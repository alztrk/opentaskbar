//! Pointer handling for the System & Controls island cards and the compact
//! Quick Settings capsule: value sliders, split toggles, network pickers and
//! the audio output selector.

use crate::dock::dynamic_island::*;
use crate::widgets::island_system::{self, SystemSlider};

/// What a press on the compact Quick Settings capsule hit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum QuickPillHit {
    /// A detail action id shared with the expanded card.
    Action(&'static str),
    /// The opacity track, in island-local DIPs.
    Opacity(DipRect),
}

/// Maps a slider position to its value: island opacity spans `20..=100`, the
/// other sliders `0..=100`.
pub(crate) fn slider_percent(kind: SystemSlider, ratio: f32) -> u8 {
    let ratio = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let percent = match kind {
        SystemSlider::Opacity => {
            f32::from(island_system::opacity_percent(
                island_system::MIN_ISLAND_OPACITY,
            )) + ratio * (100.0 - island_system::MIN_ISLAND_OPACITY as f32 * 100.0)
        }
        SystemSlider::Volume
        | SystemSlider::Microphone
        | SystemSlider::Brightness
        | SystemSlider::Application(_) => ratio * 100.0,
    };
    percent.round().clamp(0.0, 100.0) as u8
}

/// Converts a displayed percentage to the track's normalized position.
pub(crate) fn slider_ratio(kind: SystemSlider, percent: u8) -> f32 {
    match kind {
        SystemSlider::Opacity => {
            let minimum = f32::from(island_system::opacity_percent(
                island_system::MIN_ISLAND_OPACITY,
            ));
            ((f32::from(percent) - minimum) / (100.0 - minimum)).clamp(0.0, 1.0)
        }
        SystemSlider::Volume
        | SystemSlider::Microphone
        | SystemSlider::Brightness
        | SystemSlider::Application(_) => f32::from(percent) / 100.0,
    }
}

/// Whether a button-space action index belongs to one of the card's sliders.
pub(crate) fn is_system_slider_action(
    action: Option<usize>,
    button_count: usize,
    slider_count: usize,
) -> bool {
    action
        .and_then(|index| index.checked_sub(button_count))
        .is_some_and(|slider_index| slider_index < slider_count)
}

/// Slider wheel/drag input must not fall through to page navigation.
pub(crate) fn quick_settings_wheel_blocked_by_slider(
    quick_settings_home: bool,
    slider_dragging: bool,
    action: Option<usize>,
    button_count: usize,
    slider_count: usize,
) -> bool {
    quick_settings_home
        && (slider_dragging || is_system_slider_action(action, button_count, slider_count))
}

fn preview_audio_devices(input: bool) -> Vec<(String, String)> {
    let fixtures = if input {
        &widgets::preview_fixtures::PREVIEW_AUDIO_INPUT_DEVICES
    } else {
        &widgets::preview_fixtures::PREVIEW_AUDIO_OUTPUT_DEVICES
    };
    fixtures
        .iter()
        .map(|&(id, name)| (id.to_owned(), name.to_owned()))
        .collect()
}

fn select_preview_audio_device(
    runtime: &mut widgets::WidgetRuntime,
    input: bool,
    device_name: &str,
) {
    let checked = runtime.now_instant();
    let cache = runtime
        .audio_detail_cache
        .get_or_insert_with(|| widgets::AudioDetailCache {
            checked,
            out_name: Some(
                widgets::preview_fixtures::PREVIEW_AUDIO_OUTPUT_DEVICES[0]
                    .1
                    .to_owned(),
            ),
            in_name: Some(
                widgets::preview_fixtures::PREVIEW_AUDIO_INPUT_DEVICES[0]
                    .1
                    .to_owned(),
            ),
            mic: Some((48, false)),
        });
    if input {
        cache.in_name = Some(device_name.to_owned());
    } else {
        cache.out_name = Some(device_name.to_owned());
    }
}

/// The value currently presented by the card, including muted audio.
pub(crate) fn slider_value(kind: SystemSlider, card: &island_system::SystemCard) -> Option<u8> {
    match (kind, card) {
        (SystemSlider::Volume, island_system::SystemCard::Audio(audio)) => Some(if audio.muted {
            0
        } else {
            audio.volume.min(100) as u8
        }),
        (SystemSlider::Microphone, island_system::SystemCard::Audio(audio)) => {
            audio.microphone.map(
                |(volume, muted)| {
                    if muted { 0 } else { volume.min(100) as u8 }
                },
            )
        }
        (SystemSlider::Application(index), island_system::SystemCard::Audio(audio)) => audio
            .applications
            .get(usize::from(index))
            .map(|app| app.volume.min(100) as u8),
        (SystemSlider::Volume, island_system::SystemCard::Quick(quick)) => Some(if quick.muted {
            0
        } else {
            quick.volume.min(100) as u8
        }),
        (SystemSlider::Microphone, island_system::SystemCard::Quick(quick)) => {
            quick.microphone.map(
                |(volume, muted)| {
                    if muted { 0 } else { volume.min(100) as u8 }
                },
            )
        }
        (SystemSlider::Brightness, island_system::SystemCard::Quick(quick)) => quick.brightness,
        (SystemSlider::Opacity, island_system::SystemCard::Quick(quick)) => Some(quick.opacity),
        _ => None,
    }
}

pub(crate) fn slider_key_percent(current: u8, key: u16, rtl: bool) -> Option<u8> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        VK_DOWN, VK_END, VK_HOME, VK_LEFT, VK_RIGHT, VK_UP,
    };
    Some(match key {
        VK_HOME => 0,
        VK_END => 100,
        VK_UP => current.saturating_add(5).min(100),
        VK_DOWN => current.saturating_sub(5),
        VK_RIGHT | VK_LEFT if (key == VK_RIGHT) != rtl => current.saturating_add(5).min(100),
        VK_RIGHT | VK_LEFT => current.saturating_sub(5),
        _ => return None,
    })
}

/// Quick Settings capsule region under `(x, y)`, in capsule-local DIPs.
pub(crate) fn quick_pill_hit(width: f32, height: f32, x: f32, y: f32) -> Option<QuickPillHit> {
    let regions = quick_pill_layout(width, height);
    let actions = [
        (regions.wifi, "wifi"),
        (regions.wifi_more, "wifi_more"),
        (regions.bluetooth, "bluetooth"),
        (regions.bluetooth_more, "bluetooth_more"),
        (regions.night_light, "nightlight"),
        (regions.do_not_disturb, "dnd"),
    ];
    if let Some((_, id)) = actions.iter().find(|(rect, _)| rect_contains(*rect, x, y)) {
        return Some(QuickPillHit::Action(id));
    }
    let track = regions.opacity_track;
    let grab = (track.0 - 6.0, 0.0, track.2 + 6.0, height);
    rect_contains(grab, x, y).then_some(QuickPillHit::Opacity(track))
}

impl DynamicIslandWindow {
    pub(crate) fn move_quick_settings_page(&mut self, delta: isize) -> bool {
        if !self.island.expanded
            || self.quick_settings_view != island_system::QuickSettingsView::Home
            || self
                .current_widget_id()
                .is_none_or(|id| registry::canonical_widget_id(id) != "quicksettings")
        {
            return false;
        }
        self.set_quick_settings_page(self.quick_settings_page.step(delta));
        true
    }

    fn set_quick_settings_page(&mut self, page: island_system::QuickSettingsPage) {
        if page == self.quick_settings_page {
            return;
        }
        let direction = (page.index() as i32 - self.quick_settings_page.index() as i32).signum();
        self.start_detail_transition(direction);
        self.quick_settings_page = page;
        self.quick_settings_view = island_system::QuickSettingsView::Home;
        self.hovered_action = None;
        self.pressed_action = None;
        self.detail_key.clear();
        self.chrome_key.clear();
        self.refresh_system_card();
        self.render_all();
        self.update_fast_tick();
    }

    pub(crate) fn set_quick_settings_view(&mut self, view: island_system::QuickSettingsView) {
        if view == self.quick_settings_view {
            return;
        }
        if !self.island.expanded {
            self.quick_settings_view = view;
            if view != island_system::QuickSettingsView::Home {
                self.runtime.get().start_island_quick_network_scan();
            }
            self.set_expanded(true);
            self.refresh_system_card();
            self.render_all();
            return;
        }
        let direction = if view == island_system::QuickSettingsView::Home {
            -1
        } else {
            1
        };
        self.start_detail_transition(direction);
        self.quick_settings_view = view;
        self.hovered_action = None;
        self.pressed_action = None;
        self.detail_key.clear();
        self.chrome_key.clear();
        if view != island_system::QuickSettingsView::Home {
            self.runtime.get().start_island_quick_network_scan();
        }
        self.refresh_system_card();
        self.render_all();
        self.update_fast_tick();
    }

    /// Keyboard traversal places sliders after the card's buttons.
    pub(crate) fn focused_system_slider(&self) -> Option<SystemSlider> {
        if !self.island.expanded || self.current_presentation() != Presentation::Full {
            return None;
        }
        let layout = self.detail_layout.as_ref()?;
        let index = self.hovered_action?.checked_sub(layout.buttons.len())?;
        Some(layout.system.as_ref()?.sliders.get(index)?.kind)
    }

    pub(crate) fn adjust_focused_system_slider(&mut self, key: u16) -> bool {
        let Some(kind) = self.focused_system_slider() else {
            return false;
        };
        let Some((_, _, card)) = self.active_system_card() else {
            return false;
        };
        let Some(current) = slider_value(kind, card) else {
            return false;
        };
        let rtl = opentaskbar_ui::direction::direction().is_rtl();
        let Some(next) = slider_key_percent(current, key, rtl) else {
            return false;
        };
        let ratio = slider_ratio(kind, next);
        if slider_percent(kind, ratio) != current {
            self.apply_system_slider(kind, ratio);
            if kind == SystemSlider::Opacity {
                self.save_and_broadcast();
            }
        }
        true
    }

    /// Hover/action index of the expanded System card slider under the pointer.
    pub(crate) fn hit_system_slider_action(&self, mx: f32, my: f32) -> Option<usize> {
        if !self.island.expanded || self.current_presentation() != Presentation::Full {
            return None;
        }
        let layout = self.detail_layout.as_ref()?;
        let system = layout.system.as_ref()?;
        system_slider_action_index(layout.buttons.len(), &system.sliders, mx, my)
    }

    /// Slider track of the expanded System & Controls card under the pointer.
    pub(crate) fn hit_system_slider(&self, mx: f32, my: f32) -> Option<(SystemSlider, DipRect)> {
        let action = self.hit_system_slider_action(mx, my)?;
        let layout = self.detail_layout.as_ref()?;
        let slider = layout
            .system
            .as_ref()?
            .sliders
            .get(action.checked_sub(layout.buttons.len())?)?;
        Some((slider.kind, slider.track))
    }

    /// Compact Quick Settings capsule control under the pointer, with tracks in
    /// island-local DIPs.
    pub(crate) fn hit_quick_pill(&self, mx: f32, my: f32) -> Option<QuickPillHit> {
        let (idx, (l, t, r, b)) = self.hit_chip(mx, my)?;
        let id = self.page_ids.get(idx)?;
        if registry::canonical_widget_id(id) != "quicksettings" {
            return None;
        }
        Some(match quick_pill_hit(r - l, b - t, mx - l, my - t)? {
            QuickPillHit::Opacity(track) => {
                QuickPillHit::Opacity((track.0 + l, track.1 + t, track.2 + l, track.3 + t))
            }
            action @ QuickPillHit::Action(_) => action,
        })
    }

    /// Starts a slider drag and applies the pressed position.
    pub(crate) fn begin_slider_drag(&mut self, kind: SystemSlider, track: DipRect, mx: f32) {
        self.slider_drag = Some((kind, track));
        self.drag_start_x = 0.0;
        self.apply_system_slider(kind, island_slider_ratio(track, mx));
    }

    /// Applies a slider position live; island opacity is persisted on release.
    pub(crate) fn apply_system_slider(&mut self, kind: SystemSlider, ratio: f32) {
        let percent = slider_percent(kind, ratio);
        match kind {
            SystemSlider::Volume => {
                if self.preview_mode {
                    self.runtime.get().audio_vol = u32::from(percent);
                } else {
                    self.runtime.get().set_island_volume(u32::from(percent));
                }
            }
            SystemSlider::Brightness => {
                if !self.preview_mode {
                    self.runtime
                        .get()
                        .set_island_brightness(percent, &self.settings);
                }
            }
            SystemSlider::Microphone => {
                self.runtime.get().set_island_mic_volume(u32::from(percent));
            }
            SystemSlider::Opacity => {
                let opacity = island_system::opacity_from_percent(percent);
                if (self.settings.dynamic_island_opacity - opacity).abs() < f64::EPSILON {
                    return;
                }
                self.settings.dynamic_island_opacity = opacity;
                self.chrome_key.clear();
                self.apply_glass_config();
            }
            SystemSlider::Application(index) => {
                let session_id = self
                    .system_card
                    .as_mut()
                    .and_then(|(_, _, card)| match card {
                        island_system::SystemCard::Audio(audio) => {
                            audio.applications.get_mut(usize::from(index)).map(|app| {
                                app.volume = u32::from(percent);
                                app.session_id.clone()
                            })
                        }
                        _ => None,
                    });
                if let Some(session_id) = session_id {
                    self.runtime
                        .get()
                        .set_island_app_volume(&session_id, u32::from(percent));
                }
            }
        }
        self.detail_key.clear();
        self.page_keys.iter_mut().for_each(String::clear);
        self.render_all();
    }

    /// Ends a slider drag; returns `true` when one was active.
    pub(crate) fn finish_slider_drag(&mut self, mx: Option<f32>) -> bool {
        let Some((kind, track)) = self.slider_drag.take() else {
            return false;
        };
        if let Some(mx) = mx {
            self.apply_system_slider(kind, island_slider_ratio(track, mx));
        }
        if kind == SystemSlider::Opacity {
            self.save_and_broadcast();
        }
        true
    }

    /// Detail actions the window handles itself; `true` when `action_id` was one.
    pub(crate) fn dispatch_window_action(&mut self, action_id: &str) -> bool {
        match action_id {
            "wifi_more" => self.set_quick_settings_view(island_system::QuickSettingsView::Wifi),
            "bluetooth_more" => {
                self.set_quick_settings_view(island_system::QuickSettingsView::Bluetooth);
            }
            "quick_network_back" => {
                self.set_quick_settings_view(island_system::QuickSettingsView::Home);
            }
            "quick_wifi_toggle" => {
                self.runtime.get().handle_island_detail_action(
                    "quicksettings",
                    "wifi",
                    &self.settings,
                );
                self.runtime.get().start_island_quick_network_scan();
                self.runtime.get().tick(&self.settings);
                self.refresh_system_card();
                self.render_all();
            }
            "quick_bluetooth_toggle" => {
                self.runtime.get().handle_island_detail_action(
                    "quicksettings",
                    "bluetooth",
                    &self.settings,
                );
                self.runtime.get().start_island_quick_network_scan();
                self.runtime.get().tick(&self.settings);
                self.refresh_system_card();
                self.render_all();
            }
            "quick_wifi_disconnect" => {
                self.runtime.get().disconnect_island_quick_wifi();
                self.refresh_system_card();
                self.render_all();
            }
            "quick_wifi_refresh" => {
                self.runtime.get().refresh_island_quick_wifi_scan();
                self.refresh_system_card();
                self.render_all();
            }
            "quick_wifi_location" if !self.preview_mode => {
                crate::platform::pins::launch("ms-settings:privacy-location".to_owned());
            }
            "quick_wifi_settings" if !self.preview_mode => {
                crate::platform::pins::launch("ms-settings:network-wifi".to_owned());
            }
            "quick_bluetooth_add" | "quick_bluetooth_manage" if !self.preview_mode => {
                crate::platform::pins::launch("ms-settings:bluetooth".to_owned());
            }
            action if action.starts_with("quick_wifi_network:") => {
                let Some(index) = action
                    .strip_prefix("quick_wifi_network:")
                    .and_then(|value| value.parse::<usize>().ok())
                else {
                    return false;
                };
                self.runtime.get().connect_island_quick_wifi(index);
                self.refresh_system_card();
                self.render_all();
            }
            action if action.starts_with("quick_bluetooth_device:") => {
                let Some(index) = action
                    .strip_prefix("quick_bluetooth_device:")
                    .and_then(|value| value.parse::<usize>().ok())
                else {
                    return false;
                };
                self.runtime
                    .get()
                    .activate_island_quick_bluetooth_device(index);
                self.refresh_system_card();
                self.render_all();
            }
            "output_device" => self.show_output_device_menu(),
            "input_device" => self.show_input_device_menu(),
            action if action.starts_with("quick_page:") => {
                let Some(page) = action
                    .strip_prefix("quick_page:")
                    .and_then(|value| value.parse::<usize>().ok())
                    .and_then(island_system::QuickSettingsPage::from_index)
                else {
                    return false;
                };
                self.set_quick_settings_page(page);
            }
            "quick_mute" => {
                self.runtime
                    .get()
                    .handle_island_detail_action("audio", "mute", &self.settings);
                self.runtime.get().tick(&self.settings);
                self.refresh_system_card();
                self.render_all();
            }
            "quick_keep_awake" => {
                self.runtime
                    .get()
                    .handle_island_detail_action("awake", "toggle", &self.settings);
                self.refresh_system_card();
                self.render_all();
            }
            "quick_battery_saver" if !self.preview_mode => {
                crate::platform::pins::launch("ms-settings:batterysaver".to_owned());
            }
            "quick_focus" if !self.preview_mode => {
                crate::platform::pins::launch("ms-settings:quiethours".to_owned());
            }
            "quick_airplane" if !self.preview_mode => {
                crate::platform::pins::launch("ms-settings:network-airplanemode".to_owned());
            }
            "quick_system_settings" if !self.preview_mode => {
                crate::platform::pins::launch("ms-settings:system".to_owned());
            }
            "quick_power_efficiency" => {
                self.runtime.get().handle_island_detail_action(
                    "powermode",
                    "efficiency",
                    &self.settings,
                );
                self.refresh_system_card();
                self.render_all();
            }
            "quick_power_balanced" => {
                self.runtime.get().handle_island_detail_action(
                    "powermode",
                    "balanced",
                    &self.settings,
                );
                self.refresh_system_card();
                self.render_all();
            }
            "quick_power_performance" => {
                self.runtime.get().handle_island_detail_action(
                    "powermode",
                    "performance",
                    &self.settings,
                );
                self.refresh_system_card();
                self.render_all();
            }
            _ => return false,
        }
        true
    }

    /// Runs a compact Quick Settings action.
    pub(crate) fn dispatch_quick_pill_action(&mut self, action_id: &str) {
        if self.dispatch_window_action(action_id) {
            return;
        }
        if self.runtime.get().handle_island_detail_action(
            "quicksettings",
            action_id,
            &self.settings,
        ) {
            self.runtime.get().tick(&self.settings);
            self.page_keys.iter_mut().for_each(String::clear);
            self.detail_key.clear();
            self.render_all();
        }
    }

    /// Default output device picker for the expanded Audio card.
    fn show_output_device_menu(&mut self) {
        self.show_audio_device_menu(false);
    }

    /// Default input device picker for the expanded Audio card.
    fn show_input_device_menu(&mut self) {
        self.show_audio_device_menu(true);
    }

    fn show_audio_device_menu(&mut self, input: bool) {
        let devices = if self.preview_mode {
            preview_audio_devices(input)
        } else {
            let runtime = self.runtime.get();
            let notify = runtime.notify_data_ready_cb.clone().map(|callback| {
                std::sync::Arc::new(move || callback()) as widgets::telemetry::AudioNotify
            });
            let snapshot =
                widgets::telemetry::audio_snapshot(widgets::telemetry::AudioFetch::Detail, notify);
            if !snapshot.devices_ready {
                return;
            }
            if input {
                snapshot.input_devices.clone()
            } else {
                snapshot.output_devices.clone()
            }
        };
        if devices.is_empty() {
            return;
        }
        let entries: Vec<crate::ui::menu::MenuEntry> = devices
            .iter()
            .enumerate()
            .map(|(i, (_, name))| {
                crate::ui::menu::MenuEntry::item(
                    u32::try_from(i + 1).unwrap_or(u32::MAX),
                    crate::ui::menu::MenuIcon::None,
                    name.clone(),
                )
            })
            .collect();
        self.flyout_open = true;
        self.pause_modal_timers();
        let chosen = {
            let _modal_guard = ModalFlyoutGuard::enter();
            crate::ui::menu::show_popup_menu_with_anchor(
                self.hwnd,
                self.is_dark,
                &entries,
                crate::ui::menu::BorderStyle::from_menu_settings(self.is_dark, &self.settings),
                self.island_menu_anchor(),
            )
        };
        self.flyout_open = false;
        self.resume_modal_timers();
        if let Some((device_id, device_name)) = chosen
            .and_then(|id| usize::try_from(id).ok()?.checked_sub(1))
            .and_then(|index| devices.get(index))
        {
            if self.preview_mode {
                select_preview_audio_device(self.runtime.get(), input, device_name);
            } else if widgets::queue_audio_default_device(
                device_id.clone(),
                self.runtime.get().notify_data_ready_cb.clone(),
            ) {
                self.runtime.get().invalidate_audio_detail();
            }
        }
        self.detail_key.clear();
        self.render_all();
        self.update_fast_tick();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_audio_device_catalog_and_selection_are_isolated() {
        let settings = widgets::preview_fixtures::preview_studio_settings(
            &opentaskbar_core::settings::DockSettings::default(),
        );
        let mut runtime = widgets::WidgetRuntime::for_preview(&settings);
        widgets::preview_fixtures::seed_preview_studio_runtime(&mut runtime, &settings);

        let outputs = preview_audio_devices(false);
        let inputs = preview_audio_devices(true);
        assert_eq!(
            outputs,
            vec![
                (
                    "preview-out-0".to_owned(),
                    "Speakers · Realtek Audio".to_owned(),
                ),
                ("preview-out-1".to_owned(), "Headphones · USB".to_owned()),
            ]
        );
        assert_eq!(
            inputs,
            vec![
                (
                    "preview-mic-0".to_owned(),
                    "Microphone · Studio USB".to_owned(),
                ),
                (
                    "preview-mic-1".to_owned(),
                    "Microphone · Realtek".to_owned()
                ),
            ]
        );

        select_preview_audio_device(&mut runtime, false, &outputs[1].1);
        select_preview_audio_device(&mut runtime, true, &inputs[1].1);

        let cache = runtime
            .audio_detail_cache
            .as_ref()
            .expect("seeded preview audio");
        assert_eq!(cache.out_name.as_deref(), Some("Headphones · USB"));
        assert_eq!(cache.in_name.as_deref(), Some("Microphone · Realtek"));
        assert_eq!(cache.mic, Some((48, false)));
        assert!(runtime.is_preview());
    }

    #[test]
    fn slider_keyboard_steps_respect_direction_and_limits() {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            VK_DOWN, VK_END, VK_HOME, VK_LEFT, VK_RIGHT, VK_UP,
        };

        assert_eq!(slider_key_percent(50, VK_RIGHT, false), Some(55));
        assert_eq!(slider_key_percent(50, VK_RIGHT, true), Some(45));
        assert_eq!(slider_key_percent(50, VK_LEFT, true), Some(55));
        assert_eq!(slider_key_percent(98, VK_UP, false), Some(100));
        assert_eq!(slider_key_percent(2, VK_DOWN, false), Some(0));
        assert_eq!(slider_key_percent(50, VK_HOME, false), Some(0));
        assert_eq!(slider_key_percent(50, VK_END, false), Some(100));
        assert_eq!(
            slider_percent(
                SystemSlider::Opacity,
                slider_ratio(SystemSlider::Opacity, 0)
            ),
            20
        );
        assert_eq!(
            slider_percent(
                SystemSlider::Opacity,
                slider_ratio(SystemSlider::Opacity, 60)
            ),
            60
        );
        assert_eq!(slider_key_percent(50, 0, false), None);
    }

    #[test]
    fn slider_percent_maps_opacity_onto_its_floor() {
        assert_eq!(slider_percent(SystemSlider::Opacity, 0.0), 20);
        assert_eq!(slider_percent(SystemSlider::Opacity, 1.0), 100);
        assert_eq!(slider_percent(SystemSlider::Opacity, 0.5), 60);
        assert_eq!(slider_percent(SystemSlider::Volume, 0.64), 64);
        assert_eq!(slider_percent(SystemSlider::Brightness, f32::NAN), 0);
        assert_eq!(slider_percent(SystemSlider::Volume, 2.0), 100);
    }

    #[test]
    fn quick_pill_hits_split_halves_and_the_opacity_track() {
        let regions = quick_pill_layout(QUICK_PILL_WIDTH_DIPS, 38.0);
        let center = |r: DipRect| ((r.0 + r.2) * 0.5, (r.1 + r.3) * 0.5);
        let (x, y) = center(regions.wifi);
        assert_eq!(
            quick_pill_hit(QUICK_PILL_WIDTH_DIPS, 38.0, x, y),
            Some(QuickPillHit::Action("wifi"))
        );
        let (x, y) = center(regions.bluetooth_more);
        assert_eq!(
            quick_pill_hit(QUICK_PILL_WIDTH_DIPS, 38.0, x, y),
            Some(QuickPillHit::Action("bluetooth_more"))
        );
        let (x, y) = center(regions.opacity_track);
        assert_eq!(
            quick_pill_hit(QUICK_PILL_WIDTH_DIPS, 38.0, x, y),
            Some(QuickPillHit::Opacity(regions.opacity_track))
        );
        assert_eq!(
            quick_pill_hit(QUICK_PILL_WIDTH_DIPS, 38.0, regions.separator_x, y),
            None
        );
    }

    #[test]
    fn quick_pill_regions_stay_ordered_inside_the_capsule() {
        let r = quick_pill_layout(QUICK_PILL_WIDTH_DIPS, 38.0);
        assert!(r.wifi.2 <= r.wifi_more.0 + 0.01);
        assert!(r.wifi_more.2 < r.bluetooth.0);
        assert!(r.do_not_disturb.2 < r.separator_x);
        assert!(r.separator_x < r.opacity_track.0);
        assert!(r.opacity_track.2 < r.opacity_value.0);
        assert!(r.opacity_value.2 <= QUICK_PILL_WIDTH_DIPS);
        assert!(r.opacity_track.2 - r.opacity_track.0 >= 96.0);
    }
}
