//! Color-emphasized Power Mode (`powermode`) gauge rendering.
//!
//! Default `PowerModeAppearance::GaugeLabel` with `color_emphasis == false` stays on the
//! exact pre-existing painter in `paint.rs` (preserving its spring transition and look).
//! The original gauge stays on the painter in `paint.rs`; this module only handles
//! the optional semantic accent and its matching card border.
#![allow(clippy::borrow_as_ptr, clippy::undocumented_unsafe_blocks)]

use crate::dock::dcomp::*;
use opentaskbar_ui::chip_spec::{
    POWER_MODE_CHIP_GAP, POWER_MODE_CHIP_GAUGE, POWER_MODE_CHIP_PAD, PowerModeChipLevel,
};
use windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush;

#[derive(Clone, Copy)]
struct PowerTone {
    rgb: Rgb,
    border_tint: Option<Rgb>,
}

fn resolve_power_tone(
    mode: PowerModeChipLevel,
    color_emphasis: bool,
    available: bool,
    pal: &design::Palette,
    system_colors: Option<(Rgb, Rgb)>,
) -> PowerTone {
    if let Some((ink, _)) = system_colors {
        return PowerTone {
            rgb: ink,
            border_tint: color_emphasis.then_some(ink),
        };
    }
    if !available {
        let muted = pal.text_secondary;
        return PowerTone {
            rgb: muted,
            border_tint: None,
        };
    }
    if color_emphasis {
        let rgb = match mode {
            PowerModeChipLevel::Efficiency => (0x2a, 0xb5, 0x8a),
            PowerModeChipLevel::Balanced => (0x16, 0x84, 0xf2),
            PowerModeChipLevel::Performance => (0xe5, 0x92, 0x3c),
        };
        PowerTone {
            rgb,
            border_tint: Some(rgb),
        }
    } else {
        let rgb = pal.text_primary;
        PowerTone {
            rgb,
            border_tint: None,
        }
    }
}

/// Inputs for painting an opt-in or color-emphasized Power Mode chip appearance.
pub(super) struct PowerModeStylePaint<'a> {
    pub mode: PowerModeChipLevel,
    pub color_emphasis: bool,
    pub label: &'a str,
    pub available: bool,
    pub width_dips: f32,
    pub height_dips: f32,
    pub is_dark: bool,
    pub pal: &'a design::Palette,
    pub border_rgb: Option<Rgb>,
    pub system_colors: Option<(Rgb, Rgb)>,
}

/// Paints the Power Mode chip in the requested appearance and returns the border color
/// that should be passed to `draw_card` (honoring explicit user border over tint).
pub(super) fn power_mode_card_border(args: &PowerModeStylePaint<'_>) -> Option<Rgb> {
    if args.border_rgb.is_some() {
        return args.border_rgb;
    }
    resolve_power_tone(
        args.mode,
        args.color_emphasis,
        args.available,
        args.pal,
        args.system_colors,
    )
    .border_tint
}

/// Paints the color-emphasized Power Mode gauge and label.
pub(super) unsafe fn paint_power_mode_style(
    renderer: &DcompEngine,
    dc: &ID2D1RenderTarget,
    p_brush: &ID2D1SolidColorBrush,
    s_brush: &ID2D1SolidColorBrush,
    args: &PowerModeStylePaint<'_>,
) -> Result<()> {
    let width = args.width_dips;
    let height = args.height_dips;
    let center_y = height * 0.5;
    let tone = resolve_power_tone(
        args.mode,
        args.color_emphasis,
        args.available,
        args.pal,
        args.system_colors,
    );
    let label_brush = if args.available { p_brush } else { s_brush };
    let label_format = renderer.cached_text_format(design::fonts::scaled_size(12.0), true, 1)?;
    let label_width = renderer.measure_chip_text(args.label, &label_format, height);
    let content_width = POWER_MODE_CHIP_GAUGE + POWER_MODE_CHIP_GAP + label_width;
    let start_x = ((width - content_width) * 0.5).max(POWER_MODE_CHIP_PAD - 2.0);
    let gauge_center_x = start_x + POWER_MODE_CHIP_GAUGE * 0.5;
    let track_color = args
        .system_colors
        .map_or(args.pal.text_secondary, |(ink, _)| ink);

    let _ = opentaskbar_ui::flyout::draw_power_gauge_d2d(
        &renderer.d2d_factory,
        dc,
        gauge_center_x,
        center_y,
        7.2,
        args.mode.gauge_ratio(),
        1.55,
        color_rgba(
            track_color.0,
            track_color.1,
            track_color.2,
            if args.is_dark { 0.32 } else { 0.26 },
        ),
        color_rgba(tone.rgb.0, tone.rgb.1, tone.rgb.2, 0.95),
        color_rgba(tone.rgb.0, tone.rgb.1, tone.rgb.2, 1.0),
    );

    let text_left = start_x + POWER_MODE_CHIP_GAUGE + POWER_MODE_CHIP_GAP;
    let max_width = (width - 6.0 - text_left).max(1.0);
    let wide: Vec<u16> = args.label.encode_utf16().collect();
    // SAFETY: `dc` and `renderer` belong to this active Direct2D draw session.
    unsafe {
        if let Ok(layout) = renderer.dwrite_factory.CreateTextLayout(
            &wide,
            &label_format,
            max_width,
            height.max(1.0),
        ) {
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            if let Ok(sign) = renderer
                .dwrite_factory
                .CreateEllipsisTrimmingSign(&label_format)
            {
                let _ = layout.SetTrimming(&trimming, Some(&sign));
            }
            let _ = layout.SetTypography(
                &renderer.tnum_typo,
                windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: wide.len() as u32,
                },
            );
            dc.DrawTextLayout(
                Vector2 {
                    X: text_left,
                    Y: 0.0,
                },
                &layout,
                label_brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
        }
    }
    Ok(())
}
