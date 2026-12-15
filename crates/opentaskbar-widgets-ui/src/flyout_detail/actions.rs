// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_untyped)]
#![allow(
    clippy::duration_suboptimal_units,
    clippy::redundant_closure_for_method_calls
)]
use crate::*;
use opentaskbar_platform::quick_network;
use opentaskbar_ui::atmosphere::SurfaceAtmosphere;
use opentaskbar_ui::flyout::{FlyoutButton, QuickTile};
use std::ops::{Range, RangeInclusive};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// `MessageBeep` type for the "Default Beep" system sound (`MB_OK`).
const VOLUME_FEEDBACK_BEEP: u32 = 0;

/// Sound to play when a volume slider is released, as the Windows volume flyout does:
/// the "Default Beep" at the new level, or nothing while the output is muted. The user's
/// sound scheme decides what (if anything) is heard.
#[must_use]
pub const fn volume_feedback_beep(muted: bool) -> Option<u32> {
    if muted {
        None
    } else {
        Some(VOLUME_FEEDBACK_BEEP)
    }
}

/// Plays [`volume_feedback_beep`] for the current output state.
fn play_volume_feedback() {
    let (_, muted) = get_audio_state();
    if let Some(kind) = volume_feedback_beep(muted) {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBeep(u_type: u32) -> i32;
        }
        // SAFETY: `MessageBeep` is a stateless, asynchronous Win32 sound call.
        unsafe {
            let _ = MessageBeep(kind);
        }
    }
}

#[cfg(test)]
#[test]
fn app_mixer_sliders_are_the_odd_ids_of_their_row_range() {
    assert!(is_app_slider(101, 101..200) && is_app_slider(199, 101..200));
    assert!(is_app_slider(121, 121..132) && is_app_slider(131, 121..132));
    for id in [2, 4, 100, 122, 132, 133] {
        assert!(!is_app_slider(id, 121..132), "{id}");
    }
}

#[cfg(test)]
#[test]
fn releasing_a_volume_slider_beeps_unless_the_output_is_muted() {
    // MB_OK = the "Default Beep" sound the Windows volume flyout plays.
    assert_eq!(volume_feedback_beep(false), Some(0));
    assert_eq!(volume_feedback_beep(true), None);
}
/// Slider ids of the Brightness flyout, one per session monitor slot.
pub(crate) const BRIGHTNESS_SLIDERS: RangeInclusive<u32> = 100..=115;

/// Odd ids in an app-mixer row range are its volume sliders (even ids mute).
fn is_app_slider(id: u32, rows: Range<u32>) -> bool {
    rows.contains(&id) && id % 2 == 1
}

/// State of one open Brightness flyout.
#[derive(Default)]
pub(crate) struct BrightnessSession {
    /// Monitor id bound to slider `BRIGHTNESS_SLIDERS.start() + index`.
    pub(crate) slots: Vec<String>,
    /// Slider under the wheel and its unspent wheel delta.
    wheel: (u32, i32),
}

impl BrightnessSession {
    fn monitor(&self, slider_id: u32) -> Option<&str> {
        let slot = slider_id.checked_sub(*BRIGHTNESS_SLIDERS.start())?;
        self.slots.get(slot as usize).map(String::as_str)
    }
}

impl WidgetRuntime {
    /// Applies one Brightness flyout event. Releasing a slider keeps the flyout open.
    pub(crate) fn brightness_flyout_event(
        &mut self,
        session: &mut BrightnessSession,
        event: LiveEvent,
        settings: &mut DockSettings,
        is_dark: bool,
        settings_changed: &mut bool,
    ) -> LiveOutcome {
        match event {
            LiveEvent::Click(1) => {
                settings.set_brightness_unison(!settings.brightness_unison());
                self.tooltip_text = None;
                *settings_changed = true;
            }
            LiveEvent::Click(2) => self.refresh_brightness_forced(),
            LiveEvent::Click(3) => {
                pins::launch("ms-settings:display".to_owned());
                return LiveOutcome::Close;
            }
            LiveEvent::Slider { id, ratio } if BRIGHTNESS_SLIDERS.contains(&id) => {
                if let Some(monitor) = session.monitor(id) {
                    let level = (ratio.clamp(0.0, 1.0) * 100.0).round() as u8;
                    let _ = self.brightness.set_monitor_brightness(
                        monitor,
                        level,
                        settings.brightness_unison(),
                    );
                    self.tooltip_text = None;
                }
            }
            LiveEvent::SliderEnd { id } if BRIGHTNESS_SLIDERS.contains(&id) => {
                return LiveOutcome::KeepOpen;
            }
            LiveEvent::Wheel { id, delta, .. } if BRIGHTNESS_SLIDERS.contains(&id) => {
                if session.wheel.0 != id {
                    session.wheel = (id, 0);
                }
                let detents = wheel_detents(&mut session.wheel.1, i32::from(delta));
                if detents != 0
                    && let Some(monitor) = session.monitor(id)
                {
                    let step = i32::try_from(settings.brightness_wheel_step()).unwrap_or(5);
                    let _ = self.brightness.step_monitor_brightness(
                        monitor,
                        detents.saturating_mul(step).clamp(-100, 100) as i16,
                        settings.brightness_unison(),
                    );
                    self.tooltip_text = None;
                }
            }
            LiveEvent::Update => {}
            _ => return LiveOutcome::Close,
        }
        LiveOutcome::Update(self.build_brightness_spec(settings, is_dark, &mut session.slots))
    }
}

/// Flyout click ID of the first row in the Keyboard Layout widget flyout.
const KEYBOARD_ROW_BASE: u32 = 100;

/// Cached Wi-Fi/Bluetooth lists are reused for this long before a silent
/// background refresh. Reopening the picker inside the window is instant.
const QUICK_NETWORK_CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq, Eq)]
struct QuickBluetoothRow {
    name: String,
    battery: Option<u8>,
    glyph: u16,
    device_type_key: &'static str,
    connected: bool,
}

const fn bluetooth_device_type_key(kind: telemetry::BluetoothDeviceKind) -> &'static str {
    match kind {
        telemetry::BluetoothDeviceKind::Headphones => "BluetoothTypeHeadphones",
        telemetry::BluetoothDeviceKind::Mouse => "BluetoothTypeMouse",
        telemetry::BluetoothDeviceKind::Keyboard => "BluetoothTypeKeyboard",
        telemetry::BluetoothDeviceKind::Speaker => "BluetoothTypeSpeaker",
        telemetry::BluetoothDeviceKind::Watch => "BluetoothTypeWatch",
        telemetry::BluetoothDeviceKind::Phone => "BluetoothTypePhone",
        telemetry::BluetoothDeviceKind::Gamepad => "BluetoothTypeGamepad",
        telemetry::BluetoothDeviceKind::Generic => "BluetoothTypeDevice",
    }
}

fn wifi_network_detail_label(network: &quick_network::WifiNetwork) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(3);
    if network.connected {
        parts.push(loc::t("QuickConnected"));
    }
    if let Some(band) = network.band {
        parts.push(band.label().to_owned());
    }
    match network.security.short_label() {
        Some(sec) => parts.push(sec.to_owned()),
        None => parts.push(loc::t("QuickWifiOpen")),
    }
    parts.join(" · ")
}

#[derive(Default)]
#[allow(clippy::struct_excessive_bools)] // distinct per-radio loading/scanned flags
struct QuickNetworkSnapshot {
    wifi: Vec<quick_network::WifiNetwork>,
    bluetooth: Vec<QuickBluetoothRow>,
    wifi_access_denied: bool,
    loading: bool,
    bluetooth_loading: bool,
    message: Option<String>,
    update: Option<flyout::LiveUpdateHandle>,
    scanned: bool,
    /// Currently expanded Wi-Fi row key (`ssid` or `"__hidden__"`).
    expanded_wifi: Option<String>,
    /// Currently expanded Bluetooth row name.
    expanded_bluetooth: Option<String>,
    /// Whether the Bluetooth "Add device" nearby discovery panel is open.
    bt_searching: bool,
    /// True while a background Bluetooth inquiry scan is in flight.
    bt_nearby_loading: bool,
    /// Unpaired nearby Bluetooth devices returned by the latest inquiry scan.
    bt_nearby: Vec<QuickBluetoothRow>,
    /// SSID awaiting a password entry in the picker (secured-network click).
    wifi_password_target: Option<String>,
    /// Last committed password text for `wifi_password_target`; the inline
    /// Connect button connects with it (Enter/click-away only store it).
    wifi_password_value: String,
    /// Committed SSID text for a hidden-network prompt (empty-SSID target).
    wifi_hidden_ssid_value: String,
    refreshed: Option<Instant>,
    bluetooth_refreshed: Option<Instant>,
    /// Radio state when the cached list was produced; a toggle invalidates it.
    radios: (bool, bool),
}

fn quick_network_snapshot() -> &'static Mutex<QuickNetworkSnapshot> {
    static SNAPSHOT: OnceLock<Mutex<QuickNetworkSnapshot>> = OnceLock::new();
    SNAPSHOT.get_or_init(|| Mutex::new(QuickNetworkSnapshot::default()))
}

/// Pairs the WinRT paired-device list with the unified battery snapshot. Matching is
/// MAC-first: the peer's PnP instance and the battery row's stable id must resolve to
/// the same canonical `bt:<MAC12>` (surviving different friendly names), falling back
/// to an exact name match and then the cleaned-name substring heuristic. Only
/// verified-live rows show a battery; a stale or disconnected row (or an unknown
/// level) leaves `battery: None` — never a made-up `0`.
fn quick_bluetooth_rows(
    peers: Vec<quick_network::BluetoothPeer>,
    battery: &[telemetry::BluetoothBatteryDevice],
) -> Vec<QuickBluetoothRow> {
    peers
        .into_iter()
        .map(|peer| {
            let peer_bt = telemetry::canonical_bt_id(&peer.instance_id);
            let lower = peer.name.to_lowercase();
            let meta = peer_bt
                .as_deref()
                .and_then(|bt| {
                    battery.iter().find(|device| {
                        telemetry::canonical_bt_id(&device.id)
                            .is_some_and(|device_bt| device_bt.eq_ignore_ascii_case(bt))
                    })
                })
                .or_else(|| {
                    battery
                        .iter()
                        .find(|device| device.name.eq_ignore_ascii_case(&peer.name))
                })
                .or_else(|| {
                    battery.iter().find(|device| {
                        let name = device.name.to_lowercase();
                        !name.is_empty() && (name.contains(&lower) || lower.contains(&name))
                    })
                });
            let kind = meta.map_or_else(
                || telemetry::classify_bluetooth_device(&peer.name, &peer.instance_id),
                |device| device.kind,
            );
            let live_battery = meta
                .filter(|device| device.is_live())
                .map(|device| device.percent.min(100) as u8);
            QuickBluetoothRow {
                name: peer.name,
                battery: live_battery,
                glyph: kind.fluent_glyph_u16(),
                device_type_key: bluetooth_device_type_key(kind),
                connected: peer.connected || live_battery.is_some(),
            }
        })
        .collect()
}

static QUICK_NETWORK_SCANNING: AtomicBool = AtomicBool::new(false);
static QUICK_BLUETOOTH_SCANNING: AtomicBool = AtomicBool::new(false);

fn start_quick_network_scan(
    update: flyout::LiveUpdateHandle,
    wifi_on: bool,
    bluetooth_on: bool,
    bt_live_battery: Vec<telemetry::BluetoothBatteryDevice>,
) {
    // Wi-Fi and Bluetooth scans run on separate supervised threads: a hung
    // Bluetooth enumeration must not block the Wi-Fi list (or wedge the
    // scanning flag) forever.
    let (start_wifi, start_bluetooth, wifi_silent, bluetooth_silent) = {
        let mut state = quick_network_snapshot()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let radios_changed = state.radios != (wifi_on, bluetooth_on);
        let wifi_stale = state
            .refreshed
            .is_none_or(|at| at.elapsed() >= QUICK_NETWORK_CACHE_TTL);
        let bluetooth_stale = state
            .bluetooth_refreshed
            .is_none_or(|at| at.elapsed() >= QUICK_NETWORK_CACHE_TTL);
        state.update = Some(update);
        state.message = None;
        let start_wifi = radios_changed || wifi_stale;
        let start_bluetooth = radios_changed || bluetooth_stale;
        if start_wifi && state.refreshed.is_none() {
            state.loading = true;
        }
        if start_bluetooth && state.bluetooth_refreshed.is_none() {
            state.bluetooth_loading = true;
        }
        (
            start_wifi,
            start_bluetooth,
            state.refreshed.is_some(),
            state.bluetooth_refreshed.is_some(),
        )
    };
    if start_wifi && !QUICK_NETWORK_SCANNING.swap(true, Ordering::SeqCst) {
        let spawned = std::thread::Builder::new()
            .name("opentaskbar-quick-network".to_owned())
            .spawn(move || {
                let scan = quick_network::scan_wifi();
                let (handle, changed) = {
                    let mut state = quick_network_snapshot()
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let changed = state.wifi != scan.networks
                        || state.wifi_access_denied
                            != (scan.access == quick_network::WifiAccess::Denied);
                    state.wifi = scan.networks;
                    state.wifi_access_denied = scan.access == quick_network::WifiAccess::Denied;
                    state.loading = false;
                    state.scanned = true;
                    state.refreshed = Some(Instant::now());
                    state.radios = (wifi_on, bluetooth_on);
                    (state.update.clone(), changed)
                };
                QUICK_NETWORK_SCANNING.store(false, Ordering::SeqCst);
                if let Some(update) = handle
                    && (changed || !wifi_silent)
                {
                    update.notify();
                }
            });
        if spawned.is_err() {
            QUICK_NETWORK_SCANNING.store(false, Ordering::SeqCst);
            let mut state = quick_network_snapshot()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.loading = false;
            if !wifi_silent {
                state.message = Some(loc::t("QuickUnavailable"));
            }
        }
    }
    if start_bluetooth && !QUICK_BLUETOOTH_SCANNING.swap(true, Ordering::SeqCst) {
        let spawned = std::thread::Builder::new()
            .name("opentaskbar-quick-bluetooth".to_owned())
            .spawn(move || {
                // Supervised scan: enumeration can hang inside WinRT (observed
                // on Windows 11, where the async status query never returns),
                // so the inner thread is abandoned on timeout instead of
                // wedging this flag (and the Wi-Fi list) forever. The shared
                // cancel flag also stops the abandoned thread's bounded WinRT
                // waits as soon as the supervision window expires.
                let (tx, rx) = std::sync::mpsc::channel();
                let cancel = Arc::new(AtomicBool::new(false));
                let worker_cancel = Arc::clone(&cancel);
                let inner = std::thread::Builder::new()
                    .name("opentaskbar-quick-bluetooth-scan".to_owned())
                    .spawn(move || {
                        let battery = telemetry::query_bluetooth_battery_unified(
                            &worker_cancel,
                            &bt_live_battery,
                        );
                        let rows = quick_bluetooth_rows(quick_network::bluetooth_peers(), &battery);
                        let _ = tx.send(rows);
                    });
                let rows = match inner {
                    Ok(_) => {
                        let rows = rx.recv_timeout(Duration::from_secs(12)).ok();
                        if rows.is_none() {
                            cancel.store(true, Ordering::SeqCst);
                        }
                        rows
                    }
                    Err(_) => None,
                };
                let (handle, changed) = {
                    let mut state = quick_network_snapshot()
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let changed = rows.as_ref().is_some_and(|rows| state.bluetooth != *rows);
                    if let Some(rows) = rows {
                        state.bluetooth = rows;
                    }
                    state.bluetooth_loading = false;
                    state.bluetooth_refreshed = Some(Instant::now());
                    state.radios = (wifi_on, bluetooth_on);
                    (state.update.clone(), changed)
                };
                QUICK_BLUETOOTH_SCANNING.store(false, Ordering::SeqCst);
                if let Some(update) = handle
                    && (changed || !bluetooth_silent)
                {
                    update.notify();
                }
            });
        if spawned.is_err() {
            QUICK_BLUETOOTH_SCANNING.store(false, Ordering::SeqCst);
            let mut state = quick_network_snapshot()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.bluetooth_loading = false;
        }
    }
}

fn start_quick_wifi_connect(
    ssid: String,
    password: Option<String>,
    hidden: bool,
    update: flyout::LiveUpdateHandle,
    wifi_on: bool,
    bluetooth_on: bool,
) {
    {
        let mut state = quick_network_snapshot()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.message = None;
        state.update = Some(update);
    }
    std::thread::Builder::new()
        .name("opentaskbar-quick-wifi".to_owned())
        .spawn(move || {
            let had_password = password.is_some();
            let retry_ssid = ssid.clone();
            let retry_password = password.clone();
            let connected = if hidden {
                quick_network::connect_wifi_hidden(&ssid, password.as_deref().unwrap_or(""))
            } else {
                quick_network::connect_wifi_with_password(&ssid, password.as_deref())
            };
            let update = if connected {
                let scan = quick_network::scan_wifi();
                let mut state = quick_network_snapshot()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.wifi = scan.networks;
                state.wifi_access_denied = scan.access == quick_network::WifiAccess::Denied;
                state.loading = false;
                state.scanned = true;
                state.refreshed = Some(Instant::now());
                state.radios = (wifi_on, bluetooth_on);
                state.update.take()
            } else {
                // Keep the cached list: opening the Windows network flyout must not
                // erase the row the user just clicked. A failed password attempt
                // stays in our picker so the user can retry the network.
                if !had_password {
                    pins::launch("ms-availablenetworks:".to_owned());
                }
                let mut state = quick_network_snapshot()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.loading = false;
                if had_password {
                    // Reopen the inline prompt under the same row for a retry.
                    state.wifi_password_target = Some(if hidden {
                        String::new()
                    } else {
                        retry_ssid.clone()
                    });
                    state.wifi_password_value = retry_password.clone().unwrap_or_default();
                    if hidden {
                        state.wifi_hidden_ssid_value = retry_ssid;
                    }
                }
                state.message = Some(loc::t(if had_password {
                    "QuickWiFiConnectFailed"
                } else {
                    "QuickChangeFailed"
                }));
                state.update.take()
            };
            if let Some(update) = update {
                update.notify();
            }
        })
        .ok();
}

fn start_quick_wifi_disconnect(
    update: flyout::LiveUpdateHandle,
    wifi_on: bool,
    bluetooth_on: bool,
) {
    {
        let mut state = quick_network_snapshot()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.message = None;
        state.expanded_wifi = None;
        state.update = Some(update);
    }
    std::thread::Builder::new()
        .name("opentaskbar-quick-wifi-disc".to_owned())
        .spawn(move || {
            let disconnected = quick_network::disconnect_wifi();
            let scan = quick_network::scan_wifi();
            let update = {
                let mut state = quick_network_snapshot()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.wifi = scan.networks;
                state.wifi_access_denied = scan.access == quick_network::WifiAccess::Denied;
                state.loading = false;
                state.scanned = true;
                state.refreshed = Some(Instant::now());
                state.radios = (wifi_on, bluetooth_on);
                if !disconnected {
                    state.message = Some(loc::t("QuickChangeFailed"));
                }
                state.update.take()
            };
            if let Some(update) = update {
                update.notify();
            }
        })
        .ok();
}

/// Toggles the inline Bluetooth "Add device" nearby discovery section.
/// Returns `true` when the caller should start a background inquiry scan.
fn toggle_bluetooth_nearby_search() -> bool {
    let mut state = quick_network_snapshot()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state.bt_searching = !state.bt_searching;
    state.expanded_bluetooth = None;
    if state.bt_searching && !state.bt_nearby_loading {
        state.bt_nearby_loading = true;
        true
    } else {
        false
    }
}

/// Runs a bounded Bluetooth inquiry scan on a background thread and updates
/// `bt_nearby` (excluding already-paired devices) without blocking the UI thread.
fn start_quick_bluetooth_nearby_scan(update: flyout::LiveUpdateHandle) {
    {
        let mut state = quick_network_snapshot()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.bt_nearby_loading = true;
        state.update = Some(update);
    }
    let _ = std::thread::Builder::new()
        .name("opentaskbar-bt-nearby".to_owned())
        .spawn(move || {
            let discovered = quick_network::scan_nearby_bluetooth_peers();
            let update = {
                let mut state = quick_network_snapshot()
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let paired_names: std::collections::HashSet<String> = state
                    .bluetooth
                    .iter()
                    .map(|p| p.name.to_lowercase())
                    .collect();
                let filtered: Vec<quick_network::BluetoothPeer> = discovered
                    .into_iter()
                    .filter(|p| !paired_names.contains(&p.name.to_lowercase()))
                    .collect();
                state.bt_nearby = quick_bluetooth_rows(filtered, &[]);
                state.bt_nearby_loading = false;
                state.update.take()
            };
            if let Some(update) = update {
                update.notify();
            }
        });
}

impl WidgetRuntime {
    fn build_quick_network_spec(
        &self,
        is_dark: bool,
        focus: NetworkPickerFocus,
        show_back: bool,
    ) -> FlyoutSpec {
        let state = quick_network_snapshot()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let wifi_focus = focus == NetworkPickerFocus::Wifi;
        let password_target = state.wifi_password_target.clone();
        let expanded_wifi = state.expanded_wifi.clone();
        let expanded_bt = state.expanded_bluetooth.clone();
        let tone_rgb = if wifi_focus {
            if is_dark {
                (0x74, 0xe2, 0xc4)
            } else {
                (0x0f, 0x76, 0x6e)
            }
        } else if is_dark {
            (0xa6, 0xcb, 0xff)
        } else {
            (0x1d, 0x66, 0xd7)
        };
        let mut blocks = vec![FlyoutBlock::RadioHeader {
            back_id: show_back.then_some(10),
            glyph: if wifi_focus { 0xE701 } else { 0xE702 },
            glyph_color: tone_rgb,
            title: loc::t(if wifi_focus { "WiFi" } else { "Bluetooth" }),
            toggle_id: if wifi_focus { 1 } else { 2 },
            enabled: if wifi_focus {
                self.wifi_on
            } else {
                self.bluetooth_on
            },
            accent: tone_rgb,
        }];
        let mut location_button = false;
        if wifi_focus {
            if !self.wifi_on {
                blocks.push(FlyoutBlock::EmptyState {
                    glyph: 0xE701,
                    label: loc::t("QuickWifiOff"),
                    detail: None,
                });
            } else if state.loading && state.wifi.is_empty() {
                blocks.push(FlyoutBlock::Note(loc::t("QuickLoading")));
            } else if state.wifi.is_empty() {
                if state.wifi_access_denied {
                    blocks.push(FlyoutBlock::Note(loc::t("QuickWifiLocationRequired")));
                    location_button = true;
                } else {
                    blocks.push(FlyoutBlock::EmptyState {
                        glyph: 0xE701,
                        label: loc::t("QuickNoNetworks"),
                        detail: None,
                    });
                }
            } else {
                let connected_indices: Vec<usize> = state
                    .wifi
                    .iter()
                    .enumerate()
                    .filter_map(|(i, n)| n.connected.then_some(i))
                    .collect();
                let other_indices: Vec<usize> = state
                    .wifi
                    .iter()
                    .enumerate()
                    .filter_map(|(i, n)| (!n.connected).then_some(i))
                    .collect();
                for index in connected_indices {
                    let network = &state.wifi[index];
                    let row_key = network.ssid.as_str();
                    let is_expanded = expanded_wifi.as_deref() == Some(row_key);
                    blocks.push(FlyoutBlock::WifiNetworkRow {
                        id: 100 + index as u32,
                        ssid: network.ssid.clone(),
                        signal_bars: network.signal_bars,
                        secured: network.secured,
                        connected: true,
                        detail: Some(wifi_network_detail_label(network)),
                        expanded: is_expanded,
                    });
                    if is_expanded {
                        blocks.push(FlyoutBlock::Spacer(4.0));
                        blocks.push(FlyoutBlock::ButtonBar(vec![
                            FlyoutButton::new(304, loc::t("Cancel"), false),
                            FlyoutButton::new(305, loc::t("QuickDisconnect"), true),
                        ]));
                    }
                }
                if !other_indices.is_empty() {
                    blocks.push(FlyoutBlock::Spacer(12.0));
                    blocks.push(FlyoutBlock::Note(loc::t("QuickWifiAvailable")));
                    blocks.push(FlyoutBlock::Spacer(4.0));
                    let mut prompt_shown = false;
                    for index in other_indices {
                        let network = &state.wifi[index];
                        let row_key = network.ssid.as_str();
                        let is_expanded = expanded_wifi.as_deref() == Some(row_key)
                            || password_target.as_deref() == Some(row_key);
                        blocks.push(FlyoutBlock::WifiNetworkRow {
                            id: 100 + index as u32,
                            ssid: if network.hidden {
                                loc::t("QuickHiddenNetwork")
                            } else {
                                network.ssid.clone()
                            },
                            signal_bars: network.signal_bars,
                            secured: network.secured,
                            connected: false,
                            detail: Some(wifi_network_detail_label(network)),
                            expanded: is_expanded,
                        });
                        if !prompt_shown && is_expanded {
                            prompt_shown = true;
                            if network.hidden {
                                blocks.push(FlyoutBlock::TextInput {
                                    id: 401,
                                    label: loc::t("QuickWiFiSsidLabel"),
                                    value: state.wifi_hidden_ssid_value.clone(),
                                    numeric: false,
                                    password: false,
                                    min: 0.0,
                                    max: 0.0,
                                });
                            }
                            if network.hidden || network.secured {
                                blocks.push(FlyoutBlock::TextInput {
                                    id: 400,
                                    label: String::new(),
                                    value: state.wifi_password_value.clone(),
                                    numeric: false,
                                    password: true,
                                    min: 0.0,
                                    max: 0.0,
                                });
                            }
                            blocks.push(FlyoutBlock::Spacer(4.0));
                            blocks.push(FlyoutBlock::ButtonBar(vec![
                                FlyoutButton::new(304, loc::t("Cancel"), false),
                                FlyoutButton::new(303, loc::t("QuickWiFiConnect"), true),
                            ]));
                        }
                    }
                }
            }
        } else if !self.bluetooth_on {
            blocks.push(FlyoutBlock::EmptyState {
                glyph: 0xE702,
                label: loc::t("QuickBluetoothOff"),
                detail: None,
            });
        } else if state.bluetooth_loading && state.bluetooth.is_empty() {
            blocks.push(FlyoutBlock::Note(loc::t("QuickLoading")));
        } else if state.bluetooth.is_empty() {
            blocks.push(FlyoutBlock::EmptyState {
                glyph: 0xE702,
                label: loc::t("BluetoothNoDevices"),
                detail: None,
            });
        } else {
            let connected: Vec<(usize, &QuickBluetoothRow)> = state
                .bluetooth
                .iter()
                .enumerate()
                .filter(|(_, p)| p.connected)
                .collect();
            let paired: Vec<(usize, &QuickBluetoothRow)> = state
                .bluetooth
                .iter()
                .enumerate()
                .filter(|(_, p)| !p.connected)
                .collect();
                if !connected.is_empty() {
                    blocks.push(FlyoutBlock::Note(loc::t("QuickBluetoothConnectedDevices")));
                    blocks.push(FlyoutBlock::Spacer(4.0));
                    for (index, peer) in connected {
                        let is_expanded = expanded_bt.as_deref() == Some(peer.name.as_str());
                        blocks.push(FlyoutBlock::BluetoothPeerRow {
                            id: 200 + index as u32,
                            name: peer.name.clone(),
                            battery: peer.battery,
                            glyph: peer.glyph,
                            device_type: Some(loc::t(peer.device_type_key)),
                            connected: true,
                            expanded: is_expanded,
                        });
                        if is_expanded {
                            blocks.push(FlyoutBlock::Spacer(6.0));
                            blocks.push(FlyoutBlock::ButtonBar(vec![
                                FlyoutButton::new(304, loc::t("Cancel"), false),
                                FlyoutButton::new(302, loc::t("QuickBluetoothSettings"), true),
                            ]));
                        }
                    }
                }
                if !paired.is_empty() {
                    if !connected.is_empty() {
                        blocks.push(FlyoutBlock::Spacer(12.0));
                    }
                    blocks.push(FlyoutBlock::Note(loc::t("BluetoothDevices")));
                    blocks.push(FlyoutBlock::Spacer(4.0));
                    for (index, peer) in paired {
                        let is_expanded = expanded_bt.as_deref() == Some(peer.name.as_str());
                        blocks.push(FlyoutBlock::BluetoothPeerRow {
                            id: 200 + index as u32,
                            name: peer.name.clone(),
                            battery: None,
                            glyph: peer.glyph,
                            device_type: Some(loc::t(peer.device_type_key)),
                            connected: false,
                            expanded: is_expanded,
                        });
                        if is_expanded {
                            blocks.push(FlyoutBlock::Spacer(6.0));
                            blocks.push(FlyoutBlock::ButtonBar(vec![
                                FlyoutButton::new(304, loc::t("Cancel"), false),
                                FlyoutButton::new(302, loc::t("QuickBluetoothSettings"), true),
                            ]));
                        }
                    }
                }
            }
        if let Some(message) = &state.message {
            blocks.push(FlyoutBlock::Note(message.clone()));
        }
        let bt_searching = state.bt_searching;
        let bt_nearby_loading = state.bt_nearby_loading;
        let bt_nearby = state.bt_nearby.clone();
        drop(state);
        if location_button {
            blocks.push(FlyoutBlock::Spacer(12.0));
            blocks.push(FlyoutBlock::FullWidthButton {
                id: 301,
                label: loc::t("QuickOpenLocationSettings"),
                primary: true,
            });
        } else if !wifi_focus && self.bluetooth_on {
            blocks.push(FlyoutBlock::Spacer(12.0));
            blocks.push(FlyoutBlock::FullWidthButton {
                id: 306,
                label: if bt_searching {
                    loc::t("QuickBluetoothStopSearching")
                } else {
                    loc::t("QuickBluetoothAddDevice")
                },
                primary: false,
            });
            if bt_searching {
                blocks.push(FlyoutBlock::Spacer(12.0));
                blocks.push(FlyoutBlock::Note(loc::t("QuickBluetoothNearbyDevices")));
                blocks.push(FlyoutBlock::Spacer(4.0));
                if bt_nearby_loading && bt_nearby.is_empty() {
                    blocks.push(FlyoutBlock::Note(loc::t("QuickBluetoothSearching")));
                } else if bt_nearby.is_empty() {
                    blocks.push(FlyoutBlock::Note(loc::t("BluetoothNoDevices")));
                    blocks.push(FlyoutBlock::Spacer(6.0));
                    blocks.push(FlyoutBlock::FullWidthButton {
                        id: 302,
                        label: loc::t("QuickBluetoothSettings"),
                        primary: false,
                    });
                } else {
                    for (index, peer) in bt_nearby.iter().enumerate() {
                        let is_expanded = expanded_bt.as_deref() == Some(peer.name.as_str());
                        blocks.push(FlyoutBlock::BluetoothPeerRow {
                            id: 250 + index as u32,
                            name: peer.name.clone(),
                            battery: None,
                            glyph: peer.glyph,
                            device_type: Some(loc::t(peer.device_type_key)),
                            connected: false,
                            expanded: is_expanded,
                        });
                        if is_expanded {
                            blocks.push(FlyoutBlock::Spacer(6.0));
                            blocks.push(FlyoutBlock::ButtonBar(vec![
                                FlyoutButton::new(304, loc::t("Cancel"), false),
                                FlyoutButton::new(302, loc::t("QuickBluetoothPair"), true),
                            ]));
                        }
                    }
                }
            }
        }
        FlyoutSpec {
            atmosphere: Some(if wifi_focus {
                SurfaceAtmosphere::QuickNetworkWifi
            } else {
                SurfaceAtmosphere::QuickNetworkBluetooth
            }),
            title: String::new(),
            subtitle: None,
            width_dips: 360.0,
            blocks,
        }
    }

    /// One selectable row per installed keyboard layout, the active one highlighted.
    fn keyboard_layout_rows(
        &self,
        layouts: &[(isize, String, String)],
        id_base: u32,
    ) -> Vec<FlyoutBlock> {
        let active_hkl = active_keyboard_hkl(self.keyboard_target_hwnd);
        let active_code = active_keyboard_code();
        layouts
            .iter()
            .enumerate()
            .map(|(i, (hkl, code, display))| FlyoutBlock::BadgeRow {
                id: id_base + i as u32,
                code: code.clone(),
                title: display.clone(),
                active: if active_hkl != 0 {
                    *hkl == active_hkl
                } else {
                    code == &active_code
                },
            })
            .collect()
    }

    /// Switches the remembered foreground app (or the system default) to `layouts[index]`.
    fn activate_keyboard_layout_choice(
        &mut self,
        layouts: &[(isize, String, String)],
        index: usize,
    ) {
        let Some((hkl, code, _)) = layouts.get(index) else {
            return;
        };
        if let Some(target) = self.keyboard_target_hwnd {
            telemetry::activate_keyboard_layout_for(target, *hkl);
        } else {
            telemetry::activate_keyboard_layout(*hkl);
        }
        self.keyboard_override = Some((code.clone(), Instant::now()));
    }

    #[allow(clippy::too_many_arguments)]
    pub fn open_widget_flyout_on_edge(
        &mut self,
        id: &str,
        owner_hwnd: usize,
        is_dark: bool,
        anchor_x: i32,
        anchor_y: i32,
        edge: flyout::FlyoutEdge,
        settings: &mut DockSettings,
    ) -> bool {
        self.open_widget_flyout_with_chip_refresh(
            id,
            owner_hwnd,
            is_dark,
            anchor_x,
            anchor_y,
            edge,
            settings,
            &mut |_| {},
            &mut |_| {},
        )
    }

    /// Like [`Self::open_widget_flyout_on_edge`]; live flyouts whose values the
    /// dock chip also shows pass each fresh chip spec to `refresh_chip`, because
    /// the dock cannot repaint while its flyout runs. Once a second the runtime
    /// also polls as the dock would and hands every chip's spec to
    /// `refresh_all`, so the rest of the dock keeps moving behind the flyout.
    #[allow(clippy::too_many_arguments)]
    pub fn open_widget_flyout_with_chip_refresh(
        &mut self,
        id: &str,
        owner_hwnd: usize,
        is_dark: bool,
        anchor_x: i32,
        anchor_y: i32,
        edge: flyout::FlyoutEdge,
        settings: &mut DockSettings,
        refresh_chip: &mut dyn FnMut(&WidgetChipSpec),
        refresh_all: &mut dyn FnMut(&crate::ChipSpecSource<'_>),
    ) -> bool {
        let background_id = id;
        // Media is flyout-free unless its opt-in player flyout is enabled.
        let has_flyout = matches!(id, "quicknetwork" | "quicknetworkwifi" | "quicknetworkbt")
            || widget_has_flyout(id)
            || (id == "media" && media_player_flyout_enabled(settings));
        if !has_flyout {
            return false;
        }
        let border = BorderStyle::from_widget_settings(is_dark, settings);
        let mut options = flyout::FlyoutOptions::default().with_edge(edge);
        if canonical_widget_id(id) == "brightness" && settings.brightness_wheel_enabled() {
            options =
                options.with_wheel_any_slider(settings.brightness_wheel_step() as f32 / 100.0);
        }
        // Both run the flyout modally on the dock thread; once a second they
        // let this runtime poll and repaint the dock chips (`refresh_all`).
        macro_rules! show_primary {
            ($spec:expr) => {{
                let spec: FlyoutSpec = $spec;
                flyout::with_background_tick(
                    &mut || self.background_refresh(background_id, settings, is_dark, refresh_all),
                    || {
                        flyout::show_primary_with_options(
                            owner_hwnd, is_dark, anchor_x, anchor_y, spec, border, options,
                        )
                    },
                )
            }};
        }
        macro_rules! show_live {
            ($wid:expr, $init:expr, $handler:expr) => {
                flyout::show_flyout_live_with_options(
                    $wid,
                    owner_hwnd,
                    is_dark,
                    anchor_x,
                    anchor_y,
                    $init,
                    border,
                    options.with_background_events(),
                    |ev| match ev {
                        LiveEvent::Background => {
                            self.background_refresh(background_id, settings, is_dark, refresh_all);
                            LiveOutcome::Unchanged
                        }
                        // A fresh handler per event: it borrows the runtime only
                        // while it runs, which leaves the arm above free to.
                        ev => ($handler)(ev),
                    },
                )
            };
        }
        let toggle_app_mute = |idx: usize| {
            if let Some(session) = media_ext::list_app_sessions().get(idx) {
                let _ = media_ext::set_app_mute(&session.session_id, !session.muted);
            }
        };
        let set_app_vol = |idx: usize, ratio: f32| {
            if let Some(session) = media_ext::list_app_sessions().get(idx) {
                let _ =
                    media_ext::set_app_volume(&session.session_id, (ratio * 100.0).round() as u32);
            }
        };

        if id.eq_ignore_ascii_case("calendar") {
            let handle = flyout::LiveUpdateHandle::new();
            crate::calendar::set_live_update_handle(Some(handle.clone()));
            flyout::set_next_live_update_handle(Some(handle));
            let (init, mut primary_url, mut row_urls) =
                crate::calendar::flyout_with_links(settings, is_dark);
            show_live!("calendar", init, |ev| match ev {
                LiveEvent::Click(crate::calendar::ACTION_JOIN_PRIMARY) => {
                    if let Some(ref url) = primary_url {
                        crate::calendar::launch_meeting_url(url);
                    }
                    LiveOutcome::Close
                }
                LiveEvent::Click(crate::calendar::ACTION_REFRESH) => {
                    crate::calendar::force_refresh(settings);
                    let (spec, next_primary, next_rows) =
                        crate::calendar::flyout_with_links(settings, is_dark);
                    primary_url = next_primary;
                    row_urls = next_rows;
                    LiveOutcome::Update(spec)
                }
                LiveEvent::Click(crate::calendar::ACTION_OPEN_SETTINGS) => {
                    self.open_settings_for_widget("calendar");
                    LiveOutcome::Close
                }
                LiveEvent::Click(btn) if btn >= crate::calendar::ACTION_TIMELINE_BASE => {
                    let idx = (btn - crate::calendar::ACTION_TIMELINE_BASE) as usize;
                    if let Some(Some(url)) = row_urls.get(idx) {
                        crate::calendar::launch_meeting_url(url);
                        LiveOutcome::Close
                    } else {
                        let (spec, next_primary, next_rows) =
                            crate::calendar::flyout_with_links(settings, is_dark);
                        primary_url = next_primary;
                        row_urls = next_rows;
                        LiveOutcome::Update(spec)
                    }
                }
                _ => {
                    let (spec, next_primary, next_rows) =
                        crate::calendar::flyout_with_links(settings, is_dark);
                    primary_url = next_primary;
                    row_urls = next_rows;
                    LiveOutcome::Update(spec)
                }
            });
            crate::calendar::set_live_update_handle(None);
            return false;
        }

        if let Some(widget) = telemetry::DeveloperWidget::from_id(id) {
            let mut state = crate::developer::DeveloperFlyoutState::default();
            let init = crate::developer::flyout_with_state(widget, settings, state);
            show_live!(id, init, |ev| match ev {
                LiveEvent::Click(action_id) => {
                    match crate::developer::handle_flyout_click(
                        widget, settings, &mut state, action_id,
                    ) {
                        crate::developer::DeveloperClickOutcome::OpenUrl(url) => {
                            pins::launch(url);
                            LiveOutcome::Close
                        }
                        crate::developer::DeveloperClickOutcome::RefreshFeed => {
                            crate::developer::request_refresh(widget);
                            LiveOutcome::Update(crate::developer::flyout_with_state(
                                widget, settings, state,
                            ))
                        }
                        crate::developer::DeveloperClickOutcome::Refresh
                        | crate::developer::DeveloperClickOutcome::None => LiveOutcome::Update(
                            crate::developer::flyout_with_state(widget, settings, state),
                        ),
                    }
                }
                _ => LiveOutcome::Update(crate::developer::flyout_with_state(
                    widget, settings, state,
                )),
            });
            return false;
        }

        if custom_widgets::is_custom(id) {
            let init = custom_widgets::flyout(id).unwrap_or_else(|| FlyoutSpec {
                atmosphere: None,
                title: widget_name(id),
                subtitle: None,
                width_dips: 280.0,
                blocks: vec![FlyoutBlock::Note(loc::t("AiUsageStatusLoading"))],
            });
            show_live!(id, init.clone(), |ev| match ev {
                LiveEvent::Click(action_id) => {
                    custom_widgets::click_widget(id, action_id, settings);
                    LiveOutcome::Close
                }
                _ =>
                    LiveOutcome::Update(custom_widgets::flyout(id).unwrap_or_else(|| init.clone()),),
            });
            return false;
        }

        let raw_id = id;
        let id = canonical_widget_id(id);
        if matches!(id, "quicknotes" | "todo" | "filedrop" | "clipboardhistory")
            && let Ok(mut store) = self.local_widget_store.lock()
        {
            store.ensure_loaded();
        }

        if let Some(analytics) = telemetry::analytics_provider_meta(id) {
            let handle = flyout::LiveUpdateHandle::new();
            if let Ok(mut slot) = self.analytics_live_update.lock() {
                *slot = Some(handle.clone());
            }
            flyout::set_next_live_update_handle(Some(handle));
            let init = self.build_analytics_spec(analytics.id, settings, is_dark);
            show_live!(analytics.id, init, |ev| match ev {
                LiveEvent::Click(1) => {
                    self.refresh_analytics_provider(analytics.id, settings, true);
                    LiveOutcome::Update(self.build_analytics_spec(analytics.id, settings, is_dark))
                }
                LiveEvent::Click(2) => {
                    let url = telemetry::analytics_dashboard_url(analytics.id, settings);
                    if !url.is_empty() {
                        pins::launch(url);
                    }
                    LiveOutcome::Close
                }
                LiveEvent::Click(3) => {
                    self.open_settings_for_widget(analytics.id);
                    LiveOutcome::Close
                }
                _ => {
                    LiveOutcome::Update(self.build_analytics_spec(analytics.id, settings, is_dark))
                }
            });
            if let Ok(mut slot) = self.analytics_live_update.lock() {
                *slot = None;
            }
            return false;
        }

        match id {
            "quicknotes" => {
                let mut view = local_widgets::QuickNotesView::default();
                let init = if let Ok(store) = self.local_widget_store.lock() {
                    local_widgets::restore_note_draft(&store, &mut view);
                    local_widgets::quick_notes_spec(&store, &view, is_dark)
                } else {
                    FlyoutSpec {
                        atmosphere: None,
                        title: loc::t("WidgetQuickNotes"),
                        subtitle: None,
                        width_dips: 320.0,
                        blocks: vec![FlyoutBlock::Note(loc::t("LocalWidgetDataError"))],
                    }
                };
                show_live!("quicknotes", init.clone(), |ev| match ev {
                    LiveEvent::TextChange { id, text } => {
                        match id {
                            local_widgets::NOTE_TITLE_ID => view.title = text,
                            local_widgets::NOTE_BODY_ID => view.body = text,
                            _ => {}
                        }
                        view.dirty = true;
                        view.message_key = None;
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::quick_notes_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Update => {
                        if view.dirty {
                            let saved = self
                                .local_widget_store
                                .lock()
                                .map_err(|_| {
                                    std::io::Error::other("local widget data lock poisoned")
                                })
                                .and_then(|mut store| {
                                    local_widgets::persist_note_draft(&mut store, &view)
                                });
                            if let Err(error) = saved {
                                view.message_key = Some(local_widgets::error_key(&error));
                            }
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::quick_notes_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::NOTE_NEW_ID) => {
                        if view.dirty {
                            view.message_key = Some("QuickNotesDraftUnsaved");
                        } else {
                            view.selected_id = None;
                            view.creating = true;
                            view.title.clear();
                            view.body.clear();
                            view.confirm_delete_id = None;
                            view.confirm_discard = false;
                            view.message_key = None;
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::quick_notes_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::TextCommit {
                        id: local_widgets::NOTE_TITLE_ID,
                        text,
                    } => {
                        view.title = text;
                        view.dirty = true;
                        view.message_key = None;
                        let saved = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|mut store| {
                                local_widgets::persist_note_draft(&mut store, &view)
                            });
                        if let Err(error) = saved {
                            view.message_key = Some(local_widgets::error_key(&error));
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::quick_notes_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::TextCommit {
                        id: local_widgets::NOTE_BODY_ID,
                        text,
                    } => {
                        view.body = text;
                        view.dirty = true;
                        view.message_key = None;
                        let saved = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|mut store| {
                                local_widgets::persist_note_draft(&mut store, &view)
                            });
                        if let Err(error) = saved {
                            view.message_key = Some(local_widgets::error_key(&error));
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::quick_notes_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::NOTE_SAVE_ID) => {
                        let save_result = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|mut store| {
                                store.transact(|data| {
                                    let note_id = if let Some(note_id) = view.selected_id {
                                        data.update_note(
                                            note_id,
                                            view.title.clone(),
                                            view.body.clone(),
                                            local_widgets::current_unix_millis(),
                                        )?;
                                        note_id
                                    } else {
                                        data.add_note(
                                            view.title.clone(),
                                            view.body.clone(),
                                            local_widgets::current_unix_millis(),
                                        )?
                                    };
                                    data.clear_quick_note_draft();
                                    Ok(note_id)
                                })
                            });
                        match save_result {
                            Ok(note_id) => {
                                view.selected_id = Some(note_id);
                                view.creating = false;
                                view.dirty = false;
                                view.confirm_discard = false;
                                view.confirm_delete_id = None;
                                view.message_key = None;
                            }
                            Err(error) => view.message_key = Some(local_widgets::error_key(&error)),
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::quick_notes_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::NOTE_PIN_ID) => {
                        let result = view.selected_id.map_or_else(
                            || Err(std::io::Error::other("no note selected")),
                            |note_id| {
                                self.local_widget_store
                                    .lock()
                                    .map_err(|_| {
                                        std::io::Error::other("local widget data lock poisoned")
                                    })
                                    .and_then(|mut store| {
                                        let pin = store
                                            .data()
                                            .and_then(|data| {
                                                data.notes().iter().find(|note| note.id == note_id)
                                            })
                                            .is_some_and(|note| !note.pinned);
                                        store.transact(|data| data.set_note_pinned(note_id, pin))
                                    })
                            },
                        );
                        if let Err(error) = result {
                            view.message_key = Some(local_widgets::error_key(&error));
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::quick_notes_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::NOTE_DELETE_ID) => {
                        view.confirm_delete_id = view.selected_id;
                        view.confirm_discard = false;
                        view.message_key = None;
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::quick_notes_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::NOTE_CONFIRM_DELETE_ID) => {
                        let result = view.selected_id.map_or_else(
                            || Err(std::io::Error::other("no note selected")),
                            |note_id| {
                                self.local_widget_store
                                    .lock()
                                    .map_err(|_| {
                                        std::io::Error::other("local widget data lock poisoned")
                                    })
                                    .and_then(|mut store| {
                                        store.transact(|data| data.delete_note(note_id))
                                    })
                            },
                        );
                        match result {
                            Ok(()) => {
                                view = local_widgets::QuickNotesView::default();
                                if let Ok(store) = self.local_widget_store.lock()
                                    && let Some(note_id) = local_widgets::default_note_id(&store)
                                {
                                    local_widgets::select_note(&store, &mut view, note_id);
                                }
                            }
                            Err(error) => view.message_key = Some(local_widgets::error_key(&error)),
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::quick_notes_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::NOTE_CANCEL_DELETE_ID) => {
                        view.confirm_delete_id = None;
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::quick_notes_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::NOTE_DISCARD_ID) => {
                        view.confirm_discard = true;
                        view.confirm_delete_id = None;
                        view.message_key = None;
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::quick_notes_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::NOTE_CONFIRM_DISCARD_ID) => {
                        let result = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|mut store| {
                                store.transact(|data| {
                                    data.clear_quick_note_draft();
                                    Ok(())
                                })
                            });
                        match result {
                            Ok(()) => {
                                let selected_id = view.selected_id;
                                view = local_widgets::QuickNotesView::default();
                                if let Some(selected_id) = selected_id
                                    && let Ok(store) = self.local_widget_store.lock()
                                {
                                    local_widgets::select_note(&store, &mut view, selected_id);
                                }
                            }
                            Err(error) => view.message_key = Some(local_widgets::error_key(&error)),
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::quick_notes_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::NOTE_CANCEL_DISCARD_ID) => {
                        view.confirm_discard = false;
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::quick_notes_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(id)
                        if (local_widgets::NOTE_ROW_BASE..local_widgets::NOTE_ROW_BASE + 200)
                            .contains(&id) =>
                    {
                        if view.dirty {
                            view.message_key = Some("QuickNotesDraftUnsaved");
                        } else if let Ok(store) = self.local_widget_store.lock() {
                            let index = (id - local_widgets::NOTE_ROW_BASE) as usize;
                            let note_id = store
                                .data()
                                .and_then(|data| {
                                    local_widgets::ordered_notes(data).get(index).copied()
                                })
                                .map(|note| note.id);
                            if let Some(note_id) = note_id {
                                local_widgets::select_note(&store, &mut view, note_id);
                            }
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::quick_notes_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::NOTE_RETRY_ID) => {
                        if let Ok(mut store) = self.local_widget_store.lock() {
                            store.retry();
                            local_widgets::restore_note_draft(&store, &mut view);
                            LiveOutcome::Update(local_widgets::quick_notes_spec(
                                &store, &view, is_dark,
                            ))
                        } else {
                            LiveOutcome::Update(init.clone())
                        }
                    }
                    _ => LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                        local_widgets::quick_notes_spec(&store, &view, is_dark)
                    } else {
                        init.clone()
                    }),
                });
            }
            "todo" => {
                let mut view = local_widgets::TodoView::default();
                let init = if let Ok(store) = self.local_widget_store.lock() {
                    view.selected_id = local_widgets::default_task_id(&store);
                    local_widgets::todo_spec(&store, &view, is_dark)
                } else {
                    FlyoutSpec {
                        atmosphere: None,
                        title: loc::t("WidgetTodo"),
                        subtitle: None,
                        width_dips: 320.0,
                        blocks: vec![FlyoutBlock::Note(loc::t("LocalWidgetDataError"))],
                    }
                };
                show_live!("todo", init.clone(), |ev| match ev {
                    LiveEvent::TextCommit {
                        id: local_widgets::TASK_ADD_ID,
                        text,
                    } => {
                        let result = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|mut store| {
                                store.transact(|data| {
                                    data.add_task(text, local_widgets::current_unix_millis())
                                })
                            });
                        match result {
                            Ok(task_id) => {
                                view.selected_id = Some(task_id);
                                view.message_key = None;
                            }
                            Err(error) => view.message_key = Some(local_widgets::error_key(&error)),
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::todo_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::TASK_COMPLETE_ID) => {
                        let result = view.selected_id.map_or_else(
                            || Err(std::io::Error::other("no task selected")),
                            |task_id| {
                                self.local_widget_store
                                    .lock()
                                    .map_err(|_| {
                                        std::io::Error::other("local widget data lock poisoned")
                                    })
                                    .and_then(|mut store| {
                                        let completed = store
                                            .data()
                                            .and_then(|data| {
                                                data.tasks().iter().find(|task| task.id == task_id)
                                            })
                                            .is_some_and(|task| !task.completed);
                                        store.transact(|data| {
                                            data.set_task_completed(task_id, completed)
                                        })
                                    })
                            },
                        );
                        if let Err(error) = result {
                            view.message_key = Some(local_widgets::error_key(&error));
                        } else {
                            view.message_key = None;
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::todo_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::TASK_DELETE_ID) => {
                        view.confirm_delete_id = view.selected_id;
                        view.message_key = None;
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::todo_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::TASK_CONFIRM_DELETE_ID) => {
                        let result = view.selected_id.map_or_else(
                            || Err(std::io::Error::other("no task selected")),
                            |task_id| {
                                self.local_widget_store
                                    .lock()
                                    .map_err(|_| {
                                        std::io::Error::other("local widget data lock poisoned")
                                    })
                                    .and_then(|mut store| {
                                        store.transact(|data| data.delete_task(task_id))
                                    })
                            },
                        );
                        match result {
                            Ok(()) => {
                                view.confirm_delete_id = None;
                                view.message_key = None;
                                if let Ok(store) = self.local_widget_store.lock() {
                                    view.selected_id = local_widgets::default_task_id(&store);
                                }
                            }
                            Err(error) => view.message_key = Some(local_widgets::error_key(&error)),
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::todo_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::TASK_CANCEL_DELETE_ID) => {
                        view.confirm_delete_id = None;
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::todo_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(id)
                        if (local_widgets::TASK_ROW_BASE..local_widgets::TASK_ROW_BASE + 500)
                            .contains(&id) =>
                    {
                        let index = (id - local_widgets::TASK_ROW_BASE) as usize;
                        if let Ok(store) = self.local_widget_store.lock() {
                            view.selected_id = store
                                .data()
                                .and_then(|data| {
                                    local_widgets::ordered_tasks(data).get(index).copied()
                                })
                                .map(|task| task.id);
                            view.confirm_delete_id = None;
                            view.message_key = None;
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::todo_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::TASK_RETRY_ID) => {
                        if let Ok(mut store) = self.local_widget_store.lock() {
                            store.retry();
                            view.selected_id = local_widgets::default_task_id(&store);
                            LiveOutcome::Update(local_widgets::todo_spec(&store, &view, is_dark))
                        } else {
                            LiveOutcome::Update(init.clone())
                        }
                    }
                    _ => LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                        local_widgets::todo_spec(&store, &view, is_dark)
                    } else {
                        init.clone()
                    }),
                });
            }
            "clipboardhistory" => {
                let mut settings_changed = false;
                let mut view = local_widgets::ClipboardHistoryView::default();
                let unavailable = || FlyoutSpec {
                    atmosphere: None,
                    title: loc::t("WidgetClipboard"),
                    subtitle: None,
                    width_dips: 440.0,
                    blocks: vec![FlyoutBlock::Note(loc::t("LocalWidgetDataError"))],
                };
                let init = if let Ok(mut store) = self.local_widget_store.lock() {
                    local_widgets::open_clipboard_history_spec(
                        &mut store,
                        &view,
                        settings.clipboard_history_enabled(),
                        settings.clipboard_retention_days(),
                        is_dark,
                    )
                } else {
                    unavailable()
                };
                show_live!("clipboardhistory", init, |ev| match ev {
                    LiveEvent::TextChange { id, text }
                        if id == local_widgets::CLIPBOARD_SEARCH_ID =>
                    {
                        view.search = text.chars().take(120).collect();
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::clipboard_history_spec(
                                &store,
                                &view,
                                settings.clipboard_history_enabled(),
                                is_dark,
                            )
                        } else {
                            unavailable()
                        })
                    }
                    LiveEvent::TextCommit { id, text }
                        if id == local_widgets::CLIPBOARD_SEARCH_ID =>
                    {
                        view.search = text.chars().take(120).collect();
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::clipboard_history_spec(
                                &store,
                                &view,
                                settings.clipboard_history_enabled(),
                                is_dark,
                            )
                        } else {
                            unavailable()
                        })
                    }
                    LiveEvent::Click(local_widgets::CLIPBOARD_ENABLE_ID) => {
                        if !settings.clipboard_history_enabled() {
                            settings.set_clipboard_history_enabled(true);
                            settings_changed = true;
                        }
                        LiveOutcome::Close
                    }
                    LiveEvent::Click(local_widgets::CLIPBOARD_CANCEL_CLEAR_ID)
                        if !settings.clipboard_history_enabled() =>
                        LiveOutcome::Close,
                    LiveEvent::Click(local_widgets::CLIPBOARD_CANCEL_CLEAR_ID) => {
                        view.confirm_clear = false;
                        view.message_key = None;
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::clipboard_history_spec(
                                &store,
                                &view,
                                settings.clipboard_history_enabled(),
                                is_dark,
                            )
                        } else {
                            unavailable()
                        })
                    }
                    LiveEvent::Click(local_widgets::CLIPBOARD_CLEAR_ID) => {
                        view.confirm_clear = true;
                        view.message_key = None;
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::clipboard_history_spec(
                                &store,
                                &view,
                                settings.clipboard_history_enabled(),
                                is_dark,
                            )
                        } else {
                            unavailable()
                        })
                    }
                    LiveEvent::Click(local_widgets::CLIPBOARD_CONFIRM_CLEAR_ID) => {
                        let result = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|mut store| {
                                store.transact(|data| {
                                    data.clear_clipboard_history();
                                    Ok(())
                                })
                            });
                        if result.is_ok() {
                            view.clear_cache();
                        }
                        view.confirm_clear = false;
                        view.message_key = Some(if result.is_ok() {
                            "ClipboardCleared"
                        } else {
                            "LocalWidgetDataError"
                        });
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::clipboard_history_spec(
                                &store,
                                &view,
                                settings.clipboard_history_enabled(),
                                is_dark,
                            )
                        } else {
                            unavailable()
                        })
                    }
                    LiveEvent::Click(id)
                        if (local_widgets::CLIPBOARD_PIN_BASE
                            ..local_widgets::CLIPBOARD_PIN_BASE
                                + local_widgets::CLIPBOARD_ACTION_STRIDE)
                            .contains(&id) =>
                    {
                        let index = (id - local_widgets::CLIPBOARD_PIN_BASE) as usize;
                        let result = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|mut store| {
                                let (entry_id, _, pinned) = local_widgets::clipboard_text_entry_at(
                                    &store,
                                    index,
                                    &view.search,
                                )?;
                                store.transact(|data| {
                                    data.set_clipboard_entry_pinned(entry_id, !pinned)
                                })
                            });
                        view.message_key = result.is_err().then_some("LocalWidgetDataError");
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::clipboard_history_spec(
                                &store,
                                &view,
                                settings.clipboard_history_enabled(),
                                is_dark,
                            )
                        } else {
                            unavailable()
                        })
                    }
                    LiveEvent::Click(id)
                        if (local_widgets::CLIPBOARD_DELETE_BASE
                            ..local_widgets::CLIPBOARD_DELETE_BASE
                                + local_widgets::CLIPBOARD_ACTION_STRIDE)
                            .contains(&id) =>
                    {
                        let index = (id - local_widgets::CLIPBOARD_DELETE_BASE) as usize;
                        let result = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|mut store| {
                                let (entry_id, _, _) = local_widgets::clipboard_text_entry_at(
                                    &store,
                                    index,
                                    &view.search,
                                )?;
                                store.transact(|data| data.delete_clipboard_entry(entry_id))
                            });
                        view.message_key = result.is_err().then_some("LocalWidgetDataError");
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::clipboard_history_spec(
                                &store,
                                &view,
                                settings.clipboard_history_enabled(),
                                is_dark,
                            )
                        } else {
                            unavailable()
                        })
                    }
                    LiveEvent::Click(id)
                        if (local_widgets::CLIPBOARD_IMAGE_DELETE_BASE
                            ..local_widgets::CLIPBOARD_IMAGE_DELETE_BASE
                                + local_widgets::CLIPBOARD_ACTION_STRIDE)
                            .contains(&id) =>
                    {
                        let index = (id - local_widgets::CLIPBOARD_IMAGE_DELETE_BASE) as usize;
                        let deleted_id = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|mut store| {
                                let (entry_id, _, _) = local_widgets::clipboard_image_entry_at(
                                    &store,
                                    index,
                                    &view.search,
                                )?;
                                store.transact(|data| data.delete_clipboard_entry(entry_id))?;
                                Ok(entry_id)
                            });
                        if let Ok(entry_id) = deleted_id {
                            view.evict_cached_image(entry_id);
                            view.message_key = None;
                        } else {
                            view.message_key = Some("LocalWidgetDataError");
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::clipboard_history_spec(
                                &store,
                                &view,
                                settings.clipboard_history_enabled(),
                                is_dark,
                            )
                        } else {
                            unavailable()
                        })
                    }
                    LiveEvent::Click(id)
                        if (local_widgets::CLIPBOARD_IMAGE_COPY_BASE
                            ..local_widgets::CLIPBOARD_IMAGE_COPY_BASE
                                + local_widgets::CLIPBOARD_ACTION_STRIDE)
                            .contains(&id) =>
                    {
                        let index = (id - local_widgets::CLIPBOARD_IMAGE_COPY_BASE) as usize;
                        let clicked_id = self.local_widget_store.lock().ok().and_then(|store| {
                            local_widgets::clipboard_image_entry_at(&store, index, &view.search)
                                .ok()
                                .map(|(entry_id, _, _)| entry_id)
                        });
                        if let Some(entry_id) = clicked_id {
                            view.enlarged_image_id = if view.enlarged_image_id == Some(entry_id) {
                                None
                            } else {
                                Some(entry_id)
                            };
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::clipboard_history_spec(
                                &store,
                                &view,
                                settings.clipboard_history_enabled(),
                                is_dark,
                            )
                        } else {
                            unavailable()
                        })
                    }
                    LiveEvent::Click(local_widgets::CLIPBOARD_ENLARGED_CLOSE_ID) => {
                        view.enlarged_image_id = None;
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::clipboard_history_spec(
                                &store,
                                &view,
                                settings.clipboard_history_enabled(),
                                is_dark,
                            )
                        } else {
                            unavailable()
                        })
                    }
                    LiveEvent::Click(local_widgets::CLIPBOARD_ENLARGED_COPY_ID) => {
                        let content = view.enlarged_image_id.and_then(|entry_id| {
                            self.local_widget_store.lock().ok().and_then(|store| {
                                local_widgets::clipboard_entry_by_id(&store, entry_id).ok()
                            })
                        });
                        let owner = owner_hwnd as _;
                        if content.is_some_and(|content| {
                            // SAFETY: `owner` is the live flyout window on this UI thread.
                            unsafe {
                                opentaskbar_platform::clipboard_history::write_clipboard_entry(
                                    owner, &content,
                                )
                            }
                        }) {
                            LiveOutcome::Close
                        } else {
                            view.message_key = Some("ErrorClipboardCopy");
                            LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                                local_widgets::clipboard_history_spec(
                                    &store,
                                    &view,
                                    settings.clipboard_history_enabled(),
                                    is_dark,
                                )
                            } else {
                                unavailable()
                            })
                        }
                    }
                    LiveEvent::Click(id)
                        if (local_widgets::CLIPBOARD_OPEN_BASE
                            ..local_widgets::CLIPBOARD_OPEN_BASE
                                + local_widgets::CLIPBOARD_ACTION_STRIDE)
                            .contains(&id) =>
                    {
                        let index = (id - local_widgets::CLIPBOARD_OPEN_BASE) as usize;
                        let target = self.local_widget_store.lock().ok().and_then(|store| {
                            let (_, content, _) =
                                local_widgets::clipboard_text_entry_at(&store, index, &view.search)
                                    .ok()?;
                            match content {
                                opentaskbar_core::local_widget_data::ClipboardEntryContent::Text(
                                    t,
                                ) => Some(t),
                                opentaskbar_core::local_widget_data::ClipboardEntryContent::PngBase64(_) => {
                                    None
                                }
                            }
                        });
                        if let Some(raw) = target {
                            let trimmed = raw.trim().trim_matches('"');
                            if trimmed.starts_with("https://")
                                || trimmed.starts_with("http://")
                                || std::fs::metadata(trimmed).is_ok()
                            {
                                pins::launch(trimmed.to_owned());
                                return LiveOutcome::Close;
                            }
                        }
                        LiveOutcome::KeepOpen
                    }
                    LiveEvent::Click(id)
                        if (local_widgets::CLIPBOARD_COPY_BASE
                            ..local_widgets::CLIPBOARD_COPY_BASE
                                + local_widgets::CLIPBOARD_ACTION_STRIDE)
                            .contains(&id) =>
                    {
                        let index = (id - local_widgets::CLIPBOARD_COPY_BASE) as usize;
                        let content = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|store| {
                                local_widgets::clipboard_text_entry_at(&store, index, &view.search)
                                    .map(|(_, content, _)| content)
                            });
                        let owner = owner_hwnd as _;
                        if content.is_ok_and(|content| {
                            // SAFETY: `owner` is the live flyout window on this UI thread.
                            unsafe {
                                opentaskbar_platform::clipboard_history::write_clipboard_entry(
                                    owner, &content,
                                )
                            }
                        }) {
                            LiveOutcome::Close
                        } else {
                            view.message_key = Some("ErrorClipboardCopy");
                            LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                                local_widgets::clipboard_history_spec(
                                    &store,
                                    &view,
                                    settings.clipboard_history_enabled(),
                                    is_dark,
                                )
                            } else {
                                unavailable()
                            })
                        }
                    }
                    LiveEvent::Click(local_widgets::CLIPBOARD_RETRY_ID) => {
                        if let Ok(mut store) = self.local_widget_store.lock() {
                            store.retry();
                            LiveOutcome::Update(local_widgets::open_clipboard_history_spec(
                                &mut store,
                                &view,
                                settings.clipboard_history_enabled(),
                                settings.clipboard_retention_days(),
                                is_dark,
                            ))
                        } else {
                            LiveOutcome::Update(unavailable())
                        }
                    }
                    _ => LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                        local_widgets::clipboard_history_spec(
                            &store,
                            &view,
                            settings.clipboard_history_enabled(),
                            is_dark,
                        )
                    } else {
                        unavailable()
                    }),
                });
                return Self::flyout_settings_changed("clipboardhistory", settings_changed);
            }
            "filedrop" => {
                let mut view = local_widgets::FileDropView::default();
                let init = if let Ok(store) = self.local_widget_store.lock() {
                    local_widgets::file_drop_spec(&store, &view, is_dark)
                } else {
                    FlyoutSpec {
                        atmosphere: None,
                        title: loc::t("WidgetFileDrop"),
                        subtitle: None,
                        width_dips: 320.0,
                        blocks: vec![FlyoutBlock::Note(loc::t("LocalWidgetDataError"))],
                    }
                };
                show_live!("filedrop", init.clone(), |ev| match ev {
                    LiveEvent::Click(local_widgets::FILE_DROP_ZONE_ID) => {
                        let paths = opentaskbar_platform::file_dialog::pick_files(owner_hwnd);
                        if !paths.is_empty() {
                            let result = self
                                .local_widget_store
                                .lock()
                                .map_err(|_| {
                                    std::io::Error::other("local widget data lock poisoned")
                                })
                                .and_then(|mut store| {
                                    local_widgets::add_file_drop_references(
                                        &mut store,
                                        &paths,
                                        settings.shelf_max_items(),
                                    )
                                });
                            view.message = match result {
                                Ok(summary) if summary.limit_reached => {
                                    Some(loc::t("FileDropLimitReached"))
                                }
                                Ok(summary) if summary.added > 0 => {
                                    Some(loc::t_fmt("FileDropAdded", &[&summary.added.to_string()]))
                                }
                                Ok(summary) if summary.duplicates > 0 => {
                                    Some(loc::t("FileDropAlreadyPresent"))
                                }
                                Ok(_) => Some(loc::t("FileDropNothingToAdd")),
                                Err(error) => {
                                    Some(loc::t(local_widgets::file_drop_data_error_key(&error)))
                                }
                            };
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::file_drop_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::DropFiles {
                        id: local_widgets::FILE_DROP_ZONE_ID,
                        paths,
                    } => {
                        let result = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|mut store| {
                                local_widgets::add_file_drop_references(
                                    &mut store,
                                    &paths,
                                    settings.shelf_max_items(),
                                )
                            });
                        view.message = match result {
                            Ok(summary) if summary.limit_reached => {
                                Some(loc::t("FileDropLimitReached"))
                            }
                            Ok(summary) if summary.added > 0 => {
                                Some(loc::t_fmt("FileDropAdded", &[&summary.added.to_string()]))
                            }
                            Ok(summary) if summary.duplicates > 0 => {
                                Some(loc::t("FileDropAlreadyPresent"))
                            }
                            Ok(_) => Some(loc::t("FileDropNothingToAdd")),
                            Err(error) => {
                                Some(loc::t(local_widgets::file_drop_data_error_key(&error)))
                            }
                        };
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::file_drop_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::FILE_DROP_CLEAR_ID) => {
                        if settings.shelf_confirm_clear() {
                            view.confirm_clear = true;
                            view.message = None;
                        } else {
                            let result = self
                                .local_widget_store
                                .lock()
                                .map_err(|_| {
                                    std::io::Error::other("local widget data lock poisoned")
                                })
                                .and_then(|mut store| {
                                    store.transact(|data| {
                                        data.clear_file_references();
                                        Ok(())
                                    })
                                });
                            view.message = result.map_or_else(
                                |error| Some(loc::t(local_widgets::error_key(&error))),
                                |()| Some(loc::t("FileDropCleared")),
                            );
                        }
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::file_drop_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::FILE_DROP_CONFIRM_CLEAR_ID) => {
                        let result = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|mut store| {
                                store.transact(|data| {
                                    data.clear_file_references();
                                    Ok(())
                                })
                            });
                        view.confirm_clear = false;
                        view.message = result.map_or_else(
                            |error| Some(loc::t(local_widgets::error_key(&error))),
                            |()| Some(loc::t("FileDropCleared")),
                        );
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::file_drop_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::FILE_DROP_CANCEL_CLEAR_ID) => {
                        view.confirm_clear = false;
                        view.message = None;
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::file_drop_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(local_widgets::FILE_DROP_OPEN_FOLDER_ID) => {
                        let folder = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|store| local_widgets::file_drop_path_at(&store, 0))
                            .and_then(|path| {
                                let item_path = std::path::Path::new(&path);
                                let folder = match std::fs::metadata(item_path) {
                                    Ok(metadata) if metadata.is_dir() => item_path.to_path_buf(),
                                    Ok(_) => item_path
                                        .parent()
                                        .map(std::path::Path::to_path_buf)
                                        .ok_or_else(|| {
                                        std::io::Error::new(
                                            std::io::ErrorKind::NotFound,
                                            "file parent not found",
                                        )
                                    })?,
                                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                                        item_path
                                            .parent()
                                            .map(std::path::Path::to_path_buf)
                                            .ok_or(error)?
                                    }
                                    Err(error) => return Err(error),
                                };
                                if folder.try_exists()? {
                                    Ok(folder)
                                } else {
                                    Err(std::io::Error::new(
                                        std::io::ErrorKind::NotFound,
                                        "containing folder not found",
                                    ))
                                }
                            });
                        match folder {
                            Ok(path) => {
                                pins::launch_with_args(
                                    "explorer.exe".to_owned(),
                                    format!("\"{}\"", path.display()),
                                );
                                LiveOutcome::Close
                            }
                            Err(error) => {
                                view.message =
                                    Some(loc::t(local_widgets::file_drop_path_error_key(&error)));
                                LiveOutcome::Update(
                                    if let Ok(store) = self.local_widget_store.lock() {
                                        local_widgets::file_drop_spec(&store, &view, is_dark)
                                    } else {
                                        init.clone()
                                    },
                                )
                            }
                        }
                    }
                    LiveEvent::Click(id)
                        if (local_widgets::FILE_DROP_REMOVE_BASE
                            ..local_widgets::FILE_DROP_REMOVE_BASE + 32)
                            .contains(&id) =>
                    {
                        let index = (id - local_widgets::FILE_DROP_REMOVE_BASE) as usize;
                        let result = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|mut store| {
                                let file_id = store
                                    .data()
                                    .and_then(|data| {
                                        local_widgets::ordered_file_drop_entries(data)
                                            .get(index)
                                            .map(|entry| entry.id)
                                    })
                                    .ok_or_else(|| {
                                        std::io::Error::new(
                                            std::io::ErrorKind::NotFound,
                                            "file reference not found",
                                        )
                                    })?;
                                store.transact(|data| data.delete_file_reference(file_id))
                            });
                        view.message = result.map_or_else(
                            |error| Some(loc::t(local_widgets::error_key(&error))),
                            |()| Some(loc::t("FileDropRemoved")),
                        );
                        LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                            local_widgets::file_drop_spec(&store, &view, is_dark)
                        } else {
                            init.clone()
                        })
                    }
                    LiveEvent::Click(id)
                        if (local_widgets::FILE_DROP_ROW_BASE
                            ..local_widgets::FILE_DROP_ROW_BASE + 32)
                            .contains(&id) =>
                    {
                        let index = (id - local_widgets::FILE_DROP_ROW_BASE) as usize;
                        let path = self
                            .local_widget_store
                            .lock()
                            .map_err(|_| std::io::Error::other("local widget data lock poisoned"))
                            .and_then(|store| local_widgets::file_drop_path_at(&store, index));
                        match path.and_then(|path| std::fs::metadata(&path).map(|_| path)) {
                            Ok(path) => {
                                pins::launch(path);
                                LiveOutcome::Close
                            }
                            Err(error) => {
                                view.message =
                                    Some(loc::t(local_widgets::file_drop_path_error_key(&error)));
                                LiveOutcome::Update(
                                    if let Ok(store) = self.local_widget_store.lock() {
                                        local_widgets::file_drop_spec(&store, &view, is_dark)
                                    } else {
                                        init.clone()
                                    },
                                )
                            }
                        }
                    }
                    LiveEvent::Click(local_widgets::FILE_DROP_RETRY_ID) => {
                        if let Ok(mut store) = self.local_widget_store.lock() {
                            store.retry();
                            LiveOutcome::Update(local_widgets::file_drop_spec(
                                &store, &view, is_dark,
                            ))
                        } else {
                            LiveOutcome::Update(init.clone())
                        }
                    }
                    _ => LiveOutcome::Update(if let Ok(store) = self.local_widget_store.lock() {
                        local_widgets::file_drop_spec(&store, &view, is_dark)
                    } else {
                        init.clone()
                    }),
                });
            }
            // System stats flyout: uptime, memory, GPU, charts and top processes (union).
            "stats" => {
                // Opening the flyout refreshes the top-process rows immediately and arms the
                // live handle so `stats_flyout_open` keeps the fast 5 s sweep while it is up
                // (the idle dock otherwise backs the background sweep off to 60 s).
                let live_handle = flyout::LiveUpdateHandle::new();
                if let Ok(mut slot) = self.stats_live_update.lock() {
                    *slot = Some(live_handle.clone());
                }
                flyout::set_next_live_update_handle(Some(live_handle));
                self.ensure_system_info_async();
                self.invalidate_top_processes();
                let init = self.build_stats_spec(settings, is_dark);
                show_live!("stats", init, |ev| match ev {
                    // Process-table header sorts (ids from build_stats_spec).
                    LiveEvent::Click(10) => {
                        self.stats_process_sort = StatsProcessSort::Cpu;
                        LiveOutcome::Update(self.build_stats_spec(settings, is_dark))
                    }
                    LiveEvent::Click(11) => {
                        self.stats_process_sort = StatsProcessSort::Memory;
                        LiveOutcome::Update(self.build_stats_spec(settings, is_dark))
                    }
                    LiveEvent::Click(12) => {
                        self.stats_process_sort = StatsProcessSort::Name;
                        LiveOutcome::Update(self.build_stats_spec(settings, is_dark))
                    }
                    LiveEvent::Click(1) => {
                        pins::launch("taskmgr.exe".to_owned());
                        LiveOutcome::Close
                    }
                    LiveEvent::Click(2) => {
                        pins::launch("perfmon.exe".to_owned());
                        LiveOutcome::Close
                    }
                    LiveEvent::Click(3) => {
                        self.sample_stats(settings, Instant::now());
                        self.invalidate_top_processes();
                        LiveOutcome::Update(self.build_stats_spec(settings, is_dark))
                    }
                    // WM_TIMER-driven LiveEvent::Update refreshes live values.
                    _ => {
                        let spec = self.live_spec("stats", settings, is_dark);
                        refresh_chip(&self.chip_spec("stats", settings, is_dark));
                        LiveOutcome::Update(spec)
                    }
                });
            }
            "prayer" => {
                let handle = flyout::LiveUpdateHandle::new();
                if let Ok(mut slot) = self.prayer_live_update.lock() {
                    *slot = Some(handle.clone());
                }
                flyout::set_next_live_update_handle(Some(handle));
                let init = self.prayer_flyout_for(background_id, settings);
                show_live!("prayer", init, |ev| match ev {
                    LiveEvent::Click(2) => {
                        self.open_settings_for_widget("prayer");
                        LiveOutcome::Close
                    }
                    LiveEvent::Click(1) => {
                        self.request_prayer_manual_refresh_for(background_id, settings);
                        LiveOutcome::Update(self.prayer_flyout_for(background_id, settings))
                    }
                    _ => LiveOutcome::Update(self.prayer_flyout_for(background_id, settings)),
                });
                if let Ok(mut slot) = self.prayer_live_update.lock() {
                    *slot = None;
                }
            }
            "social_youtube" => {
                let live_handle = flyout::LiveUpdateHandle::new();
                flyout::set_next_live_update_handle(Some(live_handle.clone()));
                let init = self.social_youtube_flyout(settings);
                show_live!("social_youtube", init, |ev| match ev {
                    LiveEvent::Click(1) => {
                        let notify_handle = live_handle.clone();
                        telemetry::refresh_youtube_with_notify(
                            &self.social,
                            &settings.youtube_channel_id,
                            true,
                            Some(Box::new(move || notify_handle.notify())),
                        );
                        LiveOutcome::Update(self.social_youtube_flyout(settings))
                    }
                    LiveEvent::Click(2) => {
                        self.open_settings_for_widget("social_youtube");
                        LiveOutcome::Close
                    }
                    _ => LiveOutcome::Update(self.social_youtube_flyout(settings)),
                });
            }
            "social_twitch" | "social_kick" | "social_instagram" | "social_x" => {
                if let Some(platform) = telemetry::SocialFollowerPlatform::from_widget_id(id) {
                    let handle = match platform {
                        telemetry::SocialFollowerPlatform::Twitch => {
                            settings.social_twitch_handle.as_str()
                        }
                        telemetry::SocialFollowerPlatform::Kick => {
                            settings.social_kick_handle.as_str()
                        }
                        telemetry::SocialFollowerPlatform::Instagram => {
                            settings.social_instagram_handle.as_str()
                        }
                        telemetry::SocialFollowerPlatform::X => settings.social_x_handle.as_str(),
                        telemetry::SocialFollowerPlatform::YouTube => {
                            settings.youtube_channel_id.as_str()
                        }
                    };
                    let init = self.social_follower_flyout(platform, settings);
                    show_live!(platform.widget_id(), init, |ev| match ev {
                        LiveEvent::Click(1) => {
                            telemetry::refresh_social_follower(
                                &self.social,
                                platform,
                                handle,
                                true,
                            );
                            LiveOutcome::Update(self.social_follower_flyout(platform, settings))
                        }
                        LiveEvent::Click(2) => {
                            self.open_settings_for_widget(platform.widget_id());
                            LiveOutcome::Close
                        }
                        _ => LiveOutcome::Update(self.social_follower_flyout(platform, settings)),
                    });
                }
            }
            sticky_notes::WIDGET_ID => {
                let mut panel = sticky_notes::NotesPanel::default();
                let init = panel.spec(self.sticky_notes.book(), is_dark);
                show_live!(sticky_notes::WIDGET_ID, init, |ev| {
                    match ev {
                        LiveEvent::Click(id) => panel.click(id, &mut self.sticky_notes),
                        LiveEvent::TextCommit { text, .. } => {
                            panel.commit(&text, &mut self.sticky_notes);
                        }
                        LiveEvent::Reorder { group, from, to } => {
                            panel.reorder(group, from, to, &mut self.sticky_notes);
                        }
                        _ => {}
                    }
                    LiveOutcome::Update(panel.spec(self.sticky_notes.book(), is_dark))
                });
            }
            // Interactive Calendar flyout with Days/Months/Years drill-up + day notes & reminders
            "clock" => {
                let info = telemetry::local_clock_info();
                let (mut shown_y, mut shown_m) = (info.year, info.month);
                let mut selected: Option<(i32, u32, u32)> = Some((info.year, info.month, info.day));
                let mut view = flyout::CalendarView::Days;
                let mut panel = reminders::ReminderPanel::default();
                let init = self.calendar_spec(
                    (shown_y, shown_m),
                    selected,
                    view,
                    &mut panel,
                    settings,
                    is_dark,
                );
                show_live!("clock", init, |ev| {
                    match ev {
                        LiveEvent::Click(btn @ (1..=5 | 100..=141)) => match btn {
                            1 => {
                                let step = match view {
                                    flyout::CalendarView::Days => 1,
                                    flyout::CalendarView::Months => 10,
                                    flyout::CalendarView::Years => 100,
                                };
                                shown_y = (shown_y - step).max(1970);
                            }
                            2 => match view {
                                flyout::CalendarView::Days => {
                                    if shown_m == 1 {
                                        shown_m = 12;
                                        shown_y = (shown_y - 1).max(1970);
                                    } else {
                                        shown_m -= 1;
                                    }
                                }
                                flyout::CalendarView::Months => {
                                    shown_y = (shown_y - 1).max(1970);
                                }
                                flyout::CalendarView::Years => {
                                    shown_y = (shown_y - 10).max(1970);
                                }
                            },
                            3 => match view {
                                flyout::CalendarView::Days => {
                                    view = flyout::CalendarView::Months;
                                }
                                flyout::CalendarView::Months => {
                                    view = flyout::CalendarView::Years;
                                }
                                flyout::CalendarView::Years => {
                                    let now = telemetry::local_clock_info();
                                    shown_y = now.year;
                                    shown_m = now.month;
                                    selected = Some((now.year, now.month, now.day));
                                    view = flyout::CalendarView::Days;
                                    panel.reset();
                                }
                            },
                            4 => match view {
                                flyout::CalendarView::Days => {
                                    if shown_m == 12 {
                                        shown_m = 1;
                                        shown_y = (shown_y + 1).min(2100);
                                    } else {
                                        shown_m += 1;
                                    }
                                }
                                flyout::CalendarView::Months => {
                                    shown_y = (shown_y + 1).min(2100);
                                }
                                flyout::CalendarView::Years => {
                                    shown_y = (shown_y + 10).min(2100);
                                }
                            },
                            5 => {
                                let step = match view {
                                    flyout::CalendarView::Days => 1,
                                    flyout::CalendarView::Months => 10,
                                    flyout::CalendarView::Years => 100,
                                };
                                shown_y = (shown_y + step).min(2100);
                            }
                            cell_id => {
                                let idx = (cell_id - 100) as i32;
                                match view {
                                    flyout::CalendarView::Days => {
                                        let picked = Self::calendar_cell_date(
                                            shown_y,
                                            shown_m,
                                            idx,
                                            telemetry::first_day_of_week(),
                                        );
                                        selected = Some(picked);
                                        shown_y = picked.0;
                                        shown_m = picked.1;
                                        panel.reset();
                                    }
                                    flyout::CalendarView::Months if (0..12).contains(&idx) => {
                                        shown_m = (idx + 1) as u32;
                                        view = flyout::CalendarView::Days;
                                    }
                                    flyout::CalendarView::Years if (0..12).contains(&idx) => {
                                        let decade_start = (shown_y / 10) * 10;
                                        shown_y = (decade_start - 1 + idx).clamp(1970, 2100);
                                        view = flyout::CalendarView::Months;
                                    }
                                    _ => {}
                                }
                            }
                        },
                        LiveEvent::Click(id @ reminders::ICS_JOIN_BASE..=319) => {
                            if view == flyout::CalendarView::Days
                                && let Some(url) = panel.meeting_url(id)
                            {
                                calendar::launch_meeting_url(url);
                            }
                        }
                        LiveEvent::Click(id) if reminders::owns(id) => {
                            if let Some(day) = selected {
                                let (now, _) = reminders::LocalMoment::now();
                                panel.click(id, day, &mut self.reminders, now);
                            }
                        }
                        LiveEvent::TextCommit { id, text } => panel.commit(id, &text),
                        // Live tick: the header clock moves and a reminder may come due.
                        // The dock's own seconds timer waits while this flyout runs, so
                        // the dock clock is repainted from here.
                        _ => {
                            self.tick_timers(settings);
                            self.show_due_reminders(settings);
                            refresh_chip(&self.chip_spec("clock", settings, is_dark));
                        }
                    }
                    LiveOutcome::Update(self.calendar_spec(
                        (shown_y, shown_m),
                        selected,
                        view,
                        &mut panel,
                        settings,
                        is_dark,
                    ))
                });
            }
            // Multi-monitor Brightness flyout (Monitorian-style per-monitor sliders + Unison toggle)
            "brightness" => {
                let mut settings_changed = false;
                let live_handle = flyout::LiveUpdateHandle::new();
                if let Ok(mut slot) = self.brightness_live_update.lock() {
                    *slot = Some(live_handle.clone());
                }
                flyout::set_next_live_update_handle(Some(live_handle));
                let snap = self.brightness.snapshot();
                if !snap.initialized
                    || self
                        .last_brightness_poll
                        .is_none_or(|t| t.elapsed() >= Duration::from_secs(30))
                {
                    self.last_brightness_poll = Some(Instant::now());
                    self.brightness
                        .refresh_async(false, Some(self.brightness_live_notify_cb()));
                }
                let mut session = BrightnessSession::default();
                let init = self.build_brightness_spec(settings, is_dark, &mut session.slots);
                show_live!("brightness", init, |ev| self.brightness_flyout_event(
                    &mut session,
                    ev,
                    settings,
                    is_dark,
                    &mut settings_changed,
                ));
                if let Ok(mut slot) = self.brightness_live_update.lock() {
                    *slot = None;
                }
                return Self::flyout_settings_changed("brightness", settings_changed);
            }
            // Exact `AudioWidget.PopulateFlyout` (live interactive Output + Input mixer!)
            "audio" => {
                let mut picker = None;
                let audio_update = flyout::LiveUpdateHandle::new();
                flyout::set_next_live_update_handle(Some(audio_update.clone()));
                Self::prefetch_audio_app_icons(Some(audio_update));
                let init = self.build_audio_mixer_spec();
                let audio_options = options.with_wheel_any_slider(0.05).with_background_events();
                flyout::show_flyout_live_with_options(
                    "audio",
                    owner_hwnd,
                    is_dark,
                    anchor_x,
                    anchor_y,
                    init,
                    border,
                    audio_options,
                    |ev| match ev {
                        LiveEvent::Update => {
                            LiveOutcome::Update(self.build_audio_mixer_spec_with_picker(picker))
                        }
                        LiveEvent::Background => {
                            self.background_refresh(background_id, settings, is_dark, refresh_all);
                            LiveOutcome::Unchanged
                        }
                        LiveEvent::Click(1) => {
                            toggle_audio_mute();
                            (self.audio_vol, self.audio_muted) = get_audio_state();
                            LiveOutcome::Update(self.build_audio_mixer_spec_with_picker(picker))
                        }
                        LiveEvent::Slider { id: 2, ratio } => {
                            set_audio_volume((ratio * 100.0).round() as u32);
                            (self.audio_vol, self.audio_muted) = get_audio_state();
                            LiveOutcome::Update(self.build_audio_mixer_spec_with_picker(picker))
                        }
                        LiveEvent::SliderEnd { id: 2 } => {
                            play_volume_feedback();
                            LiveOutcome::Update(self.build_audio_mixer_spec_with_picker(picker))
                        }
                        LiveEvent::Click(3) => {
                            telemetry::toggle_mic_mute();
                            LiveOutcome::Update(self.build_audio_mixer_spec_with_picker(picker))
                        }
                        LiveEvent::Slider { id: 4, ratio } => {
                            telemetry::set_mic_volume((ratio * 100.0).round() as u32);
                            LiveOutcome::Update(self.build_audio_mixer_spec_with_picker(picker))
                        }
                        LiveEvent::Wheel { id, step, delta } => {
                            if id == 2 {
                                let (volume, _) = get_audio_state();
                                if let Some(next) = opentaskbar_ui::flyout::wheel_next_ratio(
                                    volume as f32 / 100.0,
                                    step,
                                    delta,
                                ) {
                                    set_audio_volume((next * 100.0).round() as u32);
                                    (self.audio_vol, self.audio_muted) = get_audio_state();
                                }
                            } else if id == 4 {
                                if let Some((volume, _)) = telemetry::get_mic_state()
                                    && let Some(next) = opentaskbar_ui::flyout::wheel_next_ratio(
                                        volume as f32 / 100.0,
                                        step,
                                        delta,
                                    )
                                {
                                    telemetry::set_mic_volume((next * 100.0).round() as u32);
                                }
                            } else if is_app_slider(id, 101..200) {
                                let idx = ((id - 101) / 2) as usize;
                                if let Some(session) = media_ext::list_app_sessions().get(idx)
                                    && let Some(next) = opentaskbar_ui::flyout::wheel_next_ratio(
                                        session.volume as f32 / 100.0,
                                        step,
                                        delta,
                                    )
                                {
                                    set_app_vol(idx, next);
                                }
                            }
                            LiveOutcome::Update(self.build_audio_mixer_spec_with_picker(picker))
                        }
                        LiveEvent::Click(id @ (6 | 7)) => {
                            let input = id == 7;
                            picker = if picker == Some(input) {
                                None
                            } else {
                                Some(input)
                            };
                            LiveOutcome::Update(self.build_audio_mixer_spec_with_picker(picker))
                        }
                        LiveEvent::Click(5) => {
                            pins::launch("ms-settings:sound".to_owned());
                            LiveOutcome::Close
                        }
                        // Per-app mixers from diagnostics (ids 100..199).
                        LiveEvent::Click(id) if (100..200).contains(&id) && id % 2 == 0 => {
                            toggle_app_mute(((id - 100) / 2) as usize);
                            LiveOutcome::Update(self.build_audio_mixer_spec_with_picker(picker))
                        }
                        LiveEvent::Slider { id, ratio } if is_app_slider(id, 101..200) => {
                            set_app_vol(((id - 101) / 2) as usize, ratio);
                            LiveOutcome::Update(self.build_audio_mixer_spec_with_picker(picker))
                        }
                        LiveEvent::SliderEnd { id } if id == 4 || is_app_slider(id, 101..200) => {
                            LiveOutcome::KeepOpen
                        }
                        // C4 `platform::core_audio::set_default_device` — output (200..=299) & input (300..=399).
                        LiveEvent::Click(id @ 200..=399) => {
                            let (devices, base) = if id < 300 {
                                (audio_output_devices(), 200)
                            } else {
                                (audio_input_devices(), 300)
                            };
                            if let Some((device_id, _)) = devices.get((id - base) as usize) {
                                opentaskbar_platform::core_audio::set_default_device(device_id);
                            }
                            picker = None;
                            LiveOutcome::Update(self.build_audio_mixer_spec_with_picker(picker))
                        }
                        _ => LiveOutcome::Close,
                    },
                );
                (self.audio_vol, self.audio_muted) = get_audio_state();
            }
            // Tokenless Twitch Live: live and offline channel rows open the channel in the browser.
            "twitch" => {
                let (spec, row_logins) = self.twitch_flyout_with_logins(settings);
                match show_primary!(spec) {
                    Some(1) => {
                        telemetry::refresh_twitch(&self.twitch, &twitch_channels(settings), true);
                    }
                    Some(2) => self.open_settings_for_widget("twitch"),
                    Some(id @ 100..=199) => {
                        if let Some(login) = row_logins.get((id - 100) as usize) {
                            pins::launch(format!("https://twitch.tv/{login}"));
                        }
                    }
                    _ => {}
                }
            }
            // Zero-login Kick widget: both live and offline channel rows open kick.com/{slug}.
            "kick" => {
                let handle = flyout::LiveUpdateHandle::new();
                if let Ok(mut slot) = self.kick_live_update.lock() {
                    *slot = Some(handle.clone());
                }
                flyout::set_next_live_update_handle(Some(handle.clone()));
                let channels = kick_channels(settings);
                if !channels.is_empty() {
                    let notify = handle.clone();
                    telemetry::refresh_kick_with_notify(
                        &self.kick,
                        &channels,
                        false,
                        Some(move || notify.notify()),
                    );
                }
                let (init, mut row_slugs) = self.kick_flyout_with_logins(settings, is_dark);
                show_live!("kick", init, |ev| match ev {
                    LiveEvent::Click(1) => {
                        let notify = handle.clone();
                        telemetry::refresh_kick_with_notify(
                            &self.kick,
                            &kick_channels(settings),
                            true,
                            Some(move || notify.notify()),
                        );
                        let (spec, slugs) = self.kick_flyout_with_logins(settings, is_dark);
                        row_slugs = slugs;
                        LiveOutcome::Update(spec)
                    }
                    LiveEvent::Click(2) => {
                        self.open_settings_for_widget("kick");
                        LiveOutcome::Close
                    }
                    LiveEvent::Click(id @ 100..=199) => {
                        if let Some(slug) = row_slugs.get((id - 100) as usize) {
                            pins::launch(format!("https://kick.com/{slug}"));
                        }
                        LiveOutcome::Close
                    }
                    _ => {
                        let (spec, slugs) = self.kick_flyout_with_logins(settings, is_dark);
                        row_slugs = slugs;
                        LiveOutcome::Update(spec)
                    }
                });
                if let Ok(mut slot) = self.kick_live_update.lock() {
                    *slot = None;
                }
            }
            // Exact `WeatherWidget.BuildFlyoutContent`
            "weather" => {
                let snap = self.weather_snapshot_for_widget(background_id, settings);
                let spec = Self::weather_spec(&snap, settings, is_dark);
                if show_primary!(spec) == Some(1) {
                    let city = settings
                        .weather_city_for_widget(background_id)
                        .unwrap_or_default();
                    let place = if city.eq_ignore_ascii_case(settings.weather_city.trim()) {
                        settings.weather_place.as_ref()
                    } else {
                        None
                    };
                    telemetry::refresh_weather(
                        &self.weather_cache_for_widget(background_id, settings),
                        &city,
                        place,
                        true,
                    );
                    self.weather_retry_at =
                        Some(Instant::now() + std::time::Duration::from_secs(30 * 60));
                }
            }
            "currency" => {
                let init = Self::currency_spec(
                    &self.currency_widget_display(background_id, settings),
                    is_dark,
                );
                show_live!("currency", init, |event| match event {
                    LiveEvent::Click(1) => {
                        self.refresh_currency_pairs(settings, true);
                        LiveOutcome::Update(Self::currency_spec(
                            &self.currency_widget_display(background_id, settings),
                            is_dark,
                        ))
                    }
                    LiveEvent::Update => LiveOutcome::Update(Self::currency_spec(
                        &self.currency_widget_display(background_id, settings),
                        is_dark,
                    )),
                    _ => LiveOutcome::Close,
                });
            }
            "crypto" => {
                let mut selected_symbol = settings.crypto_symbol_for_widget(background_id);
                let mut settings_changed = false;
                let init = Self::crypto_spec(
                    &crypto_display_for_symbol_from_shared(
                        &self.crypto,
                        selected_symbol.as_deref(),
                        settings,
                        true,
                    ),
                    is_dark,
                );
                let cache = Arc::clone(&self.crypto);
                show_live!("crypto", init, |event| match event {
                    LiveEvent::Click(CRYPTO_ACTION_REFRESH) => {
                        telemetry::refresh_crypto(
                            &cache,
                            &settings.crypto_watchlist(),
                            &settings.crypto_quote(),
                            settings.crypto_refresh_minutes(),
                            settings.crypto_period_hours(),
                            true,
                            crate::island_quotes::island_quote_enabled(settings, "crypto"),
                        );
                        LiveOutcome::Update(Self::crypto_spec(
                            &crypto_display_for_symbol_from_shared(
                                &cache,
                                selected_symbol.as_deref(),
                                settings,
                                true,
                            ),
                            is_dark,
                        ))
                    }
                    LiveEvent::Click(action_id)
                        if (CRYPTO_ROW_ID_BASE..CRYPTO_PIN_ID_BASE).contains(&action_id) =>
                    {
                        let idx = (action_id - CRYPTO_ROW_ID_BASE) as usize;
                        if let Some(symbol) = settings.crypto_watchlist().get(idx).cloned() {
                            selected_symbol = Some(symbol);
                        }
                        LiveOutcome::Update(Self::crypto_spec(
                            &crypto_display_for_symbol_from_shared(
                                &cache,
                                selected_symbol.as_deref(),
                                settings,
                                true,
                            ),
                            is_dark,
                        ))
                    }
                    LiveEvent::Click(action_id) if action_id >= CRYPTO_PIN_ID_BASE => {
                        let idx = (action_id - CRYPTO_PIN_ID_BASE) as usize;
                        if let Some(symbol) = settings.crypto_watchlist().get(idx).cloned() {
                            if settings.crypto_pinned_symbol().as_deref() != Some(symbol.as_str()) {
                                settings.set_crypto_pinned(&symbol);
                                settings_changed = true;
                            }
                            selected_symbol = Some(symbol);
                        }
                        LiveOutcome::Update(Self::crypto_spec(
                            &crypto_display_for_symbol_from_shared(
                                &cache,
                                selected_symbol.as_deref(),
                                settings,
                                true,
                            ),
                            is_dark,
                        ))
                    }
                    LiveEvent::Update => LiveOutcome::Update(Self::crypto_spec(
                        &crypto_display_for_symbol_from_shared(
                            &cache,
                            selected_symbol.as_deref(),
                            settings,
                            true,
                        ),
                        is_dark,
                    )),
                    _ => LiveOutcome::Close,
                });
                return Self::flyout_settings_changed("crypto", settings_changed);
            }
            "stockmarket" => {
                let symbol = settings
                    .stock_market_symbol_for_widget(background_id)
                    .unwrap_or_else(|| settings.stock_market_symbol());
                let cache = self.stock_market_cache_for(background_id);
                let display = self.stock_market_widget_display(background_id, settings, true);
                let init = Self::stock_market_spec(&display, is_dark);
                let mut settings_changed = false;
                show_live!("stockmarket", init, |event| match event {
                    LiveEvent::Click(action_id @ 10..=13) => {
                        let period = match action_id {
                            10 => opentaskbar_core::settings::StockMarketPeriod::Day,
                            11 => opentaskbar_core::settings::StockMarketPeriod::Week,
                            12 => opentaskbar_core::settings::StockMarketPeriod::Month,
                            _ => opentaskbar_core::settings::StockMarketPeriod::Year,
                        };
                        if settings.stock_market_period() != period {
                            settings.set_stock_market_period(period);
                            settings_changed = true;
                        }
                        telemetry::refresh_stock_market(
                            &cache,
                            &symbol,
                            &settings.stock_market_exchange(),
                            settings.stock_market_credential_revision(),
                            settings.stock_market_refresh_minutes(),
                            period,
                            true,
                            false,
                        );
                        LiveOutcome::Update(Self::stock_market_spec(
                            &self.stock_market_widget_display(background_id, settings, true),
                            is_dark,
                        ))
                    }
                    LiveEvent::Click(1) => {
                        let period = settings.stock_market_period();
                        telemetry::refresh_stock_market(
                            &cache,
                            &symbol,
                            &settings.stock_market_exchange(),
                            settings.stock_market_credential_revision(),
                            settings.stock_market_refresh_minutes(),
                            period,
                            true,
                            false,
                        );
                        LiveOutcome::Update(Self::stock_market_spec(
                            &self.stock_market_widget_display(background_id, settings, true),
                            is_dark,
                        ))
                    }
                    LiveEvent::Update => LiveOutcome::Update(Self::stock_market_spec(
                        &self.stock_market_widget_display(background_id, settings, true),
                        is_dark,
                    )),
                    _ => LiveOutcome::Update(Self::stock_market_spec(
                        &self.stock_market_widget_display(background_id, settings, true),
                        is_dark,
                    )),
                });
                return Self::flyout_settings_changed("stockmarket", settings_changed);
            }
            "gitstatus" => {
                let init = self.git_status_spec(
                    &self.git_status_display_for_id(raw_id),
                    settings,
                    is_dark,
                );
                let cache = self
                    .git_status_cache_for_id(raw_id)
                    .unwrap_or_else(|| Arc::clone(&self.git_status));
                let instance_path = Self::git_status_path_for_id(settings, raw_id);
                show_live!("gitstatus", init, |event| match event {
                    LiveEvent::Click(1) => {
                        if !instance_path.is_empty() {
                            pins::launch(instance_path.clone());
                        }
                        LiveOutcome::Close
                    }
                    LiveEvent::Click(2) => {
                        // Flyout refresh targets this chip's repository only.
                        telemetry::refresh_git_status(
                            &cache,
                            &instance_path,
                            settings.git_status_refresh_seconds(),
                            true,
                        );
                        LiveOutcome::Update(self.git_status_spec(
                            &git_status_display_from_shared(&cache),
                            settings,
                            is_dark,
                        ))
                    }
                    LiveEvent::Update => LiveOutcome::Update(self.git_status_spec(
                        &git_status_display_from_shared(&cache),
                        settings,
                        is_dark,
                    )),
                    _ => LiveOutcome::Close,
                });
            }
            "githubactivity" => {
                let init = self.github_activity_spec(
                    &self.github_activity_display_for_id(raw_id),
                    settings,
                    is_dark,
                );
                let cache = self
                    .github_activity_cache_for_id(raw_id)
                    .unwrap_or_else(|| Arc::clone(&self.github_activity));
                let instance_username = match github_activity_instance_index(raw_id) {
                    Some(index @ 1..) => settings
                        .github_activity_extra_usernames()
                        .get(index - 1)
                        .cloned(),
                    _ => None,
                };
                show_live!("githubactivity", init, |event| match event {
                    LiveEvent::Click(1) => {
                        if let Some(username) = &instance_username {
                            pins::launch(format!("https://github.com/{username}"));
                        } else if let Some(repository) =
                            opentaskbar_core::settings::normalized_github_repository(
                                &settings.github_activity_repository(),
                            )
                        {
                            pins::launch(format!("https://github.com/{repository}"));
                        }
                        LiveOutcome::Close
                    }
                    LiveEvent::Click(id @ 100..115) => {
                        let display = github_activity_display_from_shared(&cache);
                        if let Some(url) = display.item_url_for_flyout_id(id)
                            && telemetry::is_safe_github_html_url(url)
                        {
                            pins::launch(url.to_owned());
                        }
                        LiveOutcome::Close
                    }
                    LiveEvent::Click(2) => {
                        // Flyout refresh targets this chip's user only.
                        if let Some(username) = &instance_username {
                            telemetry::refresh_github_activity_user(
                                &cache,
                                username,
                                settings.github_activity_credential_revision(),
                                settings.github_activity_refresh_minutes(),
                                true,
                            );
                        } else {
                            telemetry::refresh_github_activity(
                                &cache,
                                &settings.github_activity_repositories(),
                                settings.github_activity_credential_revision(),
                                settings.github_activity_refresh_minutes(),
                                true,
                            );
                        }
                        LiveOutcome::Update(self.github_activity_spec(
                            &github_activity_display_from_shared(&cache),
                            settings,
                            is_dark,
                        ))
                    }
                    LiveEvent::Update => LiveOutcome::Update(self.github_activity_spec(
                        &github_activity_display_from_shared(&cache),
                        settings,
                        is_dark,
                    )),
                    _ => LiveOutcome::Close,
                });
            }
            "email" => {
                let init = self.email_activity_spec(
                    id,
                    &email_activity_display_from_shared(&self.email_activity),
                    settings,
                    is_dark,
                );
                let cache = Arc::clone(&self.email_activity);
                show_live!("email", init, |event| match event {
                    LiveEvent::Click(1) => {
                        let display = email_activity_display_from_shared(&cache);
                        let account = email::email_account_for_page(&display, id);
                        if settings.email_client_id().is_empty()
                            && settings.google_email_client_id().is_empty()
                        {
                            self.open_settings_for_widget("email");
                        } else if let Some(account) = account {
                            let gmail_index = display
                                .accounts
                                .iter()
                                .take_while(|a| !std::ptr::eq(*a, account))
                                .filter(|a| a.provider == telemetry::EmailProvider::Gmail)
                                .count();
                            pins::launch(telemetry::email_inbox_url_for_account(
                                account.provider,
                                &account.address,
                                gmail_index,
                            ));
                        } else {
                            pins::launch("https://outlook.office.com/mail/inbox".to_owned());
                        }
                        LiveOutcome::Close
                    }
                    LiveEvent::Click(2) => {
                        telemetry::refresh_email_activity(
                            &cache,
                            &settings.email_client_id(),
                            &settings.google_email_client_id(),
                            settings.email_credential_revision(),
                            settings.email_refresh_minutes(),
                            true,
                        );
                        LiveOutcome::Update(self.email_activity_spec(
                            id,
                            &email_activity_display_from_shared(&cache),
                            settings,
                            is_dark,
                        ))
                    }
                    LiveEvent::Update => LiveOutcome::Update(self.email_activity_spec(
                        id,
                        &email_activity_display_from_shared(&cache),
                        settings,
                        is_dark,
                    )),
                    _ => LiveOutcome::Close,
                });
            }
            // `NetSpeedWidget`: live throughput and top-10 per-app list.
            "netspeed" => {
                // Check/poll an already-installed helper without prompting UAC;
                // installing still requires clicking the explicit Enable action.
                self.net_monitor.poll(Instant::now());
                let build =
                    |runtime: &Self, cfg: &DockSettings| runtime.netspeed_flyout(cfg, is_dark);
                let init = build(self, settings);
                show_live!("netspeed", init, |ev| match ev {
                    LiveEvent::Click(NETWORK_SETTINGS_ID) => {
                        pins::launch("ms-settings:network".to_owned());
                        LiveOutcome::Close
                    }
                    LiveEvent::Click(NET_APPS_ENABLE_ID) => {
                        self.net_monitor.enable(Instant::now());
                        LiveOutcome::Update(build(self, settings))
                    }
                    _ => {
                        let now = Instant::now();
                        // The widget tick waits while this flyout is open.
                        self.sample_net_speed();
                        self.net_monitor.poll(now);
                        refresh_chip(&self.chip_spec("netspeed", settings, is_dark));
                        LiveOutcome::Update(build(self, settings))
                    }
                });
                return false;
            }
            // `StorageWidget` expanded drives flyout (DriveType.Fixed && IsReady).
            "storage" => {
                let drives = self.poll_snapshot.fixed_drives();
                let spec = Self::build_storage_spec(drives);
                let first_drive = drives.first().map(|d| d.letter);
                match show_primary!(spec) {
                    Some(1) => pins::launch("explorer.exe".to_owned()),
                    Some(2) => pins::launch_disk_cleanup(first_drive),
                    _ => {}
                }
            }
            // Exact `KeyboardLayoutWidget.BuildFlyoutContent` (`BadgeRow` with code pill + full name)
            "keyboard" => {
                let layouts = telemetry::installed_keyboard_layouts();
                let spec = FlyoutSpec {
                    atmosphere: None,
                    title: loc::t("WidgetKeyboardLayout"),
                    subtitle: None,
                    width_dips: 268.0,
                    blocks: self.keyboard_layout_rows(&layouts, KEYBOARD_ROW_BASE),
                };
                if let Some(act) = show_primary!(spec)
                    && act >= KEYBOARD_ROW_BASE
                {
                    self.activate_keyboard_layout_choice(
                        &layouts,
                        (act - KEYBOARD_ROW_BASE) as usize,
                    );
                }
            }
            "dayprogress" | "weekprogress" | "monthprogress" | "yearprogress" => {
                let spec = Self::build_period_progress_spec(id);
                let _ = show_primary!(spec);
            }
            "screenshot" => {
                let spec = widget_screenshot::build_screenshot_flyout(is_dark);
                if let Some(act) = show_primary!(spec) {
                    widget_screenshot::handle_screenshot_flyout_action(act);
                }
            }
            // `FocusWidget.BuildFocusFlyout` — Break phase + session number + pulse.
            "awake" => {
                self.tick_timers(settings);
                let mut settings_changed = false;
                let build = |runtime: &Self, settings: &DockSettings| {
                    awake::build_awake_flyout(
                        &runtime.awake.snapshot(settings, Instant::now()),
                        is_dark,
                    )
                };
                let init = build(self, settings);
                show_live!("awake", init, |ev| {
                    self.tick_timers(settings);
                    let now = Instant::now();
                    match ev {
                        LiveEvent::Click(awake::AWAKE_ACTION_TOGGLE) => {
                            self.awake.toggle(settings, now);
                        }
                        LiveEvent::Click(awake::AWAKE_ACTION_EXTEND) => {
                            self.awake.extend(
                                awake::AWAKE_EXTEND_MINUTES,
                                settings.awake_keep_display,
                                now,
                            );
                        }
                        LiveEvent::Click(
                            id @ (awake::AWAKE_ACTION_KEEP_DISPLAY
                            | awake::AWAKE_ACTION_SYSTEM_ONLY),
                        ) => {
                            let keep = id == awake::AWAKE_ACTION_KEEP_DISPLAY;
                            if settings.awake_keep_display != keep {
                                settings.awake_keep_display = keep;
                                settings_changed = true;
                                // Apply the new scope to a running session right away.
                                let _ = self.awake.tick(settings, now);
                            }
                        }
                        LiveEvent::Click(id) => {
                            if let Some(minutes) = awake::preset_for_action(id) {
                                // The picked preset also becomes the middle-click default.
                                if settings.awake_default_minutes != minutes {
                                    settings.awake_default_minutes = minutes;
                                    settings_changed = true;
                                }
                                self.awake
                                    .activate(minutes, settings.awake_keep_display, now);
                            }
                        }
                        _ => {}
                    }
                    self.tooltip_text = None;
                    LiveOutcome::Update(build(self, settings))
                });
                return Self::flyout_settings_changed("awake", settings_changed);
            }
            "focus" => {
                self.tick_timers(settings);
                self.focus.with_mut(|s| s.sync_from_settings(settings));
                self.sync_focus_mirrors();
                let build = |runtime: &Self| {
                    focus_break::build_focus_flyout(&runtime.focus.snapshot(), is_dark)
                };
                let init = build(self);
                show_live!("focus", init, |ev| match ev {
                    LiveEvent::Click(1) => {
                        self.tick_timers(settings);
                        self.focus.with_mut(|s| s.toggle());
                        self.sync_focus_mirrors();
                        LiveOutcome::Update(build(self))
                    }
                    LiveEvent::Click(2) => {
                        self.tick_timers(settings);
                        self.focus.with_mut(|s| s.reset());
                        self.sync_focus_mirrors();
                        LiveOutcome::Update(build(self))
                    }
                    LiveEvent::Click(4) => {
                        self.tick_timers(settings);
                        let event = self.focus.with_mut(|s| {
                            s.skip_phase();
                            FocusEvent::PhaseEnded(s.phase)
                        });
                        if matches!(event, Some(FocusEvent::PhaseEnded(_))) {
                            play_break_chime();
                        }
                        self.sync_focus_mirrors();
                        LiveOutcome::Update(build(self))
                    }
                    LiveEvent::Click(mins @ (15 | 25 | 50)) => {
                        self.tick_timers(settings);
                        self.focus
                            .with_mut(|s| s.set_focus_minutes(u64::from(mins)));
                        self.sync_focus_mirrors();
                        LiveOutcome::Update(build(self))
                    }
                    LiveEvent::Update => {
                        self.tick_timers(settings);
                        LiveOutcome::Update(build(self))
                    }
                    _ => LiveOutcome::Update(build(self)),
                });
            }
            "battery" => {
                let init = self.live_spec(id, settings, is_dark);
                show_live!("battery", init, |ev| match ev {
                    LiveEvent::Click(1) => {
                        self.handle_island_detail_action(id, "power_settings", settings);
                        LiveOutcome::Close
                    }
                    LiveEvent::Update => LiveOutcome::Update(self.live_spec(id, settings, is_dark)),
                    _ => LiveOutcome::KeepOpen,
                });
            }
            // Exact `TimedWidgetPanel.xaml` Stopwatch (live Lap / Start / Pause / Reset)
            "stopwatch" => {
                self.tick_timers(settings);
                let init = self.build_stopwatch_spec();
                show_live!("stopwatch", init, |ev| match ev {
                    LiveEvent::Click(1) => {
                        self.tick_timers(settings);
                        self.stopwatch_running = !self.stopwatch_running;
                        LiveOutcome::Update(self.build_stopwatch_spec())
                    }
                    LiveEvent::Click(2) => {
                        self.tick_timers(settings);
                        self.stopwatch_running = false;
                        self.stopwatch_secs = 0;
                        self.stopwatch_cs = 0;
                        self.stopwatch_debt_secs = 0.0;
                        self.stopwatch_laps.clear();
                        LiveOutcome::Update(self.build_stopwatch_spec())
                    }
                    LiveEvent::Click(3) => {
                        self.tick_timers(settings);
                        self.stopwatch_laps
                            .push((self.stopwatch_secs, self.stopwatch_cs));
                        LiveOutcome::Update(self.build_stopwatch_spec())
                    }
                    LiveEvent::Update => {
                        self.tick_timers(settings);
                        LiveOutcome::Update(self.live_spec("stopwatch", settings, is_dark))
                    }
                    _ => LiveOutcome::Update(self.live_spec("stopwatch", settings, is_dark)),
                });
            }
            // Exact `TimedWidgetPanel.xaml` Countdown (live 5/10/15/30 presets + Start/Pause/Reset)
            "countdown" => {
                self.tick_timers(settings);
                let init = self.build_countdown_spec();
                show_live!("countdown", init, |ev| match ev {
                    LiveEvent::Click(1) => {
                        self.tick_timers(settings);
                        if self.countdown_remaining_secs == 0 {
                            self.countdown_remaining_secs = self.countdown_total_secs;
                        }
                        self.countdown_running = !self.countdown_running;
                        LiveOutcome::Update(self.build_countdown_spec())
                    }
                    LiveEvent::Click(2) => {
                        self.tick_timers(settings);
                        self.countdown_running = false;
                        self.countdown_remaining_secs = self.countdown_total_secs;
                        LiveOutcome::Update(self.build_countdown_spec())
                    }
                    LiveEvent::Click(mins @ (5 | 10 | 15 | 30)) => {
                        self.tick_timers(settings);
                        self.countdown_total_secs = u64::from(mins) * 60;
                        self.countdown_remaining_secs = self.countdown_total_secs;
                        self.countdown_running = false;
                        LiveOutcome::Update(self.build_countdown_spec())
                    }
                    // C2 TextCommit — custom duration with 1-1440 minute validation.
                    LiveEvent::TextCommit { id: 50, text } => {
                        self.tick_timers(settings);
                        if let Ok(mins) = text.trim().parse::<u64>()
                            && (1..=1440).contains(&mins)
                        {
                            self.countdown_total_secs = mins * 60;
                            self.countdown_remaining_secs = self.countdown_total_secs;
                            self.countdown_running = false;
                        }
                        LiveOutcome::Update(self.build_countdown_spec())
                    }
                    LiveEvent::Update => {
                        self.tick_timers(settings);
                        LiveOutcome::Update(self.live_spec("countdown", settings, is_dark))
                    }
                    _ => LiveOutcome::Update(self.live_spec("countdown", settings, is_dark)),
                });
            }
            // `MediaWidget` live flyout: multi-session SMTC switcher + seek anchor + per-app mixer + N6 lyrics.
            "media" => {
                let mut settings_changed = false;
                let rendered_smtc_ids: std::cell::RefCell<Vec<String>> =
                    std::cell::RefCell::new(Vec::new());
                telemetry::refresh_media_session(&self.media_session, true);
                let build = |runtime: &mut Self, cfg: &DockSettings| {
                    let snap = runtime.media_snapshot();
                    let details =
                        media_ext::get_details(&snap, runtime.audio_vol, runtime.audio_muted);
                    let sessions = media_ext::list_app_sessions();
                    let mut spec = media_ext::build_media_flyout(&details, &sessions, cfg);
                    spec.atmosphere = media_ext::media_cover_atmosphere(
                        runtime.media_ambient_palette().as_ref(),
                        &details,
                        cfg,
                    );
                    // Multi-session SMTC switcher when 2+ media players are active/paused.
                    let smtc_sessions = snap.active_sessions.clone();
                    *rendered_smtc_ids.borrow_mut() = smtc_sessions
                        .iter()
                        .take(6)
                        .map(|s| s.source_app_id.clone())
                        .collect();
                    if smtc_sessions.len() >= 2 {
                        let pal = opentaskbar_design::palette(is_dark);
                        let mut session_blocks = Vec::with_capacity(smtc_sessions.len().min(6) + 2);
                        session_blocks.push(FlyoutBlock::Separator);
                        session_blocks.push(FlyoutBlock::StatRow {
                            label: loc::t("MediaSwitchSource"),
                            value: smtc_sessions.len().to_string(),
                        });
                        for (idx, s) in smtc_sessions.iter().take(6).enumerate() {
                            let is_active =
                                s.source_app_id.eq_ignore_ascii_case(&snap.source_app_id);
                            let track_line = if s.artist.trim().is_empty() {
                                s.title.clone()
                            } else {
                                format!("{} — {}", s.title, s.artist)
                            };
                            let status = if s.playing {
                                loc::t("MediaPlay")
                            } else {
                                loc::t("FocusPause")
                            };
                            session_blocks.push(FlyoutBlock::GlyphActionRow {
                                id: 200 + idx as u32,
                                glyph: if s.playing { 0xE768 } else { 0xE769 },
                                glyph_color: if is_active {
                                    pal.accent
                                } else {
                                    pal.text_secondary
                                },
                                title: s.app_name.clone(),
                                subtitle: Some(track_line),
                                badge: Some(if is_active { loc::t("Active") } else { status }),
                            });
                        }
                        // Insert directly after transport controls (before volume separator)
                        // so active players are immediately visible without scrolling.
                        let insert_at = spec
                            .blocks
                            .iter()
                            .position(|b| matches!(b, FlyoutBlock::Separator))
                            .unwrap_or(spec.blocks.len());
                        spec.blocks.splice(insert_at..insert_at, session_blocks);
                    }
                    if cfg.media_lyrics_enabled() && !snap.title.trim().is_empty() {
                        let pos_secs = snap.effective_position_secs_f64();
                        let dur_f64 = snap.effective_duration_secs_f64();
                        let dur = (dur_f64 > 0.0).then_some(dur_f64.round() as u64);
                        let cache = runtime
                            .lyrics
                            .get_or_insert_with(|| Box::new(lyrics::LyricsCache::new()));
                        if let Some(synced) =
                            cache.poll_for_track(true, &snap.title, &snap.artist, dur)
                        {
                            let window = synced.window_around_secs(pos_secs, 1, 1);
                            if !window.is_empty() {
                                let pal = opentaskbar_design::palette(is_dark);
                                spec.blocks.push(FlyoutBlock::Separator);
                                for (line_idx, line, is_current) in window {
                                    spec.blocks.push(FlyoutBlock::GlyphActionRow {
                                        id: 1000 + line_idx as u32,
                                        glyph: if is_current { 0xE768 } else { 0xE8D2 },
                                        glyph_color: if is_current {
                                            pal.accent
                                        } else {
                                            pal.text_secondary
                                        },
                                        title: line.text.clone(),
                                        subtitle: None,
                                        badge: Some(media_ext::format_time(line.time_ms / 1000)),
                                    });
                                }
                            }
                        }
                    }
                    let lyrics_on = cfg.media_lyrics_enabled();
                    let lyrics_label = format!(
                        "{}: {}",
                        loc::t("WidgetLyrics"),
                        loc::t(if lyrics_on { "QuickOn" } else { "QuickOff" })
                    );
                    spec.blocks.push(FlyoutBlock::Separator);
                    spec.blocks.push(FlyoutBlock::ButtonBar(vec![
                        FlyoutButton::new(6, lyrics_label, lyrics_on),
                        FlyoutButton::new(5, loc::t("MediaSwitchSource"), false).with_glyph(0xE8AB),
                    ]));
                    spec.blocks
                        .push(FlyoutBlock::ButtonBar(vec![FlyoutButton::new(
                            4,
                            loc::t_fmt("RadioSettings", &[&loc::t("LauncherSound")]),
                            false,
                        )]));
                    spec
                };
                let init = build(self, settings);
                show_live!("media", init, |ev| match ev {
                    LiveEvent::Click(btn @ 1..=3) => {
                        let vk = match btn {
                            1 => VK_MEDIA_PREV_TRACK,
                            2 => VK_MEDIA_PLAY_PAUSE,
                            _ => VK_MEDIA_NEXT_TRACK,
                        };
                        self.dispatch_media_command(vk);
                        LiveOutcome::Update(build(self, settings))
                    }
                    LiveEvent::Click(4) => {
                        pins::launch("ms-settings:sound".to_owned());
                        LiveOutcome::Close
                    }
                    LiveEvent::Click(5) => {
                        self.cancel_media_drag();
                        self.media_seek.reset();
                        media_ext::cycle_media_session();
                        telemetry::schedule_fast_media_refresh(&self.media_session);
                        telemetry::refresh_media_session(&self.media_session, true);
                        refresh_chip(&self.chip_spec("media", settings, is_dark));
                        LiveOutcome::Update(build(self, settings))
                    }
                    LiveEvent::Click(6) => {
                        let next = !settings.media_lyrics_enabled();
                        settings.set_media_lyrics_enabled(next);
                        self.sync_lazy_subsystems(settings);
                        settings_changed = true;
                        LiveOutcome::Update(build(self, settings))
                    }
                    LiveEvent::Click(id @ 200..=209) => {
                        let idx = (id - 200) as usize;
                        if let Some(source_id) = rendered_smtc_ids.borrow().get(idx).cloned() {
                            self.cancel_media_drag();
                            // Show the picked player's listed track before SMTC answers.
                            self.media_seek.reset();
                            telemetry::preview_media_source(&self.media_session, &source_id);
                            media_ext::select_media_source_id(Some(source_id));
                            telemetry::refresh_media_session(&self.media_session, true);
                            telemetry::schedule_fast_media_refresh(&self.media_session);
                        }
                        // The dock waits while this flyout runs: repaint its chip here.
                        refresh_chip(&self.chip_spec("media", settings, is_dark));
                        LiveOutcome::Update(build(self, settings))
                    }
                    LiveEvent::Click(60) => {
                        toggle_audio_mute();
                        (self.audio_vol, self.audio_muted) = get_audio_state();
                        LiveOutcome::Update(build(self, settings))
                    }
                    LiveEvent::Click(id) if id >= 1000 => {
                        let snap = self.media_snapshot();
                        let dur_f64 = snap.effective_duration_secs_f64();
                        let dur = (dur_f64 > 0.0).then_some(dur_f64.round() as u64);
                        let line_idx = (id - 1000) as usize;
                        let target_ms = self.lyrics.as_mut().and_then(|cache| {
                            cache
                                .poll_for_track(true, &snap.title, &snap.artist, dur)
                                .and_then(|synced| synced.lines.get(line_idx))
                                .map(|line| line.time_ms)
                        });
                        if let Some(ms) = target_ms
                            && snap.can_seek
                            && snap.timeline_status.is_ready()
                            && dur_f64 > 0.0
                        {
                            let target_secs = (ms as f64 / 1000.0).clamp(0.0, dur_f64);
                            let now = self.now_secs();
                            confirm_seek(&mut self.media_timeline, target_secs, now);
                            self.seek_media_coalesced(target_secs);
                            telemetry::schedule_fast_media_refresh(&self.media_session);
                        }
                        LiveOutcome::Update(build(self, settings))
                    }
                    // C2 LiveEvent::SeekStart/Seek/SeekEnd — the drag owns the displayed position; provider
                    // samples cannot move it, and seeks are coalesced onto a worker thread.
                    LiveEvent::SeekStart { id: 50, ratio } => {
                        self.begin_media_drag(ratio);
                        LiveOutcome::Update(build(self, settings))
                    }
                    LiveEvent::Seek { id: 50, ratio } => {
                        if self.media_drag.is_some() && ratio.is_finite() {
                            self.update_media_drag(ratio);
                        } else {
                            let (can_seek, dur) =
                                self.media_session.lock().ok().map_or((false, 0.0), |g| {
                                    (
                                        g.can_seek && g.timeline_status.is_ready(),
                                        g.effective_duration_secs_f64(),
                                    )
                                });
                            if can_seek && dur > 0.0 {
                                let target = media_ext::seek_position_secs(ratio, dur);
                                let now = self.now_secs();
                                confirm_seek(&mut self.media_timeline, target, now);
                                self.seek_media_coalesced(target);
                                telemetry::schedule_fast_media_refresh(&self.media_session);
                            }
                        }
                        LiveOutcome::Update(build(self, settings))
                    }
                    LiveEvent::SeekEnd { id: 50, ratio } => {
                        self.finish_media_drag(ratio);
                        LiveOutcome::Update(build(self, settings))
                    }
                    LiveEvent::Slider { id: 51, ratio } => {
                        set_audio_volume((ratio * 100.0).round() as u32);
                        (self.audio_vol, self.audio_muted) = get_audio_state();
                        LiveOutcome::Update(build(self, settings))
                    }
                    LiveEvent::SliderEnd { id: 51 } => {
                        play_volume_feedback();
                        LiveOutcome::Update(build(self, settings))
                    }
                    // Per-app mixer rows (ids 120..=131) from `media_ext::list_app_sessions`.
                    LiveEvent::Click(id) if (120..132).contains(&id) && id % 2 == 0 => {
                        toggle_app_mute(((id - 120) / 2) as usize);
                        LiveOutcome::Update(build(self, settings))
                    }
                    LiveEvent::Slider { id, ratio } if is_app_slider(id, 121..132) => {
                        set_app_vol(((id - 121) / 2) as usize, ratio);
                        LiveOutcome::Update(build(self, settings))
                    }
                    LiveEvent::SliderEnd { id } if is_app_slider(id, 121..132) => {
                        LiveOutcome::KeepOpen
                    }
                    LiveEvent::Update => {
                        telemetry::refresh_media_session(&self.media_session, false);
                        if let Ok(guard) = self.media_session.lock() {
                            let now = self.now_secs();
                            let sample =
                                media_ext::timeline_from_snapshot(&guard, self.timeline_epoch);
                            let rate = guard.effective_playback_rate();
                            self.media_timeline.update(sample, rate, now, now);
                        }
                        // Clear a drag whose track/session went away (no seek is sent).
                        self.clear_stale_media_drag();
                        // Source switches, track changes and play/pause also show on the
                        // dock chip, which cannot repaint itself while this flyout runs.
                        refresh_chip(&self.chip_spec("media", settings, is_dark));
                        LiveOutcome::Update(build(self, settings))
                    }
                    _ => LiveOutcome::Close,
                });
                return Self::flyout_settings_changed("media", settings_changed);
            }
            "quicknetwork" | "quicknetworkwifi" | "quicknetworkbt" => {
                let focus = if id == "quicknetworkbt" {
                    NetworkPickerFocus::Bluetooth
                } else {
                    NetworkPickerFocus::Wifi
                };
                let update = flyout::LiveUpdateHandle::new();
                flyout::set_next_live_update_handle(Some(update.clone()));
                let bt_live_battery = self.bt_battery.lock().map_or_else(
                    |poisoned| poisoned.into_inner().devices.clone(),
                    |cache| cache.devices.clone(),
                );
                start_quick_network_scan(
                    update.clone(),
                    self.wifi_on,
                    self.bluetooth_on,
                    bt_live_battery,
                );
                let init = self.build_quick_network_spec(is_dark, focus, false);
                let connect_update = update.clone();
                show_live!(id, init, |ev| match ev {
                    LiveEvent::Click(1) => {
                        self.toggle_radio("wifi");
                        {
                            let mut state = quick_network_snapshot()
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            state.expanded_wifi = None;
                            state.wifi_password_target = None;
                            state.wifi_password_value.clear();
                            state.wifi_hidden_ssid_value.clear();
                        }
                        if self.wifi_on {
                            let bt_live = self.bt_battery.lock().map_or_else(
                                |p| p.into_inner().devices.clone(),
                                |c| c.devices.clone(),
                            );
                            start_quick_network_scan(
                                connect_update.clone(),
                                self.wifi_on,
                                self.bluetooth_on,
                                bt_live,
                            );
                        }
                        LiveOutcome::Update(self.build_quick_network_spec(is_dark, focus, false))
                    }
                    LiveEvent::Click(2) => {
                        self.toggle_radio("bluetooth");
                        {
                            let mut state = quick_network_snapshot()
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            state.expanded_bluetooth = None;
                        }
                        if self.bluetooth_on {
                            let bt_live = self.bt_battery.lock().map_or_else(
                                |p| p.into_inner().devices.clone(),
                                |c| c.devices.clone(),
                            );
                            start_quick_network_scan(
                                connect_update.clone(),
                                self.wifi_on,
                                self.bluetooth_on,
                                bt_live,
                            );
                        }
                        LiveOutcome::Update(self.build_quick_network_spec(is_dark, focus, false))
                    }
                    LiveEvent::Click(id @ 100..=199) => {
                        let network = quick_network_snapshot()
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .wifi
                            .get((id - 100) as usize)
                            .cloned();
                        if let Some(network) = network {
                            let mut state = quick_network_snapshot()
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            if state.expanded_wifi.as_deref() == Some(network.ssid.as_str()) {
                                state.expanded_wifi = None;
                                state.wifi_password_target = None;
                                state.wifi_password_value.clear();
                                state.wifi_hidden_ssid_value.clear();
                            } else {
                                state.expanded_wifi = Some(network.ssid.clone());
                                state.wifi_password_value.clear();
                                state.wifi_hidden_ssid_value.clear();
                                state.wifi_password_target = (!network.connected
                                    && (network.hidden || network.secured))
                                    .then_some(network.ssid);
                            }
                        }
                        LiveOutcome::Update(self.build_quick_network_spec(is_dark, focus, false))
                    }
                    LiveEvent::Click(id @ 200..=249) => {
                        let mut state = quick_network_snapshot()
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if let Some(peer) = state.bluetooth.get((id - 200) as usize) {
                            let name = peer.name.clone();
                            state.expanded_bluetooth =
                                if state.expanded_bluetooth.as_deref() == Some(name.as_str()) {
                                    None
                                } else {
                                    Some(name)
                                };
                        }
                        drop(state);
                        LiveOutcome::Update(self.build_quick_network_spec(is_dark, focus, false))
                    }
                    LiveEvent::Click(id @ 250..=299) => {
                        let mut state = quick_network_snapshot()
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if let Some(peer) = state.bt_nearby.get((id - 250) as usize) {
                            let name = peer.name.clone();
                            state.expanded_bluetooth =
                                if state.expanded_bluetooth.as_deref() == Some(name.as_str()) {
                                    None
                                } else {
                                    Some(name)
                                };
                        }
                        drop(state);
                        LiveOutcome::Update(self.build_quick_network_spec(is_dark, focus, false))
                    }
                    LiveEvent::Click(306) => {
                        let should_scan = toggle_bluetooth_nearby_search();
                        if should_scan {
                            start_quick_bluetooth_nearby_scan(connect_update.clone());
                        }
                        LiveOutcome::Update(self.build_quick_network_spec(is_dark, focus, false))
                    }
                    LiveEvent::Click(300) => {
                        pins::launch("ms-settings:network".to_owned());
                        LiveOutcome::Close
                    }
                    LiveEvent::Click(301) => {
                        pins::launch("ms-settings:privacy-location".to_owned());
                        LiveOutcome::Close
                    }
                    LiveEvent::Click(302) => {
                        pins::launch("ms-settings:bluetooth".to_owned());
                        LiveOutcome::Close
                    }
                    LiveEvent::Click(303) => {
                        let (target, expanded, password, hidden_ssid) = {
                            let mut state = quick_network_snapshot()
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            (
                                state.wifi_password_target.take(),
                                state.expanded_wifi.take(),
                                std::mem::take(&mut state.wifi_password_value),
                                std::mem::take(&mut state.wifi_hidden_ssid_value),
                            )
                        };
                        if let Some(target) = target {
                            if target.is_empty() {
                                if !hidden_ssid.is_empty() && !password.is_empty() {
                                    start_quick_wifi_connect(
                                        hidden_ssid,
                                        Some(password),
                                        true,
                                        connect_update.clone(),
                                        self.wifi_on,
                                        self.bluetooth_on,
                                    );
                                }
                            } else if !password.is_empty() {
                                start_quick_wifi_connect(
                                    target,
                                    Some(password),
                                    false,
                                    connect_update.clone(),
                                    self.wifi_on,
                                    self.bluetooth_on,
                                );
                            }
                        } else if let Some(ssid) = expanded
                            && !ssid.is_empty()
                        {
                            start_quick_wifi_connect(
                                ssid,
                                None,
                                false,
                                connect_update.clone(),
                                self.wifi_on,
                                self.bluetooth_on,
                            );
                        }
                        LiveOutcome::Update(self.build_quick_network_spec(is_dark, focus, false))
                    }
                    LiveEvent::Click(304) => {
                        {
                            let mut state = quick_network_snapshot()
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            state.expanded_wifi = None;
                            state.expanded_bluetooth = None;
                            state.wifi_password_target = None;
                            state.wifi_password_value.clear();
                            state.wifi_hidden_ssid_value.clear();
                        }
                        LiveOutcome::Update(self.build_quick_network_spec(is_dark, focus, false))
                    }
                    LiveEvent::Click(305) => {
                        start_quick_wifi_disconnect(
                            connect_update.clone(),
                            self.wifi_on,
                            self.bluetooth_on,
                        );
                        LiveOutcome::Update(self.build_quick_network_spec(is_dark, focus, false))
                    }
                    LiveEvent::TextCommit { id: 400, text } => {
                        quick_network_snapshot()
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .wifi_password_value = text;
                        LiveOutcome::Update(self.build_quick_network_spec(is_dark, focus, false))
                    }
                    LiveEvent::TextCommit { id: 401, text } => {
                        quick_network_snapshot()
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .wifi_hidden_ssid_value = text;
                        LiveOutcome::Update(self.build_quick_network_spec(is_dark, focus, false))
                    }
                    LiveEvent::Update => {
                        LiveOutcome::Update(self.build_quick_network_spec(is_dark, focus, false))
                    }
                    _ => LiveOutcome::Close,
                });
                return false;
            }
            "quicksettings" => {
                #[derive(Clone, Copy, PartialEq, Eq)]
                enum QsView {
                    Home,
                    Wifi,
                    Bluetooth,
                    Audio,
                }
                let update = flyout::LiveUpdateHandle::new();
                flyout::set_next_live_update_handle(Some(update.clone()));
                let brightness_update = update.clone();
                self.brightness.refresh_async(
                    false,
                    Some(std::sync::Arc::new(move || {
                        brightness_update.notify();
                    })),
                );
                let build_qs_home = |runtime: &Self, qs_settings: &DockSettings| {
                    let mic_muted = telemetry::get_mic_state().is_some_and(|(_, muted)| muted);
                    let blue = if is_dark {
                        (0xa6, 0xcb, 0xff)
                    } else {
                        opentaskbar_design::active_palette(false).widget_blue
                    };
                    let snap = runtime.brightness.snapshot();
                    let primary_mon = snap
                        .monitors
                        .iter()
                        .find(|m| m.is_primary && m.is_supported())
                        .or_else(|| snap.monitors.iter().find(|m| m.is_supported()));
                    let (br_enabled, br_level) =
                        primary_mon.map_or((false, 100u8), |m| (true, m.level.min(100)));
                    let mut blocks = vec![
                        FlyoutBlock::PanelHeader {
                            glyph: 0xE713,
                            glyph_color: blue,
                            title: loc::t("WidgetQuickSettings"),
                        },
                        FlyoutBlock::QuickSettingsGrid(vec![
                            QuickTile {
                                id: 100,
                                more_id: Some(150),
                                glyph: 0xE701,
                                label: loc::t("WiFi"),
                                active: runtime.wifi_on,
                            },
                            QuickTile {
                                id: 101,
                                more_id: Some(151),
                                glyph: 0xE702,
                                label: loc::t("Bluetooth"),
                                active: runtime.bluetooth_on,
                            },
                            QuickTile {
                                id: 102,
                                more_id: None,
                                glyph: 0xE708,
                                label: loc::t("NightLight"),
                                active: runtime.night_light_on,
                            },
                            QuickTile {
                                id: 103,
                                more_id: None,
                                glyph: 0xE709,
                                label: loc::t("QuickAirplaneMode"),
                                active: false,
                            },
                            QuickTile {
                                id: 110,
                                more_id: None,
                                glyph: 0xE7ED,
                                label: loc::t("Focus"),
                                active: qs_settings.focus_mode,
                            },
                            QuickTile {
                                id: 114,
                                more_id: None,
                                glyph: 0xEC58,
                                label: loc::t("QuickMobileHotspot"),
                                active: false,
                            },
                            QuickTile {
                                id: 113,
                                more_id: None,
                                glyph: 0xE7F4,
                                label: loc::t("QuickProject"),
                                active: false,
                            },
                            QuickTile {
                                id: 115,
                                more_id: None,
                                glyph: 0xE776,
                                label: loc::t("QuickAccessibility"),
                                active: false,
                            },
                            QuickTile {
                                id: 120,
                                more_id: None,
                                glyph: 0xE720,
                                label: loc::t("Microphone"),
                                active: mic_muted,
                            },
                        ]),
                        FlyoutBlock::Spacer(12.0),
                        FlyoutBlock::InlineSlider {
                            id: 10,
                            glyph: 0xE706,
                            label: loc::t("QuickBrightness"),
                            value_text: if br_enabled {
                                format_percent(u32::from(br_level))
                            } else {
                                "—".to_owned()
                            },
                            ratio: f32::from(br_level) / 100.0,
                            enabled: br_enabled,
                        },
                        FlyoutBlock::Spacer(16.0),
                        FlyoutBlock::FullWidthButton {
                            id: 30,
                            label: loc::t("QuickOpenAudioMixer"),
                            primary: false,
                        },
                    ];
                    if qs_settings.quick_power_actions_enabled()
                        && runtime
                            .shutdown_timer
                            .show_in_quick_settings(Instant::now())
                    {
                        blocks.push(FlyoutBlock::Separator);
                        blocks.extend(runtime.shutdown_timer.blocks(
                            telemetry::local_seconds_of_day(),
                            Instant::now(),
                            qs_settings.clock_24_hour,
                            is_dark,
                        ));
                    }
                    FlyoutSpec {
                        atmosphere: None,
                        title: String::new(),
                        subtitle: None,
                        width_dips: 360.0,
                        blocks,
                    }
                };
                let mut mode = QsView::Home;
                let mut audio_picker: Option<bool> = None;
                let init = build_qs_home(self, settings);
                let qs_options = options.with_wheel_any_slider(0.05).with_background_events();
                let connect_update = update.clone();
                let build_for_mode =
                    |runtime: &Self,
                     qs_settings: &DockSettings,
                     current_mode: QsView,
                     picker: Option<bool>| match current_mode {
                        QsView::Home => build_qs_home(runtime, qs_settings),
                        QsView::Wifi => runtime.build_quick_network_spec(
                            is_dark,
                            NetworkPickerFocus::Wifi,
                            true,
                        ),
                        QsView::Bluetooth => runtime.build_quick_network_spec(
                            is_dark,
                            NetworkPickerFocus::Bluetooth,
                            true,
                        ),
                        QsView::Audio => runtime.build_audio_mixer_spec_with_picker(picker),
                    };
                flyout::show_flyout_live_with_options(
                    "quicksettings",
                    owner_hwnd,
                    is_dark,
                    anchor_x,
                    anchor_y,
                    init,
                    border,
                    qs_options,
                    |ev| match (mode, ev) {
                        (_, LiveEvent::Background) => {
                            self.background_refresh(background_id, settings, is_dark, refresh_all);
                            LiveOutcome::Unchanged
                        }
                        (_, LiveEvent::Update) => {
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        // Home view actions
                        (QsView::Home, LiveEvent::Click(100)) => {
                            self.toggle_radio("wifi");
                            LiveOutcome::Update(build_qs_home(self, settings))
                        }
                        (QsView::Home, LiveEvent::Click(101)) => {
                            self.toggle_radio("bluetooth");
                            LiveOutcome::Update(build_qs_home(self, settings))
                        }
                        (QsView::Home, LiveEvent::Click(150)) => {
                            mode = QsView::Wifi;
                            let bt_live = self.bt_battery.lock().map_or_else(
                                |p| p.into_inner().devices.clone(),
                                |c| c.devices.clone(),
                            );
                            start_quick_network_scan(
                                connect_update.clone(),
                                self.wifi_on,
                                self.bluetooth_on,
                                bt_live,
                            );
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        (QsView::Home, LiveEvent::Click(151)) => {
                            mode = QsView::Bluetooth;
                            let bt_live = self.bt_battery.lock().map_or_else(
                                |p| p.into_inner().devices.clone(),
                                |c| c.devices.clone(),
                            );
                            start_quick_network_scan(
                                connect_update.clone(),
                                self.wifi_on,
                                self.bluetooth_on,
                                bt_live,
                            );
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        (QsView::Home, LiveEvent::Click(30)) => {
                            mode = QsView::Audio;
                            audio_picker = None;
                            Self::prefetch_audio_app_icons(Some(connect_update.clone()));
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        (QsView::Home, LiveEvent::Slider { id: 10, ratio }) => {
                            let snap = self.brightness.snapshot();
                            if let Some(mon) = snap
                                .monitors
                                .iter()
                                .find(|m| m.is_primary && m.is_supported())
                                .or_else(|| snap.monitors.iter().find(|m| m.is_supported()))
                            {
                                let level = (ratio.clamp(0.0, 1.0) * 100.0).round() as u8;
                                let _ = self.brightness.set_monitor_brightness(
                                    &mon.id,
                                    level,
                                    settings.brightness_unison(),
                                );
                            }
                            LiveOutcome::Update(build_qs_home(self, settings))
                        }
                        (QsView::Home, LiveEvent::SliderEnd { id: 10 }) => LiveOutcome::KeepOpen,
                        (
                            QsView::Home,
                            LiveEvent::Wheel {
                                id: 10,
                                step,
                                delta,
                            },
                        ) => {
                            let snap = self.brightness.snapshot();
                            if let Some(mon) = snap
                                .monitors
                                .iter()
                                .find(|m| m.is_primary && m.is_supported())
                                .or_else(|| snap.monitors.iter().find(|m| m.is_supported()))
                                && let Some(next) = opentaskbar_ui::flyout::wheel_next_ratio(
                                    f32::from(mon.level) / 100.0,
                                    step,
                                    delta,
                                )
                            {
                                let _ = self.brightness.set_monitor_brightness(
                                    &mon.id,
                                    (next * 100.0).round() as u8,
                                    settings.brightness_unison(),
                                );
                            }
                            LiveOutcome::Update(build_qs_home(self, settings))
                        }
                        (QsView::Home, LiveEvent::Click(102)) => {
                            if telemetry::toggle_night_light() {
                                self.night_light_on =
                                    telemetry::read_night_light().unwrap_or(!self.night_light_on);
                                self.last_night_light_check = Some(Instant::now());
                            } else {
                                pins::launch("ms-settings:nightlight".to_owned());
                            }
                            LiveOutcome::Update(build_qs_home(self, settings))
                        }
                        (QsView::Home, LiveEvent::Click(120)) => {
                            telemetry::toggle_mic_mute();
                            LiveOutcome::Update(build_qs_home(self, settings))
                        }
                        (QsView::Home, LiveEvent::Click(id @ 103..=116)) => {
                            pins::launch(shortcut_uri(id).to_owned());
                            LiveOutcome::Close
                        }
                        (
                            QsView::Home,
                            LiveEvent::TextCommit {
                                id: super::shutdown_timer::SHUTDOWN_TIME_ID,
                                text,
                            },
                        ) => {
                            self.shutdown_timer.commit_time(&text);
                            LiveOutcome::Update(build_qs_home(self, settings))
                        }
                        (QsView::Home, LiveEvent::Click(id))
                            if super::shutdown_timer::SHUTDOWN_IDS.contains(&id) =>
                        {
                            self.shutdown_timer.click(
                                id,
                                telemetry::local_seconds_of_day(),
                                Instant::now(),
                                super::shutdown_timer::run_shutdown_exe,
                            );
                            LiveOutcome::Update(build_qs_home(self, settings))
                        }
                        // Wi-Fi / Bluetooth detail view actions
                        (QsView::Wifi | QsView::Bluetooth, LiveEvent::Click(10)) => {
                            if let Ok(mut state) = quick_network_snapshot().lock() {
                                state.bt_searching = false;
                                state.expanded_bluetooth = None;
                            }
                            mode = QsView::Home;
                            LiveOutcome::Update(build_qs_home(self, settings))
                        }
                        (QsView::Wifi, LiveEvent::Click(1)) => {
                            self.toggle_radio("wifi");
                            if let Ok(mut state) = quick_network_snapshot().lock() {
                                state.expanded_wifi = None;
                                state.wifi_password_target = None;
                                state.wifi_password_value.clear();
                                state.wifi_hidden_ssid_value.clear();
                            }
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        (QsView::Bluetooth, LiveEvent::Click(2)) => {
                            self.toggle_radio("bluetooth");
                            if let Ok(mut state) = quick_network_snapshot().lock() {
                                state.expanded_bluetooth = None;
                                state.bt_searching = false;
                            }
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        (QsView::Wifi, LiveEvent::Click(id @ 100..=199)) => {
                            let network = quick_network_snapshot()
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .wifi
                                .get((id - 100) as usize)
                                .cloned();
                            if let Some(network) = network {
                                let mut state = quick_network_snapshot()
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                if state.expanded_wifi.as_deref() == Some(network.ssid.as_str()) {
                                    state.expanded_wifi = None;
                                    state.wifi_password_target = None;
                                } else {
                                    state.expanded_wifi = Some(network.ssid.clone());
                                    state.wifi_password_value.clear();
                                    state.wifi_hidden_ssid_value.clear();
                                    state.wifi_password_target = (!network.connected
                                        && (network.hidden || network.secured))
                                        .then_some(network.ssid);
                                }
                            }
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        (QsView::Bluetooth, LiveEvent::Click(id @ 200..=249)) => {
                            let mut state = quick_network_snapshot()
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            if let Some(peer) = state.bluetooth.get((id - 200) as usize) {
                                let name = peer.name.clone();
                                state.expanded_bluetooth =
                                    if state.expanded_bluetooth.as_deref() == Some(name.as_str()) {
                                        None
                                    } else {
                                        Some(name)
                                    };
                            }
                            drop(state);
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        (QsView::Bluetooth, LiveEvent::Click(id @ 250..=299)) => {
                            let mut state = quick_network_snapshot()
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            if let Some(peer) = state.bt_nearby.get((id - 250) as usize) {
                                let name = peer.name.clone();
                                state.expanded_bluetooth =
                                    if state.expanded_bluetooth.as_deref() == Some(name.as_str()) {
                                        None
                                    } else {
                                        Some(name)
                                    };
                            }
                            drop(state);
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        (QsView::Bluetooth, LiveEvent::Click(306)) => {
                            let should_scan = toggle_bluetooth_nearby_search();
                            if should_scan {
                                start_quick_bluetooth_nearby_scan(connect_update.clone());
                            }
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        (QsView::Wifi | QsView::Bluetooth, LiveEvent::Click(300)) => {
                            pins::launch("ms-settings:network".to_owned());
                            LiveOutcome::Close
                        }
                        (QsView::Wifi | QsView::Bluetooth, LiveEvent::Click(301)) => {
                            pins::launch("ms-settings:privacy-location".to_owned());
                            LiveOutcome::Close
                        }
                        (QsView::Wifi | QsView::Bluetooth, LiveEvent::Click(302)) => {
                            pins::launch("ms-settings:bluetooth".to_owned());
                            LiveOutcome::Close
                        }
                        (QsView::Wifi, LiveEvent::Click(303)) => {
                            let (target, expanded, password, hidden_ssid) = {
                                let mut state = quick_network_snapshot()
                                    .lock()
                                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                                (
                                    state.wifi_password_target.take(),
                                    state.expanded_wifi.take(),
                                    std::mem::take(&mut state.wifi_password_value),
                                    std::mem::take(&mut state.wifi_hidden_ssid_value),
                                )
                            };
                            if let Some(target) = target {
                                if target.is_empty() {
                                    if !hidden_ssid.is_empty() && !password.is_empty() {
                                        start_quick_wifi_connect(
                                            hidden_ssid,
                                            Some(password),
                                            true,
                                            connect_update.clone(),
                                            self.wifi_on,
                                            self.bluetooth_on,
                                        );
                                    }
                                } else if !password.is_empty() {
                                    start_quick_wifi_connect(
                                        target,
                                        Some(password),
                                        false,
                                        connect_update.clone(),
                                        self.wifi_on,
                                        self.bluetooth_on,
                                    );
                                }
                            } else if let Some(ssid) = expanded
                                && !ssid.is_empty()
                            {
                                start_quick_wifi_connect(
                                    ssid,
                                    None,
                                    false,
                                    connect_update.clone(),
                                    self.wifi_on,
                                    self.bluetooth_on,
                                );
                            }
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        (QsView::Wifi | QsView::Bluetooth, LiveEvent::Click(304)) => {
                            if let Ok(mut state) = quick_network_snapshot().lock() {
                                state.expanded_wifi = None;
                                state.expanded_bluetooth = None;
                                state.wifi_password_target = None;
                                state.wifi_password_value.clear();
                                state.wifi_hidden_ssid_value.clear();
                            }
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        (QsView::Wifi, LiveEvent::Click(305)) => {
                            start_quick_wifi_disconnect(
                                connect_update.clone(),
                                self.wifi_on,
                                self.bluetooth_on,
                            );
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        (QsView::Wifi, LiveEvent::TextCommit { id: 400, text }) => {
                            quick_network_snapshot()
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .wifi_password_value = text;
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        (QsView::Wifi, LiveEvent::TextCommit { id: 401, text }) => {
                            quick_network_snapshot()
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .wifi_hidden_ssid_value = text;
                            LiveOutcome::Update(build_for_mode(self, settings, mode, audio_picker))
                        }
                        // Audio view actions
                        (QsView::Audio, LiveEvent::Click(1)) => {
                            toggle_audio_mute();
                            LiveOutcome::Update(
                                self.build_audio_mixer_spec_with_picker(audio_picker),
                            )
                        }
                        (QsView::Audio, LiveEvent::Slider { id: 2, ratio }) => {
                            set_audio_volume((ratio * 100.0).round() as u32);
                            LiveOutcome::Update(
                                self.build_audio_mixer_spec_with_picker(audio_picker),
                            )
                        }
                        (QsView::Audio, LiveEvent::SliderEnd { id: 2 }) => {
                            play_volume_feedback();
                            LiveOutcome::Update(
                                self.build_audio_mixer_spec_with_picker(audio_picker),
                            )
                        }
                        (QsView::Audio, LiveEvent::Click(3)) => {
                            telemetry::toggle_mic_mute();
                            LiveOutcome::Update(
                                self.build_audio_mixer_spec_with_picker(audio_picker),
                            )
                        }
                        (QsView::Audio, LiveEvent::Slider { id: 4, ratio }) => {
                            telemetry::set_mic_volume((ratio * 100.0).round() as u32);
                            LiveOutcome::Update(
                                self.build_audio_mixer_spec_with_picker(audio_picker),
                            )
                        }
                        (QsView::Audio, LiveEvent::Click(id @ (6 | 7))) => {
                            let input = id == 7;
                            audio_picker = if audio_picker == Some(input) {
                                None
                            } else {
                                Some(input)
                            };
                            LiveOutcome::Update(
                                self.build_audio_mixer_spec_with_picker(audio_picker),
                            )
                        }
                        (QsView::Audio, LiveEvent::Click(id))
                            if (100..200).contains(&id) && id % 2 == 0 =>
                        {
                            toggle_app_mute(((id - 100) / 2) as usize);
                            LiveOutcome::Update(
                                self.build_audio_mixer_spec_with_picker(audio_picker),
                            )
                        }
                        (QsView::Audio, LiveEvent::Slider { id, ratio })
                            if is_app_slider(id, 101..200) =>
                        {
                            set_app_vol(((id - 101) / 2) as usize, ratio);
                            LiveOutcome::Update(
                                self.build_audio_mixer_spec_with_picker(audio_picker),
                            )
                        }
                        (QsView::Audio, LiveEvent::SliderEnd { id })
                            if id == 4 || is_app_slider(id, 101..200) =>
                        {
                            LiveOutcome::KeepOpen
                        }
                        (QsView::Audio, LiveEvent::Click(id @ 200..=399)) => {
                            let (devices, base) = if id < 300 {
                                (audio_output_devices(), 200)
                            } else {
                                (audio_input_devices(), 300)
                            };
                            if let Some((device_id, _)) = devices.get((id - base) as usize) {
                                opentaskbar_platform::core_audio::set_default_device(device_id);
                            }
                            audio_picker = None;
                            LiveOutcome::Update(
                                self.build_audio_mixer_spec_with_picker(audio_picker),
                            )
                        }
                        _ => LiveOutcome::Close,
                    },
                );
                return false;
            }
            _ => {}
        }
        false
    }
}

#[cfg(test)]
mod quick_bluetooth_tests {
    use super::*;

    fn peer(name: &str, instance_id: &str) -> quick_network::BluetoothPeer {
        quick_network::BluetoothPeer {
            name: name.to_owned(),
            instance_id: instance_id.to_owned(),
            connected: false,
        }
    }

    fn live_row(id: &str, name: &str, percent: u32) -> telemetry::BluetoothBatteryDevice {
        telemetry::BluetoothBatteryDevice::new(
            id.to_owned(),
            name.to_owned(),
            percent,
            telemetry::BluetoothDeviceKind::Headphones,
        )
    }

    #[test]
    fn mac_identity_matches_even_when_names_differ() {
        // Dual-mode devices report different friendly names per PnP function; the
        // canonical `bt:<MAC12>` identity must still pair the peer with its battery.
        let rows = quick_bluetooth_rows(
            vec![peer("Studio Cans", r"BTHENUM\DEV_AABBCCDDEEFF\7&1&0")],
            &[live_row("bt:AABBCCDDEEFF", "Completely Different Name", 77)],
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].battery, Some(77));
        assert_eq!(
            rows[0].glyph,
            telemetry::BluetoothDeviceKind::Headphones.fluent_glyph_u16()
        );

        // A different MAC (and unrelated name) on the battery row is not this peer's
        // battery: MAC-first must not fall through to a foreign device.
        let rows = quick_bluetooth_rows(
            vec![peer("Studio Cans", r"BTHENUM\DEV_AABBCCDDEEFF\7&1&0")],
            &[live_row("bt:112233445566", "Other Cans", 30)],
        );
        assert_eq!(rows[0].battery, None);
    }

    #[test]
    fn name_fallback_matches_cleaned_names_and_drops_unrelated() {
        // No MAC in the peer instance: the cleaned-name exact -> substring fallback
        // pairs "Buds Pro" with its "Hands-Free AG" battery row.
        let rows = quick_bluetooth_rows(
            vec![peer("Buds Pro", r"BTHHFENUM\BthHFPAudio\8&3A2B&0&97")],
            &[live_row("bt-pnp:LEGACY", "Buds Pro Hands-Free AG", 55)],
        );
        assert_eq!(rows[0].battery, Some(55));

        // Unrelated names never borrow a battery.
        let rows = quick_bluetooth_rows(
            vec![peer("Car Kit", r"BTHHFENUM\BthHFPAudio\8&3A2B&0&97")],
            &[live_row("bt-pnp:LEGACY", "Buds Pro Hands-Free AG", 55)],
        );
        assert_eq!(rows[0].battery, None);
    }

    #[test]
    fn stale_or_disconnected_rows_never_show_a_battery() {
        let mut stale = live_row("bt:AABBCCDDEEFF", "Studio Cans", 0);
        stale.stale = true;
        stale.connected = false;
        let rows = quick_bluetooth_rows(
            vec![peer("Studio Cans", r"BTHENUM\DEV_AABBCCDDEEFF\7&1&0")],
            &[stale],
        );
        // Unknown / disconnected stale rows must stay `None`, never `Some(0)`.
        assert_eq!(rows[0].battery, None);

        let mut stale_known = live_row("bt:AABBCCDDEEFF", "Studio Cans", 50);
        stale_known.stale = true;
        stale_known.connected = false;
        let rows = quick_bluetooth_rows(
            vec![peer("Studio Cans", r"BTHENUM\DEV_AABBCCDDEEFF\7&1&0")],
            &[stale_known],
        );
        assert_eq!(rows[0].battery, None);

        // A genuine live 0% is still a real reading and stays visible.
        let rows = quick_bluetooth_rows(
            vec![peer("Studio Cans", r"BTHENUM\DEV_AABBCCDDEEFF\7&1&0")],
            &[live_row("bt:AABBCCDDEEFF", "Studio Cans", 0)],
        );
        assert_eq!(rows[0].battery, Some(0));
    }

    #[test]
    fn bluetooth_nearby_search_toggle_updates_spec_without_live_radio_calls() {
        let mut runtime = WidgetRuntime::new();
        runtime.bluetooth_on = true;
        {
            let mut state = quick_network_snapshot()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.bluetooth = quick_bluetooth_rows(
                vec![quick_network::BluetoothPeer {
                    name: "Studio Headphones".to_owned(),
                    instance_id: r"BTHENUM\DEV_AABBCCDDEEFF\0".to_owned(),
                    connected: true,
                }],
                &[],
            );
            state.bt_nearby = quick_bluetooth_rows(
                vec![quick_network::BluetoothPeer {
                    name: "Wireless Gamepad".to_owned(),
                    instance_id: r"BTHENUM\DEV_112233445566\0".to_owned(),
                    connected: false,
                }],
                &[],
            );
            state.bt_searching = false;
            state.bt_nearby_loading = false;
            state.expanded_bluetooth = None;
        }

        // Before clicking "Add device" (id 306): button shows Add device, no nearby rows.
        let closed = runtime.build_quick_network_spec(true, NetworkPickerFocus::Bluetooth, true);
        assert!(closed.blocks.iter().any(|b| matches!(
            b,
            FlyoutBlock::FullWidthButton { id: 306, label, .. }
                if label == &loc::t("QuickBluetoothAddDevice")
        )));
        assert!(!closed.blocks.iter().any(|b| matches!(
            b,
            FlyoutBlock::BluetoothPeerRow { id: 250, .. }
        )));

        // Toggle search on and expand nearby device row (id 250).
        let started = toggle_bluetooth_nearby_search();
        assert!(started);
        {
            let mut state = quick_network_snapshot()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.bt_nearby_loading = false;
            state.expanded_bluetooth = Some("Wireless Gamepad".to_owned());
        }
        let open = runtime.build_quick_network_spec(true, NetworkPickerFocus::Bluetooth, true);
        assert!(open.blocks.iter().any(|b| matches!(
            b,
            FlyoutBlock::FullWidthButton { id: 306, label, .. }
                if label == &loc::t("QuickBluetoothStopSearching")
        )));
        assert!(open.blocks.iter().any(|b| matches!(
            b,
            FlyoutBlock::BluetoothPeerRow { id: 250, expanded: true, .. }
        )));
        assert!(open.blocks.iter().any(|b| matches!(
            b,
            FlyoutBlock::ButtonBar(btns)
                if btns.iter().any(|btn| btn.id == 302 && btn.label == loc::t("QuickBluetoothPair"))
        )));

        // Reset shared snapshot cleanly.
        let _ = toggle_bluetooth_nearby_search();
        if let Ok(mut state) = quick_network_snapshot().lock() {
            state.bluetooth.clear();
            state.bt_nearby.clear();
            state.bt_searching = false;
            state.bt_nearby_loading = false;
            state.expanded_bluetooth = None;
        }
    }
}
