// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
use crate::ui::settings::*;

impl SettingsView {
    pub(crate) fn render_dynamic_island(
        &self,
        t: &UiTheme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let monitors = win32::enumerate_monitors();
        let di_opacity_pct = (self.settings.dynamic_island_opacity * 100.0).round() as i32;
        let di_scale = self.settings.dynamic_island_scale();
        let di_scale_pct = (di_scale * 100.0).round() as i32;
        let idle_mode = self.settings.dynamic_island_idle_mode();
        let closed_display_dim = idle_mode == DynamicIslandIdleMode::Full;
        let auto_close_secs = self.settings.dynamic_island_auto_close_secs() as i32;
        let auto_close_label = if auto_close_secs == 0 {
            loc::t("QuickOff")
        } else {
            loc::t_fmt("SecondsValue", &[&auto_close_secs.to_string()])
        };

        let di_disabled = !self.settings.dynamic_island_enable;
        let mut cards = vec![
            section_card(
                t,
                loc::t("DynamicIslandTitle"),
                vec![
                    setting_row_desc(
                        t,
                        Some("\u{E8A1}"),
                        loc::t("DynamicIslandEnable"),
                        loc::t("DynamicIslandEnableDescription"),
                        self.bool_switch(
                            "di-enable",
                            t,
                            self.settings.dynamic_island_enable,
                            |s| &mut s.dynamic_island_enable,
                            cx,
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "DynamicIslandIdleMode",
                            t,
                            Some("\u{E8A1}"),
                            loc::t("DynamicIslandIdleMode"),
                            self.enum_dropdown(
                                "di-idle-mode",
                                t,
                                vec![
                                    (loc::t("DynamicIslandIdleFull"), DynamicIslandIdleMode::Full),
                                    (
                                        loc::t("DynamicIslandIdleMinimal"),
                                        DynamicIslandIdleMode::Minimal,
                                    ),
                                    (
                                        loc::t("DynamicIslandIdleClosed"),
                                        DynamicIslandIdleMode::Closed,
                                    ),
                                ],
                                idle_mode,
                                |this, value, cx| {
                                    this.settings.set_dynamic_island_idle_mode(value);
                                    this.auto_save(cx);
                                },
                                cx,
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled || closed_display_dim,
                        self.target_row(
                            "DynamicIslandClosedDisplay",
                            t,
                            Some("\u{E80A}"),
                            loc::t("DynamicIslandClosedDisplay"),
                            self.enum_dropdown(
                                "di-closed-display",
                                t,
                                vec![
                                    (
                                        loc::t("DynamicIslandClosedLine"),
                                        DynamicIslandClosedDisplay::MinimalLine,
                                    ),
                                    (loc::t("WidgetClock"), DynamicIslandClosedDisplay::Clock),
                                    (loc::t("WidgetMedia"), DynamicIslandClosedDisplay::Music),
                                    (loc::t("WidgetAiUsage"), DynamicIslandClosedDisplay::AiUsage),
                                    (loc::t("QuickOff"), DynamicIslandClosedDisplay::Hidden),
                                ],
                                self.settings.dynamic_island_closed_display(),
                                |this, value, cx| {
                                    this.settings.set_dynamic_island_closed_display(value);
                                    this.auto_save(cx);
                                },
                                cx,
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "DynamicIslandHoverExpand",
                            t,
                            Some("\u{E8B0}"),
                            loc::t("DynamicIslandHoverExpand"),
                            ios_switch(
                                "di-hover-expand",
                                t,
                                self.settings.dynamic_island_hover_expand(),
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.settings.dynamic_island_hover_expand();
                                    this.settings.set_dynamic_island_hover_expand(next);
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "DynamicIslandAutoClose",
                            t,
                            Some("\u{E916}"),
                            loc::t("DynamicIslandAutoClose"),
                            stepper(
                                "di-auto-close-minus",
                                "di-auto-close-plus",
                                t,
                                auto_close_label,
                                cx.listener(|this, _, _, cx| {
                                    let cur = this.settings.dynamic_island_auto_close_secs();
                                    this.settings
                                        .set_dynamic_island_auto_close_secs(cur.saturating_sub(2));
                                    this.auto_save(cx);
                                }),
                                cx.listener(|this, _, _, cx| {
                                    let cur = this.settings.dynamic_island_auto_close_secs();
                                    this.settings
                                        .set_dynamic_island_auto_close_secs((cur + 2).min(120));
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "DynamicIslandFollowMouse",
                            t,
                            Some("\u{E962}"),
                            loc::t("DynamicIslandFollowMouse"),
                            ios_switch(
                                "di-follow-mouse",
                                t,
                                self.settings.dynamic_island_follow_mouse(),
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.settings.dynamic_island_follow_mouse();
                                    this.settings.set_dynamic_island_follow_mouse(next);
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "DynamicIslandScale",
                            t,
                            Some("\u{E71E}"),
                            loc::t("DynamicIslandScale"),
                            live_slider(
                                "di-scale",
                                t,
                                ((di_scale - 0.80) / 0.55).clamp(0.0, 1.0),
                                12,
                                loc::t_fmt("OpacityPercent", &[&di_scale_pct.to_string()]),
                                |i| {
                                    let entity = cx.entity().downgrade();
                                    std::rc::Rc::new(move |_win, app| {
                                        let _ = entity.update(app, |this, cx| {
                                            let next = (0.80 + (i as f32) * 0.05).clamp(0.80, 1.35);
                                            if (this.settings.dynamic_island_scale() - next).abs()
                                                > 0.001
                                            {
                                                this.settings.set_dynamic_island_scale(next);
                                                this.auto_save(cx);
                                            }
                                        });
                                    })
                                },
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "PrivacyIndicatorsEnabled",
                            t,
                            Some("\u{E720}"),
                            loc::t("PrivacyIndicatorsEnabled"),
                            ios_switch(
                                "di-privacy-dots",
                                t,
                                self.settings.privacy_indicators_enabled(),
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.settings.privacy_indicators_enabled();
                                    this.settings.set_privacy_indicators_enabled(next);
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "DynamicIslandStyleLabel",
                            t,
                            Some("\u{E8A1}"),
                            loc::t("DynamicIslandStyleLabel"),
                            self.enum_dropdown(
                                "di-style",
                                t,
                                vec![
                                    (loc::t("DynamicIslandStyleNotch"), DynamicIslandStyle::Notch),
                                    (
                                        loc::t("DynamicIslandStyleFloating"),
                                        DynamicIslandStyle::Floating,
                                    ),
                                ],
                                self.settings.dynamic_island_style(),
                                |this, value, cx| {
                                    this.settings.set_dynamic_island_style(value);
                                    this.auto_save(cx);
                                },
                                cx,
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "DynamicIslandLayoutLabel",
                            t,
                            Some("\u{E80A}"),
                            loc::t("DynamicIslandLayoutLabel"),
                            self.enum_dropdown(
                                "di-layout",
                                t,
                                vec![
                                    (
                                        loc::t("DynamicIslandLayoutPaged"),
                                        DynamicIslandLayout::Paged,
                                    ),
                                    (
                                        loc::t("DynamicIslandLayoutStrip"),
                                        DynamicIslandLayout::Strip,
                                    ),
                                ],
                                self.settings.dynamic_island_layout(),
                                |this, value, cx| {
                                    this.settings.set_dynamic_island_layout(value);
                                    this.auto_save(cx);
                                },
                                cx,
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "DynamicIslandShowFocusWidgets",
                            t,
                            Some("\u{E7C8}"),
                            loc::t("DynamicIslandShowFocusWidgets"),
                            ios_switch(
                                "di-show-focus-widgets",
                                t,
                                self.settings.dynamic_island_show_focus_widgets(),
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.settings.dynamic_island_show_focus_widgets();
                                    this.settings.set_dynamic_island_show_focus_widgets(next);
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row_desc(
                            "DynamicIslandVisibility",
                            t,
                            Some("\u{E7B3}"),
                            loc::t("DynamicIslandVisibility"),
                            loc::t("DynamicIslandVisibilityDescription"),
                            self.enum_dropdown(
                                "di-vis",
                                t,
                                vec![
                                    (
                                        loc::t("DynamicIslandVisibilityAlways"),
                                        DynamicIslandVisibilityMode::Always,
                                    ),
                                    (
                                        loc::t("DynamicIslandVisibilityDesktopOnly"),
                                        DynamicIslandVisibilityMode::DesktopOnly,
                                    ),
                                ],
                                self.settings.dynamic_island_visibility,
                                |this, mode, cx| {
                                    this.settings.dynamic_island_visibility = mode;
                                    this.auto_save(cx);
                                },
                                cx,
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row_desc(
                            "DynamicIslandHideFullscreen",
                            t,
                            Some("\u{E740}"),
                            loc::t("DynamicIslandHideFullscreen"),
                            loc::t("DynamicIslandHideFullscreenDescription"),
                            self.bool_switch(
                                "di-hide-fs",
                                t,
                                self.settings.dynamic_island_hide_in_fullscreen,
                                |s| &mut s.dynamic_island_hide_in_fullscreen,
                                cx,
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row_desc(
                            "DynamicIslandAutoHide",
                            t,
                            Some("\u{ED1A}"),
                            loc::t("DynamicIslandAutoHide"),
                            loc::t("DynamicIslandAutoHideDescription"),
                            self.bool_switch(
                                "di-auto-hide",
                                t,
                                self.settings.dynamic_island_auto_hide,
                                |s| &mut s.dynamic_island_auto_hide,
                                cx,
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        setting_row_desc(
                            t,
                            Some("\u{E790}"),
                            loc::t("DynamicIslandUseTheme"),
                            loc::t("SettingDescDynamicIslandUseTheme"),
                            self.bool_switch(
                                "di-use-theme",
                                t,
                                self.settings.dynamic_island_use_theme,
                                |s| &mut s.dynamic_island_use_theme,
                                cx,
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row_desc(
                            "DynamicIslandOpacity",
                            t,
                            Some("\u{E7B3}"),
                            // No `DynamicIslandOpacity` locale key exists; reuse the generic Opacity label.
                            loc::t("SurfaceOpacityLabel"),
                            loc::t("DynamicIslandOpacityDescription"),
                            self.setting_slider(
                                "di-opacity",
                                t,
                                ((self.settings.dynamic_island_opacity as f32) - 0.1) / 0.9,
                                19,
                                loc::t_fmt("OpacityPercent", &[&di_opacity_pct.to_string()]),
                                |this, i, _, cx| {
                                    let next = (0.10 + (i as f64) * 0.05).clamp(0.10, 1.0);
                                    if (this.settings.dynamic_island_opacity - next).abs() > 0.001 {
                                        this.settings.dynamic_island_opacity = next;
                                        this.auto_save(cx);
                                    }
                                },
                                cx,
                            ),
                        ),
                    )
                    .into_any_element(),
                ],
            )
            .into_any_element(),
            section_card(
                t,
                loc::t("SectionIslandHuds"),
                vec![
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "HudVolumeEnabled",
                            t,
                            Some("\u{E995}"),
                            loc::t("HudVolumeEnabled"),
                            ios_switch(
                                "sw-hud-volume",
                                t,
                                self.settings.hud_volume_enabled(),
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.settings.hud_volume_enabled();
                                    this.settings.set_hud_volume_enabled(next);
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    // Windows draws its own square volume OSD; with this ON the island's smooth
                    // HUD owns the hardware volume keys instead, so both never appear at once.
                    dim_when(
                        di_disabled || !self.settings.hud_volume_enabled(),
                        self.target_row_desc(
                            "DynamicIslandReplaceVolumeOsd",
                            t,
                            Some("\u{E74F}"),
                            t_or("DynamicIslandReplaceVolumeOsd", "Replace Windows volume OSD"),
                            t_or(
                                "SettingDescDynamicIslandReplaceVolumeOsd",
                                "Intercept the volume keys so the Dynamic Island HUD replaces Windows' native volume overlay.",
                            ),
                            self.extra_bool_switch(
                                "sw-island-replace-volume-osd",
                                t,
                                "DynamicIslandReplaceVolumeOsd",
                                true,
                                cx,
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "HudBrightnessEnabled",
                            t,
                            Some("\u{E706}"),
                            loc::t("HudBrightnessEnabled"),
                            ios_switch(
                                "sw-hud-brightness",
                                t,
                                self.settings.hud_brightness_enabled(),
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.settings.hud_brightness_enabled();
                                    this.settings.set_hud_brightness_enabled(next);
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "HudCapsLockEnabled",
                            t,
                            Some("\u{E765}"),
                            loc::t("HudCapsLockEnabled"),
                            ios_switch(
                                "sw-hud-capslock",
                                t,
                                self.settings.hud_capslock_enabled(),
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.settings.hud_capslock_enabled();
                                    this.settings.set_hud_capslock_enabled(next);
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "HudKeyboardLangEnabled",
                            t,
                            Some("\u{E774}"),
                            loc::t("HudKeyboardLangEnabled"),
                            ios_switch(
                                "sw-hud-kbd-lang",
                                t,
                                self.settings.hud_keyboard_lang_enabled(),
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.settings.hud_keyboard_lang_enabled();
                                    this.settings.set_hud_keyboard_lang_enabled(next);
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "HudPowerEnabled",
                            t,
                            Some("\u{E850}"),
                            loc::t("HudPowerEnabled"),
                            ios_switch(
                                "sw-hud-power",
                                t,
                                self.settings.hud_power_enabled(),
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.settings.hud_power_enabled();
                                    this.settings.set_hud_power_enabled(next);
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "HudNetworkEnabled",
                            t,
                            Some("\u{E701}"),
                            loc::t("HudNetworkEnabled"),
                            ios_switch(
                                "sw-hud-network",
                                t,
                                self.settings.hud_network_enabled(),
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.settings.hud_network_enabled();
                                    this.settings.set_hud_network_enabled(next);
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "HudBluetoothEnabled",
                            t,
                            Some("\u{E702}"),
                            loc::t("HudBluetoothEnabled"),
                            ios_switch(
                                "sw-hud-bluetooth",
                                t,
                                self.settings.hud_bluetooth_enabled(),
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.settings.hud_bluetooth_enabled();
                                    this.settings.set_hud_bluetooth_enabled(next);
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row(
                            "HudDurationMs",
                            t,
                            Some("\u{E916}"),
                            loc::t("HudDurationMs"),
                            self.number_stepper_with_suffix(
                                "hud-duration-ms",
                                t,
                                self.settings.hud_duration_ms() as i32,
                                &loc::t("MillisecondsSuffix"),
                                600,
                                6000,
                                200,
                                |s| s.hud_duration_ms() as i32,
                                |s, value| s.set_hud_duration_ms(value.clamp(600, 6000) as u32),
                                cx,
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled,
                        self.target_row_desc(
                            "IslandNotificationsEnabled",
                            t,
                            Some("\u{EA8F}"),
                            loc::t("IslandNotificationsEnabled"),
                            loc::t("IslandNotificationsDesc"),
                            ios_switch(
                                "sw-island-notifications",
                                t,
                                self.settings.island_notifications_enabled(),
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.settings.island_notifications_enabled();
                                    this.settings.set_island_notifications_enabled(next);
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled || !self.settings.island_notifications_enabled(),
                        self.target_row(
                            "IslandNotificationsDuration",
                            t,
                            Some("\u{E916}"),
                            loc::t("IslandNotificationsDuration"),
                            self.number_stepper_with_suffix(
                                "island-notif-duration",
                                t,
                                self.settings.island_notifications_duration_ms() as i32,
                                &loc::t("MillisecondsSuffix"),
                                1500,
                                12_000,
                                500,
                                |s| s.island_notifications_duration_ms() as i32,
                                |s, value| {
                                    s.set_island_notifications_duration_ms(
                                        value.clamp(1500, 12_000) as u32,
                                    );
                                },
                                cx,
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        di_disabled || !self.settings.island_notifications_enabled(),
                        self.target_row(
                            "IslandNotificationsRespectFocus",
                            t,
                            Some("\u{E7C8}"),
                            loc::t("IslandNotificationsRespectFocus"),
                            ios_switch(
                                "sw-island-notif-focus",
                                t,
                                self.settings.island_notifications_respect_focus(),
                                cx.listener(|this, _, _, cx| {
                                    let next = !this.settings.island_notifications_respect_focus();
                                    this.settings.set_island_notifications_respect_focus(next);
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                ],
            )
            .into_any_element(),
        ];

        // The monitor preview uses the same saved manager keys as the live island.
        let mut position_rows = Vec::new();
        for (index, monitor) in monitors.iter().enumerate() {
            let device = monitor.device_name.clone();
            let key = device.clone();
            let width = 240.0_f32;
            let capsule = 60.0_f32;
            let monitor_width_dips = monitor.width() as f32 / monitor.dpi_scale.max(0.5);
            let ratio = self
                .settings
                .dynamic_island_horizontal_ratio(&key)
                .unwrap_or_else(|| {
                    self.settings
                        .dynamic_island_custom_position(&key)
                        .map_or(0.5, |(_, dx, _)| {
                            (dx / (monitor_width_dips * 0.75).max(1.0)).clamp(0.0, 1.0)
                        })
                });
            let enabled = !di_disabled && !self.settings.dynamic_island_follow_mouse();
            let mut targets = div().absolute().inset_0().flex();
            if enabled {
                for step in 0..=20 {
                    let target = step as f32 / 20.0;
                    let device = device.clone();
                    let key = key.clone();
                    let drag_device = device.clone();
                    let drag_key = key.clone();
                    targets = targets.child(
                        div()
                            .id(SharedString::from(format!("di-position-{index}-{step}")))
                            .flex_1()
                            .h_full()
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.settings
                                        .set_dynamic_island_horizontal_ratio(&key, &device, target);
                                    this.auto_save(cx);
                                }),
                            )
                            .on_mouse_move(cx.listener(
                                move |this, ev: &gpui::MouseMoveEvent, _, cx| {
                                    if ev.pressed_button == Some(MouseButton::Left)
                                        && this.settings.dynamic_island_horizontal_ratio(&drag_key)
                                            != Some(target)
                                    {
                                        this.settings.set_dynamic_island_horizontal_ratio(
                                            &drag_key,
                                            &drag_device,
                                            target,
                                        );
                                        this.auto_save(cx);
                                    }
                                },
                            )),
                    );
                }
            }
            let preview = div()
                .relative()
                .w(px(width))
                .h(px(128.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(rgba(t.border))
                .bg(rgba(t.surface_muted))
                .overflow_hidden()
                .child(
                    div()
                        .absolute()
                        .top(px(6.0))
                        .left(px(4.0 + (width - capsule - 8.0) * ratio))
                        .w(px(capsule))
                        .h(px(13.0))
                        .rounded(px(6.5))
                        .bg(rgba(t.text_primary)),
                )
                .child(
                    div()
                        .absolute()
                        .bottom(px(5.0))
                        .left(px(80.0))
                        .w(px(80.0))
                        .h(px(9.0))
                        .rounded(px(4.5))
                        .bg(rgba(t.separator)),
                )
                .child(targets);
            position_rows.push(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(device.clone())
                            .child(loc::t_fmt(
                                "OpacityPercent",
                                &[&format!("{:.0}", ratio * 100.0)],
                            )),
                    )
                    .child(preview)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .children(
                                [(0.0_f32, "Left"), (0.5, "Center"), (1.0, "Right")]
                                    .into_iter()
                                    .map(|(target, label)| {
                                        let key = key.clone();
                                        let device = device.clone();
                                        div()
                                            .id(SharedString::from(format!(
                                                "di-position-{index}-{label}"
                                            )))
                                            .px(px(9.0))
                                            .py(px(5.0))
                                            .rounded(px(6.0))
                                            .bg(rgba(t.surface_muted))
                                            .when(enabled, |row| {
                                                row.cursor_pointer().on_click(cx.listener(
                                                    move |this, _, _, cx| {
                                                        this.settings
                                                            .set_dynamic_island_horizontal_ratio(
                                                                &key, &device, target,
                                                            );
                                                        this.auto_save(cx);
                                                    },
                                                ))
                                            })
                                            .child(loc::t(label))
                                    }),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("di-position-reset-{index}")))
                                    .px(px(9.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(rgba(t.surface_muted))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.settings.clear_dynamic_island_custom_position(&key);
                                        this.auto_save(cx);
                                    }))
                                    .child(loc::t("Reset")),
                            ),
                    )
                    .into_any_element(),
            );
        }
        if !position_rows.is_empty() {
            cards.insert(
                1,
                section_card(t, loc::t("DynamicIslandHorizontalPosition"), position_rows)
                    .into_any_element(),
            );
        }

        let all_widgets: Vec<&'static widgets::WidgetDescriptor> =
            widgets::catalog_widgets().collect();
        let placed_ids_raw: Vec<String> = all_widgets
            .iter()
            .filter(|wd| {
                self.settings
                    .dynamic_island_placements
                    .keys()
                    .any(|k| dynamic_island::same_widget_id(k, wd.id))
            })
            .map(|wd| settings::canonical_widget_setting_id(wd.id))
            .collect();
        let saved_global_order = self
            .settings
            .dynamic_island_widget_orders
            .get(settings::DYNAMIC_ISLAND_ALL_DISPLAYS)
            .map(Vec::as_slice);
        let placed_order =
            dynamic_island::order_widgets(&placed_ids_raw, saved_global_order, None, &[]);

        let mut ordered_widgets: Vec<&'static widgets::WidgetDescriptor> =
            Vec::with_capacity(all_widgets.len());
        for pid in &placed_order {
            if let Some(&wd) = all_widgets
                .iter()
                .find(|wd| dynamic_island::same_widget_id(wd.id, pid))
            {
                ordered_widgets.push(wd);
            }
        }
        for &wd in &all_widgets {
            if !ordered_widgets
                .iter()
                .any(|existing| dynamic_island::same_widget_id(existing.id, wd.id))
            {
                ordered_widgets.push(wd);
            }
        }

        let mut placement_rows: Vec<AnyElement> = Vec::with_capacity(ordered_widgets.len());
        for (index, wd) in ordered_widgets.into_iter().enumerate() {
            let wid = wd.id;
            let current = self
                .settings
                .dynamic_island_placements
                .iter()
                .find(|(k, _)| dynamic_island::same_widget_id(k, wid))
                .map(|(_, v)| v.clone());
            let in_island = current.is_some();
            let placed_pos = placed_order
                .iter()
                .position(|id| dynamic_island::same_widget_id(id, wid));

            let choices = widget_placement_choices(&monitors);

            let dd_opts: Vec<DropdownOption> = choices
                .into_iter()
                .map(|(target, label)| {
                    let is_active = match (&current, &target) {
                        (None, None) => true,
                        (Some(cur), Some(tgt)) => cur.eq_ignore_ascii_case(tgt),
                        _ => false,
                    };
                    let entity = cx.entity().downgrade();
                    DropdownOption {
                        label: SharedString::from(label),
                        flag_path: None,
                        glyph: None,
                        selected: is_active,
                        on_select: std::rc::Rc::new(move |_win, app| {
                            let _ = entity.update(app, |this, cx| {
                                this.open_dropdown = None;
                                this.settings
                                    .dynamic_island_placements
                                    .retain(|k, _| !dynamic_island::same_widget_id(k, wid));
                                if let Some(ref dev) = target {
                                    this.settings.set_widget_enabled(wid, true);
                                    if wid == "media" {
                                        this.settings.show_media = true;
                                    } else if wid == "clipboard" {
                                        this.settings.set_clipboard_history_enabled(true);
                                    }
                                    let canonical = settings::canonical_widget_setting_id(wid);
                                    this.settings
                                        .dynamic_island_placements
                                        .insert(canonical, dev.clone());
                                }
                                this.auto_save(cx);
                            });
                        }),
                    }
                })
                .collect();

            let quick_switch = ios_switch(
                SharedString::from(format!("di-sw-{wid}")),
                t,
                in_island,
                cx.listener(move |this, _, _, cx| {
                    let currently_in = this
                        .settings
                        .dynamic_island_placements
                        .keys()
                        .any(|k| dynamic_island::same_widget_id(k, wid));
                    this.settings
                        .dynamic_island_placements
                        .retain(|k, _| !dynamic_island::same_widget_id(k, wid));
                    if !currently_in {
                        this.settings.set_widget_enabled(wid, true);
                        if wid == "media" {
                            this.settings.show_media = true;
                        } else if wid == "clipboard" {
                            this.settings.set_clipboard_history_enabled(true);
                        }
                        let canonical = settings::canonical_widget_setting_id(wid);
                        this.settings
                            .dynamic_island_placements
                            .insert(canonical, settings::DYNAMIC_ISLAND_ALL_DISPLAYS.to_owned());
                    }
                    this.auto_save(cx);
                }),
            );

            let mut control = div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(quick_switch)
                .child(self.make_dropdown(format!("di-place-{wid}"), t, dd_opts, cx));

            if let Some(pos) = placed_pos
                && placed_order.len() > 1
            {
                let order_up = placed_order.clone();
                let target_dev_up = current.clone();
                let order_down = placed_order.clone();
                let target_dev_down = current.clone();
                control = control
                    .child(button_with_state(
                        SharedString::from(format!("di-up-{wid}")),
                        t,
                        "▲",
                        ButtonVariant::Secondary,
                        pos > 0,
                        cx.listener(move |this, _, _, cx| {
                            let next = dynamic_island::move_widget(&order_up, wid, -1);
                            this.settings.dynamic_island_widget_orders.insert(
                                settings::DYNAMIC_ISLAND_ALL_DISPLAYS.to_owned(),
                                next.clone(),
                            );
                            if let Some(ref dev) = target_dev_up
                                && !dev.eq_ignore_ascii_case(settings::DYNAMIC_ISLAND_ALL_DISPLAYS)
                            {
                                this.settings
                                    .dynamic_island_widget_orders
                                    .insert(dev.clone(), next);
                            }
                            this.auto_save(cx);
                        }),
                    ))
                    .child(button_with_state(
                        SharedString::from(format!("di-down-{wid}")),
                        t,
                        "▼",
                        ButtonVariant::Secondary,
                        pos + 1 < placed_order.len(),
                        cx.listener(move |this, _, _, cx| {
                            let next = dynamic_island::move_widget(&order_down, wid, 1);
                            this.settings.dynamic_island_widget_orders.insert(
                                settings::DYNAMIC_ISLAND_ALL_DISPLAYS.to_owned(),
                                next.clone(),
                            );
                            if let Some(ref dev) = target_dev_down
                                && !dev.eq_ignore_ascii_case(settings::DYNAMIC_ISLAND_ALL_DISPLAYS)
                            {
                                this.settings
                                    .dynamic_island_widget_orders
                                    .insert(dev.clone(), next);
                            }
                            this.auto_save(cx);
                        }),
                    ));
            }

            placement_rows.push(if index == 0 {
                // The catalog entry for this section targets its first widget row.
                self.target_row_desc(
                    "DynamicIslandWidgetLocation",
                    t,
                    Some(widget_glyph(wid)),
                    widgets::widget_name(wid),
                    loc::t("DynamicIslandShowInIsland"),
                    control,
                )
            } else {
                setting_row_desc(
                    t,
                    Some(widget_glyph(wid)),
                    widgets::widget_name(wid),
                    loc::t("SettingDescDynamicIslandWidgetToggle"),
                    control,
                )
                .into_any_element()
            });
        }

        cards.push(
            section_card(t, loc::t("DynamicIslandWidgetLocation"), placement_rows)
                .into_any_element(),
        );
        cards
    }
}
