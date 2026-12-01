// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
use crate::ui::settings::*;

impl SettingsView {
    pub(crate) fn render_dynamic_island(
        &self,
        t: &UiTheme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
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
        vec![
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
                        setting_row_desc(
                            t,
                            Some("\u{E7F4}"),
                            loc::t("SectionDisplays"),
                            loc::t("SettingsPageDisplaysDescription"),
                            button(
                                "di-open-displays",
                                t,
                                loc::t("DisplayOpenSettings"),
                                ButtonVariant::Secondary,
                                cx.listener(|this, _, _, cx| {
                                    this.open_dropdown = None;
                                    this.page = SettingsPage::Displays;
                                    this.display_monitors = win32::enumerate_monitors();
                                    this.highlight_row = None;
                                    this.scroll_anchor = None;
                                    this.scroll_handle.set_offset(gpui::point(px(0.0), px(0.0)));
                                    cx.notify();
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
        ]
    }
}
