//! Clipboard History motif: a hand-built clipboard board whose emblem follows the mood —
//! a precision padlock while permission is pending, a clean ruled sheet while listening,
//! and layered staggered clip cards (with a golden pin glint) once clips exist.
//! Drawn once into cached chip / flyout surfaces; never animated.

use crate::dock::dcomp::*;
use crate::widgets::ClipboardMood;
use crate::widgets::media_ambient::AmbientPalette;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED,
};
use windows::Win32::Graphics::Direct2D::{ID2D1Brush, ID2D1RenderTarget};

type Stop = (f32, Rgb, f32);

/// Draws the clipboard motif centered on `(cx, cy)` inside the shared ~22 DIP motif box.
///
/// # Safety
/// `dc` must be a live render target between `BeginDraw` and `EndDraw`, and `factory`
/// must be the factory that created it.
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn draw_clipboard_motif(
    factory: &ID2D1Factory1,
    dc: &ID2D1RenderTarget,
    cx: f32,
    cy: f32,
    mood: ClipboardMood,
    pal: AmbientPalette,
    is_dark: bool,
    halo_alpha: f32,
) -> Result<()> {
    let pt = |x: f32, y: f32| Vector2 { X: x, Y: y };
    let accent = pal.accent;
    // SAFETY: every brush, geometry and stroke style below is created from and used on the
    // caller's live render target; nothing outlives this call.
    unsafe {
        let stop_collection = |stops: &[Stop]| {
            let stops: Vec<D2D1_GRADIENT_STOP> = stops
                .iter()
                .map(|&(position, rgb, alpha)| D2D1_GRADIENT_STOP {
                    position,
                    color: color_rgba(rgb.0, rgb.1, rgb.2, alpha),
                })
                .collect();
            dc.CreateGradientStopCollection(
                &stops,
                windows::Win32::Graphics::Direct2D::D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )
        };
        let linear = |stops: &[Stop], from: Vector2, to: Vector2| -> Result<ID2D1Brush> {
            let collection = stop_collection(stops)?;
            Ok(dc
                .CreateLinearGradientBrush(
                    &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: from,
                        endPoint: to,
                    },
                    None,
                    &collection,
                )?
                .into())
        };
        let radial = |stops: &[Stop], center: Vector2, rx: f32, ry: f32| -> Result<ID2D1Brush> {
            let collection = stop_collection(stops)?;
            Ok(dc
                .CreateRadialGradientBrush(
                    &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center,
                        gradientOriginOffset: pt(0.0, 0.0),
                        radiusX: rx,
                        radiusY: ry,
                    },
                    None,
                    &collection,
                )?
                .into())
        };
        let solid = |rgb: Rgb, alpha: f32| -> Result<ID2D1Brush> {
            Ok(dc
                .CreateSolidColorBrush(&color_rgba(rgb.0, rgb.1, rgb.2, alpha), None)?
                .into())
        };
        let round: ID2D1StrokeStyle = factory
            .CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES1 {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    ..Default::default()
                },
                None,
            )?
            .into();

        // Theme-family tones: luminous paper on dark surfaces, deep inks on light ones.
        let paper_hi: Rgb = if is_dark {
            (0xf5, 0xf7, 0xff)
        } else {
            (0xff, 0xff, 0xff)
        };
        let paper_lo: Rgb = if is_dark {
            (0xc7, 0xd2, 0xfe)
        } else {
            (0xe2, 0xe8, 0xf4)
        };
        let silver_hi: Rgb = (0xf1, 0xf5, 0xf9);
        let silver_lo: Rgb = (0x94, 0xa3, 0xb8);
        let gold: Rgb = if is_dark {
            (0xfb, 0xbf, 0x24)
        } else {
            (0xb4, 0x53, 0x09)
        };
        let outline_alpha = if is_dark { 0.60 } else { 0.85 };
        let body_alpha = if is_dark { 0.92 } else { 0.97 };
        let outline = solid(accent, outline_alpha)?;
        let ink = solid(accent, if is_dark { 0.78 } else { 0.9 })?;

        // Ambient glow behind the emblem (the generic halo is drawn by the caller).
        let (glow_alpha, active) = match mood {
            ClipboardMood::Locked => (halo_alpha * 1.6, false),
            ClipboardMood::ListeningEmpty => (halo_alpha * 1.2, false),
            ClipboardMood::Active { .. } => (halo_alpha * 2.0, true),
        };
        let glow_alpha = glow_alpha.min(if is_dark { 0.5 } else { 0.38 });
        let glow = radial(
            &[
                (0.0, accent, glow_alpha),
                (0.6, accent, glow_alpha * 0.3),
                (1.0, accent, 0.0),
            ],
            pt(cx, cy),
            10.0,
            9.0,
        )?;
        dc.FillEllipse(
            &D2D1_ELLIPSE {
                point: pt(cx, cy),
                radiusX: 10.0,
                radiusY: 9.0,
            },
            &glow,
        );

        // Board placement: shifted left in the active state so the stacked cards fan out right.
        let (bx, by) = if active {
            (cx - 1.4, cy + 0.6)
        } else {
            (cx, cy)
        };
        let (half_w, top, bottom) = (5.8_f32, by - 7.0, by + 8.0);

        // 1. Layered staggered clip cards behind the board (active only).
        if active {
            for (step, alpha) in [(2usize, 0.42_f32), (1, 0.66)] {
                let d = step as f32;
                let card = rrect(
                    bx - half_w + 1.5 * d,
                    top - 1.1 * d + 1.0,
                    bx + half_w + 1.5 * d,
                    bottom - 1.1 * d - 0.6,
                    1.9,
                );
                let fill = linear(
                    &[
                        (0.0, paper_hi, body_alpha * alpha),
                        (1.0, paper_lo, body_alpha * alpha),
                    ],
                    pt(0.0, top),
                    pt(0.0, bottom),
                )?;
                dc.FillRoundedRectangle(&raw const card, &fill);
                let edge = solid(accent, outline_alpha * alpha)?;
                dc.DrawRoundedRectangle(&raw const card, &edge, 0.55, Some(&round));
            }
        }

        // 2. The board itself: soft shadow, lit paper body and a crisp outline.
        let board = rrect(bx - half_w, top + 1.0, bx + half_w, bottom, 2.2);
        let shadow = solid((0, 0, 0), if is_dark { 0.26 } else { 0.12 })?;
        dc.FillRoundedRectangle(
            &rrect(
                bx - half_w + 0.4,
                top + 1.9,
                bx + half_w + 0.4,
                bottom + 0.9,
                2.2,
            ),
            &shadow,
        );
        let body = linear(
            &[(0.0, paper_hi, body_alpha), (1.0, paper_lo, body_alpha)],
            pt(0.0, top),
            pt(0.0, bottom),
        )?;
        dc.FillRoundedRectangle(&raw const board, &body);
        dc.DrawRoundedRectangle(&raw const board, &outline, 0.7, Some(&round));

        // 3. Bevelled silver clasp straddling the top edge.
        let clasp = rrect(bx - 2.9, top - 0.6, bx + 2.9, top + 2.3, 1.1);
        let clasp_fill = linear(
            &[(0.0, silver_hi, 1.0), (1.0, silver_lo, 1.0)],
            pt(0.0, top - 0.6),
            pt(0.0, top + 2.3),
        )?;
        dc.FillRoundedRectangle(&raw const clasp, &clasp_fill);
        dc.DrawRoundedRectangle(&raw const clasp, &outline, 0.55, Some(&round));
        let clasp_hole = solid(accent, 0.55)?;
        dc.FillEllipse(
            &D2D1_ELLIPSE {
                point: pt(bx, top + 0.75),
                radiusX: 0.7,
                radiusY: 0.5,
            },
            &clasp_hole,
        );

        // 4. Emblem on the board.
        match mood {
            ClipboardMood::Locked => {
                // Precision padlock: arc shackle, lacquered body, keyhole.
                let (lx, ly) = (bx, by + 2.6);
                let shackle = factory.CreatePathGeometry()?;
                let sink = shackle.Open()?;
                sink.BeginFigure(pt(lx - 2.3, ly - 0.6), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: pt(lx + 2.3, ly - 0.6),
                    size: D2D_SIZE_F {
                        width: 2.3,
                        height: 2.6,
                    },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                dc.DrawGeometry(&shackle, &ink, 1.3, Some(&round));
                let lock_body = rrect(lx - 3.5, ly - 0.7, lx + 3.5, ly + 4.4, 1.3);
                let lock_fill = linear(
                    &[
                        (0.0, accent, if is_dark { 0.95 } else { 1.0 }),
                        (1.0, accent, if is_dark { 0.70 } else { 0.82 }),
                    ],
                    pt(0.0, ly - 0.7),
                    pt(0.0, ly + 4.4),
                )?;
                dc.FillRoundedRectangle(&raw const lock_body, &lock_fill);
                let key = solid(paper_hi, 0.96)?;
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: pt(lx, ly + 1.45),
                        radiusX: 0.85,
                        radiusY: 0.85,
                    },
                    &key,
                );
                dc.DrawLine(pt(lx, ly + 1.9), pt(lx, ly + 3.2), &key, 0.9, Some(&round));
            }
            ClipboardMood::ListeningEmpty => {
                // Minimalist ruled sheet awaiting its first clip.
                let sheet = rrect(bx - 4.2, top + 3.4, bx + 4.2, bottom - 1.5, 1.0);
                let sheet_fill = solid(accent, if is_dark { 0.12 } else { 0.10 })?;
                dc.FillRoundedRectangle(&raw const sheet, &sheet_fill);
                let rule = solid(accent, if is_dark { 0.55 } else { 0.62 })?;
                for (i, right) in [3.0_f32, 3.0, 1.2].into_iter().enumerate() {
                    let y = top + 6.2 + 2.5 * i as f32;
                    dc.DrawLine(pt(bx - 3.0, y), pt(bx + right, y), &rule, 0.6, Some(&round));
                }
                let beacon = solid(accent, 0.95)?;
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: pt(bx + 3.1, bottom - 3.1),
                        radiusX: 0.8,
                        radiusY: 0.8,
                    },
                    &beacon,
                );
            }
            ClipboardMood::Active { has_pinned } => {
                // Fine ink lines of the front card.
                for (i, right) in [3.4_f32, 3.4, 1.6].into_iter().enumerate() {
                    let y = top + 4.8 + 2.7 * i as f32;
                    dc.DrawLine(pt(bx - 3.4, y), pt(bx + right, y), &ink, 0.7, Some(&round));
                }
                if has_pinned {
                    // Warm golden star glint on the upper-right corner of the stack.
                    let (sx, sy) = (bx + half_w + 2.6, top - 1.6);
                    let glint =
                        radial(&[(0.0, gold, 0.75), (1.0, gold, 0.0)], pt(sx, sy), 4.2, 4.2)?;
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: pt(sx, sy),
                            radiusX: 4.2,
                            radiusY: 4.2,
                        },
                        &glint,
                    );
                    let star = factory.CreatePathGeometry()?;
                    let sink = star.Open()?;
                    for step in 0..8u8 {
                        let angle = f32::from(step) * std::f32::consts::FRAC_PI_4
                            - std::f32::consts::FRAC_PI_2;
                        let radius = if step % 2 == 0 { 2.9 } else { 0.95 };
                        let p = pt(sx + angle.cos() * radius, sy + angle.sin() * radius);
                        if step == 0 {
                            sink.BeginFigure(p, D2D1_FIGURE_BEGIN_FILLED);
                        } else {
                            sink.AddLine(p);
                        }
                    }
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    sink.Close()?;
                    let star_fill = solid(gold, 1.0)?;
                    dc.FillGeometry(&star, &star_fill, None);
                    dc.DrawGeometry(&star, &solid(paper_hi, 0.7)?, 0.35, Some(&round));
                }
            }
        }
        Ok(())
    }
}
