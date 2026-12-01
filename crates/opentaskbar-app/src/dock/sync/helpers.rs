use crate::dock::*;

impl DockState {
    pub(crate) fn update_tray_pin_visuals(&mut self, tray: DipRect, icon_top: f32) {
        let base = self.size_profile().cell;
        let cell = tray_pin_cell(base);
        let dpi = self.dpi;
        let count = self.tray_pin_visuals.len();
        for index in 0..count {
            let path = &self.settings.user_pinned_background_apps[index];
            let loaded = self.icon_surfaces.get(path);
            let has_icon = loaded.is_some();
            let surface_gen = loaded.map_or(0, |entry| entry.generation);
            if self.tray_pin_visuals[index].source != *path
                || self.tray_pin_visuals[index].has_icon != has_icon
                || self.tray_pin_visuals[index].bound_surface_gen != surface_gen
            {
                let path = path.clone();
                let surface = self
                    .icon_surfaces
                    .get(&path)
                    .map(|entry| entry.surface.clone());
                let label = tray::friendly_name(&path);
                let surface = surface.or_else(|| self.fallback_surface_for(&label));
                let visual = &mut self.tray_pin_visuals[index];
                visual.icon.set_content(surface.as_ref());
                visual.source = path;
                visual.has_icon = has_icon;
                visual.bound_surface_gen = surface_gen;
                visual.label = label;
            }
            let path = &self.settings.user_pinned_background_apps[index];
            let pressed = self.pressed_tray_pin.as_deref() == Some(path);
            let visual = &self.tray_pin_visuals[index];
            let (left, _, right, _) =
                tray_pin_rect(tray, cell, widget_gap(&self.settings), count, index);
            let center = (left + right) * 0.5;
            if pressed || self.hovered_tray_pin == Some(index) {
                visual.bg.set_content(Some(if pressed {
                    &self.shell_bg_press
                } else {
                    &self.shell_bg_hover
                }));
                visual.bg.set_transform(
                    (cell - 4.0) / base,
                    0.78,
                    (left + 2.0) * dpi,
                    (icon_top + base * 0.11) * dpi,
                );
            } else {
                visual.bg.hide();
            }
            let dim = base * 0.64 * visual.hover_scale * visual.press_scale;
            let press_dip = (1.0 - visual.press_scale) * 8.0;
            let scale = dim * dpi / icon_cache::ICON_PX as f32;
            visual.icon.set_transform(
                scale,
                scale,
                (center - dim * 0.5) * dpi,
                (icon_top + (base - dim) * 0.5 + press_dip) * dpi,
            );
        }
    }

    /// Draws every folder stack: hover/press backdrop inside the pill and the
    /// native folder icon scaled from the bottom baseline (`ICON_PX` surfaces).
    pub(crate) fn update_stack_visuals(
        &mut self,
        rects: &[DipRect],
        shell_top: f32,
        icon_base_bottom: f32,
        icon_size: f32,
    ) {
        let dpi = self.dpi;
        let icon_px = icon_cache::ICON_PX as f32;
        let glyph_scale = if self.icon_bubble.is_some() {
            BUBBLE_GLYPH_SCALE
        } else {
            1.0
        };
        for (index, &(left, _, right, _)) in rects.iter().enumerate().take(self.stack_visuals.len())
        {
            let path = self.stack_visuals[index].path.clone();
            let loaded = self.icon_surfaces.get(&path);
            let has_icon = loaded.is_some();
            let surface_gen = loaded.map_or(0, |entry| entry.generation);
            if self.stack_visuals[index].bound_source != path
                || self.stack_visuals[index].bound_has_icon != has_icon
                || self.stack_visuals[index].bound_surface_gen != surface_gen
            {
                let label = self.stack_visuals[index].label.clone();
                let surface = self
                    .icon_surfaces
                    .get(&path)
                    .map(|entry| entry.surface.clone())
                    .or_else(|| self.folder_fallback_surf.clone())
                    .or_else(|| self.fallback_surface_for(&label));
                let visual = &mut self.stack_visuals[index];
                visual.icon.set_content(surface.as_ref());
                visual.bound_source = path;
                visual.bound_has_icon = has_icon;
                visual.bound_surface_gen = surface_gen;
            }
            let pressed = self.pressed_stack == Some(index);
            let hovered = self.hovered_stack == Some(index);
            let fisheye_on = fisheye_enabled(&self.settings);
            let scale = self.stack_visuals[index].scale;
            let press_scale = self.stack_visuals[index].press_scale;
            let lift = if fisheye_on {
                self.stack_lift(scale)
            } else {
                0.0
            };
            let visual = &self.stack_visuals[index];
            let left = left + visual.slide_x;
            let right = right + visual.slide_x;
            let box_x_px = (left * dpi).round();
            let box_y_px = (shell_top * dpi).round();
            if pressed && !fisheye_on {
                visual.bg.set_content(Some(&self.shell_bg_press));
                visual.bg.set_transform(1.0, 1.0, box_x_px, box_y_px);
            } else if hovered && !fisheye_on {
                visual.bg.set_content(Some(&self.shell_bg_hover));
                visual.bg.set_transform(1.0, 1.0, box_x_px, box_y_px);
            } else {
                visual.bg.hide();
            }
            let dim = icon_size * scale.max(1.0) * press_scale;
            let press_dip = (1.0 - press_scale) * 14.0;
            let center = (left + right) * 0.5;
            visual.icon.set_transform(
                dim * glyph_scale * dpi / icon_px,
                dim * glyph_scale * dpi / icon_px,
                (center - dim * glyph_scale * 0.5) * dpi,
                (icon_base_bottom - dim - lift + press_dip + dim * (1.0 - glyph_scale) * 0.5) * dpi,
            );
        }
        for visual in self.stack_visuals.iter().skip(rects.len()) {
            visual.bg.hide();
            visual.icon.hide();
        }
    }

    /// Draws the Recycle Bin like an app icon: same size and baseline, with the
    /// same magnification, lift, mouse-over and click effects.
    pub(crate) fn update_recycle_bin_visual(
        &mut self,
        cell_left: f32,
        icon_base_bottom: f32,
        pill_h: f32,
        now: Instant,
    ) {
        let dpi = self.dpi;
        let profile = self.size_profile();
        let animations = self.icon_animations;
        let click = slot_click_pose(
            &animations,
            self.bin_bounce_started,
            BounceKind::Launch,
            now,
        );
        let hover = self
            .hover_effects
            .iter()
            .find(|hover| hover.key == RECYCLE_BIN_EFFECT_KEY)
            .and_then(|hover| hover.pose(&animations.mouseover, now));
        let pose = [click, hover]
            .into_iter()
            .flatten()
            .fold(IconPose::REST, IconPose::combine);

        let dim = profile.icon * self.bin_hover_scale * self.bin_press_scale;
        let (width, height) = (dim * pose.scale_x, dim * pose.scale_y);
        let small = layout::small_dock_factor(pill_h);
        let edge = effective_edge(&self.settings);
        let lift_away = bounce_direction(edge) * pose.lift * small;
        let shift = pose.shift * small;
        let (bounce_dx, bounce_dy) = if layout::is_vertical(edge) {
            (lift_away, shift)
        } else {
            (shift, lift_away)
        };
        let lift = self.icon_lift(
            self.bin_hover_scale,
            profile_max_scale_with_animations(&self.settings, &self.icon_animations),
        );
        let press_dip = (1.0 - self.bin_press_scale) * 14.0;
        let x = cell_left + (profile.cell - width) * 0.5 + bounce_dx;
        let y = icon_base_bottom - lift + bounce_dy + press_dip + dim * pose.sink - height;

        if pose.opacity < 1.0 || self.bin_fading {
            self.bin_node.set_opacity(pose.opacity);
            self.bin_fading = pose.opacity < 1.0;
        }
        // In an icon bubble the artwork shrinks to sit inside it, as app icons do.
        let center_px = ((x + width * 0.5) * dpi, (y + height * 0.5) * dpi);
        let glyph_scale = if let Some(bubble) = &self.icon_bubble {
            let bubble_scale = (width / profile.icon).max(0.01);
            let drawn = (icon_container_size_dips(&self.settings) * dpi).ceil() * bubble_scale;
            self.bin_bg.set_content(Some(bubble));
            self.bin_bg.set_rect_and_opacity(
                bubble_scale,
                bubble_scale,
                center_px.0 - drawn * 0.5,
                center_px.1 - drawn * 0.5,
                pose.opacity,
            );
            BUBBLE_GLYPH_SCALE
        } else {
            self.bin_bg.hide();
            1.0
        };
        let surf_px = self.active_bin_surf_px().max(1.0);
        self.bin_node.set_rotated_transform(
            width * glyph_scale * dpi / surf_px,
            height * glyph_scale * dpi / surf_px,
            (x + width * (1.0 - glyph_scale) * 0.5) * dpi,
            (y + height * (1.0 - glyph_scale) * 0.5) * dpi,
            pose.angle_degrees,
            center_px,
        );
    }

    /// `"{label} ({count})"` tooltip for a folder stack. Reads ONLY from the
    /// in-memory `FolderSnapshotCache` and triggers an async background scan if
    /// stale or missing (zero synchronous `read_dir` on hover).
    pub(crate) fn stack_tooltip_text(&mut self, index: usize) -> Option<String> {
        let now = Instant::now();
        let (path, label) = {
            let visual = self.stack_visuals.get(index)?;
            (visual.path.clone(), visual.label.clone())
        };
        let cached = self.folder_snapshots.get(&path);
        let count = cached.and_then(|snap| snap.total_count);
        let stale_or_missing = cached.is_none_or(|snap| !snap.is_fresh(now));
        if stale_or_missing {
            self.refresh_folder_snapshot_async(&path);
        }
        Some(layout::stack_tooltip(&label, count))
    }
}
