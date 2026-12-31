//! Direct2D painters for the System & Controls Dynamic Island cards and compact pills.
// Direct2D drawing is FFI; every call runs inside `DcompEngine::draw_surface`.
#![allow(clippy::undocumented_unsafe_blocks)]

use crate::dock::dcomp::ink::Ink;
use crate::dock::dcomp::*;
use crate::dock::dynamic_island::{IslandDetailLayout, pill_split_rects, quick_pill_layout};
use crate::widgets::IslandDetailSpec;
use crate::widgets::island_system::{
    ProcessList, QuickNetworkStatus, SystemCard, SystemPill, SystemSlider, WirelessRow, glyph,
    speaker_glyph,
};
use crate::widgets::{IslandStatsMetricKind, StatsProcessSort};
use opentaskbar_core::settings::PeriodProgressChipMode;

type Rect = (f32, f32, f32, f32);

const PILL_PAD: f32 = 10.0;
const PILL_SPARK_W: f32 = 44.0;

struct WifiRowStyle<'a> {
    hovered: &'a dyn Fn(usize) -> bool,
    pressed: &'a dyn Fn(usize) -> bool,
    dir: opentaskbar_ui::direction::Direction,
    fg: opentaskbar_design::Rgb,
    muted: opentaskbar_design::Rgb,
    accent: opentaskbar_design::Rgb,
    palette: opentaskbar_design::Palette,
}

fn card_glyph(card: &SystemCard, widget_id: &str) -> &'static str {
    match card {
        SystemCard::Wireless { .. } => "\u{E702}",
        SystemCard::Storage { .. } => glyph::STORAGE,
        SystemCard::Stats(_) => "\u{E950}",
        SystemCard::Net(_) => "\u{E968}",
        SystemCard::Audio(audio) => speaker_glyph(audio.volume, audio.muted),
        SystemCard::Quick(_) => "\u{E713}",
        SystemCard::Timer { .. } => match widget_id {
            "focus" => glyph::FOCUS,
            "stopwatch" => glyph::STOPWATCH,
            _ => glyph::COUNTDOWN,
        },
        SystemCard::Day { .. } => glyph::BRIGHTNESS,
    }
}

fn paint_wifi_network_row(
    ink: &Ink<'_>,
    row: Rect,
    network: &crate::widgets::island_system::QuickWifiNetworkRow,
    action_index: usize,
    style: &WifiRowStyle<'_>,
) -> Result<()> {
    unsafe {
        ink.button(
            row,
            10.0,
            network.connected,
            (style.hovered)(action_index),
            (style.pressed)(action_index),
        )?;
        if !network.connected {
            ink.outline(row, 10.0, style.palette.border_rgb, 0.8)?;
        }
        let (name_left, name_right) = opentaskbar_ui::direction::mirror_span(
            style.dir,
            row.0,
            row.2,
            row.0 + 10.0,
            row.2 - 58.0,
        );
        ink.text(
            &network.name,
            12.0,
            network.connected,
            1,
            (name_left, row.1 + 2.0, name_right, row.1 + 20.0),
            if network.connected {
                style.palette.selected_fg
            } else {
                style.fg
            },
            0.98,
        )?;
        ink.text(
            &network.detail,
            10.0,
            false,
            1,
            (name_left, row.1 + 20.0, name_right, row.3 - 2.0),
            style.muted,
            0.92,
        )?;
        let (signal_left, signal_right) = opentaskbar_ui::direction::mirror_span(
            style.dir,
            row.0,
            row.2,
            row.2 - 43.0,
            row.2 - 8.0,
        );
        let signal_width = signal_right - signal_left;
        for bar in 0..5 {
            let bar_height = 3.0 + bar as f32 * 2.0;
            let left = signal_left + bar as f32 * (signal_width / 5.0);
            let bar_rect = (
                left,
                row.3 - 8.0 - bar_height,
                left + signal_width / 7.0,
                row.3 - 8.0,
            );
            ink.fill(
                bar_rect,
                1.5,
                if bar < network.signal_bars as usize {
                    style.accent
                } else {
                    style.muted
                },
                if bar < network.signal_bars as usize {
                    0.94
                } else {
                    0.3
                },
            )?;
        }
    }
    Ok(())
}

/// Interaction state of the expanded card's buttons.
pub(crate) struct SystemCardState {
    pub hovered: Option<usize>,
    pub pressed: Option<usize>,
}

#[derive(Clone, Copy)]
pub(crate) struct SystemSurfacePaintOptions {
    pub dpi: f32,
    pub is_dark: bool,
    pub system_colors: Option<(design::Rgb, design::Rgb)>,
}

fn high_contrast_palette(
    mut palette: design::Palette,
    (text, background): (design::Rgb, design::Rgb),
) -> design::Palette {
    palette.canvas = background;
    palette.sidebar = background;
    palette.surface = background;
    palette.elevated = background;
    palette.hover = background;
    palette.dock_pill = background;
    palette.switch_off = background;

    palette.border_rgb = text;
    palette.specular_top = text;
    palette.sep_rgb = text;
    palette.text_primary = text;
    palette.text_secondary = text;
    palette.accent = text;
    palette.widget_accent = text;
    palette.widget_blue = text;
    palette.selected_fill = text;
    palette.selected_stroke = text;
    palette.selected_fg = background;
    palette.success = text;
    palette.warning = text;
    palette.danger = text;
    palette.danger_hover_bg = text;
    palette.danger_fg = background;
    palette
}

impl DcompEngine {
    /// Expanded System & Controls card, drawn into the detail panel of `layout`.
    pub(crate) fn create_island_system_surface(
        &self,
        card: &SystemCard,
        spec: &IslandDetailSpec,
        layout: &IslandDetailLayout,
        options: SystemSurfacePaintOptions,
        state: &SystemCardState,
    ) -> Result<IDCompositionSurface> {
        self.paint_island_system_surface_to(
            card,
            spec,
            layout,
            options,
            state,
            |engine, width, height, paint| engine.draw_surface(width, height, |dc, _, _| paint(dc)),
        )
    }

    /// Paints the same System & Controls card into an arbitrary D2D target.
    pub(crate) fn paint_island_system_surface_to<R>(
        &self,
        card: &SystemCard,
        spec: &IslandDetailSpec,
        layout: &IslandDetailLayout,
        options: SystemSurfacePaintOptions,
        state: &SystemCardState,
        target: impl FnOnce(
            &DcompEngine,
            u32,
            u32,
            &mut dyn FnMut(&ID2D1RenderTarget) -> Result<()>,
        ) -> Result<R>,
    ) -> Result<R> {
        let is_dark = options.is_dark;
        let pal = options.system_colors.map_or_else(
            || design::active_palette(is_dark),
            |colors| high_contrast_palette(design::active_palette(is_dark), colors),
        );
        let dpi = options.dpi.max(0.5);
        let (pl, pt, pr, pb) = layout.panel;
        let w_px = ((pr - pl).max(1.0) * dpi).ceil() as u32;
        let h_px = ((pb - pt).max(1.0) * dpi).ceil() as u32;
        let Some(sys) = layout.system.as_ref() else {
            return Err(windows::Win32::Foundation::E_INVALIDARG.into());
        };
        self.draw_chip_to(target, w_px, h_px, |dc| unsafe {
            let prev = set_dpi_transform(dc, dpi);
            let mut ink = Ink::new(self, dc, (pl, pt), is_dark)?;
            ink.pal = pal;
            let fg = pal.text_primary;
            let muted = pal.text_secondary;
            let accent = pal.widget_accent;
            let accent_fg = ink.accent_foreground();
            let soft = if is_dark { 0.07 } else { 0.05 };

            let dir = opentaskbar_ui::direction::direction();
            let title = sys.title;
            let title_right = if matches!(card, SystemCard::Audio(_)) {
                title.2 - 32.0
            } else {
                title.2
            };
            let (t_gl, t_gr) = opentaskbar_ui::direction::mirror_span(
                dir,
                title.0,
                title.2,
                title.0,
                title.0 + 18.0,
            );
            let (t_xl, t_xr) = opentaskbar_ui::direction::mirror_span(
                dir,
                title.0,
                title.2,
                title.0 + 26.0,
                title_right,
            );
            // Keep the remaining time clear of long translated period titles.
            let (title_l, title_r) = if let SystemCard::Day { remaining, .. } = card {
                let reserve =
                    (ink.measure(remaining, 12.0, false) + 10.0).min((t_xr - t_xl) * 0.55);
                opentaskbar_ui::direction::mirror_span(
                    dir,
                    title.0,
                    title.2,
                    title.0 + 26.0,
                    title.2 - reserve,
                )
            } else {
                (t_xl, t_xr)
            };
            if !matches!(card, SystemCard::Stats(_)) {
                ink.glyph(
                    card_glyph(card, &spec.widget_id),
                    (t_gl, title.1, t_gr, title.3),
                    15.0,
                    fg,
                    0.92,
                )?;
                ink.text(
                    &spec.title,
                    13.0,
                    true,
                    1,
                    (title_l, title.1, title_r, title.3),
                    fg,
                    0.98,
                )?;
            }

            let hovered = |i: usize| state.hovered == Some(i);
            let pressed = |i: usize| state.pressed == Some(i);
            let wifi_style = WifiRowStyle {
                hovered: &hovered,
                pressed: &pressed,
                dir,
                fg,
                muted,
                accent,
                palette: pal,
            };

            match card {
                SystemCard::Wireless { devices, empty } => {
                    use opentaskbar_ui::chip_spec::WirelessChipState;
                    if devices.is_empty()
                        && let Some(&row) = sys.rows.first()
                    {
                        ink.text(empty, 13.0, false, 1, row, muted, 0.92)?;
                    }
                    for (device, &row) in devices.iter().zip(&sys.rows) {
                        let mr = |l: f32, r: f32| {
                            opentaskbar_ui::direction::mirror_span(dir, row.0, row.2, l, r)
                        };
                        let cap_w = 30.0;
                        let cap_l = row.2 - cap_w;
                        let (cl, cr) = mr(cap_l, row.2);
                        let cap = (cl, row.1 + 6.0, cr, row.3 - 6.0);
                        ink.battery(
                            cap,
                            if device.state == WirelessChipState::Disconnected {
                                0
                            } else {
                                device.percent
                            },
                            device.charging,
                        )?;
                        let pct = match device.state {
                            WirelessChipState::Disconnected => "–".to_owned(),
                            WirelessChipState::Sleeping => {
                                format!("~{}", crate::widgets::format_percent(device.percent))
                            }
                            WirelessChipState::Low => {
                                format!("△ {}", crate::widgets::format_percent(device.percent))
                            }
                            WirelessChipState::Critical => {
                                format!("! {}", crate::widgets::format_percent(device.percent))
                            }
                            WirelessChipState::Charging => {
                                format!("⚡ {}", crate::widgets::format_percent(device.percent))
                            }
                            WirelessChipState::Normal => {
                                crate::widgets::format_percent(device.percent)
                            }
                        };
                        let pct_col = match device.state {
                            WirelessChipState::Charging => pal.success,
                            WirelessChipState::Low => pal.warning,
                            WirelessChipState::Critical => pal.danger_fg,
                            WirelessChipState::Sleeping | WirelessChipState::Disconnected => muted,
                            WirelessChipState::Normal => fg,
                        };
                        let pct_w = ink.measure(&pct, 13.0, true);
                        let (pl, pr) = mr(cap_l - 8.0 - pct_w - 4.0, cap_l - 8.0);
                        ink.text(&pct, 13.0, true, 2, (pl, row.1, pr, row.3), pct_col, 0.98)?;
                        let (gl, gr) = mr(row.0, row.0 + 18.0);
                        ink.glyph(device.glyph, (gl, row.1, gr, row.3), 15.0, fg, 0.9)?;
                        let (nl, nr) = mr(row.0 + 26.0, cap_l - pct_w - 20.0);
                        ink.text(
                            &device.name,
                            13.0,
                            false,
                            1,
                            (nl, row.1, nr, row.3),
                            fg,
                            0.98,
                        )?;
                    }
                }
                SystemCard::Storage { drives, empty } => {
                    if drives.is_empty()
                        && let Some(&row) = sys.rows.first()
                    {
                        ink.text(empty, 13.0, false, 1, row, muted, 0.92)?;
                    }
                    for (drive, &row) in drives.iter().zip(&sys.rows) {
                        let line = (row.0, row.1, row.2, row.1 + 18.0);
                        ink.text(&drive.label, 13.0, false, 1, line, fg, 0.98)?;
                        ink.text(&drive.capacity, 12.0, false, 2, line, muted, 0.92)?;
                        ink.bar((row.0, row.3 - 6.0, row.2, row.3), drive.used_ratio, accent)?;
                    }
                }
                SystemCard::Stats(stats) => {
                    let columns = [
                        StatsProcessSort::Name,
                        StatsProcessSort::Cpu,
                        StatsProcessSort::Memory,
                        StatsProcessSort::Gpu,
                    ];
                    for (metric, &tile) in stats.metrics.iter().zip(&sys.tiles) {
                        let metric_accent = match metric.kind {
                            IslandStatsMetricKind::Cpu => pal.widget_blue,
                            IslandStatsMetricKind::Memory => pal.widget_accent,
                            IslandStatsMetricKind::Gpu if is_dark => (0xbd, 0xa5, 0xf3),
                            IslandStatsMetricKind::Gpu => (0x75, 0x53, 0xb4),
                            IslandStatsMetricKind::GpuTemperature => pal.widget_blue,
                        };
                        ink.text(
                            &metric.label,
                            12.0,
                            false,
                            1,
                            (tile.0 + 12.0, tile.1 + 8.0, tile.2 - 12.0, tile.1 + 26.0),
                            muted,
                            0.95,
                        )?;
                        if let Some(temp) = &metric.temperature {
                            let tw = ink.measure(temp, 11.0, true) + 16.0;
                            let pill = (
                                tile.2 - 10.0 - tw,
                                tile.1 + 8.0,
                                tile.2 - 10.0,
                                tile.1 + 26.0,
                            );
                            ink.fill(pill, 9.0, pal.surface, 0.9)?;
                            ink.outline(pill, 9.0, pal.border_rgb, 0.9)?;
                            ink.text(temp, 11.0, true, 0, pill, muted, 0.98)?;
                        }
                        ink.text(
                            &metric.value,
                            24.0,
                            true,
                            1,
                            (tile.0 + 12.0, tile.1 + 28.0, tile.2 - 12.0, tile.1 + 60.0),
                            fg,
                            0.98,
                        )?;
                        ink.sparkline(
                            (tile.0 + 10.0, tile.1 + 64.0, tile.2 - 10.0, tile.3 - 10.0),
                            &metric.history,
                            metric_accent,
                            0.16,
                        )?;
                    }
                    for divider in &sys.metric_dividers {
                        ink.fill(*divider, 0.0, pal.border_rgb, 0.82)?;
                    }
                    if let Some(title) = sys.values.first() {
                        ink.text(&stats.process_label, 12.0, true, 1, *title, fg, 0.98)?;
                    }
                    if let Some(headers) = sys.stats_header {
                        let labels = [
                            &stats.name_label,
                            &stats.cpu_label,
                            &stats.memory_label,
                            &stats.gpu_label,
                        ];
                        let header_left = headers
                            .iter()
                            .map(|header| header.0)
                            .fold(f32::INFINITY, f32::min);
                        let header_right = headers
                            .iter()
                            .map(|header| header.2)
                            .fold(f32::NEG_INFINITY, f32::max);
                        ink.fill(
                            (header_left, headers[0].1, header_right, headers[0].3),
                            5.0,
                            ink.theme_ink(),
                            soft,
                        )?;
                        for (index, ((header, label), column)) in
                            headers.iter().zip(labels).zip(columns).enumerate()
                        {
                            if hovered(index) || pressed(index) {
                                ink.button(*header, 4.0, false, hovered(index), pressed(index))?;
                            }
                            let selected = stats.process_sort == column;
                            let text_rect = if selected && dir.is_rtl() {
                                (header.0 + 13.0, header.1, header.2 - 5.0, header.3)
                            } else if selected {
                                (header.0 + 5.0, header.1, header.2 - 13.0, header.3)
                            } else {
                                (header.0 + 5.0, header.1, header.2 - 5.0, header.3)
                            };
                            ink.text(
                                label,
                                10.0,
                                selected,
                                if (index == 0) != dir.is_rtl() { 1 } else { 2 },
                                text_rect,
                                if selected { fg } else { muted },
                                0.95,
                            )?;
                            if selected {
                                ink.glyph(
                                    if stats.process_sort_descending {
                                        "\u{E70D}"
                                    } else {
                                        "\u{E70E}"
                                    },
                                    if dir.is_rtl() {
                                        (header.0 + 3.0, header.1, header.0 + 14.0, header.3)
                                    } else {
                                        (header.2 - 14.0, header.1, header.2 - 3.0, header.3)
                                    },
                                    9.0,
                                    fg,
                                    0.92,
                                )?;
                            }
                        }
                    }
                    if let Some(viewport) = sys.process_rows_viewport {
                        ink.dc.PushAxisAlignedClip(
                            &ink.d2d(viewport),
                            windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                        );
                        let rows_result = (|| -> Result<()> {
                            match &stats.processes {
                                ProcessList::Ready(rows) => {
                                    for (process, &row) in
                                        rows.iter().skip(sys.process_start_index).zip(&sys.rows)
                                    {
                                        let row_w = row.2 - row.0;
                                        let col_ends =
                                            [0.0, row_w * 0.46, row_w * 0.63, row_w * 0.84, row_w];
                                        let cell = |index: usize| {
                                            let (left, right) =
                                                opentaskbar_ui::direction::mirror_span(
                                                    dir,
                                                    row.0,
                                                    row.2,
                                                    row.0 + col_ends[index],
                                                    row.0 + col_ends[index + 1],
                                                );
                                            (left, row.1, right, row.3)
                                        };
                                        let name_cell = cell(0);
                                        let icon_rect = if dir.is_rtl() {
                                            (
                                                name_cell.2 - 20.0,
                                                row.1 + 5.0,
                                                name_cell.2 - 4.0,
                                                row.3 - 5.0,
                                            )
                                        } else {
                                            (
                                                name_cell.0 + 4.0,
                                                row.1 + 5.0,
                                                name_cell.0 + 20.0,
                                                row.3 - 5.0,
                                            )
                                        };
                                        let drew = match &process.icon {
                                            Some(icon) => ink.icon(icon, icon_rect)?,
                                            None => false,
                                        };
                                        if !drew {
                                            ink.glyph("\u{ECAA}", icon_rect, 13.0, muted, 0.9)?;
                                        }
                                        let name_rect = if dir.is_rtl() {
                                            (name_cell.0 + 5.0, row.1, icon_rect.0 - 4.0, row.3)
                                        } else {
                                            (icon_rect.2 + 4.0, row.1, name_cell.2 - 4.0, row.3)
                                        };
                                        ink.text(
                                            &process.name,
                                            11.0,
                                            false,
                                            if dir.is_rtl() { 2 } else { 1 },
                                            name_rect,
                                            fg,
                                            0.98,
                                        )?;
                                        for (index, value) in [
                                            &process.cpu_text,
                                            &process.memory_text,
                                            &process.gpu_text,
                                        ]
                                        .into_iter()
                                        .enumerate()
                                        {
                                            let column = columns[index + 1];
                                            let selected = stats.process_sort == column;
                                            let right_aligned = !dir.is_rtl();
                                            ink.text(
                                                value,
                                                11.0,
                                                selected,
                                                if right_aligned { 2 } else { 1 },
                                                cell(index + 1),
                                                if selected { fg } else { muted },
                                                0.98,
                                            )?;
                                        }
                                    }
                                }
                                ProcessList::Status(message) => {
                                    if let Some(&row) = sys.rows.first() {
                                        ink.text(message, 12.0, false, 1, row, muted, 0.9)?;
                                    }
                                }
                            }
                            Ok(())
                        })();
                        ink.dc.PopAxisAlignedClip();
                        rows_result?;
                    }
                    if let Some(track) = sys.process_scroll_track {
                        ink.fill(track, 2.0, pal.border_rgb, 0.3)?;
                    }
                    if let Some(thumb) = sys.process_scroll_thumb {
                        ink.fill(thumb, 2.0, muted, 0.75)?;
                    }
                }
                SystemCard::Net(net) => {
                    if let Some(chart) = sys.chart {
                        ink.fill(chart, 12.0, ink.theme_ink(), soft)?;
                        let plot = (chart.0 + 6.0, chart.1 + 8.0, chart.2 - 6.0, chart.3 - 4.0);
                        ink.sparkline(plot, &net.down_history, accent, 0.16)?;
                        ink.sparkline(plot, &net.up_history, pal.warning, 0.12)?;
                    }
                    for ((label, value), &block) in
                        [(&net.down_label, &net.down), (&net.up_label, &net.up)]
                            .into_iter()
                            .zip(&sys.values)
                    {
                        ink.text(
                            label,
                            13.0,
                            false,
                            1,
                            (block.0, block.1, block.2, block.1 + 18.0),
                            muted,
                            0.95,
                        )?;
                        let value_rect = (block.0, block.1 + 18.0, block.2, block.3);
                        ink.text(value, 24.0, true, 1, value_rect, fg, 0.98)?;
                        let value_w = ink.measure(value, 24.0, true);
                        ink.text(
                            &net.unit,
                            13.0,
                            false,
                            1,
                            (block.0 + value_w + 6.0, block.1 + 22.0, block.2, block.3),
                            muted,
                            0.92,
                        )?;
                    }
                }
                SystemCard::Audio(audio) => {
                    if let Some(&mute) = layout.buttons.first() {
                        ink.button(mute, 8.0, audio.muted, hovered(0), pressed(0))?;
                        let mute_glyph = if audio.muted {
                            glyph::SPEAKER_MUTED
                        } else {
                            glyph::SPEAKER
                        };
                        ink.glyph(mute_glyph, mute, 13.0, fg, 0.95)?;
                    }
                    if let Some(caption) = sys.caption {
                        ink.text(&audio.device_label, 12.0, false, 1, caption, muted, 0.92)?;
                    }
                    if let Some(&drop) = layout.buttons.get(1) {
                        let md = |l: f32, r: f32| {
                            opentaskbar_ui::direction::mirror_span(dir, drop.0, drop.2, l, r)
                        };
                        ink.button(drop, 10.0, false, hovered(1), pressed(1))?;
                        ink.outline(drop, 10.0, pal.border_rgb, 0.8)?;
                        let (sl, sr) = md(drop.0 + 10.0, drop.0 + 28.0);
                        ink.glyph(
                            speaker_glyph(audio.volume, audio.muted),
                            (sl, drop.1, sr, drop.3),
                            15.0,
                            fg,
                            0.92,
                        )?;
                        let (tl, tr) = md(drop.0 + 36.0, drop.2 - 32.0);
                        ink.text(
                            &audio.device,
                            13.0,
                            false,
                            1,
                            (tl, drop.1, tr, drop.3),
                            fg,
                            0.98,
                        )?;
                        let (cl, cr) = md(drop.2 - 28.0, drop.2 - 10.0);
                        ink.glyph(
                            glyph::CHEVRON_DOWN,
                            (cl, drop.1, cr, drop.3),
                            11.0,
                            muted,
                            0.9,
                        )?;
                    }
                    if let (Some(&caption), Some(&drop)) =
                        (sys.values.first(), layout.buttons.get(2))
                    {
                        ink.text(
                            &audio.input_device_label,
                            12.0,
                            false,
                            1,
                            caption,
                            muted,
                            0.92,
                        )?;
                        let md = |l: f32, r: f32| {
                            opentaskbar_ui::direction::mirror_span(dir, drop.0, drop.2, l, r)
                        };
                        ink.button(drop, 10.0, false, hovered(2), pressed(2))?;
                        ink.outline(drop, 10.0, pal.border_rgb, 0.8)?;
                        let (sl, sr) = md(drop.0 + 10.0, drop.0 + 28.0);
                        ink.glyph("\u{E720}", (sl, drop.1, sr, drop.3), 15.0, fg, 0.92)?;
                        let (tl, tr) = md(drop.0 + 36.0, drop.2 - 32.0);
                        ink.text(
                            &audio.input_device,
                            13.0,
                            false,
                            1,
                            (tl, drop.1, tr, drop.3),
                            fg,
                            0.98,
                        )?;
                        let (cl, cr) = md(drop.2 - 28.0, drop.2 - 10.0);
                        ink.glyph(
                            glyph::CHEVRON_DOWN,
                            (cl, drop.1, cr, drop.3),
                            11.0,
                            muted,
                            0.9,
                        )?;
                    }
                    if let (Some((_, mic_muted)), Some(&mic_mute)) =
                        (audio.microphone, layout.buttons.get(3))
                    {
                        ink.button(mic_mute, 8.0, mic_muted, hovered(3), pressed(3))?;
                        ink.glyph(
                            "\u{E720}",
                            mic_mute,
                            13.0,
                            if mic_muted { pal.selected_fg } else { fg },
                            0.95,
                        )?;
                    }
                    for (index, slider) in sys.sliders.iter().enumerate() {
                        let (label, value, is_muted, slider_glyph) = match slider.kind {
                            SystemSlider::Volume => (
                                audio.volume_label.as_str(),
                                audio.volume.min(100),
                                audio.muted,
                                glyph::SPEAKER,
                            ),
                            SystemSlider::Microphone => {
                                let (volume, mic_muted) = audio.microphone.unwrap_or((0, true));
                                (
                                    loc::t(loc::Key::AudioInput),
                                    volume.min(100),
                                    mic_muted,
                                    "\u{E720}",
                                )
                            }
                            _ => continue,
                        };
                        let value = if is_muted { 0 } else { value };
                        ink.text(label, 13.0, false, 1, slider.label, fg, 0.98)?;
                        ink.text(
                            &crate::widgets::format_percent(value),
                            13.0,
                            true,
                            2,
                            slider.label,
                            fg,
                            0.98,
                        )?;
                        paint_pill_slider(&ink, slider.track, value as f32 / 100.0, slider_glyph)?;
                        if hovered(layout.buttons.len() + index) {
                            ink.outline(slider.track, 10.0, accent, 1.0)?;
                        }
                    }
                    if let Some(header) = sys.row_header {
                        ink.text(
                            loc::t(loc::Key::AudioApps),
                            12.0,
                            true,
                            1,
                            header,
                            muted,
                            0.96,
                        )?;
                    }
                    for (index, app) in audio.applications.iter().take(3).enumerate() {
                        let (Some(&row), Some(slider)) = (
                            sys.apps.get(index),
                            sys.sliders.iter().find(|slider| {
                                slider.kind == SystemSlider::Application(index as u8)
                            }),
                        ) else {
                            continue;
                        };
                        let icon_rect = (row.0 + 2.0, row.1 + 3.0, row.0 + 18.0, row.3 - 3.0);
                        let icon_painted = if let Some(icon) = &app.icon {
                            ink.icon(icon, icon_rect)?
                        } else {
                            false
                        };
                        if !icon_painted {
                            ink.glyph(&app.glyph.to_string(), icon_rect, 14.0, fg, 0.92)?;
                        }
                        let (name_left, name_right) = opentaskbar_ui::direction::mirror_span(
                            dir,
                            row.0,
                            row.2,
                            slider.label.0,
                            slider.label.2,
                        );
                        ink.text(
                            &app.name,
                            11.0,
                            false,
                            1,
                            (name_left, slider.label.1, name_right, slider.label.3),
                            fg,
                            0.96,
                        )?;
                        let value = if app.muted { 0 } else { app.volume.min(100) };
                        let value_rect = sys.values.get(index + 1).copied().unwrap_or(row);
                        let display_value = if app.muted {
                            loc::t(loc::Key::AudioMuted).to_owned()
                        } else {
                            crate::widgets::format_percent(value)
                        };
                        ink.text(&display_value, 10.0, true, 2, value_rect, muted, 0.96)?;
                        paint_thumb_slider(&ink, slider.track, value as f32 / 100.0, accent)?;
                        if let Some(slider_index) =
                            sys.sliders.iter().position(|item| item.kind == slider.kind)
                            && hovered(layout.buttons.len() + slider_index)
                        {
                            ink.outline(slider.track, 6.0, accent, 0.9)?;
                        }
                    }
                }
                SystemCard::Quick(quick) => {
                    if quick.view == crate::widgets::island_system::QuickSettingsView::Home
                        && let Some(header) = sys.page_header
                    {
                        let label = match quick.page {
                            crate::widgets::island_system::QuickSettingsPage::Connectivity => {
                                loc::t(loc::Key::QuickPageConnectivity)
                            }
                            crate::widgets::island_system::QuickSettingsPage::DisplaySound => {
                                loc::t(loc::Key::QuickPageDisplaySound)
                            }
                            crate::widgets::island_system::QuickSettingsPage::System => {
                                loc::t(loc::Key::QuickPageSystem)
                            }
                        };
                        ink.text(label, 11.0, true, 1, header, muted, 0.96)?;
                    }
                    let draw_tile = |tile: &crate::widgets::island_system::QuickTile,
                                     action_index: usize,
                                     rect: Rect|
                     -> Result<()> {
                        ink.button(
                            rect,
                            12.0,
                            tile.on,
                            hovered(action_index),
                            pressed(action_index),
                        )?;
                        if !tile.on {
                            ink.outline(rect, 12.0, pal.border_rgb, 0.8)?;
                        }
                        let ink_c = if tile.on { pal.selected_fg } else { fg };
                        let center_x = (rect.0 + rect.2) * 0.5;
                        ink.glyph(
                            tile.glyph,
                            (
                                center_x - 10.0,
                                rect.1 + 7.0,
                                center_x + 10.0,
                                rect.1 + 27.0,
                            ),
                            17.0,
                            ink_c,
                            0.95,
                        )?;
                        ink.text(
                            tile.label,
                            10.0,
                            true,
                            0,
                            (rect.0 + 4.0, rect.1 + 28.0, rect.2 - 4.0, rect.1 + 48.0),
                            ink_c,
                            0.98,
                        )?;
                        ink.text(
                            if tile.on {
                                loc::t(loc::Key::QuickOn)
                            } else {
                                loc::t(loc::Key::QuickOff)
                            },
                            9.0,
                            false,
                            0,
                            (rect.0 + 4.0, rect.1 + 47.0, rect.2 - 4.0, rect.3 - 4.0),
                            if tile.on { pal.selected_fg } else { muted },
                            0.9,
                        )
                    };
                    let draw_detail_control =
                        |rect: Rect,
                         action_index: usize,
                         glyph_text: &str,
                         label: &str,
                         on: bool| {
                            ink.button(
                                rect,
                                10.0,
                                on,
                                hovered(action_index),
                                pressed(action_index),
                            )?;
                            if !on {
                                ink.outline(rect, 10.0, pal.border_rgb, 0.8)?;
                            }
                            let color = if on { pal.selected_fg } else { fg };
                            let (glyph_left, glyph_right) = opentaskbar_ui::direction::mirror_span(
                                dir,
                                rect.0,
                                rect.2,
                                rect.0 + 8.0,
                                rect.0 + 26.0,
                            );
                            ink.glyph(
                                glyph_text,
                                (glyph_left, rect.1, glyph_right, rect.3),
                                14.0,
                                color,
                                0.96,
                            )?;
                            let (text_left, text_right) = opentaskbar_ui::direction::mirror_span(
                                dir,
                                rect.0,
                                rect.2,
                                rect.0 + 32.0,
                                rect.2 - 8.0,
                            );
                            ink.text(
                                label,
                                11.0,
                                on,
                                1,
                                (text_left, rect.1, text_right, rect.3),
                                color,
                                0.98,
                            )
                        };
                    if quick.view == crate::widgets::island_system::QuickSettingsView::Wifi {
                        if let Some(&back) = sys.tiles.first() {
                            draw_detail_control(
                                back,
                                0,
                                opentaskbar_ui::direction::glyph(glyph::CHEVRON_LEFT),
                                "",
                                false,
                            )?;
                        }
                        if let Some(&toggle) = sys.tiles.get(1) {
                            draw_detail_control(
                                toggle,
                                1,
                                glyph::WIFI,
                                if quick.wifi.on {
                                    loc::t(loc::Key::QuickOn)
                                } else {
                                    loc::t(loc::Key::QuickOff)
                                },
                                quick.wifi.on,
                            )?;
                        }
                        let mut action_index = 2;
                        let mut tile_index = 2;
                        let mut row_index = 0;
                        let mut section_index = 0;
                        let mut network_rows: Vec<_> =
                            quick.wifi_panel.networks.iter().take(6).collect();
                        network_rows.sort_by_key(|network| !network.connected);
                        let has_connected = network_rows
                            .first()
                            .is_some_and(|network| network.connected);
                        if has_connected {
                            if let Some(&header) = sys.section_headers.get(section_index) {
                                ink.text(
                                    loc::t(loc::Key::QuickConnected),
                                    10.5,
                                    true,
                                    1,
                                    header,
                                    muted,
                                    0.96,
                                )?;
                            }
                            section_index += 1;
                            if let (Some(network), Some(row)) =
                                (network_rows.first(), sys.rows.first().copied())
                            {
                                paint_wifi_network_row(
                                    &ink,
                                    row,
                                    network,
                                    action_index,
                                    &wifi_style,
                                )?;
                                action_index += 1;
                                row_index += 1;
                            }
                            if let Some(&disconnect) = sys.tiles.get(tile_index) {
                                draw_detail_control(
                                    disconnect,
                                    action_index,
                                    glyph::WIFI,
                                    loc::t(loc::Key::QuickDisconnect),
                                    false,
                                )?;
                            }
                            tile_index += 1;
                            action_index += 1;
                        }
                        if quick.wifi.on {
                            if let Some(&header) = sys.section_headers.get(section_index) {
                                ink.text(
                                    loc::t(loc::Key::QuickAvailableNetworks),
                                    10.5,
                                    true,
                                    1,
                                    header,
                                    muted,
                                    0.96,
                                )?;
                            }
                            if let Some(status_rect) = sys.row_header {
                                let label = if quick.wifi_panel.radio_loading
                                    || quick.wifi_panel.status == QuickNetworkStatus::Loading
                                {
                                    loc::t(loc::Key::QuickLoading)
                                } else if quick.wifi_panel.status
                                    == QuickNetworkStatus::AccessDenied
                                {
                                    loc::t(loc::Key::QuickWifiLocationRequired)
                                } else {
                                    loc::t(loc::Key::QuickNoNetworks)
                                };
                                ink.text(label, 12.0, false, 1, status_rect, muted, 0.98)?;
                            }
                            if quick.wifi_panel.status == QuickNetworkStatus::AccessDenied {
                                if let Some(&location) = sys.tiles.get(tile_index) {
                                    draw_detail_control(
                                        location,
                                        action_index,
                                        "\u{E713}",
                                        loc::t(loc::Key::QuickOpenLocationSettings),
                                        false,
                                    )?;
                                }
                                tile_index += 1;
                                action_index += 1;
                            } else {
                                for network in
                                    network_rows.iter().filter(|network| !network.connected)
                                {
                                    if let Some(row) = sys.rows.get(row_index).copied() {
                                        paint_wifi_network_row(
                                            &ink,
                                            row,
                                            network,
                                            action_index,
                                            &wifi_style,
                                        )?;
                                    }
                                    action_index += 1;
                                    row_index += 1;
                                }
                            }
                            if quick.wifi_panel.refresh_available
                                && let Some(&refresh) = sys.tiles.get(tile_index)
                            {
                                draw_detail_control(
                                    refresh,
                                    action_index,
                                    "\u{E72C}",
                                    loc::t(loc::Key::AiUsageRefresh),
                                    false,
                                )?;
                                tile_index += 1;
                                action_index += 1;
                            }
                            if quick.wifi_panel.settings_available
                                && let Some(&settings) = sys.tiles.get(tile_index)
                            {
                                draw_detail_control(
                                    settings,
                                    action_index,
                                    glyph::CHEVRON_RIGHT,
                                    loc::t(loc::Key::NetworkSettings),
                                    false,
                                )?;
                            }
                        } else if let Some(status_rect) = sys.row_header {
                            let label = if quick.wifi_panel.radio_loading {
                                loc::t(loc::Key::QuickLoading)
                            } else {
                                loc::t(loc::Key::QuickWifiOff)
                            };
                            ink.text(label, 12.0, false, 1, status_rect, muted, 0.98)?;
                        }
                        if let (Some(status), Some(&rect)) =
                            (&quick.wifi_panel.message, sys.values.first())
                        {
                            ink.text(status, 10.5, false, 1, rect, muted, 0.96)?;
                        }
                    } else if quick.view
                        == crate::widgets::island_system::QuickSettingsView::Bluetooth
                    {
                        if let Some(&back) = sys.tiles.first() {
                            draw_detail_control(
                                back,
                                0,
                                opentaskbar_ui::direction::glyph(glyph::CHEVRON_LEFT),
                                "",
                                false,
                            )?;
                        }
                        if let Some(&toggle) = sys.tiles.get(1) {
                            draw_detail_control(
                                toggle,
                                1,
                                glyph::BLUETOOTH,
                                if quick.bluetooth.on {
                                    loc::t(loc::Key::QuickOn)
                                } else {
                                    loc::t(loc::Key::QuickOff)
                                },
                                quick.bluetooth.on,
                            )?;
                        }
                        let mut action_index = 2;
                        let mut section_index = 0;
                        if let Some(status_rect) = sys.row_header {
                            let label = if !quick.bluetooth.on {
                                loc::t(loc::Key::QuickBluetoothOff)
                            } else if quick.bluetooth_panel.radio_loading {
                                loc::t(loc::Key::QuickLoading)
                            } else {
                                match quick.bluetooth_panel.status {
                                    QuickNetworkStatus::Loading => loc::t(loc::Key::QuickLoading),
                                    QuickNetworkStatus::Unavailable => {
                                        loc::t(loc::Key::SystemDataUnavailable)
                                    }
                                    QuickNetworkStatus::Ready
                                    | QuickNetworkStatus::Disabled
                                    | QuickNetworkStatus::AccessDenied => {
                                        loc::t(loc::Key::BluetoothNoDevices)
                                    }
                                }
                            };
                            ink.text(label, 12.0, false, 1, status_rect, muted, 0.98)?;
                        }
                        let mut devices: Vec<_> =
                            quick.bluetooth_panel.devices.iter().take(6).collect();
                        devices.sort_by_key(|device| !device.connected);
                        let connected_count =
                            devices.iter().filter(|device| device.connected).count();
                        if connected_count > 0
                            && let Some(&header) = sys.section_headers.get(section_index)
                        {
                            ink.text(
                                loc::t(loc::Key::QuickBluetoothConnectedDevices),
                                10.5,
                                true,
                                1,
                                header,
                                muted,
                                0.96,
                            )?;
                            section_index += 1;
                        }
                        let paired_count = devices.len().saturating_sub(connected_count);
                        if paired_count > 0
                            && let Some(&header) = sys.section_headers.get(section_index)
                        {
                            ink.text(
                                loc::t(loc::Key::BluetoothDevices),
                                10.5,
                                true,
                                1,
                                header,
                                muted,
                                0.96,
                            )?;
                        }
                        for (device, row) in devices.iter().zip(sys.rows.iter().copied()) {
                            let action = action_index;
                            ink.button(
                                row,
                                10.0,
                                device.connected,
                                hovered(action),
                                pressed(action),
                            )?;
                            if !device.connected {
                                ink.outline(row, 10.0, pal.border_rgb, 0.8)?;
                            }
                            let device_glyph = char::from_u32(u32::from(device.glyph))
                                .map_or_else(|| "\u{E8D4}".to_owned(), |glyph| glyph.to_string());
                            ink.glyph(
                                &device_glyph,
                                (row.0 + 8.0, row.1, row.0 + 30.0, row.3),
                                15.0,
                                fg,
                                0.94,
                            )?;
                            ink.text(
                                &device.name,
                                11.5,
                                device.connected,
                                1,
                                (row.0 + 34.0, row.1 + 1.0, row.2 - 28.0, row.1 + 20.0),
                                fg,
                                0.98,
                            )?;
                            ink.text(
                                &device.detail,
                                10.0,
                                false,
                                1,
                                (row.0 + 34.0, row.1 + 20.0, row.2 - 28.0, row.3 - 1.0),
                                muted,
                                0.92,
                            )?;
                            ink.glyph(
                                opentaskbar_ui::direction::glyph(glyph::CHEVRON_RIGHT),
                                (row.2 - 24.0, row.1, row.2 - 6.0, row.3),
                                12.0,
                                muted,
                                0.82,
                            )?;
                            action_index += 1;
                        }
                        if quick.bluetooth_panel.manage_available && quick.bluetooth.on {
                            if let Some(&add) = sys.tiles.get(2) {
                                draw_detail_control(
                                    add,
                                    action_index,
                                    glyph::CHEVRON_RIGHT,
                                    loc::t(loc::Key::QuickBluetoothAddDevice),
                                    false,
                                )?;
                            }
                            action_index += 1;
                            if let Some(&manage) = sys.tiles.get(3) {
                                draw_detail_control(
                                    manage,
                                    action_index,
                                    glyph::CHEVRON_RIGHT,
                                    loc::t(loc::Key::QuickBluetoothSettings),
                                    false,
                                )?;
                            }
                        }
                    } else if quick.page
                        == crate::widgets::island_system::QuickSettingsPage::Connectivity
                    {
                        for (tile_index, tile) in
                            [&quick.wifi, &quick.bluetooth].into_iter().enumerate()
                        {
                            let main_index = tile_index * 2;
                            let (Some(&main), Some(&more), Some(&tile_rect)) = (
                                layout.buttons.get(main_index),
                                layout.buttons.get(main_index + 1),
                                sys.tiles.get(tile_index),
                            ) else {
                                continue;
                            };
                            let whole = tile_rect;
                            ink.button(whole, 12.0, tile.on, false, false)?;
                            if !tile.on {
                                ink.outline(whole, 12.0, pal.border_rgb, 0.8)?;
                            }
                            let ink_c = if tile.on { pal.selected_fg } else { fg };
                            for (index, rect) in [(main_index, main), (main_index + 1, more)] {
                                if hovered(index) || pressed(index) {
                                    ink.fill(
                                        rect,
                                        12.0,
                                        ink_c,
                                        if pressed(index) { 0.16 } else { 0.08 },
                                    )?;
                                }
                            }
                            let divider = if dir.is_rtl() { more.2 } else { more.0 };
                            ink.vline(divider, more.1 + 10.0, more.3 - 10.0, ink_c, 0.28)?;
                            let center_x = (main.0 + main.2) * 0.5;
                            ink.glyph(
                                tile.glyph,
                                (
                                    center_x - 10.0,
                                    main.1 + 7.0,
                                    center_x + 10.0,
                                    main.1 + 27.0,
                                ),
                                17.0,
                                ink_c,
                                0.95,
                            )?;
                            ink.text(
                                tile.label,
                                10.0,
                                true,
                                0,
                                (main.0 + 2.0, main.1 + 28.0, main.2 - 2.0, main.1 + 48.0),
                                ink_c,
                                0.98,
                            )?;
                            ink.text(
                                if tile.on {
                                    loc::t(loc::Key::QuickOn)
                                } else {
                                    loc::t(loc::Key::QuickOff)
                                },
                                9.0,
                                false,
                                0,
                                (main.0 + 2.0, main.1 + 47.0, main.2 - 2.0, main.3 - 4.0),
                                if tile.on { pal.selected_fg } else { muted },
                                0.9,
                            )?;
                            ink.glyph(
                                opentaskbar_ui::direction::glyph(glyph::CHEVRON_RIGHT),
                                more,
                                10.0,
                                ink_c,
                                0.9,
                            )?;
                        }
                        if let Some(&rect) = sys.tiles.get(2) {
                            draw_tile(&quick.night_light, 4, rect)?;
                        }
                    } else if quick.page
                        == crate::widgets::island_system::QuickSettingsPage::DisplaySound
                    {
                        for (index, tile) in [&quick.mute, &quick.night_light, &quick.keep_awake]
                            .into_iter()
                            .enumerate()
                        {
                            if let Some(&rect) = sys.tiles.get(index) {
                                draw_tile(tile, index, rect)?;
                            }
                        }
                    } else {
                        for (index, tile) in [&quick.battery_saver, &quick.focus, &quick.airplane]
                            .into_iter()
                            .enumerate()
                        {
                            if let Some(&rect) = sys.tiles.get(index) {
                                draw_tile(tile, index, rect)?;
                            }
                        }
                        if quick.power_mode_supported {
                            if let Some(&header) = sys.section_headers.first() {
                                ink.text(
                                    loc::t(loc::Key::WidgetPowerMode),
                                    12.0,
                                    true,
                                    1,
                                    header,
                                    muted,
                                    0.96,
                                )?;
                            }
                            let modes = [
                                (
                                    opentaskbar_platform::power_mode::PowerMode::BestEfficiency,
                                    loc::t(loc::Key::PowerModeShortEfficiency),
                                ),
                                (
                                    opentaskbar_platform::power_mode::PowerMode::Balanced,
                                    loc::t(loc::Key::PowerModeShortBalanced),
                                ),
                                (
                                    opentaskbar_platform::power_mode::PowerMode::BestPerformance,
                                    loc::t(loc::Key::PowerModeShortPerformance),
                                ),
                            ];
                            for (index, (mode, label)) in modes.into_iter().enumerate() {
                                let Some(&rect) = sys.values.get(index) else {
                                    continue;
                                };
                                let selected = mode == quick.power_mode;
                                if index == 0
                                    && let Some(last) = sys.values.get(2)
                                {
                                    let group =
                                        (rect.0.min(last.0), rect.1, rect.2.max(last.2), rect.3);
                                    ink.fill(group, 10.0, ink.theme_ink(), soft)?;
                                    ink.outline(group, 10.0, pal.border_rgb, 0.8)?;
                                }
                                if selected {
                                    ink.fill(
                                        (rect.0 + 2.0, rect.1 + 2.0, rect.2 - 2.0, rect.3 - 2.0),
                                        8.0,
                                        pal.selected_fill,
                                        if pressed(index + 3) { 0.78 } else { 1.0 },
                                    )?;
                                } else if hovered(index + 3) || pressed(index + 3) {
                                    ink.fill(
                                        (rect.0 + 2.0, rect.1 + 2.0, rect.2 - 2.0, rect.3 - 2.0),
                                        8.0,
                                        ink.theme_ink(),
                                        if pressed(index + 3) { 0.12 } else { 0.06 },
                                    )?;
                                }
                                if index > 0 {
                                    let previous = sys.values[index - 1];
                                    let divider = if previous.2 <= rect.0 {
                                        previous.2
                                    } else {
                                        rect.2
                                    };
                                    ink.vline(
                                        divider,
                                        rect.1 + 9.0,
                                        rect.3 - 9.0,
                                        pal.border_rgb,
                                        0.5,
                                    )?;
                                }
                                let font_size = if ink.measure(label, 12.0, selected)
                                    > rect.2 - rect.0 - 12.0
                                {
                                    11.0
                                } else {
                                    12.0
                                };
                                ink.text(
                                    label,
                                    font_size,
                                    selected,
                                    0,
                                    rect,
                                    if selected { pal.selected_fg } else { fg },
                                    0.98,
                                )?;
                            }
                        }
                        if let Some(rect) = sys.settings_button {
                            let action_index =
                                layout.buttons.len().saturating_sub(sys.page_dots.len() + 1);
                            ink.button(
                                rect,
                                8.0,
                                false,
                                hovered(action_index),
                                pressed(action_index),
                            )?;
                            if !hovered(action_index) && !pressed(action_index) {
                                ink.outline(rect, 8.0, pal.border_rgb, 0.8)?;
                            }
                            ink.text(
                                loc::t(loc::Key::QuickSettingsSystemSettings),
                                11.0,
                                false,
                                0,
                                rect,
                                fg,
                                0.98,
                            )?;
                        }
                    }
                    if quick.view == crate::widgets::island_system::QuickSettingsView::Home {
                        let dot_start = layout.buttons.len().saturating_sub(sys.page_dots.len());
                        for (index, rect) in sys.page_dots.iter().copied().enumerate() {
                            let action_index = dot_start + index;
                            let active = index == quick.page.index();
                            let center_x = (rect.0 + rect.2) * 0.5;
                            let center_y = (rect.1 + rect.3) * 0.5;
                            let dot = if active {
                                (
                                    center_x - 3.0,
                                    center_y - 9.0,
                                    center_x + 3.0,
                                    center_y + 9.0,
                                )
                            } else {
                                (
                                    center_x - 3.0,
                                    center_y - 3.0,
                                    center_x + 3.0,
                                    center_y + 3.0,
                                )
                            };
                            ink.fill(
                                dot,
                                if active { 6.0 } else { 3.0 },
                                if active { accent } else { muted },
                                if active {
                                    1.0
                                } else if hovered(action_index) || pressed(action_index) {
                                    0.78
                                } else {
                                    0.46
                                },
                            )?;
                        }
                        for (index, slider) in sys.sliders.iter().enumerate() {
                            let (label, value, muted_value, ratio, slider_glyph) = match slider.kind
                            {
                                SystemSlider::Volume => (
                                    loc::t(loc::Key::LauncherSound),
                                    quick.volume.min(100),
                                    quick.muted,
                                    quick.volume.min(100) as f32 / 100.0,
                                    glyph::SPEAKER,
                                ),
                                SystemSlider::Microphone => {
                                    let (value, is_muted) = quick.microphone.unwrap_or((0, true));
                                    (
                                        loc::t(loc::Key::Microphone),
                                        value.min(100),
                                        is_muted,
                                        if is_muted {
                                            0.0
                                        } else {
                                            value.min(100) as f32 / 100.0
                                        },
                                        "\u{E720}",
                                    )
                                }
                                SystemSlider::Brightness => {
                                    let value = quick.brightness.unwrap_or(0);
                                    (
                                        quick.brightness_label,
                                        u32::from(value),
                                        false,
                                        f32::from(value) / 100.0,
                                        glyph::BRIGHTNESS,
                                    )
                                }
                                SystemSlider::Opacity => (
                                    quick.opacity_label,
                                    u32::from(quick.opacity),
                                    false,
                                    (f32::from(quick.opacity) - 20.0) / 80.0,
                                    glyph::OPACITY,
                                ),
                                SystemSlider::Application(_) => continue,
                            };
                            let display_value = if muted_value {
                                loc::t(loc::Key::AudioMuted).to_owned()
                            } else {
                                crate::widgets::format_percent(value)
                            };
                            ink.text(label, 13.0, false, 1, slider.label, fg, 0.98)?;
                            ink.text(&display_value, 13.0, true, 2, slider.label, fg, 0.98)?;
                            paint_pill_slider(&ink, slider.track, ratio, slider_glyph)?;
                            if hovered(layout.buttons.len() + index) {
                                ink.outline(slider.track, 10.0, accent, 1.0)?;
                            }
                        }
                    }
                }
                SystemCard::Timer { clock, countdown } => {
                    if let Some(&value) = sys.values.first() {
                        let size = if countdown.is_some() { 40.0 } else { 34.0 };
                        ink.text(clock, size, true, 1, value, fg, 0.98)?;
                        if let Some(countdown) = countdown {
                            let total = format!("/ {}", countdown.total);
                            ink.text(&total, 13.0, false, 2, value, muted, 0.95)?;
                        }
                    }
                    if let Some(countdown) = countdown {
                        let chip_w = ink.measure(&countdown.status, 11.0, true) + 16.0;
                        let (ml, mr) = opentaskbar_ui::direction::mirror_span(
                            dir,
                            title.0,
                            title.2,
                            title.2 - chip_w,
                            title.2,
                        );
                        let chip = (ml, title.1, mr, title.3);
                        let (chip_color, chip_fill) = if countdown.running {
                            (accent, 0.18)
                        } else {
                            (muted, 0.12)
                        };
                        ink.fill(chip, 8.0, chip_color, chip_fill)?;
                        ink.text(&countdown.status, 11.0, true, 0, chip, chip_color, 0.98)?;
                        if let Some(bar) = sys.timeline {
                            ink.bar(bar, countdown.ratio, accent)?;
                        }
                    }
                    for (i, (action, &rect)) in spec.actions.iter().zip(&layout.buttons).enumerate()
                    {
                        if action.id.starts_with("preset:") {
                            // `primary` marks the configured duration.
                            if action.primary {
                                ink.fill(rect, 8.0, accent, 0.18)?;
                                ink.text(&action.label, 12.0, true, 0, rect, accent, 0.98)?;
                            } else {
                                ink.button(rect, 8.0, false, hovered(i), pressed(i))?;
                                ink.text(&action.label, 12.0, false, 0, rect, fg, 0.92)?;
                            }
                        } else if action.primary {
                            let alpha = if pressed(i) {
                                0.78
                            } else if hovered(i) {
                                1.0
                            } else {
                                0.92
                            };
                            ink.fill(rect, 12.0, accent, alpha)?;
                            ink.text(&action.label, 13.0, true, 0, rect, accent_fg, 0.98)?;
                        } else {
                            ink.button(rect, 12.0, false, hovered(i), pressed(i))?;
                            ink.outline(rect, 12.0, pal.border_rgb, 0.8)?;
                            ink.text(&action.label, 13.0, true, 0, rect, fg, 0.98)?;
                        }
                    }
                }
                SystemCard::Day {
                    percent,
                    hours,
                    segments,
                    start_label,
                    end_label,
                    remaining,
                    metrics,
                } => {
                    let span = if !dir.is_rtl() {
                        (title_r + 8.0, title.1, t_xr, title.3)
                    } else {
                        (t_xl, title.1, title_l - 8.0, title.3)
                    };
                    ink.text(remaining, 12.0, false, 2, span, muted, 1.0)?;
                    if let Some(&value) = sys.values.first() {
                        ink.text(percent, 34.0, true, 0, value, fg, 0.98)?;
                    }
                    for ((value, label), &cell) in metrics.iter().zip(&sys.tiles) {
                        ink.fill(cell, 8.0, ink.theme_ink(), soft)?;
                        let (l, t, r, b) = (cell.0 + 10.0, cell.1, cell.2 - 10.0, cell.3);
                        ink.text(value, 15.0, true, 0, (l, t + 4.0, r, t + 26.0), fg, 0.98)?;
                        ink.text(
                            label,
                            12.0,
                            false,
                            0,
                            (l, t + 26.0, r, b - 4.0),
                            muted,
                            0.95,
                        )?;
                    }
                    if let Some(line) = sys.timeline {
                        let count = (*segments).max(1);
                        let gap = if count > 24 { 2.0 } else { 3.0 };
                        let cell = ((line.2 - line.0) - gap * (count - 1) as f32) / count as f32;
                        for idx in 0..count {
                            let visual = opentaskbar_ui::direction::grid_col(
                                dir,
                                idx as usize,
                                count as usize,
                            );
                            let x = line.0 + visual as f32 * (cell + gap);
                            let passed = (idx as f32) < *hours;
                            let (color, alpha) = if passed {
                                (accent, 0.9)
                            } else {
                                (ink.theme_ink(), soft)
                            };
                            ink.fill((x, line.1, x + cell, line.3), 2.0, color, alpha)?;
                        }
                    }
                    if let Some(labels) = sys.timeline_labels {
                        ink.text(start_label, 12.0, false, 1, labels, muted, 0.9)?;
                        ink.text(end_label, 12.0, false, 2, labels, muted, 0.9)?;
                    }
                }
            }
            dc.SetTransform(&raw const prev);
            Ok(())
        })
    }

    /// Paints an idle System & Controls card for the isolated Preview Studio.
    pub(crate) fn paint_island_system_preview_to<R>(
        &self,
        card: &SystemCard,
        spec: &IslandDetailSpec,
        layout: &IslandDetailLayout,
        options: SystemSurfacePaintOptions,
        target: impl FnOnce(
            &DcompEngine,
            u32,
            u32,
            &mut dyn FnMut(&ID2D1RenderTarget) -> Result<()>,
        ) -> Result<R>,
    ) -> Result<R> {
        self.paint_island_system_surface_to(
            card,
            spec,
            layout,
            options,
            &SystemCardState {
                hovered: None,
                pressed: None,
            },
            target,
        )
    }

    /// Paints a compact System & Controls capsule directly onto an active D2D context
    /// so Dock chips (`DayProgress`, `Timed`) share the exact Dynamic Island pill renderer.
    ///
    /// # Safety
    /// `dc` must be between `BeginDraw` and `EndDraw` with the DPI transform applied.
    pub(crate) unsafe fn draw_system_pill(
        &self,
        dc: &ID2D1RenderTarget,
        pill: &SystemPill,
        width_dips: f32,
        height_dips: f32,
        is_dark: bool,
    ) -> Result<()> {
        let flex = (width_dips - self.system_pill_width(pill)).max(0.0);
        let mut ink = Ink::new(self, dc, (0.0, 0.0), is_dark)?;
        if let Some(colors) = crate::platform::win32::forced_window_colors() {
            ink.pal = high_contrast_palette(ink.pal, colors);
        }
        // SAFETY: caller guarantees `dc` is live between BeginDraw and EndDraw.
        unsafe { paint_pill(&ink, pill, width_dips, height_dips, flex) }
    }

    /// Paints a Period Progress dock chip in its configured display mode (`Both`, `Bar`, or `Percent`)
    /// without a prefix unit label (unit stays in tooltip and flyout).
    ///
    /// # Safety
    /// `dc` must be between `BeginDraw` and `EndDraw` with the DPI transform applied.
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn draw_period_progress_chip(
        &self,
        dc: &ID2D1RenderTarget,
        period: &str,
        percent: &str,
        ratio: f32,
        mode: PeriodProgressChipMode,
        width_dips: f32,
        height_dips: f32,
        is_dark: bool,
    ) -> Result<()> {
        let mut ink = Ink::new(self, dc, (0.0, 0.0), is_dark)?;
        if let Some(colors) = crate::platform::win32::forced_window_colors() {
            ink.pal = high_contrast_palette(ink.pal, colors);
        }
        let fg = ink.pal.text_primary;
        let accent = ink.pal.accent;
        let compact = height_dips <= 42.0;
        let pad = if compact { 9.0 } else { 10.0 };
        let cy = height_dips * 0.5;
        let seg_h = if compact { 11.0 } else { 12.0 };
        let seg_top = (cy - seg_h * 0.5).round();
        let lit = (ratio.clamp(0.0, 1.0) * 10.0).round() as usize;

        let dir = opentaskbar_ui::direction::direction();
        let chip_w = width_dips;
        let label_w = 40.0;
        let width_dips = (chip_w - label_w).max(1.0);
        let span = |l, r| opentaskbar_ui::direction::mirror_span(dir, 0.0, chip_w, l, r);
        let m = |l: f32, r: f32| span(l + label_w, r + label_w);
        // SAFETY: caller guarantees `dc` is live between BeginDraw and EndDraw.
        unsafe {
            let (l, r) = span(4.0, label_w + 4.0);
            ink.text(
                period,
                10.5,
                true,
                0,
                (l, 0.0, r, height_dips),
                ink.pal.text_secondary,
                1.0,
            )?;
            match mode {
                PeriodProgressChipMode::Percent => {
                    let (left, right) = m(4.0, (width_dips - 4.0).max(8.0));
                    ink.text(
                        percent,
                        12.5,
                        true,
                        0,
                        (left, 0.0, right, height_dips),
                        fg,
                        0.98,
                    )?;
                }
                PeriodProgressChipMode::Bar => {
                    let avail_w = (width_dips - pad * 2.0).max(30.0);
                    let gap = 2.0_f32;
                    let seg_w = ((avail_w - gap * 9.0) / 10.0).clamp(3.0, 5.0).floor();
                    let total_w = seg_w * 10.0 + gap * 9.0;
                    let start_x = ((width_dips - total_w) * 0.5).round().max(pad);
                    for i in 0..10 {
                        let left = (start_x + i as f32 * (seg_w + gap)).round();
                        if left + seg_w > width_dips - pad + 1.0 {
                            break;
                        }
                        let (ml, mr) = m(left, left + seg_w);
                        let (color, alpha) = if i < lit {
                            (accent, 0.95)
                        } else {
                            (ink.theme_ink(), if ink.is_dark { 0.14 } else { 0.10 })
                        };
                        ink.fill((ml, seg_top, mr, seg_top + seg_h), 1.5, color, alpha)?;
                    }
                }
                PeriodProgressChipMode::Both => {
                    let pct_w = ink.measure(percent, 12.5, true);
                    let (pl, pr) = m(pad, pad + pct_w + 1.0);
                    ink.text(percent, 12.5, true, 1, (pl, 0.0, pr, height_dips), fg, 0.98)?;
                    let dx = pad + pct_w + 7.0;
                    let avail_w = (width_dips - pad - dx).max(30.0);
                    let gap = 2.0_f32;
                    let seg_w = ((avail_w - gap * 9.0) / 10.0).clamp(3.0, 5.0).floor();
                    for i in 0..10 {
                        let left = (dx + i as f32 * (seg_w + gap)).round();
                        if left + seg_w > width_dips - pad + 1.0 {
                            break;
                        }
                        let (ml, mr) = m(left, left + seg_w);
                        let (color, alpha) = if i < lit {
                            (accent, 0.95)
                        } else {
                            (ink.theme_ink(), if ink.is_dark { 0.14 } else { 0.10 })
                        };
                        ink.fill((ml, seg_top, mr, seg_top + seg_h), 1.5, color, alpha)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Left-aligned compact capsule content for a System & Controls widget.
    pub(crate) fn create_system_pill_surface(
        &self,
        pill: &SystemPill,
        width_dips: f32,
        height_dips: f32,
        options: SystemSurfacePaintOptions,
    ) -> Result<IDCompositionSurface> {
        self.paint_system_pill_surface(
            pill,
            width_dips,
            height_dips,
            options,
            |engine, w, h, paint| engine.draw_surface(w, h, |dc, _, _| paint(dc)),
        )
    }

    /// The body of [`Self::create_system_pill_surface`] over an arbitrary
    /// render target (the drag ghost paints it into a DIB).
    pub(crate) fn paint_system_pill_surface<R>(
        &self,
        pill: &SystemPill,
        width_dips: f32,
        height_dips: f32,
        options: SystemSurfacePaintOptions,
        target: impl FnOnce(
            &DcompEngine,
            u32,
            u32,
            &mut dyn FnMut(&ID2D1RenderTarget) -> Result<()>,
        ) -> Result<R>,
    ) -> Result<R> {
        let dpi = options.dpi.max(0.5);
        let w_px = surface_px(width_dips, dpi);
        let h_px = surface_px(height_dips, dpi);
        let flex = (width_dips - self.system_pill_width(pill)).max(0.0);
        self.draw_chip_to(target, w_px, h_px, |dc| unsafe {
            let prev = set_dpi_transform(dc, dpi);
            let mut ink = Ink::new(self, dc, (0.0, 0.0), options.is_dark)?;
            if let Some(colors) = options.system_colors {
                ink.pal = high_contrast_palette(ink.pal, colors);
            }
            paint_pill(&ink, pill, width_dips, height_dips, flex)?;
            dc.SetTransform(&raw const prev);
            Ok(())
        })
    }

    /// Natural width of a compact System & Controls capsule.
    pub(crate) fn system_pill_width(&self, pill: &SystemPill) -> f32 {
        pill_width(pill, &|text, size, bold| {
            measure_text(self, text, size, bold)
        })
    }
}

/// Advance width of single-line `text` in the island UI font.
pub(super) fn measure_text(engine: &DcompEngine, text: &str, size: f32, bold: bool) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let Ok(fmt) = engine.cached_text_format(design::fonts::scaled_size(size), bold, 1) else {
        return 0.0;
    };
    engine.measure_chip_text(text, &fmt, 40.0)
}

/// Minimum widths of the flexible element of each pill (name, bar, unit).
const FLEX_NAME_MAX: f32 = 140.0;
const FLEX_BAR_MIN: f32 = 72.0;

fn pill_width(pill: &SystemPill, measure: &dyn Fn(&str, f32, bool) -> f32) -> f32 {
    let pct = |v: u32| crate::widgets::format_percent(v);
    match pill {
        SystemPill::Wireless(row) => match row {
            Some(row) => {
                PILL_PAD
                    + 24.0
                    + measure(&row.name, 13.0, true).min(FLEX_NAME_MAX)
                    + 10.0
                    + measure(&pct(row.percent), 12.0, true)
                    + 6.0
                    + 25.0
                    + PILL_PAD
            }
            None => PILL_PAD * 2.0 + 24.0 + measure("–", 13.0, true),
        },
        SystemPill::Storage {
            label, capacity, ..
        } => {
            PILL_PAD
                + 24.0
                + measure(label, 13.0, true)
                + 8.0
                + FLEX_BAR_MIN
                + 8.0
                + measure(capacity, 12.0, false)
                + PILL_PAD
        }
        SystemPill::Stats {
            cpu_label,
            cpu,
            memory,
            gpu,
            temperature,
            ..
        } => {
            let mut w = PILL_PAD + measure(cpu_label, 11.0, false) + 4.0 + measure(cpu, 13.0, true);
            w += 8.0 + PILL_SPARK_W;
            if let Some((label, value)) = memory {
                w += 17.0 + measure(label, 11.0, false) + 4.0 + measure(value, 13.0, true);
            }
            if let Some((label, value)) = gpu {
                w += 17.0 + measure(label, 11.0, false) + 4.0 + measure(value, 13.0, true);
            }
            if let Some(temp) = temperature {
                w += 17.0 + measure(temp, 12.0, false);
            }
            w + PILL_PAD
        }
        SystemPill::Net { down, up, unit, .. } => {
            PILL_PAD
                + measure("↓", 13.0, true)
                + 3.0
                + measure(down, 13.0, true)
                + 8.0
                + measure("↑", 13.0, true)
                + 3.0
                + measure(up, 13.0, true)
                + 6.0
                + measure(unit, 11.0, false)
                + 10.0
                + PILL_SPARK_W
                + PILL_PAD
        }
        SystemPill::Audio { volume, .. } => {
            PILL_PAD
                + 26.0
                + 84.0
                + 8.0
                + measure(&pct(*volume), 12.0, true).max(measure("100%", 12.0, true))
                + PILL_PAD
        }
        SystemPill::Quick { .. } => crate::dock::dynamic_island::QUICK_PILL_WIDTH_DIPS,
        SystemPill::Timer { text, .. } => {
            PILL_PAD + 26.0 + measure(text, 13.0, true) + PILL_PAD + 2.0
        }
        SystemPill::Day {
            label,
            percent,
            mode,
            ..
        } => {
            let percent_width = || measure(percent, 12.5, true).max(measure("100%", 12.5, true));
            let progress_width = match mode {
                PeriodProgressChipMode::Both => percent_width() + 8.0 + 68.0,
                PeriodProgressChipMode::Bar => 68.0,
                PeriodProgressChipMode::Percent => percent_width(),
            };
            PILL_PAD * 2.0 + measure(label, 11.0, false) + 5.0 + progress_width
        }
    }
}

unsafe fn paint_pill(
    ink: &Ink<'_>,
    pill: &SystemPill,
    width: f32,
    height: f32,
    flex: f32,
) -> Result<()> {
    let pal = ink.pal;
    let fg = pal.text_primary;
    let muted = pal.text_secondary;
    let accent = pal.widget_accent;
    let accent_fg = ink.accent_foreground();
    let cy = height * 0.5;
    let dir = opentaskbar_ui::direction::direction();
    let full = |l: f32, r: f32| -> Rect {
        let (ml, mr) = opentaskbar_ui::direction::mirror_span(dir, 0.0, width, l, r);
        (ml, 0.0, mr, height)
    };
    let flip = |r: Rect| -> Rect {
        let (ml, mr) = opentaskbar_ui::direction::mirror_span(dir, 0.0, width, r.0, r.2);
        (ml, r.1, mr, r.3)
    };
    let mut x = PILL_PAD;
    // Draws text at the cursor and advances it.
    let put =
        |x: &mut f32, text: &str, size: f32, bold: bool, color: Rgb, gap: f32| -> Result<()> {
            let w = ink.measure(text, size, bold);
            unsafe { ink.text(text, size, bold, 1, full(*x, *x + w + 1.0), color, 0.98)? };
            *x += w + gap;
            Ok(())
        };
    let separator = |x: &mut f32| -> Result<()> {
        *x += 8.0;
        let (sx, _) = opentaskbar_ui::direction::mirror_span(dir, 0.0, width, *x, *x);
        unsafe { ink.vline(sx, cy - 8.0, cy + 8.0, pal.border_rgb, 0.9)? };
        *x += 9.0;
        Ok(())
    };
    unsafe {
        match pill {
            SystemPill::Wireless(row) => {
                use opentaskbar_ui::chip_spec::WirelessChipState;
                let Some(WirelessRow {
                    glyph: device_glyph,
                    name,
                    percent,
                    state,
                    ..
                }) = row
                else {
                    ink.glyph("\u{E702}", full(x, x + 18.0), 15.0, fg, 0.9)?;
                    ink.text(
                        "–",
                        13.0,
                        true,
                        1,
                        full(x + 24.0, width - PILL_PAD),
                        muted,
                        0.9,
                    )?;
                    return Ok(());
                };
                let pct_col = match state {
                    WirelessChipState::Charging => pal.success,
                    WirelessChipState::Low => pal.warning,
                    WirelessChipState::Critical => pal.danger_fg,
                    _ => muted,
                };
                ink.glyph(device_glyph, full(x, x + 18.0), 15.0, fg, 0.92)?;
                x += 24.0;
                let cap = (
                    width - PILL_PAD - 25.0,
                    cy - 6.0,
                    width - PILL_PAD,
                    cy + 6.0,
                );
                ink.battery(
                    flip(cap),
                    if *state == WirelessChipState::Disconnected {
                        0
                    } else {
                        *percent
                    },
                    *state == WirelessChipState::Charging,
                )?;
                let pct = match state {
                    WirelessChipState::Disconnected => "–".to_owned(),
                    WirelessChipState::Sleeping => {
                        format!("~{}", crate::widgets::format_percent(*percent))
                    }
                    WirelessChipState::Low => {
                        format!("△ {}", crate::widgets::format_percent(*percent))
                    }
                    WirelessChipState::Critical => {
                        format!("! {}", crate::widgets::format_percent(*percent))
                    }
                    WirelessChipState::Charging => {
                        format!("⚡ {}", crate::widgets::format_percent(*percent))
                    }
                    WirelessChipState::Normal => crate::widgets::format_percent(*percent),
                };
                let pct_w = ink.measure(&pct, 12.0, true);
                let pct_l = cap.0 - 6.0 - pct_w;
                ink.text(&pct, 12.0, true, 1, full(pct_l, cap.0), pct_col, 0.98)?;
                ink.text(name, 13.0, true, 1, full(x, pct_l - 10.0), fg, 0.98)?;
            }
            SystemPill::Storage {
                label,
                capacity,
                used_ratio,
            } => {
                ink.glyph(glyph::STORAGE, full(x, x + 18.0), 15.0, fg, 0.92)?;
                x += 24.0;
                put(&mut x, label, 13.0, true, fg, 8.0)?;
                let bar_w = FLEX_BAR_MIN + flex;
                ink.bar(
                    flip((x, cy - 3.0, x + bar_w, cy + 3.0)),
                    *used_ratio,
                    accent,
                )?;
                x += bar_w + 8.0;
                put(&mut x, capacity, 12.0, false, muted, 0.0)?;
            }
            SystemPill::Stats {
                cpu_label,
                cpu,
                history,
                memory,
                gpu,
                temperature,
            } => {
                put(&mut x, cpu_label, 11.0, false, muted, 4.0)?;
                put(&mut x, cpu, 13.0, true, fg, 8.0)?;
                ink.sparkline(
                    flip((x, cy - 9.0, x + PILL_SPARK_W, cy + 9.0)),
                    history,
                    accent,
                    0.0,
                )?;
                x += PILL_SPARK_W;
                if let Some((label, value)) = memory {
                    separator(&mut x)?;
                    put(&mut x, label, 11.0, false, muted, 4.0)?;
                    put(&mut x, value, 13.0, true, fg, 0.0)?;
                }
                if let Some((label, value)) = gpu {
                    separator(&mut x)?;
                    put(&mut x, label, 11.0, false, muted, 4.0)?;
                    put(&mut x, value, 13.0, true, fg, 0.0)?;
                }
                if let Some(temp) = temperature {
                    separator(&mut x)?;
                    put(&mut x, temp, 12.0, false, muted, 0.0)?;
                }
            }
            SystemPill::Net {
                down,
                up,
                unit,
                history,
            } => {
                put(&mut x, "↓", 13.0, true, accent, 3.0)?;
                put(&mut x, down, 13.0, true, fg, 8.0)?;
                put(&mut x, "↑", 13.0, true, pal.success, 3.0)?;
                put(&mut x, up, 13.0, true, fg, 6.0)?;
                put(&mut x, unit, 11.0, false, muted, 0.0)?;
                let spark_l = width - PILL_PAD - PILL_SPARK_W;
                ink.sparkline(
                    flip((spark_l, cy - 9.0, width - PILL_PAD, cy + 9.0)),
                    history,
                    pal.success,
                    0.0,
                )?;
            }
            SystemPill::Audio {
                volume,
                muted: silent,
            } => {
                ink.glyph(
                    speaker_glyph(*volume, *silent),
                    full(x, x + 18.0),
                    15.0,
                    fg,
                    0.92,
                )?;
                x += 26.0;
                let value = if *silent { 0 } else { *volume };
                let pct = crate::widgets::format_percent(value);
                let pct_w = ink.measure(&pct, 12.0, true);
                let bar_r = width - PILL_PAD - pct_w - 8.0;
                ink.bar(
                    flip((x, cy - 3.0, bar_r, cy + 3.0)),
                    value as f32 / 100.0,
                    accent,
                )?;
                ink.text(
                    &pct,
                    12.0,
                    true,
                    2,
                    full(bar_r, width - PILL_PAD),
                    muted,
                    0.98,
                )?;
            }
            SystemPill::Quick {
                wifi,
                bluetooth,
                night_light,
                opacity,
            } => {
                let regions = quick_pill_layout(width, height);
                let split = |main: Rect, more: Rect, on: bool, g: &str| -> Result<()> {
                    let (whole, divider) = pill_split_rects(main, more, dir.is_rtl());
                    let (fill, alpha, ink_c) = if on {
                        (accent, 1.0, accent_fg)
                    } else {
                        (ink.theme_ink(), if ink.is_dark { 0.10 } else { 0.07 }, fg)
                    };
                    ink.fill(whole, 13.0, fill, alpha)?;
                    ink.vline(divider, more.1 + 6.0, more.3 - 6.0, ink_c, 0.35)?;
                    ink.glyph(g, main, 14.0, ink_c, 0.98)?;
                    ink.glyph(
                        opentaskbar_ui::direction::glyph(glyph::CHEVRON_RIGHT),
                        more,
                        9.0,
                        ink_c,
                        0.95,
                    )?;
                    Ok(())
                };
                split(regions.wifi, regions.wifi_more, *wifi, glyph::WIFI)?;
                split(
                    regions.bluetooth,
                    regions.bluetooth_more,
                    *bluetooth,
                    glyph::BLUETOOTH,
                )?;
                for (rect, on, g) in [
                    (regions.night_light, *night_light, glyph::NIGHT_LIGHT),
                    (regions.do_not_disturb, false, glyph::DO_NOT_DISTURB),
                ] {
                    let (fill, alpha, ink_c) = if on {
                        (accent, 1.0, accent_fg)
                    } else {
                        (ink.theme_ink(), if ink.is_dark { 0.10 } else { 0.07 }, fg)
                    };
                    ink.fill(rect, 13.0, fill, alpha)?;
                    ink.glyph(g, rect, 14.0, ink_c, 0.98)?;
                }
                ink.vline(regions.separator_x, cy - 9.0, cy + 9.0, pal.border_rgb, 0.9)?;
                ink.glyph(glyph::OPACITY, regions.opacity_icon, 14.0, fg, 0.9)?;
                let ratio = (f32::from(*opacity) - 20.0) / 80.0;
                paint_thumb_slider(ink, regions.opacity_track, ratio, accent)?;
                ink.text(
                    &crate::widgets::format_percent(u32::from(*opacity)),
                    12.0,
                    true,
                    2,
                    regions.opacity_value,
                    muted,
                    0.98,
                )?;
            }
            SystemPill::Timer {
                glyph: g,
                text,
                focus,
            } => {
                let color = if *focus { pal.accent } else { muted };
                let text_w = ink.measure(text, 13.0, true) + 2.0;
                let icon_space = if width >= text_w + 33.0 { 25.0 } else { 0.0 };
                let start = ((width - text_w - icon_space) * 0.5)
                    .clamp(0.0, PILL_PAD)
                    .round();
                if icon_space > 0.0 {
                    ink.glyph(g, full(start, start + 18.0), 15.0, color, 0.96)?;
                }
                ink.text(
                    text,
                    13.0,
                    true,
                    1,
                    full(start + icon_space, width - start),
                    fg,
                    0.98,
                )?;
            }
            SystemPill::Day {
                label,
                percent,
                ratio,
                mode,
            } => {
                let compact = height <= 42.0;
                let pad = if compact { 10.0 } else { PILL_PAD };
                let mut dx = pad;
                put(&mut dx, label, 11.0, false, muted, 5.0)?;
                if *mode != PeriodProgressChipMode::Bar {
                    put(&mut dx, percent, 12.5, true, fg, 8.0)?;
                }
                if *mode == PeriodProgressChipMode::Percent {
                    return Ok(());
                }
                let avail_w = (width - pad - dx).max(30.0);
                let gap = 2.0_f32;
                let seg_w = ((avail_w - gap * 9.0) / 10.0).clamp(3.0, 5.0).floor();
                let seg_h = if compact { 11.0 } else { 12.0 };
                let seg_top = (cy - seg_h * 0.5).round();
                let lit = (ratio.clamp(0.0, 1.0) * 10.0).round() as usize;
                for i in 0..10 {
                    let left = (dx + i as f32 * (seg_w + gap)).round();
                    if left + seg_w > width - pad + 1.0 {
                        break;
                    }
                    let (color, alpha) = if i < lit {
                        (accent, 0.95)
                    } else {
                        (ink.theme_ink(), if ink.is_dark { 0.14 } else { 0.10 })
                    };
                    let (ml, mr) =
                        opentaskbar_ui::direction::mirror_span(dir, 0.0, width, left, left + seg_w);
                    ink.fill((ml, seg_top, mr, seg_top + seg_h), 1.5, color, alpha)?;
                }
            }
        }
    }
    Ok(())
}

/// Thin track with a filled portion and a round thumb (volume, compact opacity).
unsafe fn paint_thumb_slider(ink: &Ink<'_>, track: Rect, ratio: f32, color: Rgb) -> Result<()> {
    let rtl = opentaskbar_ui::direction::direction().is_rtl();
    let cy = (track.1 + track.3) * 0.5;
    let radius = 7.0;
    let thumb_offset =
        opentaskbar_widgets::media_ext::island_slider_thumb_x(ratio, track.2 - track.0, radius);
    let thumb_x = if rtl {
        track.2 - thumb_offset
    } else {
        track.0 + thumb_offset
    };
    let (fl, fr) = if rtl {
        (thumb_x, track.2)
    } else {
        (track.0, thumb_x)
    };
    unsafe {
        ink.bar((track.0, cy - 2.5, track.2, cy + 2.5), 0.0, color)?;
        ink.fill((fl, cy - 2.5, fr, cy + 2.5), 2.5, color, 0.95)?;
        let brush = ink.brush(color, 1.0);
        ink.dc.FillEllipse(
            &D2D1_ELLIPSE {
                point: ink.point(thumb_x, cy),
                radiusX: radius,
                radiusY: radius,
            },
            brush,
        );
    }
    Ok(())
}

/// Thick rounded value pill with a leading glyph (brightness, opacity).
unsafe fn paint_pill_slider(ink: &Ink<'_>, track: Rect, ratio: f32, g: &str) -> Result<()> {
    let ratio = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dir = opentaskbar_ui::direction::direction();
    let radius = ((track.3 - track.1) * 0.36).clamp(10.0, 18.0);
    let (gl, gr) = opentaskbar_ui::direction::mirror_span(
        dir,
        track.0,
        track.2,
        track.0 + 10.0,
        track.0 + 32.0,
    );
    let glyph_rect = (gl, track.1, gr, track.3);
    // SAFETY: the clip is popped before propagating a failed paint operation.
    unsafe {
        ink.fill(
            track,
            radius,
            ink.theme_ink(),
            if ink.is_dark { 0.16 } else { 0.10 },
        )?;
        ink.glyph(g, glyph_rect, 18.0, ink.theme_ink(), 1.0)?;
        if ratio > 0.0 {
            let extent = (track.2 - track.0) * ratio;
            let (l, r) = if dir.is_rtl() {
                (track.2 - extent, track.2)
            } else {
                (track.0, track.0 + extent)
            };
            ink.dc.PushAxisAlignedClip(
                &ink.d2d((l, track.1, r, track.3)),
                windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            );
            let result = ink
                .fill(track, radius, ink.pal.accent, 1.0)
                .and_then(|()| ink.glyph(g, glyph_rect, 18.0, ink.accent_foreground(), 1.0));
            ink.dc.PopAxisAlignedClip();
            result?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_contrast_system_card_palette_uses_only_the_supplied_pair() {
        let text = (255, 255, 0);
        let background = (0, 0, 0);
        let palette = high_contrast_palette(design::DARK, (text, background));

        assert_eq!(palette.surface, background);
        assert_eq!(palette.elevated, background);
        assert_eq!(palette.text_primary, text);
        assert_eq!(palette.text_secondary, text);
        assert_eq!(palette.accent, text);
        assert_eq!(palette.warning, text);
        assert_eq!(palette.selected_fill, text);
        assert_eq!(palette.selected_fg, background);
    }

    #[test]
    fn high_contrast_system_pill_paints_with_the_supplied_pair() {
        let engine = DcompEngine::for_previews().expect("headless preview engine");
        let pill = SystemPill::Timer {
            glyph: glyph::FOCUS,
            text: "18:45".to_owned(),
            focus: true,
        };
        let image = engine
            .paint_system_pill_surface(
                &pill,
                140.0,
                38.0,
                SystemSurfacePaintOptions {
                    dpi: 1.0,
                    is_dark: true,
                    system_colors: Some(((255, 255, 0), (0, 0, 0))),
                },
                |engine, width, height, paint| {
                    engine.preview_pixels(width, height, &mut |dc| paint(dc))
                },
            )
            .expect("paint high-contrast system pill");

        assert!(
            image.pixels().any(|pixel| {
                pixel[0] == 0 && pixel[1] >= 200 && pixel[2] >= 200 && pixel[3] > 0
            })
        );
    }
}
