// Legacy Win32/DirectComposition/GPUI FFI glue; new unsafe blocks must carry SAFETY comments.
#![allow(clippy::borrow_as_ptr, clippy::undocumented_unsafe_blocks)]
// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(clippy::map_unwrap_or, clippy::redundant_closure_for_method_calls)]
use crate::dock::dcomp::*;

impl DcompEngine {
    pub fn new(hwnd: usize) -> Result<Self> {
        let d3d_device = design::spatial_glass::shared_d3d11_device()?;
        // Stroke styles and device contexts must use the shared device's factory or EndDraw can
        // fail with D2DERR_WRONG_FACTORY.
        let (d2d_factory, d2d_device) = design::spatial_glass::shared_d2d_resources()?;

        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let font_name = HSTRING::from(design::fonts::dwrite_ui_family().as_str());
        let locale = HSTRING::from(design::fonts::ui_locale().as_str());
        let tooltip_format = unsafe {
            let fmt = dwrite_factory.CreateTextFormat(
                &font_name,
                None,
                DWRITE_FONT_WEIGHT_MEDIUM,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                design::fonts::scaled_size(12.0),
                &locale,
            )?;
            fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let trim = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            if let Ok(ellipsis) = dwrite_factory.CreateEllipsisTrimmingSign(&fmt) {
                let _ = fmt.SetTrimming(&trim, &ellipsis);
            }
            fmt
        };
        let fallback_format = unsafe {
            let fmt = dwrite_factory.CreateTextFormat(
                &font_name,
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                design::fonts::scaled_size(18.0),
                &locale,
            )?;
            fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            fmt
        };

        // OpenType `tnum` (tabular lining figures) cached once per engine instance.
        let tnum_typo = unsafe {
            let typo = dwrite_factory.CreateTypography()?;
            let _ = typo
                .AddFontFeature(windows::Win32::Graphics::DirectWrite::DWRITE_FONT_FEATURE {
                nameTag:
                    windows::Win32::Graphics::DirectWrite::DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                parameter: 1,
            });
            typo
        };
        let stroke_props = D2D1_STROKE_STYLE_PROPERTIES1 {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 10.0,
            ..Default::default()
        };
        let round_stroke: ID2D1StrokeStyle =
            unsafe { d2d_factory.CreateStrokeStyle(&stroke_props, None)?.into() };

        let dcomp_device: IDCompositionDevice = unsafe { DCompositionCreateDevice2(&d2d_device)? };
        let target = unsafe {
            dcomp_device.CreateTargetForHwnd(HWND(hwnd as *mut core::ffi::c_void), true)?
        };
        let root = unsafe { dcomp_device.CreateVisual()? };
        unsafe {
            root.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
            root.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
            target.SetRoot(&root)?;
        }

        Ok(Self {
            dirty: Rc::new(Cell::new(true)),
            root_alpha: Cell::new(None),
            root_x: Cell::new(None),
            root_y: Cell::new(None),
            glyph_formats: RefCell::new(HashMap::new()),
            _d3d_device: d3d_device,
            d2d_factory,
            _d2d_device: d2d_device,
            dwrite_factory,
            tooltip_format,
            fallback_format,
            text_formats: Mutex::new(HashMap::new()),
            tnum_typo,
            round_stroke,
            dcomp_device,
            _target: target,
            root,
        })
    }

    pub fn create_node(&self) -> Result<VisualNode> {
        unsafe {
            let visual = self.dcomp_device.CreateVisual()?;
            visual.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
            visual.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
            let transform = self.dcomp_device.CreateMatrixTransform()?;
            visual.SetTransform(&transform)?;
            let opacity = visual.cast().ok();
            Ok(VisualNode {
                visual,
                transform,
                opacity,
                state: Rc::default(),
                dirty: self.dirty.clone(),
            })
        }
    }

    pub fn create_rect_clip(&self) -> Result<IDCompositionRectangleClip> {
        let clip = unsafe { self.dcomp_device.CreateRectangleClip()? };
        CLIPS.with_borrow_mut(|clips| {
            clips.retain(|_, v| v.dirty.strong_count() > 0);
            clips.insert(
                clip.as_raw() as usize,
                ClipState {
                    dirty: Rc::downgrade(&self.dirty),
                    bounds: [None; 4],
                    radii: [None; 8],
                },
            );
        });
        Ok(clip)
    }

    pub fn update_clip_rect(
        clip: &IDCompositionRectangleClip,
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
    ) {
        CLIPS.with_borrow_mut(|clips| {
            let mut state = clips.get_mut(&(clip.as_raw() as usize));
            unsafe {
                update_clip_value(&mut state, |s| &mut s.bounds[0], left, |v| clip.SetLeft2(v));
                update_clip_value(&mut state, |s| &mut s.bounds[1], top, |v| clip.SetTop2(v));
                update_clip_value(
                    &mut state,
                    |s| &mut s.bounds[2],
                    right.max(left),
                    |v| clip.SetRight2(v),
                );
                update_clip_value(
                    &mut state,
                    |s| &mut s.bounds[3],
                    bottom.max(top),
                    |v| clip.SetBottom2(v),
                );
            }
        });
    }

    /// Updates a DirectComposition clip to a rounded capsule matching the dock pill inner edge
    /// so scrolled widgets and controls never bleed outside the rounded corners.
    #[allow(clippy::too_many_arguments)]
    pub fn update_rounded_clip_rect(
        clip: &IDCompositionRectangleClip,
        left: f32,
        top: f32,
        right: f32,
        bottom: f32,
        top_radius: f32,
        bottom_radius: f32,
    ) {
        let w = (right - left).max(0.0);
        let h = (bottom - top).max(0.0);
        let max_r = (w * 0.5).min(h * 0.5);
        let tr = top_radius.clamp(0.0, max_r);
        let br = bottom_radius.clamp(0.0, max_r);
        Self::update_clip_rect(clip, left, top, right, bottom);
        CLIPS.with_borrow_mut(|clips| {
            let mut state = clips.get_mut(&(clip.as_raw() as usize));
            unsafe {
                update_clip_value(
                    &mut state,
                    |s| &mut s.radii[0],
                    tr,
                    |v| clip.SetTopLeftRadiusX2(v),
                );
                update_clip_value(
                    &mut state,
                    |s| &mut s.radii[1],
                    tr,
                    |v| clip.SetTopLeftRadiusY2(v),
                );
                update_clip_value(
                    &mut state,
                    |s| &mut s.radii[2],
                    tr,
                    |v| clip.SetTopRightRadiusX2(v),
                );
                update_clip_value(
                    &mut state,
                    |s| &mut s.radii[3],
                    tr,
                    |v| clip.SetTopRightRadiusY2(v),
                );
                update_clip_value(
                    &mut state,
                    |s| &mut s.radii[4],
                    br,
                    |v| clip.SetBottomLeftRadiusX2(v),
                );
                update_clip_value(
                    &mut state,
                    |s| &mut s.radii[5],
                    br,
                    |v| clip.SetBottomLeftRadiusY2(v),
                );
                update_clip_value(
                    &mut state,
                    |s| &mut s.radii[6],
                    br,
                    |v| clip.SetBottomRightRadiusX2(v),
                );
                update_clip_value(
                    &mut state,
                    |s| &mut s.radii[7],
                    br,
                    |v| clip.SetBottomRightRadiusY2(v),
                );
            }
        });
    }

    /// Creates a directional edge-fade scrim + crisp Fluent chevron button for overflowing dock scroll.
    #[allow(clippy::too_many_arguments, clippy::fn_params_excessive_bools)]
    pub fn create_scroll_edge_surface(
        &self,
        is_left: bool,
        width_px: u32,
        height_px: u32,
        radius_px: f32,
        pill_rgb: Rgb,
        show_scrim: bool,
        is_dark: bool,
        hovered: bool,
        dpi: f32,
    ) -> Result<IDCompositionSurface> {
        let pal = design::active_palette(is_dark);
        self.draw_surface(width_px, height_px, |dc, w, h| unsafe {
            if show_scrim {
                let (start_x, end_x) = if is_left { (0.0, w) } else { (w, 0.0) };
                let grad = linear_grad_brush(
                    dc,
                    (start_x, 0.0),
                    (end_x, 0.0),
                    &[
                        (0.0, color_rgba(pill_rgb.0, pill_rgb.1, pill_rgb.2, 0.94)),
                        (0.55, color_rgba(pill_rgb.0, pill_rgb.1, pill_rgb.2, 0.72)),
                        (1.0, color_rgba(pill_rgb.0, pill_rgb.1, pill_rgb.2, 0.0)),
                    ],
                )?;

                let pad_v = (1.0 * dpi).max(1.0);
                let r = (radius_px - dpi).clamp(0.0, ((h - pad_v * 2.0) * 0.5).max(0.0));
                // Clip a wider rounded rect to keep both left (`19,0,0,19`) and right (`0,19,19,0`)
                // scroll overlays flush with the outer rounded corners of the dock pill (exact reference parity).
                dc.PushAxisAlignedClip(
                    &rect(0.0, pad_v, w, h - pad_v),
                    windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                );
                let (rl, rr_x) = if is_left {
                    (0.0, w + r * 2.0)
                } else {
                    (-(r * 2.0), w)
                };
                dc.FillRoundedRectangle(&rrect(rl, pad_v, rr_x, h - pad_v, r), &grad);
                dc.PopAxisAlignedClip();
            }

            // Crisp hover highlight pill behind the chevron
            let pill_sz = (22.0 * dpi).min(h - 8.0 * dpi).max(14.0);
            let cx = if is_left { w * 0.40 } else { w * 0.60 };
            let cy = h * 0.5;
            let pill_rc = rect(
                cx - pill_sz * 0.5,
                cy - pill_sz * 0.5,
                cx + pill_sz * 0.5,
                cy + pill_sz * 0.5,
            );
            if hovered {
                let hb = dc.CreateSolidColorBrush(
                    &if is_dark {
                        color_rgba(0xff, 0xff, 0xff, 0.14)
                    } else {
                        color_rgba(0x18, 0x18, 0x1b, 0.10)
                    },
                    None,
                )?;
                dc.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: pill_rc,
                        radiusX: 7.0 * dpi,
                        radiusY: 7.0 * dpi,
                    },
                    &hb,
                );
            }

            let glyph = icons::glyph_for_icon(if is_left {
                AppIcon::ChevronLeft
            } else {
                AppIcon::ChevronRight
            });
            let ink = if hovered {
                pal.accent
            } else {
                pal.text_primary
            };
            draw_fluent_str_d2d(
                self,
                dc,
                glyph,
                pill_rc,
                13.0 * dpi,
                ink,
                if hovered { 1.0 } else { 0.88 },
            )?;
            Ok(())
        })
    }

    pub fn add_child(&self, parent: &IDCompositionVisual, child: &VisualNode) {
        unsafe {
            if parent.AddVisual(&child.visual, false, None).is_ok() {
                self.dirty.set(true);
            }
        }
    }

    pub fn remove_all_children(&self, parent: &IDCompositionVisual) {
        unsafe {
            if parent.RemoveAllVisuals().is_ok() {
                self.dirty.set(true);
            }
        }
    }

    pub fn mark_dirty(&mut self) {
        self.dirty.set(true);
    }
    pub fn commit_if_dirty(&mut self) -> bool {
        if !self.dirty.get() {
            return false;
        }
        self.commit();
        !self.dirty.get()
    }
    pub fn commit(&self) {
        unsafe {
            self.dirty.set(self.dcomp_device.Commit().is_err());
        }
    }

    pub fn set_root_offset_y(&self, offset_y_px: f32) {
        unsafe {
            let v = offset_y_px;
            if v.is_finite() && self.root_y.get() != Some(v) && self.root.SetOffsetY2(v).is_ok() {
                self.root_y.set(Some(v));
                self.dirty.set(true);
            }
        }
    }

    /// Drops every cached chip/island text format so `ui_font_family`, `ui_font_size` and
    /// `InterfaceFont` changes apply on the next redraw instead of after a restart.
    pub fn clear_text_format_cache(&self) {
        self.glyph_formats.borrow_mut().clear();
        self.text_formats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// Fades the whole DComp tree to `to`. A DirectComposition animation runs on the
    /// compositor (zero UI-thread frames); falls back to an instant opacity set.
    pub fn animate_root_opacity(&self, from: f32, to: f32, duration_secs: f32) {
        let Ok(visual) = self.root.cast::<IDCompositionVisual3>() else {
            return;
        };
        if ![from, to, duration_secs].iter().all(|v| v.is_finite()) {
            return;
        }
        let from = from.clamp(0.0, 1.0);
        let to = to.clamp(0.0, 1.0);
        if (duration_secs <= 0.001 || (to - from).abs() <= 0.001)
            && self.root_alpha.get() == Some(to)
        {
            return;
        }
        if self.try_animate_opacity(&visual, from, to, duration_secs) {
            self.root_alpha.set(None);
            return;
        }
        // SAFETY: the root visual is a live COM object owned by the UI thread.
        if unsafe { visual.SetOpacity2(to) }.is_ok() {
            self.root_alpha.set(Some(to));
            self.dirty.set(true);
        }
    }

    /// Pre-renders a small (`96x96` px) soft radial gradient blob used as one layer of the
    /// Media widget's compositor-driven Adaptive Ambient Background mesh gradient.
    pub(crate) fn create_ambient_blob_surface(&self, color: Rgb) -> Result<IDCompositionSurface> {
        let edge = crate::widgets::media_ambient::AMBIENT_BLOB_EDGE_PX;
        self.draw_surface(edge, edge, |dc, w, h| unsafe {
            let wf = w;
            let hf = h;
            let center = Vector2 {
                X: wf * 0.5,
                Y: hf * 0.5,
            };
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: color_rgba(color.0, color.1, color.2, 0.90),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.42,
                    color: color_rgba(color.0, color.1, color.2, 0.54),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.76,
                    color: color_rgba(color.0, color.1, color.2, 0.16),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: color_rgba(color.0, color.1, color.2, 0.0),
                },
            ];
            let collection = dc.CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
            )?;
            let props = windows::Win32::Graphics::Direct2D::D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center,
                gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 },
                radiusX: wf * 0.5,
                radiusY: hf * 0.5,
            };
            let brush = dc.CreateRadialGradientBrush(&props, None, &collection)?;
            dc.FillRectangle(&rect(0.0, 0.0, wf, hf), &brush);
            Ok(())
        })
    }

    /// Drives one ambient gradient blob either statically or with an infinite, zero-CPU
    /// DirectComposition sinusoidal compositor animation on `M31`/`M32` translation.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply_ambient_blob_motion(
        &self,
        node: &VisualNode,
        base_x: f32,
        base_y: f32,
        amp_x: f32,
        amp_y: f32,
        scale_x: f32,
        scale_y: f32,
        cycle_secs: Option<f32>,
        phase_x_deg: f32,
        phase_y_deg: f32,
    ) {
        let Some(period) = cycle_secs.filter(|p| p.is_finite() && *p > 0.1) else {
            node.set_transform(scale_x, scale_y, base_x, base_y);
            return;
        };
        let freq = 1.0 / period;
        // SAFETY: `node.transform` and `self.dcomp_device` are live UI-thread COM objects.
        unsafe {
            let mat = Matrix3x2 {
                M11: scale_x.max(0.01),
                M12: 0.0,
                M21: 0.0,
                M22: scale_y.max(0.01),
                M31: base_x,
                M32: base_y,
            };
            if node.transform.SetMatrix(&mat).is_err() {
                return;
            }
            // Invalidate cached static matrix before binding element animations so a partial
            // failure (e.g. X succeeds, Y fails) always restores the clean static matrix.
            node.state.matrix.set(None);
            if let (Ok(anim_x), Ok(anim_y)) = (
                self.dcomp_device.CreateAnimation(),
                self.dcomp_device.CreateAnimation(),
            ) && anim_x
                .AddSinusoidal(0.0, base_x, amp_x, freq, phase_x_deg)
                .is_ok()
                && anim_x
                    .AddRepeat(f64::from(period), f64::from(period))
                    .is_ok()
                && anim_y
                    .AddSinusoidal(0.0, base_y, amp_y, freq, phase_y_deg)
                    .is_ok()
                && anim_y
                    .AddRepeat(f64::from(period), f64::from(period))
                    .is_ok()
                && node.transform.SetMatrixElement(2, 0, &anim_x).is_ok()
                && node.transform.SetMatrixElement(2, 1, &anim_y).is_ok()
            {
                self.dirty.set(true);
            } else {
                // Unconditionally overwrite the matrix to clear any partially bound X animation.
                let _ = node.transform.SetMatrix(&mat);
                node.state.matrix.set(Some([
                    scale_x.max(0.01),
                    scale_y.max(0.01),
                    base_x,
                    base_y,
                    0.0,
                    0.0,
                    0.0,
                ]));
                self.dirty.set(true);
            }
        }
    }

    pub(crate) fn animate_node_opacity(
        &self,
        node: &VisualNode,
        from: f32,
        to: f32,
        duration_secs: f32,
    ) {
        if let Some(visual) = &node.opacity
            && self.try_animate_opacity(visual, from, to, duration_secs)
        {
            node.state.alpha.set(None);
            return;
        }
        node.set_opacity(to);
    }

    fn try_animate_opacity(
        &self,
        visual: &IDCompositionVisual3,
        from: f32,
        to: f32,
        duration_secs: f32,
    ) -> bool {
        // SAFETY: the visual and device are live COM objects owned by the UI thread.
        unsafe {
            if duration_secs > 0.001
                && (to - from).abs() > 0.001
                && let Ok(animation) = self.dcomp_device.CreateAnimation()
                && animation
                    .AddCubic(0.0, from, (to - from) / duration_secs, 0.0, 0.0)
                    .is_ok()
                && animation.End(f64::from(duration_secs), to).is_ok()
                && visual.SetOpacity(&animation).is_ok()
            {
                self.dirty.set(true);
                return true;
            }
        }
        false
    }

    /// Returns a cached chip text format; only the first request per (size, weight, alignment)
    /// creates COM objects, later redraws just AddRef the existing format.
    pub(crate) fn cached_text_format(
        &self,
        size: f32,
        bold: bool,
        align: u8,
    ) -> Result<IDWriteTextFormat> {
        let key = ((size * 2.0) as u16, bold, align);
        if let Some(cached) = self
            .text_formats
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            return Ok(cached.clone());
        }
        unsafe {
            let fmt = self.dwrite_factory.CreateTextFormat(
                &HSTRING::from(design::fonts::dwrite_ui_family().as_str()),
                None,
                if bold {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_MEDIUM
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                &HSTRING::from(design::fonts::ui_locale().as_str()),
            )?;
            let al = match align {
                1 => windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_LEADING,
                2 => windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_ALIGNMENT_TRAILING,
                _ => DWRITE_TEXT_ALIGNMENT_CENTER,
            };
            fmt.SetTextAlignment(al)?;
            fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            fmt.SetWordWrapping(
                windows::Win32::Graphics::DirectWrite::DWRITE_WORD_WRAPPING_NO_WRAP,
            )?;
            let trim = windows::Win32::Graphics::DirectWrite::DWRITE_TRIMMING {
                granularity:
                    windows::Win32::Graphics::DirectWrite::DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            if let Ok(ellipsis) = self.dwrite_factory.CreateEllipsisTrimmingSign(&fmt) {
                let _ = fmt.SetTrimming(&trim, &ellipsis);
            }
            self.text_formats
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(key, fmt.clone());
            Ok(fmt)
        }
    }

    /// Horizontal auto-hide slide for left/right docks.
    pub fn set_root_offset_x(&self, offset_x_px: f32) {
        unsafe {
            let v = offset_x_px;
            if v.is_finite() && self.root_x.get() != Some(v) && self.root.SetOffsetX2(v).is_ok() {
                self.root_x.set(Some(v));
                self.dirty.set(true);
            }
        }
    }
}

impl DcompEngine {
    /// Draws the Dynamic Island capsule (Notch: top-flush with rounded bottom corners,
    /// Floating: fully rounded pill), border, symmetric `‹`/`›` navigation, clickable page
    /// dots, the compact expand chevron and the Strip layout hairline dividers.
    pub fn create_island_chrome_surface(
        &self,
        r: &IslandChromeRender<'_>,
    ) -> Result<IDCompositionSurface> {
        let pal = design::active_palette(r.is_dark);
        let dpi = r.dpi.max(0.5);
        let w_px = (r.width_dips * dpi).ceil().max(1.0) as u32;
        let h_px = (r.height_dips * dpi).ceil().max(1.0) as u32;
        let ink = if r.is_dark {
            (0xff_u8, 0xff_u8, 0xff_u8)
        } else {
            (0x18_u8, 0x18_u8, 0x1b_u8)
        };
        let fmt_line = match r.lyric_pill {
            Some(_) if r.minimal => {
                Some(self.cached_text_format(design::fonts::scaled_size(11.5), true, 0)?)
            }
            _ => None,
        };

        self.draw_surface(w_px, h_px, |dc, _w, _h| unsafe {
            let prev = set_dpi_transform(dc, dpi);
            let w = r.width_dips;
            let h = r.height_dips;
            let stroke = r.border_width_dips.clamp(0.0, 8.0);
            let radius = r.radius_dips.clamp(0.0, (h * 0.5).min(w * 0.5));
            let fill_rgb = if r.background == SurfaceBackground::TrueBlack {
                (0_u8, 0_u8, 0_u8)
            } else {
                r.fill_rgb
            };
            let fill_alpha = match r.background {
                SurfaceBackground::None => 0.0,
                SurfaceBackground::Solid | SurfaceBackground::TrueBlack => 1.0,
                SurfaceBackground::Glass if r.glass_host_active => 0.0,
                SurfaceBackground::Glass => r.opacity.clamp(0.1, 1.0),
            };
            let inset = stroke * 0.5;
            // Notch: extend the rounded rect above the surface so only the bottom
            // corners are rounded and the top edge stays razor-flat at y = 0.
            let capsule = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: inset,
                    top: if r.top_flush { -radius } else { inset },
                    right: w - inset,
                    bottom: h - inset,
                },
                radiusX: radius,
                radiusY: radius,
            };
            if fill_alpha > 0.0 {
                let bg = dc.CreateSolidColorBrush(
                    &color_rgba(fill_rgb.0, fill_rgb.1, fill_rgb.2, fill_alpha),
                    None,
                )?;
                dc.FillRoundedRectangle(&capsule, &bg);
            }
            if stroke > 0.0
                && r.background != SurfaceBackground::None
                && r.background != SurfaceBackground::TrueBlack
                && !(r.glass_host_active && r.background == SurfaceBackground::Glass)
            {
                let bd_alpha = if r.is_dark { 0.14 } else { 0.12 };
                let bd = dc.CreateSolidColorBrush(
                    &color_rgba(r.border_rgb.0, r.border_rgb.1, r.border_rgb.2, bd_alpha),
                    None,
                )?;
                dc.DrawRoundedRectangle(&capsule, &bd, stroke, None);
            }

            let show_nav = !r.minimal && !r.bare && r.controls_visible;
            // Strip layout: one physical-pixel hairlines between packed widgets.
            // Strip dividers belong to the widgets, not the control chrome: keep
            // them visible even while nav chevrons/dots are hover-hidden.
            if !r.minimal && !r.bare && !r.dividers_dips.is_empty() {
                let header = r.layout.chip_top + r.layout.chip_h;
                let div = dc.CreateSolidColorBrush(
                    &color_rgba(ink.0, ink.1, ink.2, if r.is_dark { 0.16 } else { 0.14 }),
                    None,
                )?;
                for x in r.dividers_dips {
                    let (left, right) = hairline_bounds_dips(*x, dpi);
                    dc.FillRectangle(
                        &D2D_RECT_F {
                            left,
                            top: r.layout.chip_top + 8.0,
                            right,
                            bottom: (header - 8.0).max(r.layout.chip_top + 9.0),
                        },
                        &div,
                    );
                }
            }

            let draw_btn =
                |btn: IslandButton, rect: (f32, f32, f32, f32), glyph: &str| -> Result<()> {
                    let is_pressed = r.pressed_btn == Some(btn);
                    let is_hovered = r.hovered_btn == Some(btn);
                    let (l, t, rr, b) = rect;
                    if is_pressed || is_hovered {
                        let alpha = if is_pressed {
                            0.16
                        } else if r.is_dark {
                            0.10
                        } else {
                            0.08
                        };
                        let hb = dc
                            .CreateSolidColorBrush(&color_rgba(ink.0, ink.1, ink.2, alpha), None)?;
                        let br = island_geo::BUTTON_RADIUS_DIPS.max(6.0);
                        dc.FillRoundedRectangle(
                            &D2D1_ROUNDED_RECT {
                                rect: D2D_RECT_F {
                                    left: l,
                                    top: t,
                                    right: rr,
                                    bottom: b,
                                },
                                radiusX: br,
                                radiusY: br,
                            },
                            &hb,
                        );
                    }
                    draw_fluent_str_d2d(
                        self,
                        dc,
                        glyph,
                        D2D_RECT_F {
                            left: l,
                            top: t,
                            right: rr,
                            bottom: b,
                        },
                        12.0,
                        pal.text_primary,
                        if is_hovered || is_pressed { 0.98 } else { 0.78 },
                    )
                };

            if show_nav && let Some(rect) = r.layout.prev {
                draw_btn(
                    IslandButton::Prev,
                    rect,
                    icons::glyph_for_icon(AppIcon::ChevronLeft),
                )?;
            }
            if show_nav && let Some(rect) = r.layout.next {
                draw_btn(
                    IslandButton::Next,
                    rect,
                    icons::glyph_for_icon(AppIcon::ChevronRight),
                )?;
            }
            if show_nav
                && r.show_pin
                && let Some(rect) = r.layout.pin
            {
                // Pin (E718) / pinned fill (E841).
                let glyph = if r.pinned { "\u{E841}" } else { "\u{E718}" };
                draw_btn(IslandButton::Pin, rect, glyph)?;
            }
            if show_nav && let Some(rect) = r.layout.expand {
                let glyph = if r.expanded {
                    icons::named_glyph("ChevronUp").unwrap_or("\u{E70E}")
                } else {
                    icons::named_glyph("ChevronDown").unwrap_or("\u{E70D}")
                };
                draw_btn(IslandButton::Expand, rect, glyph)?;
            }

            // Page indicator: 6 DIP dots, the active page a 14×6 DIP pill.
            let dots = if show_nav {
                r.layout.dots.as_slice()
            } else {
                &[]
            };
            for (page, (l, t, rr, b)) in dots {
                let active = *page == r.current_page;
                let hovered = r.hovered_btn == Some(IslandButton::Dot(*page as u8));
                let (color, alpha) = if active {
                    (pal.text_primary, 0.92)
                } else if hovered {
                    (pal.text_primary, 0.62)
                } else {
                    (pal.text_secondary, 0.38)
                };
                let brush =
                    dc.CreateSolidColorBrush(&color_rgba(color.0, color.1, color.2, alpha), None)?;
                let dot_r = (b - t) * 0.5;
                dc.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: *l,
                            top: *t,
                            right: *rr,
                            bottom: *b,
                        },
                        radiusX: dot_r,
                        radiusY: dot_r,
                    },
                    &brush,
                );
            }

            let wave_on = r.waveform_active;
            if r.minimal {
                // Slim resting capsule: `line [waveform]`, symmetric side reserves.
                let pad = (radius * 0.55).clamp(10.0, 16.0);
                let side: f32 = if wave_on { 22.0 } else { 0.0 };
                if let (Some(text), Some(fmt)) = (r.lyric_pill, fmt_line.as_ref())
                    && !text.is_empty()
                {
                    let left = pad + side + if side > 0.0 { 4.0 } else { 0.0 };
                    let right = (w - left).max(left + 1.0);
                    let wtxt: Vec<u16> = text.encode_utf16().collect();
                    if let Ok(text_layout) =
                        self.dwrite_factory
                            .CreateTextLayout(&wtxt, fmt, right - left, h.max(1.0))
                    {
                        let brush = dc.CreateSolidColorBrush(
                            &color_rgba(
                                pal.text_primary.0,
                                pal.text_primary.1,
                                pal.text_primary.2,
                                0.94,
                            ),
                            None,
                        )?;
                        dc.DrawTextLayout(
                            Vector2 { X: left, Y: 0.0 },
                            &text_layout,
                            &brush,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                    }
                }
            }
            dc.SetTransform(&prev);
            Ok(())
        })
    }

    /// Transient Dynamic Island overlay drawn into the single lazily allocated overlay node:
    /// N1 system HUD pill (icon, title and a smooth
    /// progress bar or badge) and O5 notification pill (app badge, title, one-line body, `×`).
    /// The capsule background comes from the chrome surface underneath.
    pub fn create_island_overlay_surface(
        &self,
        r: &IslandOverlayRender<'_>,
    ) -> Result<IDCompositionSurface> {
        let pal = design::active_palette(r.is_dark);
        let dpi = r.dpi.max(0.5);
        let layout = r.layout;
        let w_px = (layout.width * dpi).ceil().max(1.0) as u32;
        let h_px = (layout.height * dpi).ceil().max(1.0) as u32;
        let ink = if r.is_dark {
            (0xff_u8, 0xff_u8, 0xff_u8)
        } else {
            (0x00_u8, 0x00_u8, 0x00_u8)
        };
        let fmt_small = self.cached_text_format(design::fonts::scaled_size(10.5), false, 1)?;
        let fmt_title = self.cached_text_format(design::fonts::scaled_size(13.0), true, 1)?;
        let fmt_body = self.cached_text_format(design::fonts::scaled_size(11.0), false, 1)?;
        let fmt_value = self.cached_text_format(design::fonts::scaled_size(11.0), true, 2)?;
        let fmt_button = self.cached_text_format(design::fonts::scaled_size(11.0), true, 0)?;
        let fmt_badge = self.cached_text_format(design::fonts::scaled_size(14.0), true, 0)?;
        let accent = pal.widget_accent;

        self.draw_surface(w_px, h_px, |dc, _w, _h| unsafe {
            let mut prev = Matrix3x2::identity();
            dc.GetTransform(&mut prev);
            dc.SetTransform(&Matrix3x2 {
                M11: dpi,
                M12: 0.0,
                M21: 0.0,
                M22: dpi,
                M31: prev.M31,
                M32: prev.M32,
            });
            let rect = |rc: (f32, f32, f32, f32)| D2D_RECT_F {
                left: rc.0,
                top: rc.1,
                right: rc.2,
                bottom: rc.3,
            };
            let rounded = |rc: D2D_RECT_F, radius: f32| D2D1_ROUNDED_RECT {
                rect: rc,
                radiusX: radius,
                radiusY: radius,
            };
            let p_brush = dc.CreateSolidColorBrush(
                &color_rgba(
                    pal.text_primary.0,
                    pal.text_primary.1,
                    pal.text_primary.2,
                    0.98,
                ),
                None,
            )?;
            let s_brush = dc.CreateSolidColorBrush(
                &color_rgba(
                    pal.text_secondary.0,
                    pal.text_secondary.1,
                    pal.text_secondary.2,
                    0.92,
                ),
                None,
            )?;
            let white = dc.CreateSolidColorBrush(&color_rgba(0xff, 0xff, 0xff, 0.98), None)?;
            let draw_text =
                |text: &str,
                 fmt: &IDWriteTextFormat,
                 rc: D2D_RECT_F,
                 brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush| {
                    if text.is_empty() {
                        return;
                    }
                    let wtxt: Vec<u16> = text.encode_utf16().collect();
                    if let Ok(text_layout) = self.dwrite_factory.CreateTextLayout(
                        &wtxt,
                        fmt,
                        (rc.right - rc.left).max(1.0),
                        (rc.bottom - rc.top).max(1.0),
                    ) {
                        dc.DrawTextLayout(
                            Vector2 {
                                X: rc.left,
                                Y: rc.top,
                            },
                            &text_layout,
                            brush,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                    }
                };
            // Tinted disc behind the leading icon / badge.
            let icon_disc = |tint: Rgb, alpha: f32| -> Result<()> {
                let (l, t, rr, b) = layout.icon;
                let radius = ((rr - l).min(b - t) * 0.5).max(1.0);
                let brush =
                    dc.CreateSolidColorBrush(&color_rgba(tint.0, tint.1, tint.2, alpha), None)?;
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: Vector2 {
                            X: (l + rr) * 0.5,
                            Y: (t + b) * 0.5,
                        },
                        radiusX: radius,
                        radiusY: radius,
                    },
                    &brush,
                );
                Ok(())
            };

            match &r.content {
                IslandOverlayContent::Hud {
                    icon,
                    title,
                    subtitle,
                    progress,
                    accent_rgb,
                } => {
                    let tint = accent_rgb.unwrap_or(accent);
                    icon_disc(tint, if r.is_dark { 0.22 } else { 0.16 })?;
                    draw_fluent_str_d2d(self, dc, icon, rect(layout.icon), 15.0, tint, 0.98)?;
                    draw_text(title, &fmt_title, rect(layout.title), &p_brush);
                    match (progress.filter(|p| p.is_finite()), layout.progress) {
                        (Some(level), Some(bar)) => {
                            draw_text(subtitle, &fmt_value, rect(layout.subtitle), &s_brush);
                            let bar = rect(bar);
                            let radius = ((bar.bottom - bar.top) * 0.5).max(1.0);
                            let track = dc.CreateSolidColorBrush(
                                &color_rgba(
                                    ink.0,
                                    ink.1,
                                    ink.2,
                                    if r.is_dark { 0.16 } else { 0.10 },
                                ),
                                None,
                            )?;
                            dc.FillRoundedRectangle(&rounded(bar, radius), &track);
                            let fill_w = (bar.right - bar.left) * level.clamp(0.0, 1.0);
                            if fill_w >= 1.0 {
                                let fill = dc.CreateSolidColorBrush(
                                    &color_rgba(tint.0, tint.1, tint.2, 0.96),
                                    None,
                                )?;
                                dc.FillRoundedRectangle(
                                    &rounded(
                                        D2D_RECT_F {
                                            right: bar.left + fill_w.max(radius * 2.0),
                                            ..bar
                                        },
                                        radius,
                                    ),
                                    &fill,
                                );
                            }
                        }
                        _ if !subtitle.is_empty() => {
                            // Badge pill (Caps Lock, keyboard layout, network, Bluetooth).
                            let mut badge = rect(layout.subtitle);
                            let text_w = subtitle.chars().count() as f32 * 6.4 + 16.0;
                            badge.left = (badge.right - text_w).max(badge.left);
                            let badge_brush = dc.CreateSolidColorBrush(
                                &color_rgba(
                                    tint.0,
                                    tint.1,
                                    tint.2,
                                    if r.is_dark { 0.24 } else { 0.16 },
                                ),
                                None,
                            )?;
                            let radius = ((badge.bottom - badge.top) * 0.5).max(1.0);
                            dc.FillRoundedRectangle(&rounded(badge, radius), &badge_brush);
                            draw_text(subtitle, &fmt_button, badge, &p_brush);
                        }
                        _ => {}
                    }
                }
                IslandOverlayContent::Notification {
                    app_name,
                    title,
                    body,
                } => {
                    icon_disc(accent, 0.92)?;
                    let initial: String = app_name
                        .chars()
                        .find(|c| c.is_alphanumeric())
                        .map(|c| c.to_uppercase().collect())
                        .unwrap_or_else(|| "\u{2022}".to_owned());
                    draw_text(&initial, &fmt_badge, rect(layout.icon), &white);
                    draw_text(app_name, &fmt_small, rect(layout.subtitle), &s_brush);
                    draw_text(title, &fmt_title, rect(layout.title), &p_brush);
                    draw_text(body, &fmt_body, rect(layout.body), &s_brush);
                }
            }

            for (button, rc) in &layout.buttons {
                let hovered = r.hovered == Some(*button);
                let pressed = r.pressed == Some(*button);
                let rc = rect(*rc);
                if hovered || pressed {
                    let alpha = if pressed { 0.18 } else { 0.10 };
                    let hb =
                        dc.CreateSolidColorBrush(&color_rgba(ink.0, ink.1, ink.2, alpha), None)?;
                    let radius = ((rc.right - rc.left).min(rc.bottom - rc.top) * 0.5).max(1.0);
                    dc.FillRoundedRectangle(&rounded(rc, radius), &hb);
                }
                draw_text(&button.label(), &fmt_button, rc, &p_brush);
            }
            dc.SetTransform(&prev);
            Ok(())
        })
    }

    /// Rich expanded Dynamic Island card: localized title, bold headline metric, subtitle,
    /// up to four stat rows with rounded progress bars and up to three quick actions plus
    /// an "open full flyout" button. Geometry comes from `IslandDetailLayout` so the
    /// island's hit testing always matches what is drawn.
    pub fn create_island_detail_surface(
        &self,
        r: &IslandDetailRender<'_>,
    ) -> Result<IDCompositionSurface> {
        let pal = design::active_palette(r.is_dark);
        let dpi = r.dpi.max(0.5);
        let layout = r.layout;
        let (pl, pt, pr, pb) = layout.panel;
        let panel_w = (pr - pl).max(1.0);
        let panel_h = (pb - pt).max(1.0);
        let w_px = (panel_w * dpi).ceil().max(1.0) as u32;
        let h_px = (panel_h * dpi).ceil().max(1.0) as u32;
        let ink = if r.is_dark {
            (0xff_u8, 0xff_u8, 0xff_u8)
        } else {
            (0x00_u8, 0x00_u8, 0x00_u8)
        };
        let fmt_title = self.cached_text_format(design::fonts::scaled_size(11.0), true, 1)?;
        let fmt_headline = self.cached_text_format(design::fonts::scaled_size(20.0), true, 1)?;
        let fmt_sub = self.cached_text_format(design::fonts::scaled_size(11.0), false, 1)?;
        let fmt_label = self.cached_text_format(design::fonts::scaled_size(11.0), false, 1)?;
        let fmt_value = self.cached_text_format(design::fonts::scaled_size(11.0), true, 2)?;
        let fmt_button = self.cached_text_format(design::fonts::scaled_size(11.0), true, 0)?;
        let accent = pal.widget_accent;

        self.draw_surface(w_px, h_px, |dc, _w, _h| unsafe {
            let prev = set_dpi_transform(dc, dpi);
            // Island-local rect -> panel-local rect.
            let local = |rect: (f32, f32, f32, f32)| D2D_RECT_F {
                left: rect.0 - pl,
                top: rect.1 - pt,
                right: rect.2 - pl,
                bottom: rect.3 - pt,
            };
            let rounded = |rect: D2D_RECT_F, radius: f32| D2D1_ROUNDED_RECT {
                rect,
                radiusX: radius,
                radiusY: radius,
            };
            let panel_fill = if r.glass_host_active {
                color_rgba(ink.0, ink.1, ink.2, if r.is_dark { 0.07 } else { 0.05 })
            } else if r.is_dark {
                color_rgba(0x1b, 0x21, 0x2d, 0.97)
            } else {
                color_rgba(0xf2, 0xf4, 0xfa, 0.97)
            };
            let panel_brush = dc.CreateSolidColorBrush(&panel_fill, None)?;
            dc.FillRoundedRectangle(
                &rounded(
                    D2D_RECT_F {
                        left: 0.0,
                        top: 0.0,
                        right: panel_w,
                        bottom: panel_h,
                    },
                    island_geo::CHIP_RADIUS_DIPS,
                ),
                &panel_brush,
            );

            let p_brush = dc.CreateSolidColorBrush(
                &color_rgba(
                    pal.text_primary.0,
                    pal.text_primary.1,
                    pal.text_primary.2,
                    0.98,
                ),
                None,
            )?;
            let s_brush = dc.CreateSolidColorBrush(
                &color_rgba(
                    pal.text_secondary.0,
                    pal.text_secondary.1,
                    pal.text_secondary.2,
                    0.92,
                ),
                None,
            )?;
            let draw_text =
                |text: &str,
                 fmt: &IDWriteTextFormat,
                 rect: D2D_RECT_F,
                 brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush| {
                    if text.is_empty() {
                        return;
                    }
                    let wtxt: Vec<u16> = text.encode_utf16().collect();
                    if let Ok(text_layout) = self.dwrite_factory.CreateTextLayout(
                        &wtxt,
                        fmt,
                        (rect.right - rect.left).max(1.0),
                        (rect.bottom - rect.top).max(1.0),
                    ) {
                        dc.DrawTextLayout(
                            Vector2 {
                                X: rect.left,
                                Y: rect.top,
                            },
                            &text_layout,
                            brush,
                            D2D1_DRAW_TEXT_OPTIONS_NONE,
                        );
                    }
                };

            draw_text(&r.spec.title, &fmt_title, local(layout.title), &s_brush);
            draw_text(
                &r.spec.headline,
                &fmt_headline,
                local(layout.headline),
                &p_brush,
            );
            draw_text(&r.spec.subtitle, &fmt_sub, local(layout.subtitle), &s_brush);

            let track = dc.CreateSolidColorBrush(
                &color_rgba(ink.0, ink.1, ink.2, if r.is_dark { 0.14 } else { 0.10 }),
                None,
            )?;
            for (row, rect) in r.spec.rows.iter().zip(layout.rows.iter()) {
                let rc = local(*rect);
                let text_bottom = if row.progress.is_some() {
                    rc.bottom - 7.0
                } else {
                    rc.bottom
                };
                draw_text(
                    &row.label,
                    &fmt_label,
                    D2D_RECT_F {
                        right: rc.left + (rc.right - rc.left) * 0.58,
                        bottom: text_bottom,
                        ..rc
                    },
                    &s_brush,
                );
                draw_text(
                    &row.value,
                    &fmt_value,
                    D2D_RECT_F {
                        left: rc.left + (rc.right - rc.left) * 0.42,
                        bottom: text_bottom,
                        ..rc
                    },
                    &p_brush,
                );
                if let Some(progress) = row.progress.filter(|p| p.is_finite()) {
                    let ratio = progress.clamp(0.0, 1.0);
                    let bar = D2D_RECT_F {
                        left: rc.left,
                        top: rc.bottom - 5.0,
                        right: rc.right,
                        bottom: rc.bottom - 1.0,
                    };
                    dc.FillRoundedRectangle(&rounded(bar, 2.0), &track);
                    let fill_w = (bar.right - bar.left) * ratio;
                    if fill_w >= 1.0 {
                        let color = if ratio >= 0.9 {
                            pal.danger
                        } else if ratio >= 0.75 {
                            pal.warning
                        } else {
                            accent
                        };
                        let fill = dc.CreateSolidColorBrush(
                            &color_rgba(color.0, color.1, color.2, 0.95),
                            None,
                        )?;
                        dc.FillRoundedRectangle(
                            &rounded(
                                D2D_RECT_F {
                                    right: bar.left + fill_w.max(4.0),
                                    ..bar
                                },
                                2.0,
                            ),
                            &fill,
                        );
                    }
                }
            }

            for (idx, rect) in layout.buttons.iter().enumerate() {
                let (label, primary) = match r.spec.actions.get(idx) {
                    Some(action) => (action.label.as_str(), action.primary),
                    None => (r.open_full_label, false),
                };
                let hovered = r.hovered_button == Some(idx);
                let pressed = r.pressed_button == Some(idx);
                let rc = local(*rect);
                let (fill, text_brush) = if primary {
                    let alpha = if pressed {
                        0.78
                    } else if hovered {
                        1.0
                    } else {
                        0.90
                    };
                    let white =
                        dc.CreateSolidColorBrush(&color_rgba(0xff, 0xff, 0xff, 0.98), None)?;
                    (color_rgba(accent.0, accent.1, accent.2, alpha), white)
                } else {
                    let alpha = match (pressed, hovered, r.is_dark) {
                        (true, _, true) => 0.20,
                        (true, _, false) => 0.15,
                        (false, true, true) => 0.14,
                        (false, true, false) => 0.10,
                        (false, false, true) => 0.08,
                        (false, false, false) => 0.06,
                    };
                    (color_rgba(ink.0, ink.1, ink.2, alpha), p_brush.clone())
                };
                let fill_brush = dc.CreateSolidColorBrush(&fill, None)?;
                dc.FillRoundedRectangle(&rounded(rc, 8.0), &fill_brush);
                draw_text(
                    label,
                    &fmt_button,
                    D2D_RECT_F {
                        left: rc.left + 6.0,
                        right: rc.right - 6.0,
                        ..rc
                    },
                    &text_brush,
                );
            }
            dc.SetTransform(&prev);
            Ok(())
        })
    }
}
