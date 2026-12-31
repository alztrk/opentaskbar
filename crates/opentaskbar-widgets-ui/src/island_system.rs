//! Dynamic Island cards and compact pills for the System & Controls widgets:
//! wireless battery, storage, system stats, network speed, audio, quick settings,
//! focus, stopwatch, countdown and day progress.
//!
//! The laptop `battery` widget keeps its dedicated island component and is not
//! handled here.

use opentaskbar_core::settings::PeriodProgressChipMode;

use crate::*;

/// Segoe Fluent glyphs shared by the expanded cards and the compact pills.
pub mod glyph {
    pub const STORAGE: &str = "\u{EDA2}";
    pub const SPEAKER: &str = "\u{E995}";
    pub const SPEAKER_LOW: &str = "\u{E993}";
    pub const SPEAKER_MUTED: &str = "\u{E74F}";
    pub const WIFI: &str = "\u{E701}";
    pub const BLUETOOTH: &str = "\u{E702}";
    pub const NIGHT_LIGHT: &str = "\u{E793}";
    pub const DO_NOT_DISTURB: &str = "\u{E708}";
    pub const BRIGHTNESS: &str = "\u{E706}";
    pub const OPACITY: &str = "\u{E790}";
    pub const FOCUS: &str = "\u{E7C8}";
    pub const STOPWATCH: &str = "\u{E916}";
    pub const COUNTDOWN: &str = "\u{E823}";
    pub const CHEVRON_DOWN: &str = "\u{E70D}";
    pub const CHEVRON_LEFT: &str = "\u{E76B}";
    pub const CHEVRON_RIGHT: &str = "\u{E76C}";
}

/// Lowest Dynamic Island opacity the island opacity sliders can set.
pub const MIN_ISLAND_OPACITY: f64 = 0.2;

/// Draggable value bars of the System & Controls island surfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemSlider {
    Volume,
    Microphone,
    Brightness,
    Opacity,
    Application(u8),
}

/// One device row of the wireless battery card and pill.
#[derive(Clone, Debug, PartialEq)]
pub struct WirelessRow {
    pub glyph: &'static str,
    pub name: String,
    pub percent: u32,
    pub charging: bool,
    pub state: opentaskbar_ui::chip_spec::WirelessChipState,
    pub appearance: opentaskbar_core::settings::WirelessBatteryAppearance,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DriveRow {
    pub label: String,
    pub capacity: String,
    pub used_ratio: f32,
}

/// A system metric: usage, optional temperature pill and its history (`0..=1`).
#[derive(Clone, Debug, PartialEq)]
pub struct StatsMetric {
    pub kind: IslandStatsMetricKind,
    pub label: String,
    pub value: String,
    pub temperature: Option<String>,
    pub history: Vec<f32>,
}

#[derive(Clone, PartialEq)]
pub struct ProcessRow {
    pub name: String,
    pub icon: Option<FlyoutIcon>,
    pub cpu_percent: Option<f32>,
    pub memory_bytes: u64,
    pub gpu_percent: Option<f32>,
    pub cpu_text: String,
    pub memory_text: String,
    pub gpu_text: String,
}

// Render cache keys use `Debug`; icon pixels are summarized, not dumped.
impl std::fmt::Debug for ProcessRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcessRow")
            .field("name", &self.name)
            .field("icon", &self.icon.as_ref().map(|i| (i.width, i.height)))
            .field("cpu_percent", &self.cpu_percent)
            .field("memory_bytes", &self.memory_bytes)
            .field("gpu_percent", &self.gpu_percent)
            .field("cpu_text", &self.cpu_text)
            .field("memory_text", &self.memory_text)
            .field("gpu_text", &self.gpu_text)
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProcessList {
    Ready(Vec<ProcessRow>),
    Status(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct StatsCard {
    pub metrics: Vec<StatsMetric>,
    pub process_label: String,
    pub name_label: String,
    pub cpu_label: String,
    pub memory_label: String,
    pub gpu_label: String,
    pub process_sort: StatsProcessSort,
    pub process_sort_descending: bool,
    pub processes: ProcessList,
}

/// Download/upload readings sharing one unit, plus their histories on one scale.
#[derive(Clone, Debug, PartialEq)]
pub struct NetCard {
    pub down_label: String,
    pub up_label: String,
    pub down: String,
    pub up: String,
    pub unit: String,
    pub down_history: Vec<f32>,
    pub up_history: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioCard {
    pub device_label: String,
    pub device: String,
    pub input_device_label: String,
    pub input_device: String,
    pub volume_label: String,
    pub volume: u32,
    pub muted: bool,
    pub microphone: Option<(u32, bool)>,
    pub applications: Vec<AudioAppRow>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioAppRow {
    pub session_id: String,
    pub name: String,
    pub volume: u32,
    pub muted: bool,
    pub glyph: char,
    pub icon: Option<opentaskbar_ui::flyout::FlyoutIcon>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuickTile {
    pub glyph: &'static str,
    pub label: &'static str,
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuickCard {
    pub page: QuickSettingsPage,
    pub view: QuickSettingsView,
    pub wifi: QuickTile,
    pub bluetooth: QuickTile,
    pub night_light: QuickTile,
    pub do_not_disturb: QuickTile,
    pub mute: QuickTile,
    pub keep_awake: QuickTile,
    pub battery_saver: QuickTile,
    pub focus: QuickTile,
    pub airplane: QuickTile,
    pub volume: u32,
    pub muted: bool,
    pub microphone: Option<(u32, bool)>,
    pub power_mode: opentaskbar_platform::power_mode::PowerMode,
    pub power_mode_supported: bool,
    pub wifi_panel: QuickWifiPanel,
    pub bluetooth_panel: QuickBluetoothPanel,
    pub brightness_label: &'static str,
    /// `None` when no monitor accepts brightness changes.
    pub brightness: Option<u8>,
    pub opacity_label: &'static str,
    pub opacity: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QuickNetworkStatus {
    Disabled,
    Loading,
    AccessDenied,
    Unavailable,
    #[default]
    Ready,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuickWifiPanel {
    pub status: QuickNetworkStatus,
    pub radio_loading: bool,
    pub refresh_available: bool,
    pub settings_available: bool,
    pub networks: Vec<QuickWifiNetworkRow>,
    pub message: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuickBluetoothPanel {
    pub status: QuickNetworkStatus,
    pub radio_loading: bool,
    pub manage_available: bool,
    pub devices: Vec<QuickBluetoothDeviceRow>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickWifiNetworkRow {
    pub name: String,
    pub detail: String,
    pub signal_bars: u8,
    pub secured: bool,
    pub connected: bool,
    pub can_connect_without_password: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickBluetoothDeviceRow {
    pub name: String,
    pub detail: String,
    pub glyph: u16,
    pub battery: Option<u8>,
    pub connected: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct QuickNetworkPanelData {
    pub wifi_status: QuickNetworkStatus,
    pub wifi_networks: Vec<QuickWifiNetworkRow>,
    pub wifi_message: Option<String>,
    pub bluetooth_status: QuickNetworkStatus,
    pub bluetooth_devices: Vec<QuickBluetoothDeviceRow>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QuickSettingsView {
    #[default]
    Home,
    Wifi,
    Bluetooth,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QuickSettingsPage {
    #[default]
    Connectivity,
    DisplaySound,
    System,
}

impl QuickSettingsPage {
    pub const ALL: [Self; 3] = [Self::Connectivity, Self::DisplaySound, Self::System];

    pub const fn index(self) -> usize {
        match self {
            Self::Connectivity => 0,
            Self::DisplaySound => 1,
            Self::System => 2,
        }
    }

    pub const fn from_index(index: usize) -> Option<Self> {
        match index {
            0 => Some(Self::Connectivity),
            1 => Some(Self::DisplaySound),
            2 => Some(Self::System),
            _ => None,
        }
    }

    pub fn step(self, delta: isize) -> Self {
        let last = (Self::ALL.len() - 1) as isize;
        match (self.index() as isize).saturating_add(delta).clamp(0, last) as usize {
            0 => Self::Connectivity,
            1 => Self::DisplaySound,
            _ => Self::System,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SystemCard {
    Wireless {
        devices: Vec<WirelessRow>,
        empty: String,
    },
    Storage {
        drives: Vec<DriveRow>,
        empty: String,
    },
    Stats(StatsCard),
    Net(NetCard),
    Audio(AudioCard),
    Quick(Box<QuickCard>),
    Timer {
        clock: String,
        /// Status, progress and presets; only the countdown has them.
        countdown: Option<CountdownCard>,
    },
    Day {
        percent: String,
        hours: f32,
        /// Number of timeline segments (24 hours, 7 days, days in month, or 12 months).
        segments: u32,
        /// Start label beneath the timeline (e.g. `"00:00"` or `"1/7"`).
        start_label: String,
        /// End label beneath the timeline (e.g. `"24:00"` or `"7/7"`).
        end_label: String,
        /// Remaining time shown beside the title.
        remaining: String,
        /// Secondary progress metrics as `(value, label)`.
        metrics: [(String, String); 2],
    },
}

/// Countdown durations offered on the card, in minutes (the flyout's set).
pub const COUNTDOWN_PRESETS: [u32; 4] = [5, 10, 15, 30];

#[derive(Clone, Debug, PartialEq)]
pub struct CountdownCard {
    pub running: bool,
    pub status: String,
    /// The configured duration.
    pub total: String,
    /// Share of the duration still left.
    pub ratio: f32,
    /// Index into [`COUNTDOWN_PRESETS`] of the configured duration.
    pub selected: Option<usize>,
}

impl SystemCard {
    /// Expanded island height that fits the card's content.
    pub fn expanded_height(&self) -> f32 {
        match self {
            Self::Wireless { devices, .. } => 104.0 + 30.0 * devices.len().clamp(1, 4) as f32,
            Self::Storage { drives, .. } => 104.0 + 40.0 * drives.len().clamp(1, 4) as f32,
            Self::Stats(_) => 339.0,
            Self::Net(_) => 200.0,
            Self::Audio(audio) => {
                176.0
                    + if audio.microphone.is_some() {
                        40.0
                    } else {
                        0.0
                    }
                    + if audio.applications.is_empty() {
                        0.0
                    } else {
                        18.0 + 22.0 * audio.applications.len().min(3) as f32
                    }
            }
            Self::Quick(quick) => match quick.view {
                QuickSettingsView::Home => 320.0,
                QuickSettingsView::Wifi => {
                    let rows = quick.wifi_panel.networks.len().min(6) as f32;
                    let connected = quick
                        .wifi_panel
                        .networks
                        .iter()
                        .take(6)
                        .any(|row| row.connected);
                    let available_rows = quick
                        .wifi_panel
                        .networks
                        .iter()
                        .take(6)
                        .filter(|row| !row.connected)
                        .count();
                    let sections = if quick.wifi.on {
                        1.0 + if connected { 1.0 } else { 0.0 }
                    } else {
                        0.0
                    };
                    let status = if !quick.wifi.on
                        || matches!(
                            quick.wifi_panel.status,
                            QuickNetworkStatus::Loading | QuickNetworkStatus::AccessDenied
                        )
                        || available_rows == 0
                    {
                        40.0
                    } else {
                        0.0
                    };
                    let message = if quick.wifi_panel.message.is_some() {
                        24.0
                    } else {
                        0.0
                    };
                    let disconnect = if connected { 40.0 } else { 0.0 };
                    let location = if quick.wifi_panel.status == QuickNetworkStatus::AccessDenied {
                        40.0
                    } else {
                        0.0
                    };
                    let footer = if quick.wifi_panel.refresh_available
                        || quick.wifi_panel.settings_available
                    {
                        40.0
                    } else {
                        0.0
                    };
                    90.0 + 46.0 * rows
                        + 22.0 * sections
                        + status
                        + message
                        + disconnect
                        + location
                        + footer
                }
                QuickSettingsView::Bluetooth => {
                    let rows = quick.bluetooth_panel.devices.len().min(6) as f32;
                    let connected_rows = quick
                        .bluetooth_panel
                        .devices
                        .iter()
                        .take(6)
                        .filter(|device| device.connected)
                        .count();
                    let paired_rows = quick
                        .bluetooth_panel
                        .devices
                        .iter()
                        .take(6)
                        .filter(|device| !device.connected)
                        .count();
                    let sections = (if connected_rows > 0 { 1.0 } else { 0.0 })
                        + if paired_rows > 0 { 1.0 } else { 0.0 };
                    let status = if !quick.bluetooth.on
                        || matches!(
                            quick.bluetooth_panel.status,
                            QuickNetworkStatus::Loading | QuickNetworkStatus::Unavailable
                        )
                        || rows == 0.0
                        || (paired_rows == 0 && connected_rows == 0)
                    {
                        40.0
                    } else {
                        0.0
                    };
                    let footer = if quick.bluetooth_panel.manage_available && quick.bluetooth.on {
                        40.0
                    } else {
                        0.0
                    };
                    92.0 + 46.0 * rows + 22.0 * sections + status + footer
                }
            },
            Self::Timer { .. } => 192.0,
            Self::Day { .. } => 196.0,
        }
    }
}

/// Compact capsule content of the System & Controls widgets.
#[derive(Clone, Debug, PartialEq)]
pub enum SystemPill {
    Wireless(Option<WirelessRow>),
    Storage {
        label: String,
        capacity: String,
        used_ratio: f32,
    },
    Stats {
        cpu_label: String,
        cpu: String,
        history: Vec<f32>,
        memory: Option<(String, String)>,
        gpu: Option<(String, String)>,
        temperature: Option<String>,
    },
    Net {
        down: String,
        up: String,
        unit: String,
        history: Vec<f32>,
    },
    Audio {
        volume: u32,
        muted: bool,
    },
    Quick {
        wifi: bool,
        bluetooth: bool,
        night_light: bool,
        opacity: u8,
    },
    Timer {
        glyph: &'static str,
        text: String,
        focus: bool,
    },
    Day {
        label: String,
        percent: String,
        ratio: f32,
        mode: PeriodProgressChipMode,
    },
}

/// Canonical widget ids with a System & Controls island card.
pub fn is_system_widget(canonical_id: &str) -> bool {
    matches!(
        canonical_id,
        "bluetoothbattery"
            | "storage"
            | "stats"
            | "netspeed"
            | "audio"
            | "quicksettings"
            | "focus"
            | "stopwatch"
            | "countdown"
            | "dayprogress"
            | "weekprogress"
            | "monthprogress"
            | "yearprogress"
    )
}

/// Speaker glyph for a volume level.
pub fn speaker_glyph(volume: u32, muted: bool) -> &'static str {
    if muted || volume == 0 {
        glyph::SPEAKER_MUTED
    } else if volume < 50 {
        glyph::SPEAKER_LOW
    } else {
        glyph::SPEAKER
    }
}

/// Formats two rates sharing one unit label: `(down, up, unit)`. The island
/// shows a single unit next to both readings, so both are scaled by the larger
/// one. `unit` and `decimals` come from the user's net-speed settings and mirror
/// the dock chip's tiers in `telemetry::format_speed_with`, so the island card
/// and pill no longer disagree with the chip about bytes vs bits or decimals.
pub fn speed_pair(
    down_bps: u64,
    up_bps: u64,
    unit: opentaskbar_core::settings::NetSpeedUnit,
    decimals: bool,
) -> (String, String, &'static str) {
    let bits = unit.resolved() == opentaskbar_core::settings::NetSpeedUnit::Bits;
    let scaled = |bps: u64| if bits { bps.saturating_mul(8) } else { bps };
    let peak = scaled(down_bps).max(scaled(up_bps));
    // Pick the shared unit from the larger reading, matching the dock tiers.
    let (divisor, unit_label, top) = if bits {
        if peak >= 1_000_000 {
            (1_000_000.0, "Mbps", true)
        } else if peak >= 1_000 {
            (1_000.0, "Kbps", false)
        } else {
            (1.0, "bps", false)
        }
    } else if peak >= 1_048_576 {
        (1_048_576.0, "MB/s", true)
    } else if peak >= 1024 {
        (1024.0, "KB/s", false)
    } else {
        (1.0, "B/s", false)
    };
    let text = |bps: u64| {
        let value = scaled(bps) as f64 / divisor;
        if top {
            if decimals {
                format!("{value:.1}")
            } else {
                format!("{}", value.round() as u64)
            }
        } else {
            format!("{}", value as u64)
        }
    };
    (text(down_bps), text(up_bps), unit_label)
}

/// Maps a percentage onto the island opacity range and back.
pub fn opacity_from_percent(percent: u8) -> f64 {
    (f64::from(percent.min(100)) / 100.0).clamp(MIN_ISLAND_OPACITY, 1.0)
}

pub fn opacity_percent(opacity: f64) -> u8 {
    if opacity.is_finite() {
        (opacity.clamp(MIN_ISLAND_OPACITY, 1.0) * 100.0).round() as u8
    } else {
        100
    }
}

/// Elapsed hours of the local day (`0..24`) for the day progress timeline.
fn day_hours(ratio: f32) -> f32 {
    (ratio.clamp(0.0, 1.0) * 24.0).clamp(0.0, 24.0)
}

fn history(values: &[f32]) -> Vec<f32> {
    values
        .iter()
        .map(|value| {
            if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                0.0
            }
        })
        .collect()
}

fn net_histories(down: &VecDeque<u64>, up: &VecDeque<u64>) -> (Vec<f32>, Vec<f32>) {
    let peak = down
        .iter()
        .chain(up)
        .copied()
        .max()
        .unwrap_or(0)
        .max(64 * 1024) as f32;
    let scale = |values: &VecDeque<u64>| {
        values
            .iter()
            .map(|&v| (v as f32 / peak).clamp(0.0, 1.0))
            .collect()
    };
    (scale(down), scale(up))
}

impl WidgetRuntime {
    fn wireless_rows(&self, settings: &DockSettings) -> Vec<WirelessRow> {
        let appearance = settings.wireless_battery_appearance.resolved();
        self.bluetooth_chip_devices(settings)
            .into_iter()
            .take(4)
            .map(|d| WirelessRow {
                glyph: d.kind.fluent_glyph(),
                name: d.name,
                percent: d.percent.min(100),
                charging: d.state == opentaskbar_ui::chip_spec::WirelessChipState::Charging,
                state: d.state,
                appearance,
            })
            .collect()
    }

    fn stats_metrics(&self, settings: &DockSettings) -> Vec<StatsMetric> {
        // Mirror the dock chip: a meter appears only when its bit in
        // `stats_meters` is set, so a disabled CPU meter no longer forces a
        // CPU tile into the island card and pill.
        let mut metrics = Vec::new();
        if settings.stats_meters & 1 != 0 {
            metrics.push(StatsMetric {
                kind: IslandStatsMetricKind::Cpu,
                label: loc::t(loc::Key::StatsCpuShort).to_owned(),
                value: format_percent(self.cpu_pct),
                temperature: None,
                history: self.stats.cpu_history.with_samples(history),
            });
        }
        if settings.stats_meters & 2 != 0 {
            let (label, value) = self
                .ram_capacity_gib
                .filter(|(used, total)| {
                    used.is_finite() && *used >= 0.0 && total.is_finite() && *total > 0.0
                })
                .map(|(used, total)| {
                    (
                        format!(
                            "{} · {}",
                            loc::t(loc::Key::StatsRamShort),
                            format_percent(self.ram_pct)
                        ),
                        format!(
                            "{} / {} GB",
                            telemetry::culture_number(f64::from(used.min(total)), 0),
                            telemetry::culture_number(f64::from(total), 0)
                        ),
                    )
                })
                .unwrap_or_else(|| {
                    (
                        loc::t(loc::Key::StatsRamShort).to_owned(),
                        format_percent(self.ram_pct),
                    )
                });
            metrics.push(StatsMetric {
                kind: IslandStatsMetricKind::Memory,
                label,
                value,
                temperature: None,
                history: self.stats.ram_history.with_samples(history),
            });
        }
        if settings.stats_meters & (16 | 32) != 0
            && gpu_metrics_visible(self.gpu_samples, self.gpu_misses)
        {
            metrics.push(StatsMetric {
                kind: IslandStatsMetricKind::Gpu,
                label: loc::t(loc::Key::StatsGpuShort).to_owned(),
                value: format_percent(self.gpu_pct),
                temperature: self
                    .gpu_temp_c
                    .filter(|_| settings.stats_meters & 32 != 0)
                    .map(|c| {
                        telemetry::format_temperature(
                            f64::from(c),
                            settings.effective_stats_temperature_unit(),
                        )
                    }),
                history: self.stats.gpu_history.with_samples(history),
            });
        }
        metrics
    }

    fn stats_processes(&self, sort: StatsProcessSort, descending: bool) -> ProcessList {
        let rows = self.stats_top.lock().map(|rows| {
            let mut sorted: Vec<_> = rows.iter().collect();
            sorted.sort_by(|a, b| {
                use std::cmp::Ordering;

                fn compare_optional_f32(
                    a: Option<f32>,
                    b: Option<f32>,
                    descending: bool,
                ) -> Ordering {
                    match (a.filter(|v| v.is_finite()), b.filter(|v| v.is_finite())) {
                        (Some(a), Some(b)) => {
                            if descending {
                                b.total_cmp(&a)
                            } else {
                                a.total_cmp(&b)
                            }
                        }
                        (Some(_), None) => Ordering::Less,
                        (None, Some(_)) => Ordering::Greater,
                        (None, None) => Ordering::Equal,
                    }
                }

                let order = match sort {
                    StatsProcessSort::Name => {
                        let order = a.name.cmp(&b.name);
                        if descending { order.reverse() } else { order }
                    }
                    StatsProcessSort::Cpu => {
                        compare_optional_f32(a.cpu_percent, b.cpu_percent, descending)
                    }
                    StatsProcessSort::Gpu => {
                        compare_optional_f32(a.gpu_percent, b.gpu_percent, descending)
                    }
                    StatsProcessSort::Memory => {
                        let order = a.bytes.cmp(&b.bytes);
                        if descending { order.reverse() } else { order }
                    }
                };
                order.then_with(|| a.name.cmp(&b.name))
            });
            sorted
                .into_iter()
                .map(|process| {
                    let percent = |value: Option<f32>| {
                        value.filter(|value| value.is_finite()).map_or_else(
                            || loc::t(loc::Key::SystemDataUnavailable).to_owned(),
                            |value| {
                                let number = telemetry::culture_number(
                                    f64::from(value.clamp(0.0, 100.0)),
                                    1,
                                );
                                loc::t(loc::Key::Percent.arg(&number))
                            },
                        )
                    };
                    let memory_mb =
                        telemetry::culture_number(process.bytes as f64 / (1024.0 * 1024.0), 0);
                    ProcessRow {
                        name: process.name.clone(),
                        icon: process.icon.clone(),
                        cpu_percent: process.cpu_percent,
                        memory_bytes: process.bytes,
                        gpu_percent: process.gpu_percent,
                        cpu_text: percent(process.cpu_percent),
                        memory_text: format!("{memory_mb} MB"),
                        gpu_text: percent(process.gpu_percent),
                    }
                })
                .collect::<Vec<_>>()
        });
        match rows {
            Ok(rows) if !rows.is_empty() => ProcessList::Ready(rows),
            Ok(_) => ProcessList::Status(loc::t(loc::Key::StatsSamplingProcesses).to_owned()),
            Err(_) => ProcessList::Status(loc::t(loc::Key::SystemDataUnavailable).to_owned()),
        }
    }

    fn quick_card(
        &mut self,
        settings: &DockSettings,
        page: QuickSettingsPage,
        view: QuickSettingsView,
    ) -> QuickCard {
        let [
            wifi_label,
            bt_label,
            night_label,
            dnd_label,
            mute_label,
            awake_label,
            battery_label,
            focus_label,
            airplane_label,
            brightness_label,
            opacity_label,
        ] = loc::t([
            loc::Key::WiFi,
            loc::Key::Bluetooth,
            loc::Key::NightLight,
            loc::Key::IslandDoNotDisturb,
            loc::Key::AudioMute,
            loc::Key::WidgetAwake,
            loc::Key::BatterySaver,
            loc::Key::FocusMode,
            loc::Key::QuickAirplaneMode,
            loc::Key::QuickBrightness,
            loc::Key::SurfaceOpacityLabel,
        ]);
        let snap = self.brightness.snapshot();
        let microphone = if self.is_preview() {
            Some((48, false))
        } else {
            self.cached_audio_detail().1
        };
        let (power_mode, power_mode_supported) = if self.is_preview() {
            (
                self.quick_settings_preview_power_mode
                    .unwrap_or(opentaskbar_platform::power_mode::PowerMode::Balanced),
                self.quick_settings_preview_power_mode.is_some(),
            )
        } else {
            self.power_mode.lock().map_or(
                (opentaskbar_platform::power_mode::PowerMode::Balanced, false),
                |mut controller| {
                    let snapshot = controller.ensure_snapshot();
                    (snapshot.active_mode(), snapshot.overlay_supported)
                },
            )
        };
        let battery_saver_on = if self.is_preview() {
            self.quick_settings_preview_battery_saver.unwrap_or(false)
        } else {
            self.battery_info().saver_enabled.unwrap_or(false)
        };
        let network = if view == QuickSettingsView::Home {
            QuickNetworkPanelData::default()
        } else {
            self.quick_network_panel_data()
        };
        QuickCard {
            page,
            view,
            wifi: QuickTile {
                glyph: glyph::WIFI,
                label: wifi_label,
                on: self.wifi_on && !self.radio_loading,
            },
            bluetooth: QuickTile {
                glyph: glyph::BLUETOOTH,
                label: bt_label,
                on: self.bluetooth_on && !self.radio_loading,
            },
            night_light: QuickTile {
                glyph: glyph::NIGHT_LIGHT,
                label: night_label,
                on: self.night_light_on,
            },
            do_not_disturb: QuickTile {
                glyph: glyph::DO_NOT_DISTURB,
                label: dnd_label,
                on: false,
            },
            mute: QuickTile {
                glyph: glyph::SPEAKER,
                label: mute_label,
                on: self.audio_muted,
            },
            keep_awake: QuickTile {
                glyph: glyph::FOCUS,
                label: awake_label,
                on: self.awake.snapshot(settings, self.now_instant()).mood != CaffeineMood::Off,
            },
            battery_saver: QuickTile {
                glyph: "\u{E83F}",
                label: battery_label,
                on: battery_saver_on,
            },
            focus: QuickTile {
                glyph: glyph::FOCUS,
                label: focus_label,
                on: self.quick_settings_preview_focus.unwrap_or(false),
            },
            airplane: QuickTile {
                glyph: "\u{E709}",
                label: airplane_label,
                on: self.quick_settings_preview_airplane.unwrap_or(false),
            },
            volume: self.audio_vol.min(100),
            muted: self.audio_muted,
            microphone,
            power_mode,
            power_mode_supported,
            wifi_panel: QuickWifiPanel {
                status: if !self.wifi_on {
                    QuickNetworkStatus::Disabled
                } else {
                    network.wifi_status
                },
                radio_loading: self.radio_loading,
                refresh_available: !self.is_preview()
                    && self.wifi_on
                    && network.wifi_status == QuickNetworkStatus::Ready,
                settings_available: !self.is_preview() && self.wifi_on,
                networks: if self.wifi_on && network.wifi_status != QuickNetworkStatus::AccessDenied
                {
                    network.wifi_networks
                } else {
                    Vec::new()
                },
                message: network.wifi_message,
            },
            bluetooth_panel: QuickBluetoothPanel {
                status: if !self.bluetooth_on {
                    QuickNetworkStatus::Disabled
                } else {
                    network.bluetooth_status
                },
                radio_loading: self.radio_loading,
                manage_available: !self.is_preview() && self.bluetooth_on,
                devices: if self.bluetooth_on {
                    network.bluetooth_devices
                } else {
                    Vec::new()
                },
            },
            brightness_label,
            brightness: Self::brightness_primary_percent(&snap),
            opacity_label,
            opacity: opacity_percent(settings.dynamic_island_opacity),
        }
    }

    fn audio_app_rows(&mut self) -> Vec<AudioAppRow> {
        if self.is_preview() {
            return [
                ("preview:firefox", "Firefox", 78, 0xE774),
                ("preview:spotify", "Spotify", 46, 0xE767),
                ("preview:terminal", "Windows Terminal", 92, 0xE756),
            ]
            .into_iter()
            .map(|(session_id, name, volume, glyph)| AudioAppRow {
                session_id: session_id.to_owned(),
                name: name.to_owned(),
                volume: self
                    .audio_app_volume_overrides
                    .get(session_id)
                    .copied()
                    .unwrap_or(volume),
                muted: false,
                glyph: char::from_u32(glyph).unwrap_or('\u{E8D4}'),
                icon: None,
            })
            .collect();
        }
        let notify_callback = self.notify_data_ready_cb.clone();
        let notify = notify_callback
            .clone()
            .map(|callback| Arc::new(move || callback()) as telemetry::AudioNotify);
        let snapshot = telemetry::audio_snapshot(telemetry::AudioFetch::Full, notify);
        crate::flyout_detail::request_audio_app_icons(
            snapshot
                .sessions
                .iter()
                .take(3)
                .filter_map(|session| session.exe_path.clone())
                .collect(),
            notify_callback,
        );
        snapshot
            .sessions
            .iter()
            .take(3)
            .map(|session| {
                let icon = session.exe_path.as_deref().and_then(|exe| {
                    opentaskbar_platform::icon_cache::cached_process_icon(exe).map(|raw| {
                        opentaskbar_ui::flyout::FlyoutIcon {
                            width: raw.width,
                            height: raw.height,
                            bgra: raw.pixels.clone(),
                        }
                    })
                });
                AudioAppRow {
                    session_id: session.session_id.clone(),
                    name: session.app_name.clone(),
                    volume: self
                        .audio_app_volume_overrides
                        .get(&session.session_id)
                        .copied()
                        .unwrap_or(session.volume.min(100)),
                    muted: session.muted,
                    glyph: char::from_u32(u32::from(session.icon_glyph)).unwrap_or('\u{E8D4}'),
                    icon,
                }
            })
            .collect()
    }

    fn timer_actions(&self, id: &str) -> Vec<IslandDetailAction> {
        let act = Self::island_detail_action;
        let (running, start_key, pause_key, reset_key) = match id {
            "focus" => (
                self.focus.snapshot().running,
                "FocusStart",
                "FocusPause",
                "FocusReset",
            ),
            "stopwatch" => (
                self.stopwatch_running,
                "TimedWidgetStart",
                "TimedWidgetPause",
                "Reset",
            ),
            _ => (
                self.countdown_running,
                "TimedWidgetStart",
                "TimedWidgetPause",
                "Reset",
            ),
        };
        vec![
            act(
                "toggle",
                loc::t(if running { pause_key } else { start_key }),
                true,
            ),
            act("reset", loc::t(reset_key), false),
        ]
    }

    fn countdown_card(&self) -> CountdownCard {
        let total = self.countdown_total_secs;
        let running = self.countdown_running;
        CountdownCard {
            running,
            status: loc::t(if running {
                "WidgetDetailRunning"
            } else {
                "WidgetDetailPaused"
            })
            .to_owned(),
            total: format_mm_secs(total),
            ratio: (self.countdown_remaining_secs as f32 / total.max(1) as f32).clamp(0.0, 1.0),
            selected: COUNTDOWN_PRESETS
                .iter()
                .position(|&minutes| u64::from(minutes) * 60 == total),
        }
    }

    /// Expanded island card and its actions (in button order) for a System &
    /// Controls widget, or `None` for every other widget.
    pub fn island_system_detail(
        &mut self,
        widget_id: &str,
        settings: &DockSettings,
    ) -> Option<(IslandDetailSpec, SystemCard)> {
        self.island_system_detail_page(widget_id, settings, QuickSettingsPage::Connectivity)
    }

    /// Expanded system card using the selected Quick Settings page.
    pub fn island_system_detail_page(
        &mut self,
        widget_id: &str,
        settings: &DockSettings,
        quick_page: QuickSettingsPage,
    ) -> Option<(IslandDetailSpec, SystemCard)> {
        self.island_system_detail_view(widget_id, settings, quick_page, QuickSettingsView::Home)
    }

    /// Expanded system card using the selected Quick Settings page or radio detail view.
    pub fn island_system_detail_view(
        &mut self,
        widget_id: &str,
        settings: &DockSettings,
        quick_page: QuickSettingsPage,
        quick_view: QuickSettingsView,
    ) -> Option<(IslandDetailSpec, SystemCard)> {
        let id = canonical_widget_id(widget_id);
        if !is_system_widget(id) {
            return None;
        }
        fn act(
            id: impl Into<String>,
            label: impl Into<std::borrow::Cow<'static, str>>,
            primary: bool,
        ) -> IslandDetailAction {
            WidgetRuntime::island_detail_action(id, label, primary)
        }
        let (card, actions) = match id {
            "bluetoothbattery" => (
                SystemCard::Wireless {
                    devices: self.wireless_rows(settings),
                    empty: loc::t(loc::Key::WirelessBatteryNoDevices).to_owned(),
                },
                Vec::new(),
            ),
            "storage" => (
                SystemCard::Storage {
                    drives: self
                        .poll_snapshot()
                        .fixed_drives()
                        .iter()
                        .take(4)
                        .map(|d| DriveRow {
                            label: format!("{}:", d.letter),
                            capacity: d.format_capacity_pair(),
                            used_ratio: ((d.total_gb - d.free_gb).max(0.0) / d.total_gb.max(1.0))
                                .clamp(0.0, 1.0) as f32,
                        })
                        .collect(),
                    empty: loc::t(loc::Key::StorageNoFixedDrives).to_owned(),
                },
                Vec::new(),
            ),
            "stats" => {
                self.stats_island_seen = Some(Instant::now());
                let process_sort = self.stats_island_process_sort;
                let process_sort_descending = self.stats_island_process_sort_descending;
                (
                    SystemCard::Stats(StatsCard {
                        metrics: self.stats_metrics(settings),
                        process_label: loc::t(loc::Key::StatsProcessColumn).to_owned(),
                        name_label: loc::t(loc::Key::Application).to_owned(),
                        cpu_label: loc::t(loc::Key::StatsCpuShort).to_owned(),
                        memory_label: loc::t(loc::Key::StatsRamShort).to_owned(),
                        gpu_label: loc::t(loc::Key::StatsGpuShort).to_owned(),
                        process_sort,
                        process_sort_descending,
                        processes: self.stats_processes(process_sort, process_sort_descending),
                    }),
                    vec![
                        act(
                            "stats_sort:name",
                            loc::t(loc::Key::StatsProcessColumn),
                            process_sort == StatsProcessSort::Name,
                        ),
                        act(
                            "stats_sort:cpu",
                            loc::t(loc::Key::StatsCpuShort),
                            process_sort == StatsProcessSort::Cpu,
                        ),
                        act(
                            "stats_sort:memory",
                            loc::t(loc::Key::StatsRamShort),
                            process_sort == StatsProcessSort::Memory,
                        ),
                        act(
                            "stats_sort:gpu",
                            loc::t(loc::Key::StatsGpuShort),
                            process_sort == StatsProcessSort::Gpu,
                        ),
                    ],
                )
            }
            "netspeed" => {
                let (down, up, unit) = match (self.net.rx_bps, self.net.tx_bps) {
                    (Some(rx), Some(tx)) => {
                        let (down, up, unit) = speed_pair(
                            rx,
                            tx,
                            settings.net_speed_unit,
                            settings.net_speed_show_decimals,
                        );
                        (down, up, unit.to_owned())
                    }
                    _ => ("–".to_owned(), "–".to_owned(), String::new()),
                };
                let (down_history, up_history) =
                    net_histories(&self.net_down_history, &self.net_up_history);
                (
                    SystemCard::Net(NetCard {
                        down_label: loc::t(loc::Key::NetworkDownload).to_owned(),
                        up_label: loc::t(loc::Key::NetworkUpload).to_owned(),
                        down,
                        up,
                        unit,
                        down_history,
                        up_history,
                    }),
                    Vec::new(),
                )
            }
            "audio" => {
                let (out_name, microphone) = self.cached_audio_detail();
                let input_device = self
                    .cached_audio_input_name()
                    .unwrap_or_else(|| loc::t(loc::Key::AudioInput).to_owned());
                (
                    SystemCard::Audio(AudioCard {
                        device_label: loc::t(loc::Key::AudioOutputDevices).to_owned(),
                        device: out_name.unwrap_or_else(|| loc::t(loc::Key::Speakers).to_owned()),
                        input_device_label: loc::t(loc::Key::AudioInput).to_owned(),
                        input_device,
                        volume_label: loc::t(loc::Key::Volume).to_owned(),
                        volume: self.audio_vol.min(100),
                        muted: self.audio_muted,
                        microphone,
                        applications: self.audio_app_rows(),
                    }),
                    vec![
                        act("mute", loc::t(loc::Key::AudioMute), self.audio_muted),
                        act("output_device", loc::t(loc::Key::AudioOutputDevices), false),
                        act("input_device", loc::t(loc::Key::AudioInput), false),
                        act(
                            "input_mute",
                            loc::t(loc::Key::AudioMute),
                            microphone.is_some_and(|(_, muted)| muted),
                        ),
                    ],
                )
            }
            "quicksettings" => {
                let card = self.quick_card(settings, quick_page, quick_view);
                let mut actions = match quick_view {
                    QuickSettingsView::Wifi => {
                        let mut actions = vec![
                            act("quick_network_back", loc::t(loc::Key::MediaPrevious), false),
                            act("quick_wifi_toggle", card.wifi.label, card.wifi.on),
                        ];
                        if card.wifi.on {
                            let connected = card
                                .wifi_panel
                                .networks
                                .iter()
                                .take(6)
                                .enumerate()
                                .find(|(_, network)| network.connected)
                                .map(|(index, network)| (index, network.name.clone()));
                            if let Some((index, name)) = connected {
                                actions.push(act(
                                    format!("quick_wifi_network:{index}"),
                                    name,
                                    true,
                                ));
                                actions.push(act(
                                    "quick_wifi_disconnect",
                                    loc::t(loc::Key::QuickDisconnect),
                                    false,
                                ));
                            }
                            if card.wifi_panel.status == QuickNetworkStatus::AccessDenied {
                                actions.push(act(
                                    "quick_wifi_location",
                                    loc::t(loc::Key::QuickOpenLocationSettings),
                                    false,
                                ));
                            }
                            actions.extend(
                                card.wifi_panel
                                    .networks
                                    .iter()
                                    .take(6)
                                    .enumerate()
                                    .filter(|(_, network)| !network.connected)
                                    .map(|(index, row)| {
                                        let label = if row.can_connect_without_password {
                                            format!(
                                                "{}: {}",
                                                loc::t(loc::Key::QuickWiFiConnect),
                                                row.name
                                            )
                                        } else {
                                            format!(
                                                "{}: {}",
                                                row.name,
                                                loc::t(loc::Key::QuickWiFiSignInUnsupported)
                                            )
                                        };
                                        act(format!("quick_wifi_network:{index}"), label, false)
                                    }),
                            );
                            if card.wifi_panel.refresh_available {
                                actions.push(act(
                                    "quick_wifi_refresh",
                                    loc::t(loc::Key::AiUsageRefresh),
                                    false,
                                ));
                            }
                            if card.wifi_panel.settings_available {
                                actions.push(act(
                                    "quick_wifi_settings",
                                    loc::t(loc::Key::NetworkSettings),
                                    false,
                                ));
                            }
                        }
                        actions
                    }
                    QuickSettingsView::Bluetooth => {
                        let mut actions = vec![
                            act("quick_network_back", loc::t(loc::Key::MediaPrevious), false),
                            act(
                                "quick_bluetooth_toggle",
                                card.bluetooth.label,
                                card.bluetooth.on,
                            ),
                        ];
                        actions.extend(card.bluetooth_panel.devices.iter().enumerate().map(
                            |(index, device)| {
                                act(
                                    format!("quick_bluetooth_device:{index}"),
                                    format!(
                                        "{}: {}: {}",
                                        device.name,
                                        device.detail,
                                        loc::t(loc::Key::QuickBluetoothSettings)
                                    ),
                                    device.connected,
                                )
                            },
                        ));
                        if card.bluetooth_panel.manage_available && card.bluetooth.on {
                            actions.extend([
                                act(
                                    "quick_bluetooth_add",
                                    loc::t(loc::Key::QuickBluetoothAddDevice),
                                    false,
                                ),
                                act(
                                    "quick_bluetooth_manage",
                                    loc::t(loc::Key::QuickBluetoothSettings),
                                    false,
                                ),
                            ]);
                        }
                        actions
                    }
                    QuickSettingsView::Home => match quick_page {
                        QuickSettingsPage::Connectivity => vec![
                            act("wifi", card.wifi.label, card.wifi.on),
                            act("wifi_more", loc::t(loc::Key::WiFi), false),
                            act("bluetooth", card.bluetooth.label, card.bluetooth.on),
                            act("bluetooth_more", loc::t(loc::Key::Bluetooth), false),
                            act("nightlight", card.night_light.label, card.night_light.on),
                        ],
                        QuickSettingsPage::DisplaySound => vec![
                            act("quick_mute", loc::t(loc::Key::AudioMute), card.muted),
                            act("nightlight", card.night_light.label, card.night_light.on),
                            act(
                                "quick_keep_awake",
                                card.keep_awake.label,
                                card.keep_awake.on,
                            ),
                        ],
                        QuickSettingsPage::System => {
                            let mut actions = vec![
                                act(
                                    "quick_battery_saver",
                                    card.battery_saver.label,
                                    card.battery_saver.on,
                                ),
                                act("quick_focus", card.focus.label, card.focus.on),
                                act("quick_airplane", card.airplane.label, card.airplane.on),
                            ];
                            if card.power_mode_supported {
                                actions.extend([
                                act(
                                    "quick_power_efficiency",
                                    loc::t(loc::Key::PowerModeShortEfficiency),
                                    card.power_mode
                                        == opentaskbar_platform::power_mode::PowerMode::BestEfficiency,
                                ),
                                act(
                                    "quick_power_balanced",
                                    loc::t(loc::Key::PowerModeShortBalanced),
                                    card.power_mode
                                        == opentaskbar_platform::power_mode::PowerMode::Balanced,
                                ),
                                act(
                                    "quick_power_performance",
                                    loc::t(loc::Key::PowerModeShortPerformance),
                                    card.power_mode
                                        == opentaskbar_platform::power_mode::PowerMode::BestPerformance,
                                ),
                                ]);
                            }
                            actions.push(act(
                                "quick_system_settings",
                                loc::t(loc::Key::QuickSettingsSystemSettings),
                                false,
                            ));
                            actions
                        }
                    },
                };
                if quick_view == QuickSettingsView::Home {
                    for page in QuickSettingsPage::ALL {
                        let label = match page {
                            QuickSettingsPage::Connectivity => loc::t(loc::Key::WiFi),
                            QuickSettingsPage::DisplaySound => loc::t(loc::Key::AudioOutput),
                            QuickSettingsPage::System => loc::t(loc::Key::BatterySaver),
                        };
                        actions.push(WidgetRuntime::island_detail_action(
                            format!("quick_page:{}", page.index()),
                            format!("{}: {}", loc::t(loc::Key::WidgetQuickSettings), label),
                            page == quick_page,
                        ));
                    }
                }
                (SystemCard::Quick(Box::new(card)), actions)
            }
            "focus" => {
                self.focus.with_mut(|s| s.sync_from_settings(settings));
                self.sync_focus_mirrors();
                (
                    SystemCard::Timer {
                        clock: format_mm_secs(self.focus.snapshot().remaining_secs),
                        countdown: None,
                    },
                    self.timer_actions(id),
                )
            }
            "stopwatch" => (
                SystemCard::Timer {
                    clock: format_mm_ss_cs(self.stopwatch_secs, self.stopwatch_cs),
                    countdown: None,
                },
                self.timer_actions(id),
            ),
            "countdown" => {
                let card = self.countdown_card();
                let mut actions = self.timer_actions(id);
                actions.extend(COUNTDOWN_PRESETS.iter().enumerate().map(|(i, minutes)| {
                    Self::island_detail_action(
                        format!("preset:{minutes}"),
                        loc::t(loc::Key::CountdownMinutesShort.arg(&minutes.to_string())),
                        card.selected == Some(i),
                    )
                }));
                (
                    SystemCard::Timer {
                        clock: format_mm_secs(self.countdown_remaining_secs),
                        countdown: Some(card),
                    },
                    actions,
                )
            }
            _ => {
                let detail = self.day_progress_detail();
                let metric = |ratio: f32, key: &str| {
                    (day_progress_percent_text(ratio), loc::t(key).to_owned())
                };
                let card = match id {
                    "weekprogress" => SystemCard::Day {
                        percent: day_progress_percent_text(detail.week_ratio),
                        hours: detail.week_ratio.clamp(0.0, 1.0) * 7.0,
                        segments: 7,
                        start_label: "1/7".to_owned(),
                        end_label: "7/7".to_owned(),
                        remaining: loc::t(
                            loc::Key::PeriodProgressRemainingDays
                                .arg(&detail.week_remaining_days().to_string()),
                        ),
                        metrics: [
                            metric(detail.day_ratio, "DayProgressDay"),
                            metric(detail.month_ratio, "DayProgressMonth"),
                        ],
                    },
                    "monthprogress" => SystemCard::Day {
                        percent: day_progress_percent_text(detail.month_ratio),
                        hours: detail.month_ratio.clamp(0.0, 1.0) * detail.days_in_month as f32,
                        segments: detail.days_in_month,
                        start_label: "1".to_owned(),
                        end_label: detail.days_in_month.to_string(),
                        remaining: loc::t(
                            loc::Key::PeriodProgressRemainingDays
                                .arg(&detail.month_remaining_days().to_string()),
                        ),
                        metrics: [
                            metric(detail.week_ratio, "DayProgressWeek"),
                            metric(detail.year_ratio, "DayProgressYear"),
                        ],
                    },
                    "yearprogress" => SystemCard::Day {
                        percent: day_progress_percent_text(detail.year_ratio),
                        hours: detail.year_ratio.clamp(0.0, 1.0) * 12.0,
                        segments: 12,
                        start_label: telemetry::month_name(1),
                        end_label: telemetry::month_name(12),
                        remaining: loc::t(
                            loc::Key::PeriodProgressRemainingDays
                                .arg(&detail.year_remaining_days().to_string()),
                        ),
                        metrics: [
                            metric(detail.day_ratio, "DayProgressDay"),
                            metric(detail.month_ratio, "DayProgressMonth"),
                        ],
                    },
                    _ => SystemCard::Day {
                        percent: day_progress_percent_text(detail.day_ratio),
                        hours: day_hours(detail.day_ratio),
                        segments: 24,
                        start_label: "00:00".to_owned(),
                        end_label: "24:00".to_owned(),
                        remaining: loc::t(
                            loc::Key::DayProgressRemaining.arg(&detail.remaining_hours.to_string()),
                        ),
                        metrics: [
                            metric(detail.week_ratio, "DayProgressWeek"),
                            metric(detail.year_ratio, "DayProgressYear"),
                        ],
                    },
                };
                (card, Vec::new())
            }
        };
        let title = if id == "quicksettings" {
            match quick_view {
                QuickSettingsView::Home => loc::t(loc::Key::WidgetQuickSettings).to_owned(),
                QuickSettingsView::Wifi => loc::t(loc::Key::WiFi).to_owned(),
                QuickSettingsView::Bluetooth => loc::t(loc::Key::Bluetooth).to_owned(),
            }
        } else {
            widget_name(id)
        };
        let spec = IslandDetailSpec {
            widget_id: id.to_owned(),
            title,
            headline: String::new(),
            subtitle: String::new(),
            rows: Vec::new(),
            ai_quota: None,
            actions,
            has_full_flyout: false,
            stats: None,
            live: None,
            productivity: None,
            dev: None,
            empty: None,
        };
        Some((spec, card))
    }

    /// Compact island capsule content for a System & Controls widget.
    pub fn island_system_pill(
        &self,
        widget_id: &str,
        settings: &DockSettings,
    ) -> Option<SystemPill> {
        let id = canonical_widget_id(widget_id);
        Some(match id {
            "bluetoothbattery" => {
                SystemPill::Wireless(self.wireless_rows(settings).into_iter().next())
            }
            "storage" => {
                let drive = self.poll_snapshot().fixed_drives().first().cloned()?;
                SystemPill::Storage {
                    label: format!("{}:", drive.letter),
                    capacity: drive.format_capacity_pair(),
                    used_ratio: ((drive.total_gb - drive.free_gb).max(0.0)
                        / drive.total_gb.max(1.0))
                    .clamp(0.0, 1.0) as f32,
                }
            }
            "stats" => {
                // Respect the dock chip's meter flags. The first enabled
                // metric leads with the sparkline; any further enabled
                // metrics follow as label/value pairs. Only the GPU metric
                // carries a temperature.
                let metrics = self.stats_metrics(settings);
                let primary = metrics.first()?;
                SystemPill::Stats {
                    cpu_label: primary.label.clone(),
                    cpu: primary.value.clone(),
                    history: primary.history.clone(),
                    memory: metrics.get(1).map(|m| (m.label.clone(), m.value.clone())),
                    gpu: metrics.get(2).map(|m| (m.label.clone(), m.value.clone())),
                    temperature: metrics.iter().find_map(|m| m.temperature.clone()),
                }
            }
            "netspeed" => {
                let (down, up, unit) = match (self.net.rx_bps, self.net.tx_bps) {
                    (Some(rx), Some(tx)) => speed_pair(
                        rx,
                        tx,
                        settings.net_speed_unit,
                        settings.net_speed_show_decimals,
                    ),
                    _ => ("–".to_owned(), "–".to_owned(), ""),
                };
                let (history, _) = net_histories(&self.net_down_history, &self.net_up_history);
                SystemPill::Net {
                    down,
                    up,
                    unit: unit.to_owned(),
                    history,
                }
            }
            "audio" => SystemPill::Audio {
                volume: self.audio_vol.min(100),
                muted: self.audio_muted,
            },
            "quicksettings" => SystemPill::Quick {
                wifi: self.wifi_on && !self.radio_loading,
                bluetooth: self.bluetooth_on && !self.radio_loading,
                night_light: self.night_light_on,
                opacity: opacity_percent(settings.dynamic_island_opacity),
            },
            "focus" => SystemPill::Timer {
                glyph: glyph::FOCUS,
                text: format_mm_secs(self.focus.snapshot().remaining_secs),
                focus: true,
            },
            "stopwatch" => SystemPill::Timer {
                glyph: glyph::STOPWATCH,
                text: format_mm_ss_cs(self.stopwatch_secs, self.stopwatch_cs),
                focus: false,
            },
            "countdown" => SystemPill::Timer {
                glyph: glyph::COUNTDOWN,
                text: format_mm_secs(self.countdown_remaining_secs),
                focus: false,
            },
            "dayprogress" => {
                let (day, _, _, _) = self.day_progress_metrics();
                SystemPill::Day {
                    label: loc::t(loc::Key::DayProgressDay).to_owned(),
                    percent: day_progress_percent_text(day),
                    ratio: day.clamp(0.0, 1.0),
                    mode: settings.period_progress_chip_mode(id),
                }
            }
            "weekprogress" | "monthprogress" | "yearprogress" => {
                let detail = self.day_progress_detail();
                let (label_key, ratio) = match id {
                    "weekprogress" => ("DayProgressWeek", detail.week_ratio),
                    "monthprogress" => ("DayProgressMonth", detail.month_ratio),
                    _ => ("DayProgressYear", detail.year_ratio),
                };
                SystemPill::Day {
                    label: loc::t(label_key).to_owned(),
                    percent: day_progress_percent_text(ratio),
                    ratio: ratio.clamp(0.0, 1.0),
                    mode: settings.period_progress_chip_mode(id),
                }
            }
            _ => return None,
        })
    }

    /// Forgets the cached default output device name after the device changed.
    pub fn invalidate_audio_detail(&mut self) {
        self.audio_detail_cache = None;
        telemetry::invalidate_audio_cache();
    }

    /// Sets the master volume from an island slider (`0..=100`).
    pub fn set_island_volume(&mut self, percent: u32) {
        crate::flyout_detail::queue_audio_master_volume(percent);
        (self.audio_vol, self.audio_muted) = telemetry::audio_snapshot_peek().audio;
        self.tooltip_text = None;
    }

    /// Sets the input endpoint level from an island slider.
    pub fn set_island_mic_volume(&mut self, percent: u32) {
        let percent = percent.min(100);
        if self.is_preview() {
            let cache = self
                .audio_detail_cache
                .get_or_insert_with(|| AudioDetailCache {
                    checked: Instant::now(),
                    out_name: Some("Speakers · Realtek Audio".to_owned()),
                    in_name: Some("Microphone · Studio USB".to_owned()),
                    mic: Some((48, false)),
                });
            cache.mic = Some((percent, percent == 0));
        } else {
            crate::flyout_detail::queue_audio_mic_volume(percent);
            if let Some(cache) = &mut self.audio_detail_cache {
                cache.mic = Some((percent, percent == 0));
            }
        }
        self.tooltip_text = None;
    }

    /// Sets one application session from its Island mixer slider.
    pub fn set_island_app_volume(&mut self, session_id: &str, percent: u32) {
        let percent = percent.min(100);
        if self.is_preview() {
            self.audio_app_volume_overrides
                .insert(session_id.to_owned(), percent);
        } else {
            crate::flyout_detail::queue_audio_app_volume(session_id.to_owned(), percent);
        }
    }

    /// Sets the primary monitor brightness from an island slider (`0..=100`).
    pub fn set_island_brightness(&mut self, percent: u8, settings: &DockSettings) {
        let snap = self.brightness.snapshot();
        let Some(monitor) = snap.monitors.iter().find(|m| m.is_supported()) else {
            return;
        };
        if self
            .brightness
            .set_monitor_brightness(&monitor.id, percent.min(100), settings.brightness_unison())
            .is_some()
        {
            self.tooltip_text = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_metrics_only_publish_sampled_gpu_values_and_keep_series_distinct() {
        use opentaskbar_core::settings::{TemperatureUnit, stats_meters};

        let mut settings = DockSettings {
            stats_meters: stats_meters::ALL as u32,
            stats_temperature_unit: Some(TemperatureUnit::Celsius),
            ..DockSettings::default()
        };
        let mut runtime = WidgetRuntime {
            cpu_pct: 24,
            ram_pct: 0,
            gpu_pct: 79,
            gpu_temp_c: None,
            gpu_samples: 0,
            gpu_misses: 0,
            ..WidgetRuntime::default()
        };
        for value in [0.12, 0.24] {
            runtime.stats.cpu_history.push(value);
        }
        for value in [0.0, 0.36] {
            runtime.stats.ram_history.push(value);
        }
        for value in [0.55, 0.79] {
            runtime.stats.gpu_history.push(value);
        }

        let metrics = runtime.stats_metrics(&settings);
        assert_eq!(
            metrics
                .iter()
                .map(|metric| metric.label.as_str())
                .collect::<Vec<_>>(),
            [
                loc::t(loc::Key::StatsCpuShort),
                loc::t(loc::Key::StatsRamShort),
            ]
        );
        assert_eq!(metrics[1].value, format_percent(0));
        assert!(metrics.iter().all(|metric| metric.temperature.is_none()));

        runtime.ram_pct = 50;
        runtime.ram_capacity_gib = Some((8.0, 16.0));
        let metrics = runtime.stats_metrics(&settings);
        assert_eq!(
            metrics[1].label,
            format!(
                "{} · {}",
                loc::t(loc::Key::StatsRamShort),
                format_percent(50)
            )
        );
        assert!(metrics[1].value.contains('8'));
        assert!(metrics[1].value.contains("16"));
        for invalid_memory in [Some((f32::NAN, 16.0)), Some((-1.0, 16.0)), Some((1.0, 0.0))] {
            runtime.ram_capacity_gib = invalid_memory;
            let metrics = runtime.stats_metrics(&settings);
            assert_eq!(metrics[1].label, loc::t(loc::Key::StatsRamShort));
            assert_eq!(metrics[1].value, format_percent(runtime.ram_pct));
        }
        runtime.ram_capacity_gib = None;

        runtime.gpu_samples = 2;
        let metrics = runtime.stats_metrics(&settings);
        let gpu = metrics
            .iter()
            .find(|metric| metric.label == loc::t(loc::Key::StatsGpuShort))
            .expect("validated GPU sample is included");
        assert_eq!(gpu.value, format_percent(79));
        assert_eq!(gpu.temperature, None, "no GPU temperature was reported");
        assert_eq!(gpu.history, [0.55, 0.79]);
        assert_eq!(metrics.len(), 3, "each enabled metric appears once");
        assert_eq!(metrics[0].history, [0.12, 0.24]);
        assert_eq!(metrics[1].history, [0.0, 0.36]);

        runtime.gpu_temp_c = Some(65);
        let metrics = runtime.stats_metrics(&settings);
        let gpu = metrics
            .iter()
            .find(|metric| metric.label == loc::t(loc::Key::StatsGpuShort))
            .expect("GPU metric remains singular");
        assert_eq!(gpu.temperature.as_deref(), Some("65°C"));
        assert_eq!(
            metrics
                .iter()
                .filter(|metric| metric.temperature.is_some())
                .count(),
            1
        );

        runtime.gpu_misses = 5;
        let metrics = runtime.stats_metrics(&settings);
        assert!(
            metrics
                .iter()
                .all(|metric| metric.label != loc::t(loc::Key::StatsGpuShort)),
            "stale GPU usage and temperature disappear after repeated misses"
        );

        settings.stats_meters = (stats_meters::CPU | stats_meters::MEMORY) as u32;
        runtime.gpu_misses = 0;
        let metrics = runtime.stats_metrics(&settings);
        assert_eq!(metrics.len(), 2, "disabled GPU metrics stay hidden");
    }

    #[test]
    fn speed_pair_uses_the_unit_of_the_faster_direction() {
        use opentaskbar_core::settings::NetSpeedUnit;
        let (down, up, unit) = speed_pair(3 * 1_048_576, 512 * 1024, NetSpeedUnit::Bytes, true);
        assert_eq!(unit, "MB/s");
        assert!(down.starts_with('3'));
        assert!(up.starts_with('0'));
        let (down, up, unit) = speed_pair(2048, 0, NetSpeedUnit::Bytes, true);
        assert_eq!((down.as_str(), up.as_str(), unit), ("2", "0", "KB/s"));
        assert_eq!(speed_pair(0, 0, NetSpeedUnit::Bytes, true).2, "B/s");
    }

    #[test]
    fn speed_pair_follows_the_unit_and_decimals_settings() {
        use opentaskbar_core::settings::NetSpeedUnit;
        // Bits unit: 1_500_000 B/s * 8 = 12 Mbit/s, shown as Mbps like the dock.
        let (down, _, unit) = speed_pair(1_500_000, 0, NetSpeedUnit::Bits, true);
        assert_eq!(unit, "Mbps");
        assert_eq!(down, "12.0");
        // Decimals off rounds the top tier to a whole number.
        let (down, _, _) = speed_pair(1_500_000, 0, NetSpeedUnit::Bits, false);
        assert_eq!(down, "12");
        // Bytes keep the binary tiers regardless of the decimals flag.
        let (_, _, unit) = speed_pair(2_000_000, 0, NetSpeedUnit::Bytes, false);
        assert_eq!(unit, "MB/s");
        // A sub-Mbps bits reading stays in whole Kbps.
        let (down, _, unit) = speed_pair(100_000, 0, NetSpeedUnit::Bits, true);
        assert_eq!(unit, "Kbps");
        assert_eq!(down, "800");
    }

    #[test]
    fn opacity_percent_round_trips_inside_the_island_range() {
        assert_eq!(opacity_percent(0.84), 84);
        assert_eq!(opacity_percent(0.05), 20);
        assert_eq!(opacity_percent(f64::NAN), 100);
        assert!((opacity_from_percent(84) - 0.84).abs() < 1e-9);
        assert!((opacity_from_percent(0) - MIN_ISLAND_OPACITY).abs() < 1e-9);
        assert!((opacity_from_percent(200) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn histories_are_clamped_and_share_one_network_scale() {
        assert_eq!(
            history(&[-1.0, 0.5, f32::NAN, 3.0]),
            vec![0.0, 0.5, 0.0, 1.0]
        );
        let down: VecDeque<u64> = [0, 256 * 1024].into_iter().collect();
        let up: VecDeque<u64> = [128 * 1024].into_iter().collect();
        let (d, u) = net_histories(&down, &up);
        assert_eq!(d, vec![0.0, 1.0]);
        assert_eq!(u, vec![0.5]);
    }

    #[test]
    fn day_hours_track_the_day_ratio() {
        assert!((day_hours(0.5) - 12.0).abs() < f32::EPSILON);
        assert!((day_hours(2.0) - 24.0).abs() < f32::EPSILON);
        assert!(day_hours(-1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn system_widgets_exclude_the_laptop_battery_component() {
        assert!(is_system_widget("bluetoothbattery"));
        assert!(is_system_widget("quicksettings"));
        assert!(!is_system_widget("battery"));
        assert!(!is_system_widget("privacy"));
    }

    #[test]
    fn card_heights_grow_with_rows() {
        let one = SystemCard::Storage {
            drives: Vec::new(),
            empty: String::new(),
        };
        let row = DriveRow {
            label: "C:".into(),
            capacity: String::new(),
            used_ratio: 0.5,
        };
        let three = SystemCard::Storage {
            drives: vec![row.clone(), row.clone(), row],
            empty: String::new(),
        };
        assert!(three.expanded_height() > one.expanded_height());
    }

    #[test]
    fn audio_card_height_tracks_visible_input_and_application_rows() {
        let mut audio = AudioCard {
            device_label: "Output".to_owned(),
            device: "Speakers".to_owned(),
            input_device_label: "Input".to_owned(),
            input_device: "Microphone".to_owned(),
            volume_label: "Volume".to_owned(),
            volume: 50,
            muted: false,
            microphone: None,
            applications: Vec::new(),
        };
        assert_eq!(SystemCard::Audio(audio.clone()).expanded_height(), 176.0);

        audio.microphone = Some((48, false));
        assert_eq!(SystemCard::Audio(audio.clone()).expanded_height(), 216.0);

        audio.applications = (0..3)
            .map(|index| AudioAppRow {
                session_id: format!("{}:app-{index}", index + 1),
                name: format!("App {index}"),
                volume: 50,
                muted: false,
                glyph: 'A',
                icon: None,
            })
            .collect();
        assert_eq!(SystemCard::Audio(audio).expanded_height(), 300.0);
    }
}
