//! Direct2D renderer for all 6 Network Speed dock chip appearances.
//!
//! Pure lightweight Direct2D primitives (rounded rects, hairlines, glyphs, text)
//! with zero continuous animations and zero extra OS queries.
#![allow(clippy::borrow_as_ptr, clippy::undocumented_unsafe_blocks)]

use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;
use windows::Win32::Graphics::Direct2D::{ID2D1RenderTarget, ID2D1SolidColorBrush};
use windows::Win32::Graphics::DirectWrite::IDWriteTextFormat;
use windows::core::Result;

use opentaskbar_core::i18n as loc;
use opentaskbar_core::settings::NetSpeedAppearance;

use crate::dock::dcomp::*;

const WIFI_GLYPH: &str = "\u{E701}";
const ARROW_DOWN_GLYPH: &str = "\u{E74B}";
const ARROW_UP_GLYPH: &str = "\u{E74A}";
/// Between a number and its unit.
const UNIT_GAP: f32 = 2.5;
/// Slack that keeps a measured text from being trimmed by rounding.
const SLACK: f32 = 1.0;

#[inline]
fn down_rgb(is_dark: bool) -> Rgb {
    if is_dark {
        (0x2e, 0xcc, 0x71)
    } else {
        (0x16, 0xa3, 0x4a)
    }
}

#[inline]
fn up_rgb(is_dark: bool) -> Rgb {
    if is_dark {
        (0x38, 0x98, 0xff)
    } else {
        (0x02, 0x84, 0xc7)
    }
}

/// Splits a formatted speed string such as `"12.4 MB/s"` into `("12.4", "MB/s")`.
fn split_speed(text: &str) -> (&str, &str) {
    text.rsplit_once(' ').unwrap_or((text, ""))
}

/// Number and the longest spelling of its unit that fit in `room` together: `MB/s`, then
/// `MB`, then the number alone. `measure` returns the width of a number with a unit.
fn fit_speed(text: &str, room: f32, measure: impl Fn(&str, &str) -> f32) -> (&str, &str) {
    let (number, unit) = split_speed(text);
    let short = unit.trim_end_matches("/s").trim_end_matches("ps");
    let unit = [unit, short]
        .into_iter()
        .find(|unit| measure(number, unit) <= room)
        .unwrap_or("");
    (number, unit)
}

/// Renders one of the retained Network Speed appearances into `dc`.
#[allow(clippy::too_many_arguments, clippy::fn_params_excessive_bools)]
pub(crate) unsafe fn paint_net_speed_chip<FG, FV, FM, FT>(
    dc: &ID2D1RenderTarget,
    appearance: NetSpeedAppearance,
    down: &str,
    up: &str,
    down_ratio: f32,
    up_ratio: f32,
    show_icon: bool,
    compact: bool,
    width_dips: f32,
    height_dips: f32,
    is_dark: bool,
    tone: super::ChipTone,
    pal: &design::Palette,
    p_brush: &ID2D1SolidColorBrush,
    s_brush: &ID2D1SolidColorBrush,
    tr_brush: &ID2D1SolidColorBrush,
    fmt_11_b_l: &IDWriteTextFormat,
    fmt_11_b_r: &IDWriteTextFormat,
    fmt_10_l: &IDWriteTextFormat,
    fmt_9_l: &IDWriteTextFormat,
    draw_glyph: &FG,
    draw_vdiv: &FV,
    measure_text_w: &FM,
    draw_text: &FT,
) -> Result<()>
where
    FG: Fn(&str, D2D_RECT_F, f32, Rgb, f32) -> Result<()>,
    FV: Fn(f32, f32),
    FM: Fn(&str, &IDWriteTextFormat) -> f32,
    FT: Fn(&str, &IDWriteTextFormat, D2D_RECT_F, &ID2D1SolidColorBrush),
{
    let down_col = tone.rgb(down_rgb(is_dark));
    let up_col = tone.rgb(up_rgb(is_dark));
    let cy = height_dips * 0.5;
    let pad_x = if compact { 7.0 } else { 8.0 };

    let content_x = if show_icon {
        draw_glyph(
            WIFI_GLYPH,
            rect(pad_x, cy - 7.5, pad_x + 14.0, cy + 7.5),
            13.0,
            pal.text_secondary,
            0.90,
        )?;
        pad_x + 18.0
    } else {
        pad_x
    };
    let right_edge = (width_dips - pad_x).max(content_x + 12.0);
    let avail_w = (right_edge - content_x).max(12.0);
    // A bold number with a small unit after it.
    let speed_width = |number: &str, unit: &str| {
        let unit_width = if unit.is_empty() {
            0.0
        } else {
            UNIT_GAP + measure_text_w(unit, fmt_9_l)
        };
        measure_text_w(number, fmt_11_b_l) + unit_width
    };
    let draw_speed = |number: &str, unit: &str, left: f32, right: f32, cy: f32| {
        let unit_left = left + measure_text_w(number, fmt_11_b_l) + UNIT_GAP;
        draw_text(
            number,
            fmt_11_b_l,
            rect(left, cy - 9.0, right, cy + 9.0),
            p_brush,
        );
        if !unit.is_empty() {
            draw_text(
                unit,
                fmt_9_l,
                rect(unit_left, cy - 8.0, right, cy + 9.5),
                s_brush,
            );
        }
    };

    match appearance.resolved() {
        NetSpeedAppearance::Original | NetSpeedAppearance::Unknown => {}
        NetSpeedAppearance::Stacked => {
            let num_x = content_x + 12.5;
            let (unit_x, num_fmt) = if compact {
                let unit_w =
                    measure_text_w("Mbit/s", fmt_10_l).max(design::fonts::scaled_size(30.0));
                let num_w = super::compact_netspeed_number_width(
                    width_dips - if show_icon { 18.0 } else { 0.0 },
                    unit_w,
                );
                ((num_x + num_w + 2.0).min(right_edge - unit_w), fmt_11_b_r)
            } else {
                let unit_w = [down, up]
                    .iter()
                    .map(|t| {
                        let (_, u) = split_speed(t);
                        measure_text_w(u, fmt_10_l)
                    })
                    .fold(0.0_f32, f32::max);
                ((right_edge - unit_w).max(num_x + 22.0), fmt_11_b_l)
            };
            for (glyph, col, text, y_top, y_bot, num_top, num_bot) in [
                (
                    ARROW_DOWN_GLYPH,
                    down_col,
                    down,
                    (cy - 14.0).max(2.0),
                    cy,
                    (cy - 15.0).max(2.0),
                    cy + 1.0,
                ),
                (
                    ARROW_UP_GLYPH,
                    up_col,
                    up,
                    cy,
                    (cy + 14.0).min(height_dips - 2.0),
                    cy - 1.0,
                    (cy + 15.0).min(height_dips - 2.0),
                ),
            ] {
                let (num, unit) = split_speed(text);
                draw_glyph(
                    glyph,
                    rect(content_x, y_top, content_x + 10.5, y_bot),
                    9.5,
                    col,
                    0.98,
                )?;
                draw_text(
                    num,
                    num_fmt,
                    rect(num_x, num_top, (unit_x - 2.0).max(num_x + 4.0), num_bot),
                    p_brush,
                );
                if !unit.is_empty() {
                    draw_text(
                        unit,
                        fmt_10_l,
                        rect(unit_x, y_top, right_edge, num_bot.min(y_bot + 1.0)),
                        s_brush,
                    );
                }
            }
        }

        NetSpeedAppearance::Horizontal => {
            let div_x = content_x + avail_w * 0.5;
            let gap = 5.0_f32;
            let halves = [
                (content_x, div_x - gap, ARROW_DOWN_GLYPH, down_col, down),
                (div_x + gap, right_edge, ARROW_UP_GLYPH, up_col, up),
            ];
            for (left, right, glyph, col, text) in halves {
                draw_glyph(
                    glyph,
                    rect(left, cy - 6.0, left + 11.0, cy + 6.0),
                    10.0,
                    col,
                    0.98,
                )?;
                let left = left + 12.5;
                let (number, unit) = fit_speed(text, right - left - SLACK, speed_width);
                draw_speed(number, unit, left, right.max(left + 4.0), cy);
            }
            draw_vdiv(div_x, (height_dips - 18.0).clamp(12.0, 18.0));
        }

        // One meter with zero in the middle: downloads fill it to the left, uploads to the
        // right, each under its own speed.
        NetSpeedAppearance::DirectionBars => {
            let mid = content_x + avail_w * 0.5;
            let gap = 2.5_f32;
            let bar_h = 4.0_f32;
            let bar_y = (cy + 6.0).min(height_dips - 8.0);
            let text_cy = bar_y - 10.5;
            let room = avail_w * 0.5 - 6.0 - 12.0;

            let (number, unit) = fit_speed(down, room - SLACK, speed_width);
            draw_glyph(
                ARROW_DOWN_GLYPH,
                rect(content_x, text_cy - 6.0, content_x + 10.5, text_cy + 6.0),
                9.5,
                down_col,
                0.98,
            )?;
            draw_speed(number, unit, content_x + 12.0, mid - 4.0, text_cy);
            let (number, unit) = fit_speed(up, room - SLACK, speed_width);
            draw_glyph(
                ARROW_UP_GLYPH,
                rect(right_edge - 10.5, text_cy - 6.0, right_edge, text_cy + 6.0),
                9.5,
                up_col,
                0.98,
            )?;
            let up_right = right_edge - 12.0;
            let up_left = (up_right - speed_width(number, unit) - SLACK).max(mid + 4.0);
            draw_speed(number, unit, up_left, up_right, text_cy);

            let half = mid - gap - content_x;
            let bars = [
                (content_x, mid - gap, down_ratio, down_col, true),
                (mid + gap, right_edge, up_ratio, up_col, false),
            ];
            for (left, right, ratio, col, leftwards) in bars {
                let fill = (half * ratio.clamp(0.0, 1.0)).max(if ratio > 0.0 { 2.0 } else { 0.0 });
                unsafe {
                    let track = rrect(left, bar_y, right, bar_y + bar_h, bar_h * 0.5);
                    dc.FillRoundedRectangle(&track, tr_brush);
                    if fill > 0.0 {
                        let (left, right) = if leftwards {
                            (right - fill, right)
                        } else {
                            (left, left + fill)
                        };
                        let bar = rrect(left, bar_y, right, bar_y + bar_h, bar_h * 0.5);
                        let brush =
                            dc.CreateSolidColorBrush(&tone.rgba(col.0, col.1, col.2, 0.96), None)?;
                        dc.FillRoundedRectangle(&bar, &brush);
                    }
                    let zero = rrect(
                        mid - 0.75,
                        bar_y - 2.5,
                        mid + 0.75,
                        bar_y + bar_h + 2.5,
                        0.75,
                    );
                    dc.FillRoundedRectangle(&zero, s_brush);
                }
            }
        }

        NetSpeedAppearance::CompactColumns => {
            let pair_gap = 6.0_f32;
            let pair_w = ((avail_w - pair_gap) * 0.5).max(18.0);
            let bar_w = 4.0_f32;
            let bar_h = (height_dips - 14.0).clamp(14.0, 24.0);
            let bar_y = cy - bar_h * 0.5;

            let pairs = [
                (content_x, down_col, down, down_ratio),
                (content_x + pair_w + pair_gap, up_col, up, up_ratio),
            ];
            for (px_left, col, text, ratio) in pairs {
                let track_rr = rrect(px_left, bar_y, px_left + bar_w, bar_y + bar_h, 2.0);
                unsafe {
                    dc.FillRoundedRectangle(&track_rr, tr_brush);
                    let fill_h = (bar_h * ratio.clamp(0.0, 1.0)).clamp(0.0, bar_h);
                    if fill_h >= 1.5 {
                        let fill_b =
                            dc.CreateSolidColorBrush(&tone.rgba(col.0, col.1, col.2, 0.96), None)?;
                        let fill_rr = rrect(
                            px_left,
                            bar_y + bar_h - fill_h,
                            px_left + bar_w,
                            bar_y + bar_h,
                            2.0,
                        );
                        dc.FillRoundedRectangle(&fill_rr, &fill_b);
                    }
                }
                let text_l = px_left + bar_w + 5.0;
                let text_r = (px_left + pair_w).max(text_l + 8.0);
                let (num, unit) = fit_speed(text, text_r - text_l - SLACK, |_, unit| {
                    measure_text_w(unit, fmt_9_l)
                });
                draw_text(
                    num,
                    fmt_11_b_l,
                    rect(text_l, (cy - 12.5).max(2.0), text_r, cy + 1.5),
                    p_brush,
                );
                draw_text(
                    unit,
                    fmt_9_l,
                    rect(text_l, cy, text_r, (cy + 12.0).min(height_dips - 2.0)),
                    s_brush,
                );
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_speed_drops_its_unit_before_any_digit() {
        let width = |number: &str, unit: &str| (number.len() + unit.len()) as f32;
        for (text, spellings) in [
            (
                "12.4 MB/s",
                [("12.4", "MB/s"), ("12.4", "MB"), ("12.4", "")],
            ),
            ("940 Mbps", [("940", "Mbps"), ("940", "Mb"), ("940", "")]),
            ("0 B/s", [("0", "B/s"), ("0", "B"), ("0", "")]),
        ] {
            for (number, unit) in spellings {
                let room = width(number, unit);
                assert_eq!(
                    fit_speed(text, room, width),
                    (number, unit),
                    "{text} {room}"
                );
            }
        }
        assert_eq!(fit_speed("–", 0.0, width), ("–", ""));
    }
}
