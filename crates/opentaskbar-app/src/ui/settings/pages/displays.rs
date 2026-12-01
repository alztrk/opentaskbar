// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
use crate::dock::dynamic_island::{
    is_dynamic_island_active_on_monitor, resolve_dynamic_island_displays,
};
use crate::dock::layout::effective_edge;
use crate::dock::{main_dock_monitor_index, monitor_matches_target, resolve_dock_monitors};
use crate::platform::win32::MonitorInfo;
use crate::ui::components::{CONTROL_RADIUS, ROW_INSET};
use crate::ui::settings::*;
use opentaskbar_core::settings::DockEdge;

const PREVIEW_CANVAS_H: f32 = 224.0;
const PREVIEW_PADDING: f32 = 16.0;
const PREVIEW_MIN_TILE_W: f32 = 96.0;
const PREVIEW_MIN_TILE_H: f32 = 64.0;
const ISLAND_TRACK_INSET: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MonitorDockRole {
    Main,
    Mirrored,
    Secondary,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonitorPreviewRect {
    pub index: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone)]
struct IslandCapsuleDrag {
    device: String,
    capsule_w: f32,
}

/// Resolves the effective dock role of `monitor` using the authoritative runtime policy.
pub fn monitor_dock_role(
    monitor: &MonitorInfo,
    all_monitors: &[MonitorInfo],
    settings: &DockSettings,
) -> MonitorDockRole {
    let resolved = resolve_dock_monitors(all_monitors, settings);
    match resolved
        .iter()
        .find(|(candidate, _)| monitor_matches_target(candidate, &monitor.device_name))
    {
        Some((_, true)) => MonitorDockRole::Main,
        Some((_, false)) if settings.mirror_main_dock => MonitorDockRole::Mirrored,
        Some((_, false)) => MonitorDockRole::Secondary,
        None => MonitorDockRole::None,
    }
}

/// Resolves which monitor is currently selected in the Displays UI.
/// Falls back to the main dock monitor when no selection exists or the previously
/// selected monitor was disconnected, without mutating `settings.target_display`.
pub fn resolve_selected_display_index(
    selected: Option<&str>,
    monitors: &[MonitorInfo],
    settings: &DockSettings,
) -> Option<usize> {
    if monitors.is_empty() {
        return None;
    }
    selected
        .filter(|target| !target.trim().is_empty())
        .and_then(|target| {
            monitors
                .iter()
                .position(|mon| monitor_matches_target(mon, target))
        })
        .or_else(|| main_dock_monitor_index(monitors, settings))
}

/// Returns the saved `target_display` label when it points to a currently disconnected monitor.
pub fn saved_target_disconnected(
    monitors: &[MonitorInfo],
    settings: &DockSettings,
) -> Option<String> {
    let saved = settings
        .target_display
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())?;
    if monitors
        .iter()
        .any(|mon| monitor_matches_target(mon, saved))
    {
        return None;
    }
    let short = saved.trim_start_matches(r"\\.\").trim();
    Some(if short.is_empty() {
        saved.to_owned()
    } else {
        short.to_owned()
    })
}

/// Normalizes real Windows monitor bounds (including negative coordinates, portrait
/// orientations, stacked layouts, and mixed aspect ratios) into responsive preview rects.
pub fn compute_monitor_layout(
    monitors: &[MonitorInfo],
    canvas_w: f32,
    canvas_h: f32,
) -> Vec<MonitorPreviewRect> {
    if monitors.is_empty()
        || !canvas_w.is_finite()
        || !canvas_h.is_finite()
        || canvas_w <= 0.0
        || canvas_h <= 0.0
    {
        return Vec::new();
    }

    let min_x = monitors.iter().map(|m| m.left).min().unwrap_or(0) as f32;
    let min_y = monitors.iter().map(|m| m.top).min().unwrap_or(0) as f32;
    let max_x = monitors
        .iter()
        .map(|m| m.left + m.width())
        .max()
        .unwrap_or(1) as f32;
    let max_y = monitors
        .iter()
        .map(|m| m.top + m.height())
        .max()
        .unwrap_or(1) as f32;

    let bbox_w = (max_x - min_x).max(1.0);
    let bbox_h = (max_y - min_y).max(1.0);
    let inner_w = (canvas_w - PREVIEW_PADDING * 2.0).max(1.0);
    let inner_h = (canvas_h - PREVIEW_PADDING * 2.0).max(1.0);

    // Keep a single display comfortably proportioned rather than stretching wall-to-wall.
    let target_w = if monitors.len() == 1 {
        inner_w.min(320.0)
    } else {
        inner_w
    };
    let scale = (target_w / bbox_w).min(inner_h / bbox_h);
    let scaled_w = bbox_w * scale;
    let scaled_h = bbox_h * scale;
    let offset_x = (canvas_w - scaled_w) * 0.5;
    let offset_y = (canvas_h - scaled_h) * 0.5;

    let min_tile_w = PREVIEW_MIN_TILE_W.min(inner_w);
    let min_tile_h = PREVIEW_MIN_TILE_H.min(inner_h);

    monitors
        .iter()
        .enumerate()
        .map(|(index, mon)| {
            let raw_w = (mon.width() as f32 * scale).max(min_tile_w).min(inner_w);
            let raw_h = (mon.height() as f32 * scale).max(min_tile_h).min(inner_h);
            let raw_x = offset_x + (mon.left as f32 - min_x) * scale;
            let raw_y = offset_y + (mon.top as f32 - min_y) * scale;
            let max_left = (canvas_w - PREVIEW_PADDING - raw_w).max(PREVIEW_PADDING);
            let max_top = (canvas_h - PREVIEW_PADDING - raw_h).max(PREVIEW_PADDING);
            MonitorPreviewRect {
                index,
                x: raw_x.clamp(PREVIEW_PADDING, max_left),
                y: raw_y.clamp(PREVIEW_PADDING, max_top),
                width: raw_w,
                height: raw_h,
            }
        })
        .collect()
}

/// Computes the effective normalized horizontal position (`0.0..=1.0`) of the Dynamic Island
/// on `monitor`, preserving legacy `dx_dips` offset compatibility when no ratio is stored.
pub fn effective_island_horizontal_ratio(settings: &DockSettings, monitor: &MonitorInfo) -> f32 {
    settings
        .dynamic_island_horizontal_ratio(&monitor.device_name)
        .unwrap_or_else(|| {
            let monitor_width_dips = monitor.width() as f32 / monitor.dpi_scale.max(0.5);
            settings
                .dynamic_island_custom_position(&monitor.device_name)
                .map_or(0.5, |(_, dx, _)| {
                    (dx / (monitor_width_dips * 0.75).max(1.0)).clamp(0.0, 1.0)
                })
        })
}

/// Maps a pointer x-coordinate inside a monitor preview track to a quantized `0.0..=1.0`
/// Dynamic Island horizontal ratio, taking the capsule width and edge insets into account.
pub fn island_drag_ratio_from_pointer(
    pointer_x: f32,
    track_w: f32,
    capsule_w: f32,
    inset: f32,
) -> f32 {
    if !pointer_x.is_finite()
        || !track_w.is_finite()
        || !capsule_w.is_finite()
        || !inset.is_finite()
    {
        return 0.5;
    }
    let usable = (track_w - capsule_w - inset * 2.0).max(1.0);
    let raw = ((pointer_x - inset - capsule_w * 0.5) / usable).clamp(0.0, 1.0);
    (raw * 100.0).round() / 100.0
}

fn preview_capsule_width(tile_w: f32) -> f32 {
    (tile_w * 0.30)
        .clamp(26.0, 68.0)
        .min((tile_w - 16.0).max(16.0))
}

impl SettingsView {
    pub(crate) fn render_displays(
        &self,
        t: &UiTheme,
        content_width: f32,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let monitors = &self.display_monitors;
        let single_monitor = monitors.len() <= 1;
        let di_disabled = !self.settings.dynamic_island_enable;
        let follow_mouse = self.settings.dynamic_island_follow_mouse();
        let selected_idx = resolve_selected_display_index(
            self.selected_display.as_deref(),
            monitors,
            &self.settings,
        );

        let focus_filter = self.settings.focus_mode;
        let show_focus_widgets = self.settings.dynamic_island_show_focus_widgets();
        let active_widget_ids: Vec<String> = widgets::active_widgets(&self.settings)
            .into_iter()
            .map(|w| w.id.to_owned())
            .filter(|id| !focus_filter || (show_focus_widgets && is_focus_mode_widget_id(id)))
            .collect();
        let island_displays =
            resolve_dynamic_island_displays(monitors, &self.settings, &active_widget_ids);

        let canvas_w = (content_width - ROW_INSET * 2.0).clamp(280.0, 760.0);
        let rects = compute_monitor_layout(monitors, canvas_w, PREVIEW_CANVAS_H);
        let dock_edge = effective_edge(&self.settings);

        let mut canvas = div()
            .relative()
            .w_full()
            .h(px(PREVIEW_CANVAS_H))
            .rounded(px(10.0))
            .border_1()
            .border_color(rgba(t.border))
            .bg(rgba(t.surface_muted))
            .overflow_hidden();

        let monitor_devices: Vec<String> = monitors.iter().map(|m| m.device_name.clone()).collect();
        for rect in rects {
            let mon = &monitors[rect.index];
            let is_selected = selected_idx == Some(rect.index);
            let dock_role = monitor_dock_role(mon, monitors, &self.settings);
            let island_active = if follow_mouse {
                !di_disabled
            } else {
                island_displays
                    .iter()
                    .any(|(candidate, _)| monitor_matches_target(candidate, &mon.device_name))
            };
            let ratio = effective_island_horizontal_ratio(&self.settings, mon);
            let capsule_w = preview_capsule_width(rect.width);
            let capsule_left = ISLAND_TRACK_INSET
                + (rect.width - capsule_w - ISLAND_TRACK_INSET * 2.0).max(0.0) * ratio;
            let island_drag_enabled = !di_disabled && !follow_mouse && island_active;

            let device = mon.device_name.clone();
            let select_device = device.clone();
            let prev_device = monitor_devices
                .get(if rect.index == 0 {
                    monitor_devices.len().saturating_sub(1)
                } else {
                    rect.index - 1
                })
                .cloned();
            let next_device = monitor_devices
                .get((rect.index + 1) % monitor_devices.len().max(1))
                .cloned();
            let key_device = device.clone();

            let mut tile = div()
                .id(SharedString::from(format!("display-tile-{}", rect.index)))
                .absolute()
                .left(px(rect.x))
                .top(px(rect.y))
                .w(px(rect.width))
                .h(px(rect.height))
                .rounded(px(9.0))
                .bg(rgba(if is_selected {
                    t.accent_soft
                } else {
                    t.surface
                }))
                .border_color(rgba(if is_selected { t.accent } else { t.border }))
                .when(is_selected, gpui::Styled::border_2)
                .when(!is_selected, gpui::Styled::border_1)
                .overflow_hidden()
                .cursor_pointer()
                .tab_index(0)
                .focus({
                    let ring = t.accent;
                    move |style| style.border_color(rgba(ring))
                })
                .hover({
                    let hover_border = if is_selected { t.accent } else { t.line_strong };
                    move |style| style.border_color(rgba(hover_border))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected_display = Some(select_device.clone());
                    cx.notify();
                }))
                .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, _, cx| {
                    match ev.keystroke.key.as_str() {
                        "enter" | "space" => {
                            this.selected_display = Some(key_device.clone());
                            cx.notify();
                            cx.stop_propagation();
                        }
                        "left" | "up" => {
                            if let Some(ref prev) = prev_device {
                                this.selected_display = Some(prev.clone());
                                cx.notify();
                                cx.stop_propagation();
                            }
                        }
                        "right" | "down" => {
                            if let Some(ref next) = next_device {
                                this.selected_display = Some(next.clone());
                                cx.notify();
                                cx.stop_propagation();
                            }
                        }
                        _ => {}
                    }
                }));

            // Dynamic Island visual indicator + interactive drag track along the top edge.
            if island_active {
                let mut track = div()
                    .id(SharedString::from(format!(
                        "display-island-track-{}",
                        rect.index
                    )))
                    .absolute()
                    .top(px(0.0))
                    .left(px(0.0))
                    .right(px(0.0))
                    .h(px(22.0))
                    // Subtle center alignment tick.
                    .child(
                        div()
                            .absolute()
                            .top(px(0.0))
                            .left(px(rect.width * 0.5 - 0.5))
                            .w(px(1.0))
                            .h(px(14.0))
                            .bg(rgba(t.separator)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(5.0))
                            .left(px(capsule_left))
                            .w(px(capsule_w))
                            .h(px(8.0))
                            .rounded(px(4.0))
                            .bg(rgba(if follow_mouse {
                                t.line_strong
                            } else {
                                t.accent
                            })),
                    );

                if island_drag_enabled {
                    let drag_device = device.clone();
                    let drag_payload = IslandCapsuleDrag {
                        device: device.clone(),
                        capsule_w,
                    };
                    let mut cells = div().absolute().inset_0().flex();
                    for step in 0..=20 {
                        let target = step as f32 / 20.0;
                        let click_device = device.clone();
                        cells = cells.child(
                            div()
                                .id(SharedString::from(format!(
                                    "display-island-step-{}-{step}",
                                    rect.index
                                )))
                                .flex_1()
                                .h_full()
                                .cursor_ew_resize()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.selected_display = Some(click_device.clone());
                                        if this
                                            .settings
                                            .dynamic_island_horizontal_ratio(&click_device)
                                            != Some(target)
                                        {
                                            this.settings.set_dynamic_island_horizontal_ratio(
                                                &click_device,
                                                &click_device,
                                                target,
                                            );
                                            this.auto_save(cx);
                                        } else {
                                            cx.notify();
                                        }
                                        cx.stop_propagation();
                                    }),
                                ),
                        );
                    }
                    track = track
                        .cursor_ew_resize()
                        .child(cells)
                        .on_drag(drag_payload, |_, _, _, cx| cx.new(|_| gpui::Empty))
                        .on_drag_move::<IslandCapsuleDrag>(cx.listener(
                            move |this, ev: &gpui::DragMoveEvent<IslandCapsuleDrag>, _, cx| {
                                let payload = ev.drag(cx);
                                if !payload.device.eq_ignore_ascii_case(&drag_device) {
                                    return;
                                }
                                let track_w = f32::from(ev.bounds.size.width).max(1.0);
                                let pointer_x = f32::from(ev.event.position.x - ev.bounds.origin.x);
                                let next = island_drag_ratio_from_pointer(
                                    pointer_x,
                                    track_w,
                                    payload.capsule_w,
                                    ISLAND_TRACK_INSET,
                                );
                                this.selected_display = Some(drag_device.clone());
                                if this
                                    .settings
                                    .dynamic_island_horizontal_ratio(&drag_device)
                                    .is_none_or(|cur| (cur - next).abs() >= 0.005)
                                {
                                    this.settings.set_dynamic_island_horizontal_ratio(
                                        &drag_device,
                                        &drag_device,
                                        next,
                                    );
                                    this.auto_save(cx);
                                }
                            },
                        ));
                }
                tile = tile.child(track);
            }

            // Effective Dock bar indicator matching `dock_edge` and `dock_role`.
            if dock_role != MonitorDockRole::None {
                let dock_color = match dock_role {
                    MonitorDockRole::Main => t.accent,
                    MonitorDockRole::Mirrored => (t.accent & 0xffff_ff00) | 0x8c,
                    MonitorDockRole::Secondary => t.line_strong,
                    MonitorDockRole::None => 0,
                };
                let dock_bar = match dock_edge {
                    DockEdge::Bottom => {
                        let bar_w = (rect.width * 0.52).clamp(28.0, 96.0);
                        div()
                            .absolute()
                            .bottom(px(5.0))
                            .left(px((rect.width - bar_w) * 0.5))
                            .w(px(bar_w))
                            .h(px(6.0))
                            .rounded(px(3.0))
                            .bg(rgba(dock_color))
                    }
                    DockEdge::Left => {
                        let bar_h = (rect.height * 0.52).clamp(24.0, 76.0);
                        div()
                            .absolute()
                            .left(px(5.0))
                            .top(px((rect.height - bar_h) * 0.5))
                            .w(px(6.0))
                            .h(px(bar_h))
                            .rounded(px(3.0))
                            .bg(rgba(dock_color))
                    }
                    DockEdge::Right => {
                        let bar_h = (rect.height * 0.52).clamp(24.0, 76.0);
                        div()
                            .absolute()
                            .right(px(5.0))
                            .top(px((rect.height - bar_h) * 0.5))
                            .w(px(6.0))
                            .h(px(bar_h))
                            .rounded(px(3.0))
                            .bg(rgba(dock_color))
                    }
                };
                tile = tile.child(dock_bar);
            }

            // Center label: monitor number, device label, resolution, and concise role markers.
            let dpi_pct = (mon.dpi_scale * 100.0).round() as i32;
            let meta_line = if dpi_pct != 100 {
                format!("{}×{} · {}%", mon.width(), mon.height(), dpi_pct)
            } else {
                format!("{}×{}", mon.width(), mon.height())
            };
            let mut center = div()
                .w_full()
                .h_full()
                .px(px(8.0))
                .pt(px(18.0))
                .pb(px(14.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(fonts::scaled_size(12.0)))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgba(t.text_primary))
                        .truncate()
                        .child(format!("{} · {}", rect.index + 1, mon.display_label())),
                )
                .child(
                    div()
                        .text_size(px(fonts::scaled_size(10.5)))
                        .text_color(rgba(t.text_secondary))
                        .truncate()
                        .child(meta_line),
                );

            if rect.height >= 88.0 {
                let mut tags = div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(px(4.0))
                    .mt(px(2.0));
                let mut has_tag = false;
                if mon.is_primary {
                    has_tag = true;
                    tags = tags.child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(rgba(t.surface_muted))
                            .border_1()
                            .border_color(rgba(t.border))
                            .text_size(px(fonts::scaled_size(9.5)))
                            .text_color(rgba(t.text_secondary))
                            .child(loc::t("TargetDisplayPrimary")),
                    );
                }
                if dock_role == MonitorDockRole::Main {
                    has_tag = true;
                    tags = tags.child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(rgba(t.accent))
                            .text_size(px(fonts::scaled_size(9.5)))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgba(t.accent_fg))
                            .child(loc::t("DisplayMainDockBadge")),
                    );
                }
                if has_tag {
                    center = center.child(tags);
                }
            }

            tile = tile.child(center);
            canvas = canvas.child(tile);
        }

        let layout_row = div()
            .w_full()
            .px(px(ROW_INSET))
            .py(px(14.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(fonts::scaled_size(12.0)))
                            .text_color(rgba(t.text_secondary))
                            .child(if single_monitor {
                                loc::t("DisplaySingleMonitorHint")
                            } else {
                                loc::t("SettingsPageDisplaysDescription")
                            }),
                    )
                    .child(button(
                        "displays-refresh",
                        t,
                        loc::t("WirelessBatteryRefresh"),
                        ButtonVariant::Secondary,
                        cx.listener(|this, _, _, cx| {
                            this.display_monitors = win32::enumerate_monitors();
                            cx.notify();
                        }),
                    )),
            )
            .child(canvas)
            .into_any_element();

        let mut cards = vec![
            section_card(t, loc::t("DisplayLayoutHeading"), vec![layout_row]).into_any_element(),
        ];

        // Section 2: Selected Display Settings (single panel reflecting the selected monitor).
        if let Some(idx) = selected_idx
            && let Some(sel) = monitors.get(idx)
        {
            let sel_device = sel.device_name.clone();
            let sel_dock_role = monitor_dock_role(sel, monitors, &self.settings);
            let sel_dpi = (sel.dpi_scale * 100.0).round() as i32;
            let sel_summary = format!(
                "{} · {} ({}×{}, {}%)",
                idx + 1,
                sel.display_label(),
                sel.width(),
                sel.height(),
                sel_dpi
            );

            let explicit_target = self
                .settings
                .target_display
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty());
            let already_main = sel_dock_role == MonitorDockRole::Main
                && (explicit_target.is_some_and(|saved| monitor_matches_target(sel, saved))
                    || (explicit_target.is_none() && sel.is_primary));
            let can_set_main = !already_main;
            let set_main_device = sel_device.clone();

            let mut target_controls = div().flex().items_center().gap(px(8.0)).flex_shrink_0();
            if explicit_target.is_some() {
                target_controls = target_controls.child(button(
                    "display-follow-primary",
                    t,
                    loc::t("DisplayFollowPrimary"),
                    ButtonVariant::Secondary,
                    cx.listener(|this, _, _, cx| {
                        this.settings.target_display = None;
                        this.auto_save(cx);
                    }),
                ));
            }
            target_controls = target_controls.child(button_with_state(
                "display-set-main-dock",
                t,
                if already_main {
                    loc::t("DisplayMainDockBadge")
                } else {
                    loc::t("DisplaySetMainDock")
                },
                if can_set_main {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                can_set_main,
                cx.listener(move |this, _, _, cx| {
                    this.settings.target_display = Some(set_main_device.clone());
                    this.auto_save(cx);
                }),
            ));

            let mut selected_rows: Vec<AnyElement> = vec![
                div()
                    .w_full()
                    .px(px(ROW_INSET))
                    .py(px(12.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .min_w_0()
                            .child(icon_glyph("\u{E7F4}", 15.0, t.accent))
                            .child(
                                div()
                                    .text_size(px(fonts::scaled_size(13.0)))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgba(t.text_primary))
                                    .child(sel_summary),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(sel.is_primary, |row| {
                                row.child(badge(t, loc::t("TargetDisplayPrimary"), false))
                            })
                            .when(sel_dock_role == MonitorDockRole::Main, |row| {
                                row.child(badge(t, loc::t("DisplayMainDockBadge"), true))
                            }),
                    )
                    .into_any_element(),
            ];

            if let Some(disconnected_name) = saved_target_disconnected(monitors, &self.settings) {
                selected_rows.push(
                    div()
                        .w_full()
                        .px(px(ROW_INSET))
                        .py(px(10.0))
                        .text_size(px(fonts::scaled_size(12.0)))
                        .text_color(rgba(t.text_secondary))
                        .child(loc::t_fmt("DisplayDisconnectedNote", &[&disconnected_name]))
                        .into_any_element(),
                );
            }

            selected_rows.push(self.target_row_desc(
                "TargetDisplay",
                t,
                Some("\u{E7F4}"),
                loc::t("TargetDisplay"),
                loc::t("TargetDisplayDescription"),
                target_controls,
            ));

            // Per-monitor Dynamic Island enabled toggle (separate from widget placement).
            let sel_island_active =
                is_dynamic_island_active_on_monitor(monitors, &self.settings, &sel_device);
            let island_toggle_enabled = !di_disabled && !follow_mouse;
            let toggle_device = sel_device.clone();
            selected_rows.push(
                dim_when(
                    !island_toggle_enabled,
                    setting_row_desc(
                        t,
                        Some("\u{E8A1}"),
                        loc::t("DisplayIslandEnabled"),
                        loc::t("DisplayIslandEnabledDesc"),
                        ios_switch(
                            "display-island-enabled",
                            t,
                            sel_island_active,
                            cx.listener(move |this, _, _, cx| {
                                if !this.settings.dynamic_island_enable
                                    || this.settings.dynamic_island_follow_mouse()
                                {
                                    return;
                                }
                                let next = !is_dynamic_island_active_on_monitor(
                                    &this.display_monitors,
                                    &this.settings,
                                    &toggle_device,
                                );
                                this.settings
                                    .set_dynamic_island_display_enabled(&toggle_device, next);
                                this.auto_save(cx);
                            }),
                        ),
                    ),
                )
                .into_any_element(),
            );

            // Dynamic Island horizontal position presets + percentage readout + reset.
            let sel_ratio = effective_island_horizontal_ratio(&self.settings, sel);
            let pos_enabled = island_toggle_enabled && sel_island_active;
            let segmented = div()
                .flex()
                .items_center()
                .gap(px(4.0))
                .p(px(3.0))
                .rounded(px(CONTROL_RADIUS + 2.0))
                .bg(rgba(t.surface_muted))
                .border_1()
                .border_color(rgba(t.border))
                .children(
                    [(0.0_f32, "Left"), (0.5, "Center"), (1.0, "Right")]
                        .into_iter()
                        .map(|(target, label)| {
                            let preset_device = sel_device.clone();
                            let active = (sel_ratio - target).abs() < 0.025;
                            let hover_bg = if active {
                                t.accent_hover
                            } else {
                                t.surface_hover
                            };
                            let hover_fg = if active { t.accent_fg } else { t.text_primary };
                            div()
                                .id(SharedString::from(format!("display-island-preset-{label}")))
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(CONTROL_RADIUS))
                                .text_size(px(fonts::scaled_size(12.0)))
                                .font_weight(if active {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::MEDIUM
                                })
                                .bg(rgba(if active { t.accent } else { 0x0000_0000 }))
                                .text_color(rgba(if active {
                                    t.accent_fg
                                } else {
                                    t.text_secondary
                                }))
                                .when(pos_enabled, |btn| {
                                    btn.cursor_pointer()
                                        .hover(move |s| {
                                            s.bg(rgba(hover_bg)).text_color(rgba(hover_fg))
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.settings.set_dynamic_island_horizontal_ratio(
                                                &preset_device,
                                                &preset_device,
                                                target,
                                            );
                                            this.auto_save(cx);
                                        }))
                                })
                                .child(loc::t(label))
                        }),
                );

            let reset_device = sel_device.clone();
            let pos_controls = div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(badge(
                    t,
                    loc::t_fmt("OpacityPercent", &[&format!("{:.0}", sel_ratio * 100.0)]),
                    false,
                ))
                .child(segmented)
                .child(button_with_state(
                    "display-island-reset",
                    t,
                    loc::t("Reset"),
                    ButtonVariant::Secondary,
                    pos_enabled,
                    cx.listener(move |this, _, _, cx| {
                        this.settings
                            .clear_dynamic_island_custom_position(&reset_device);
                        this.auto_save(cx);
                    }),
                ));

            selected_rows.push(
                dim_when(
                    !pos_enabled,
                    self.target_row_desc(
                        "DynamicIslandHorizontalPosition",
                        t,
                        Some("\u{E745}"),
                        loc::t("DynamicIslandHorizontalPosition"),
                        if follow_mouse {
                            loc::t("SettingDescDynamicIslandFollowMouse")
                        } else {
                            loc::t("DisplayIslandPositionDesc")
                        },
                        pos_controls,
                    ),
                )
                .into_any_element(),
            );

            // Per-display Dynamic Island widget placements (reuses the single shared placement model).
            let active_widgets = widgets::active_widgets(&self.settings);
            if !active_widgets.is_empty() {
                let mut widget_rows = div()
                    .w_full()
                    .px(px(ROW_INSET))
                    .py(px(12.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(fonts::scaled_size(13.0)))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgba(t.text_primary))
                                    .child(loc::t("DisplayIslandWidgets")),
                            )
                            .child(
                                div()
                                    .text_size(px(fonts::scaled_size(11.5)))
                                    .text_color(rgba(t.text_secondary))
                                    .child(loc::t("DisplayIslandWidgetsDesc")),
                            ),
                    );

                for widget in active_widgets {
                    let wid = widget.id;
                    let current_placement = self
                        .settings
                        .dynamic_island_placements
                        .iter()
                        .find(|(k, _)| dynamic_island::same_widget_id(k, wid))
                        .map(|(_, v)| v.clone());
                    let choices = widget_placement_choices(monitors);
                    let opts: Vec<DropdownOption> = choices
                        .into_iter()
                        .map(|(target, label)| {
                            let selected = match (&current_placement, &target) {
                                (None, None) => true,
                                (Some(cur), Some(tgt)) => cur.eq_ignore_ascii_case(tgt),
                                _ => false,
                            };
                            let entity = cx.entity().downgrade();
                            DropdownOption {
                                label: SharedString::from(label),
                                flag_path: None,
                                glyph: None,
                                selected,
                                on_select: std::rc::Rc::new(move |_win, app| {
                                    let _ = entity.update(app, |this, cx| {
                                        this.open_dropdown = None;
                                        if !apply_widget_island_placement(
                                            &mut this.settings,
                                            wid,
                                            target.as_deref(),
                                        ) {
                                            cx.notify();
                                            return;
                                        }
                                        this.auto_save(cx);
                                    });
                                }),
                            }
                        })
                        .collect();

                    widget_rows = widget_rows.child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .min_w_0()
                                    .child(icon_glyph(widget_glyph(wid), 14.0, t.text_secondary))
                                    .child(
                                        div()
                                            .text_size(px(fonts::scaled_size(12.5)))
                                            .text_color(rgba(t.text_primary))
                                            .truncate()
                                            .child(widgets::widget_name(wid)),
                                    ),
                            )
                            .child(self.make_dropdown(
                                format!("display-widget-place-{wid}"),
                                t,
                                opts,
                                cx,
                            )),
                    );
                }

                selected_rows.push(dim_when(di_disabled, widget_rows).into_any_element());
            }

            cards.push(
                section_card(t, loc::t("DisplaySelectedHeading"), selected_rows).into_any_element(),
            );
        }

        // Section 3: General Dock Display Behavior (moved from Dock page).
        let multi_dock_enabled = !single_monitor && self.settings.show_on_all_monitors;
        let secondary_controls_enabled = multi_dock_enabled && !self.settings.mirror_main_dock;
        let secondary_apps_dd = self.enum_dropdown(
            "dock-secondary-apps",
            t,
            vec![
                (
                    loc::t("SecondaryAppsCurrent"),
                    SecondaryAppScope::CurrentMonitorOnly,
                ),
                (loc::t("SecondaryAppsAll"), SecondaryAppScope::AllMonitors),
            ],
            self.settings.secondary_apps,
            move |this, scope, cx| {
                if !secondary_controls_enabled {
                    return;
                }
                this.settings.secondary_apps = scope;
                this.auto_save(cx);
            },
            cx,
        );

        cards.push(
            section_card(
                t,
                loc::t("DisplayDockBehaviorHeading"),
                vec![
                    dim_when(
                        single_monitor,
                        self.target_row_desc(
                            "AllMonitors",
                            t,
                            Some("\u{E7F4}"),
                            loc::t("AllMonitors"),
                            loc::t("AllMonitorsDescription"),
                            ios_switch(
                                "sw-allmon",
                                t,
                                self.settings.show_on_all_monitors,
                                cx.listener(move |this, _, _, cx| {
                                    if single_monitor {
                                        return;
                                    }
                                    this.settings.show_on_all_monitors =
                                        !this.settings.show_on_all_monitors;
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        !multi_dock_enabled,
                        self.target_row_desc(
                            "MirrorMainDock",
                            t,
                            Some("\u{E7F4}"),
                            loc::t("MirrorMainDock"),
                            loc::t("MirrorMainDockDescription"),
                            ios_switch(
                                "sw-mirror-dock",
                                t,
                                self.settings.mirror_main_dock,
                                cx.listener(move |this, _, _, cx| {
                                    if !multi_dock_enabled {
                                        return;
                                    }
                                    this.settings.mirror_main_dock =
                                        !this.settings.mirror_main_dock;
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        !secondary_controls_enabled,
                        self.target_row_desc(
                            "SecondaryApps",
                            t,
                            Some("\u{E7C4}"),
                            loc::t("SecondaryApps"),
                            loc::t("SecondaryAppsDescription"),
                            secondary_apps_dd,
                        ),
                    )
                    .into_any_element(),
                    dim_when(
                        !secondary_controls_enabled,
                        self.target_row_desc(
                            "SecondaryWidgets",
                            t,
                            Some("\u{E74C}"),
                            loc::t("SecondaryWidgets"),
                            loc::t("SecondaryWidgetsDescription"),
                            ios_switch(
                                "sw-secondary-widgets",
                                t,
                                self.settings.secondary_widgets,
                                cx.listener(move |this, _, _, cx| {
                                    if !secondary_controls_enabled {
                                        return;
                                    }
                                    this.settings.secondary_widgets =
                                        !this.settings.secondary_widgets;
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                ],
            )
            .into_any_element(),
        );

        // Section 4: General Dynamic Island Display Behavior (moved from Dynamic Island page).
        let follow_mouse_enabled = !di_disabled && !single_monitor;
        cards.push(
            section_card(
                t,
                loc::t("DisplayIslandBehaviorHeading"),
                vec![
                    dim_when(
                        !follow_mouse_enabled,
                        self.target_row(
                            "DynamicIslandFollowMouse",
                            t,
                            Some("\u{E962}"),
                            loc::t("DynamicIslandFollowMouse"),
                            ios_switch(
                                "di-follow-mouse",
                                t,
                                follow_mouse,
                                cx.listener(move |this, _, _, cx| {
                                    if !follow_mouse_enabled {
                                        return;
                                    }
                                    let next = !this.settings.dynamic_island_follow_mouse();
                                    this.settings.set_dynamic_island_follow_mouse(next);
                                    this.auto_save(cx);
                                }),
                            ),
                        ),
                    )
                    .into_any_element(),
                ],
            )
            .into_any_element(),
        );

        cards
    }
}

fn is_focus_mode_widget_id(id: &str) -> bool {
    matches!(
        opentaskbar_core::settings::canonical_widget_setting_id(id)
            .to_ascii_lowercase()
            .as_str(),
        "clock" | "focus"
    )
}
