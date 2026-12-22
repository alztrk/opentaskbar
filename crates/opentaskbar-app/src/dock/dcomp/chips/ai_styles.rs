//! Direct2D painter of the opt-in AI usage chip appearances.
//!
//! Geometry comes from [`opentaskbar_ui::ai_style`], which also sizes the chip. This
//! module only resolves inks and mirrors the marks for right-to-left languages.
#![allow(clippy::too_many_arguments)]

use crate::dock::dcomp::*;
use opentaskbar_core::settings::AiChipAppearance;
use opentaskbar_ui::ai_style::{AiInk, AiMark, AiStyleView, AiTextAlign, layout};
use windows::Win32::Graphics::Direct2D::{D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, ID2D1SolidColorBrush};

/// Brushes the surrounding chip painter already resolved for the active theme.
pub(super) struct AiStyleInks<'a> {
    pub primary: &'a ID2D1SolidColorBrush,
    pub secondary: &'a ID2D1SolidColorBrush,
    pub track: &'a ID2D1SolidColorBrush,
    pub divider: &'a ID2D1SolidColorBrush,
    pub secondary_rgb: Rgb,
}

impl DcompEngine {
    /// Paints a styled AI usage chip body inside `width` x `height` DIPs.
    ///
    /// # Safety
    /// `dc` must be a live render target inside an active draw session.
    pub(super) unsafe fn paint_ai_styled_chip(
        &self,
        dc: &ID2D1RenderTarget,
        base: &WidgetChipSpec,
        appearance: AiChipAppearance,
        show_reset: bool,
        (width, height): (f32, f32),
        is_dark: bool,
        inks: &AiStyleInks<'_>,
        draw_text: &dyn Fn(&str, &IDWriteTextFormat, D2D_RECT_F, &ID2D1SolidColorBrush),
    ) -> Result<()> {
        let Some(view) = AiStyleView::from_spec(base) else {
            return Ok(());
        };
        let measure = |text: &str, size: f32, bold: bool| {
            self.measure_cached_chip_text(text, design::fonts::scaled_size(size), bold, 38.0)
                .unwrap_or(0.0)
        };
        let chip = layout(
            &view,
            appearance,
            show_reset,
            Some((width, height)),
            &measure,
        );
        let brand = view.brand.unwrap_or_else(|| {
            crate::widgets::ai_provider_color_for_theme(view.provider_id, is_dark)
        });
        let level = |ink: AiInk| match ink {
            AiInk::Level(rgb) => rgb,
            AiInk::Brand => brand,
            AiInk::Primary | AiInk::Secondary => inks.secondary_rgb,
        };
        let cy = height * 0.5;
        let dir = opentaskbar_ui::direction::direction();
        let mirror = |l: f32, r: f32| opentaskbar_ui::direction::mirror_span(dir, 0.0, width, l, r);
        let mirror_x = |x: f32| mirror(x, x).0;
        let brush = |rgb: Rgb, alpha: f32| {
            // SAFETY: `dc` is a live render target (function contract).
            unsafe { dc.CreateSolidColorBrush(&color_rgba(rgb.0, rgb.1, rgb.2, alpha), None) }
        };

        for mark in &chip.marks {
            match *mark {
                AiMark::Logo { cx, size } => {
                    let (cx, half) = (mirror_x(cx), size * 0.5);
                    // SAFETY: `dc` and the factory are live COM objects.
                    unsafe {
                        design::brand_paths::draw_brand_logo(
                            &self.d2d_factory,
                            dc,
                            view.provider_id,
                            rect(cx - half, cy - half, cx + half, cy + half),
                            brand,
                            0.98,
                        )?;
                    }
                }
                AiMark::Divider { x, height } => {
                    let (l, r) = mirror(x, x + 1.0);
                    // SAFETY: `dc` and the brush are live COM objects.
                    unsafe {
                        dc.FillRectangle(
                            &rect(l, cy - height * 0.5, r, cy + height * 0.5),
                            inks.divider,
                        );
                    }
                }
                AiMark::Text {
                    ref text,
                    size,
                    bold,
                    align,
                    left,
                    right,
                    dy,
                    ink,
                } => {
                    let size = design::fonts::scaled_size(size) * chip.scale;
                    let align = match align {
                        AiTextAlign::Leading => 1,
                        AiTextAlign::Trailing => 2,
                        AiTextAlign::Center => 0,
                    };
                    let format = self.cached_text_format(size, bold, align)?;
                    let (l, r) = mirror(left, right);
                    let half = size * 0.8;
                    let bounds = rect(l, cy + dy - half, r, cy + dy + half);
                    let ink = if ink == AiInk::Primary {
                        inks.primary
                    } else {
                        inks.secondary
                    };
                    draw_text(text, &format, bounds, ink);
                }
                AiMark::Bar {
                    left,
                    right,
                    dy,
                    thickness,
                    ratio,
                    ink,
                } => {
                    let (l, r) = mirror(left, right);
                    // SAFETY: `dc` and the track brush are live COM objects.
                    unsafe {
                        draw_bar(
                            dc,
                            l,
                            cy + dy - thickness * 0.5,
                            r - l,
                            thickness,
                            (thickness * 0.5).min((r - l) * 0.5),
                            ratio.unwrap_or(0.0),
                            0.0,
                            inks.track,
                            level(ink),
                            0.98,
                        )?;
                    }
                }
                AiMark::Column {
                    left,
                    width: column,
                    height,
                    ratio,
                    ink,
                } => {
                    let (l, r) = mirror(left, left + column);
                    let (top, bottom) = (cy - height * 0.5, cy + height * 0.5);
                    let fill = brush(level(ink), 0.98)?;
                    // SAFETY: `dc` and both brushes are live COM objects.
                    unsafe {
                        let shape = rrect(l, top, r, bottom, column * 0.5);
                        dc.FillRoundedRectangle(&raw const shape, inks.track);
                        if let Some(ratio) = ratio.filter(|ratio| *ratio > 0.0) {
                            let fill_top = bottom - height * ratio;
                            dc.PushAxisAlignedClip(
                                &rect(l, fill_top, r, bottom),
                                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                            );
                            dc.FillRoundedRectangle(&raw const shape, &fill);
                            dc.PopAxisAlignedClip();
                        }
                    }
                }
                AiMark::Pill {
                    left,
                    right,
                    height,
                    ratio,
                    ink,
                } => {
                    let (l, r) = mirror(left, right);
                    let (top, bottom) = (cy - height * 0.5, cy + height * 0.5);
                    let fill = brush(level(ink), if is_dark { 0.38 } else { 0.30 })?;
                    // SAFETY: `dc` and both brushes are live COM objects.
                    unsafe {
                        let shape = rrect(l, top, r, bottom, (height * 0.5).min(8.0));
                        dc.FillRoundedRectangle(&raw const shape, inks.track);
                        if let Some(ratio) = ratio.filter(|ratio| *ratio > 0.0) {
                            let (fill_l, fill_r) = mirror(left, left + (right - left) * ratio);
                            dc.PushAxisAlignedClip(
                                &rect(fill_l, top, fill_r, bottom),
                                D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                            );
                            dc.FillRoundedRectangle(&raw const shape, &fill);
                            dc.PopAxisAlignedClip();
                        }
                    }
                }
                AiMark::Arc {
                    cx,
                    dy,
                    radius,
                    stroke,
                    half,
                    ratio,
                    ink,
                } => {
                    let center = Vector2 {
                        X: mirror_x(cx),
                        Y: cy + dy,
                    };
                    let (start, extent) = if half {
                        (-std::f32::consts::PI, std::f32::consts::PI)
                    } else {
                        (-std::f32::consts::FRAC_PI_2, std::f32::consts::TAU)
                    };
                    let fill = brush(level(ink), 0.98)?;
                    let arc = |sweep: f32, brush: &ID2D1SolidColorBrush| {
                        // SAFETY: `dc`, the factory and the brush are live COM objects.
                        unsafe { self.stroke_arc(dc, center, radius, stroke, start, sweep, brush) }
                    };
                    arc(extent, inks.track)?;
                    if let Some(ratio) = ratio.filter(|ratio| *ratio > 0.005) {
                        arc(extent * ratio, &fill)?;
                    }
                }
                AiMark::Clock { cx, radius } => {
                    let center = Vector2 {
                        X: mirror_x(cx),
                        Y: cy,
                    };
                    let hands = [(0.0, -radius * 0.6), (radius * 0.5, 0.0)];
                    // SAFETY: `dc`, the brush and the stroke style are live COM objects.
                    unsafe {
                        dc.DrawEllipse(
                            &D2D1_ELLIPSE {
                                point: center,
                                radiusX: radius,
                                radiusY: radius,
                            },
                            inks.secondary,
                            1.2,
                            None,
                        );
                        for (x, y) in hands {
                            let tip = Vector2 {
                                X: center.X + x,
                                Y: center.Y + y,
                            };
                            dc.DrawLine(center, tip, inks.secondary, 1.2, Some(&self.round_stroke));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Strokes `sweep` radians clockwise from `start`; a full turn draws an ellipse.
    ///
    /// # Safety
    /// `dc` must be a live render target inside an active draw session.
    unsafe fn stroke_arc(
        &self,
        dc: &ID2D1RenderTarget,
        center: Vector2,
        radius: f32,
        stroke: f32,
        start: f32,
        sweep: f32,
        brush: &ID2D1SolidColorBrush,
    ) -> Result<()> {
        let at = |angle: f32| Vector2 {
            X: center.X + angle.cos() * radius,
            Y: center.Y + angle.sin() * radius,
        };
        // SAFETY: every COM object is owned by this engine or live per the contract.
        unsafe {
            if sweep >= std::f32::consts::TAU * 0.995 {
                let ring = D2D1_ELLIPSE {
                    point: center,
                    radiusX: radius,
                    radiusY: radius,
                };
                dc.DrawEllipse(&raw const ring, brush, stroke, None);
                return Ok(());
            }
            let path = self.d2d_factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(at(start), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: at(start + sweep),
                size: D2D_SIZE_F {
                    width: radius,
                    height: radius,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if sweep > std::f32::consts::PI {
                    D2D1_ARC_SIZE_LARGE
                } else {
                    D2D1_ARC_SIZE_SMALL
                },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            dc.DrawGeometry(&path, brush, stroke, Some(&self.round_stroke));
        }
        Ok(())
    }
}
