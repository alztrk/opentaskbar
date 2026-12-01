// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(clippy::ref_as_ptr)]
// Legacy Win32/DirectComposition/GPUI FFI glue; new unsafe blocks must carry SAFETY comments.
#![allow(clippy::borrow_as_ptr, clippy::undocumented_unsafe_blocks)]
// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(clippy::single_match_else)]
use crate::dock::dynamic_island::*;

impl DynamicIslandWindow {
    #[allow(clippy::too_many_arguments)] // explicit construction inputs keep the Win32 setup readable
    pub(crate) fn create(
        monitor: MonitorInfo,
        widget_ids: Vec<String>,
        settings: &DockSettings,
        all_monitors: &[MonitorInfo],
        is_dark: bool,
        reload_msg: u32,
        runtime: SharedRuntime,
        position_key: &str,
    ) -> Option<Box<Self>> {
        let class_name = wide("OpenTaskBarDynamicIsland");
        let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
        let ex_style =
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
        let init_w = (MIN_COMPACT_WIDTH_DIPS * monitor.dpi_scale).ceil() as i32;
        let init_h = (COMPACT_HEIGHT_DIPS * monitor.dpi_scale).ceil() as i32;
        // Spawn already at the persisted spot so a restarted island never flashes
        // at the monitor top before the first `position_window()`.
        let (init_x, init_y) =
            island_settings_origin(&monitor, init_w, init_h, settings, position_key);

        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                class_name.as_ptr(),
                wide("Dynamic Island").as_ptr(),
                WS_POPUP,
                init_x,
                init_y,
                init_w,
                init_h,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return None;
        }
        let hwnd_val = hwnd as usize;
        win32::configure_native_dock_hwnd(hwnd_val);

        let dcomp = match DcompEngine::new(hwnd_val) {
            Ok(engine) => engine,
            Err(err) => {
                opentaskbar_core::log::error(format!(
                    "DynamicIsland DcompEngine init failed on {}: {err}",
                    monitor.device_name
                ));
                unsafe {
                    DestroyWindow(hwnd);
                }
                return None;
            }
        };

        let entrance_node = dcomp.create_node().ok()?;
        dcomp.add_child(&dcomp.root, &entrance_node);
        let wave_nodes = [
            dcomp.create_node().ok()?,
            dcomp.create_node().ok()?,
            dcomp.create_node().ok()?,
            dcomp.create_node().ok()?,
        ];
        let chrome_node = dcomp.create_node().ok()?;
        let viewport_node = dcomp.create_node().ok()?;
        let viewport_clip = dcomp.create_rect_clip().ok()?;
        unsafe {
            let _ = viewport_node.visual.SetClip(&viewport_clip);
        }
        entrance_node.add_child(&chrome_node);
        let bar_clip = dcomp.create_rect_clip().ok()?;
        DcompEngine::update_clip_rect(&bar_clip, 0.0, 0.0, 8.0, 16.0);
        for node in &wave_nodes {
            node.set_clip(&bar_clip);
            chrome_node.add_child(node);
            node.hide();
        }
        entrance_node.add_child(&viewport_node);
        let details_node = dcomp.create_node().ok()?;
        details_node.hide();
        entrance_node.add_child(&details_node);

        let top_flush = settings.dynamic_island_style() == DynamicIslandStyle::Notch;
        let (tint, rim) = island_theme_tint(settings);
        let glass_cfg = design::spatial_glass::SpatialGlassConfig::from_settings(
            settings,
            settings.dynamic_island_background,
            settings.dynamic_island_opacity,
            is_dark,
            top_flush,
        )
        .with_theme_tint(tint, rim);
        let spatial_glass = if glass_cfg.enabled {
            design::spatial_glass::SpatialGlassHost::attach(hwnd_val, false, glass_cfg)
        } else {
            None
        };
        let refresh_hz = win32::monitor_refresh_hz(&monitor.device_name);

        let mut boxed = Box::new(Self {
            hwnd: hwnd_val,
            monitor,
            all_monitors: all_monitors.to_vec(),
            settings: settings.clone(),
            is_dark,
            reload_msg,
            runtime,
            dcomp,
            spatial_glass,
            entrance_node,
            entrance: None,
            entrance_center: 0.0,
            wave_nodes,
            wave_color: None,
            wave_rect: None,
            modal_paused: false,
            overlay_deadline: None,
            paused_overlay_ms: None,
            chrome_node,
            viewport_node,
            viewport_clip,
            page_nodes: Vec::new(),
            page_ids: Vec::new(),
            groups: Vec::new(),
            current_page: 0,
            focus_slot: 0,
            width_dips: MIN_COMPACT_WIDTH_DIPS,
            slide_offset_px: 0.0,
            slide_anim: None,
            pointer_down: false,
            is_dragging: false,
            drag_start_x: 0.0,
            drag_start_page: 0,
            move_drag_active: false,
            move_start_cursor: (0, 0),
            move_start_origin: (0, 0),
            move_target_device: None,
            position_key: position_key.to_owned(),
            hovered_btn: None,
            pressed_btn: None,
            hovered_chip: None,
            hovered_widget_sub: None,
            pressed_chip: None,
            hovered_action: None,
            pressed_action: None,
            tracking_mouse: false,
            is_visible: false,
            target_hidden: true,
            hide_progress: 1.0,
            hide_last_tick: None,
            island: IslandState::new(widget_ids.clone()),
            details_node,
            details_visible: false,
            detail_page_id: None,
            detail_spec: None,
            detail_layout: None,
            wheel_dedup: WheelDedup::default(),
            last_wheel_page: None,
            refresh_hz,
            last_fullscreen_scan: None,
            fullscreen_cached: false,
            page_keys: Vec::new(),
            page_pos: Vec::new(),
            page_base: Vec::new(),
            window_bounds: None,
            chrome_key: String::new(),
            detail_key: String::new(),
            fast_tick: false,
            flyout_open: false,
            scale: settings.dynamic_island_scale(),
            idle_mode: settings.dynamic_island_idle_mode(),
            closed_display: settings.dynamic_island_closed_display(),
            services: None,
            overlay_node: None,
            active_overlay: None,
            overlay_queue: VecDeque::new(),
            overlay_layout: None,
            overlay_key: String::new(),
            hovered_overlay_btn: None,
            pressed_overlay_btn: None,
            presentation: Presentation::Full,
            revealed: false,
            pinned: false,
            pointer_inside: false,
            privacy_dots: 0,
            waveform_bars: [0; 4],
            waveform_timer: false,
            minimal_text: None,
            minimal_is_lyric: false,
            gulp_start: None,
            morph_anim: None,
        });

        let ptr = (&mut *boxed as *mut Self) as isize;
        unsafe {
            set_window_long_ptr(hwnd, GWLP_USERDATA, ptr);
            SetTimer(hwnd, TIMER_VISIBILITY, 400, None);
        }
        // The island lives on the dock UI thread: let the dock's `WH_MOUSE_LL`
        // hook route wheel notches here as well.
        crate::dock::register_island_wheel_hwnd(hwnd_val);

        boxed.apply_internal(widget_ids, settings, is_dark);
        Some(boxed)
    }

    pub(crate) fn apply(
        &mut self,
        monitor: MonitorInfo,
        widget_ids: Vec<String>,
        settings: &DockSettings,
        all_monitors: &[MonitorInfo],
        is_dark: bool,
    ) {
        self.monitor = monitor;
        self.all_monitors = all_monitors.to_vec();
        // Settings reloads and display changes are the only events that can change
        // the refresh rate; never query it per animation frame.
        self.refresh_hz = win32::monitor_refresh_hz(&self.monitor.device_name);
        self.apply_internal(widget_ids, settings, is_dark);
    }

    pub(crate) fn apply_internal(
        &mut self,
        widget_ids: Vec<String>,
        settings: &DockSettings,
        is_dark: bool,
    ) {
        self.settings = settings.clone();
        self.is_dark = is_dark;
        self.scale = settings.dynamic_island_scale();
        self.idle_mode = settings.dynamic_island_idle_mode();
        self.closed_display = settings.dynamic_island_closed_display();
        if self.idle_mode != DynamicIslandIdleMode::Minimal {
            self.minimal_text = None;
            self.minimal_is_lyric = false;
        }
        // SAFETY: `self.hwnd` is this island's live window.
        unsafe {
            DragAcceptFiles(self.hwnd as HWND, 0);
            if !settings.dynamic_island_hover_expand() {
                KillTimer(self.hwnd as HWND, TIMER_HOVER_EXPAND);
            }
        }
        // Theme, font, colour or style may have changed: every cached surface is stale.
        self.invalidate_surfaces();
        // `ui_font_family` / `ui_font_size` resolve when a text format is created, and
        // the format cache is keyed by (size, weight, alignment) only. Drop the
        // engine's cached `IDWriteTextFormat`s so island text re-renders with the
        // new face instead of staying frozen at window creation.
        self.dcomp.clear_text_format_cache();

        let display_order = settings
            .dynamic_island_widget_orders
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&self.monitor.device_name))
            .map(|(_, v)| v.as_slice());
        // reference passes displayOrder, widgetOrder, defaultOrder and timedOrder. The
        // timed widgets are already part of DEFAULT_WIDGET_ORDER; adding the
        // persisted widget order restores user reordering in the island.
        let ordered = policy::order_widgets(
            &widget_ids,
            display_order,
            Some(&settings.widget_order),
            DEFAULT_WIDGET_ORDER,
        );

        let selected_id = self.current_widget_id().map(str::to_owned);
        if ordered != self.page_ids {
            self.page_ids = ordered;
            self.groups.clear();
            self.hovered_chip = None;
            self.pressed_chip = None;
            self.rebuild_page_nodes();
            self.relayout();
            let selected = selected_id
                .and_then(|sel| {
                    self.page_ids
                        .iter()
                        .position(|id| island_widget_matches(id, &sel))
                })
                .and_then(|idx| group_position(&self.groups, idx));
            let (page, slot) = selected.unwrap_or((0, 0));
            self.current_page = page;
            self.focus_slot = slot;
            self.slide_anim = None;
        }
        // Keep the shared state machine's page view in sync without losing the
        // expanded flag: a settings reload must not silently collapse the island.
        self.island.page_ids = self.page_ids.clone();
        self.island.page_index = self.current_page;

        self.apply_glass_config();
        self.relayout();
        self.slide_offset_px = -(self.current_page as f32) * self.viewport_width_px();
        self.position_window();
        self.render_all();
        let vis_interval_ms = if settings.dynamic_island_auto_hide
            || settings.dynamic_island_follow_mouse()
            || self.idle_mode == DynamicIslandIdleMode::Closed
            || (self.idle_mode == DynamicIslandIdleMode::Minimal
                && self.closed_display == DynamicIslandClosedDisplay::Hidden)
        {
            120
        } else {
            400
        };
        unsafe {
            SetTimer(self.hwnd as HWND, TIMER_VISIBILITY, vis_interval_ms, None);
        }
        self.refresh_visibility();
    }

    pub(crate) fn invalidate_surfaces(&mut self) {
        self.chrome_key.clear();
        self.detail_key.clear();
        for key in &mut self.page_keys {
            key.clear();
        }
    }

    /// Frees the pixel memory of every cached island surface once the window is
    /// fully hidden. `show_window()` re-renders from scratch on reveal, so a
    /// resting-hidden island (Closed idle mode, auto-hide, fullscreen or Focus
    /// Mode suppression) pins no DComp surfaces while nobody can see it.
    pub(crate) fn release_hidden_surfaces(&mut self) {
        if self.is_visible {
            return;
        }
        let mut dirty = false;
        for (node, key) in self.page_nodes.iter().zip(self.page_keys.iter_mut()) {
            if !key.is_empty() && node.try_set_content(None).is_ok() {
                key.clear();
                dirty = true;
            }
        }
        if !self.chrome_key.is_empty() && self.chrome_node.try_set_content(None).is_ok() {
            self.chrome_key.clear();
            dirty = true;
        }
        if !self.detail_key.is_empty() && self.details_node.try_set_content(None).is_ok() {
            self.detail_key.clear();
            dirty = true;
        }
        if dirty {
            self.dcomp.commit_if_dirty();
        }
    }

    pub(crate) fn top_flush(&self) -> bool {
        self.settings.dynamic_island_style() == DynamicIslandStyle::Notch
    }

    pub(crate) fn glass_config(&self) -> design::spatial_glass::SpatialGlassConfig {
        let (tint, rim) = island_theme_tint(&self.settings);
        design::spatial_glass::SpatialGlassConfig::from_settings(
            &self.settings,
            self.settings.dynamic_island_background,
            self.settings.dynamic_island_opacity,
            self.is_dark,
            self.top_flush(),
        )
        .with_theme_tint(tint, rim)
    }

    pub(crate) fn apply_glass_config(&mut self) {
        let cfg = self.glass_config();
        if cfg.enabled {
            if let Some(ref mut glass) = self.spatial_glass {
                glass.apply_config(cfg);
            } else {
                self.spatial_glass =
                    design::spatial_glass::SpatialGlassHost::attach(self.hwnd, false, cfg);
            }
        } else {
            self.spatial_glass = None;
        }
    }

    pub(crate) fn glass_host_active(&self) -> bool {
        self.spatial_glass
            .as_ref()
            .is_some_and(design::spatial_glass::SpatialGlassHost::is_enabled)
    }

    /// Capsule origin inside the window (DIPs): `Notch` is flush at `(0, 0)`, `Floating`
    /// sits `8 DIP` below the monitor top with a transparent shadow margin around it.
    pub(crate) fn origin_dips(&self) -> (f32, f32) {
        if self.top_flush() {
            (0.0, 0.0)
        } else {
            (FLOATING_MARGIN_DIPS, FLOATING_GAP_DIPS)
        }
    }

    /// Effective DPI: monitor scale × `DynamicIslandScale` (pill, chips and fonts scale
    /// together; hit testing divides by the same factor).
    pub(crate) fn dpi(&self) -> f32 {
        (self.monitor.dpi_scale * self.scale).max(0.5)
    }

    pub(crate) fn current_presentation(&self) -> Presentation {
        if self.active_overlay.is_some() {
            Presentation::Overlay
        } else if self.idle_mode == DynamicIslandIdleMode::Minimal
            && !self.revealed
            && !self.pinned
            && !self.island.expanded
            && !self.flyout_open
        {
            Presentation::Minimal
        } else {
            Presentation::Full
        }
    }

    /// Side reserve of the Minimal capsule (privacy dots left, waveform right).
    pub(crate) fn minimal_side_reserve(&self) -> f32 {
        let dots: f32 = match self.privacy_dots & 0b11 {
            0 => 0.0,
            0b11 => 22.0,
            _ => 12.0,
        };
        let wave = if self.waveform_timer { 22.0 } else { 0.0 };
        dots.max(wave)
    }

    /// Visible capsule width for the current presentation.
    pub(crate) fn capsule_width(&self) -> f32 {
        match self.current_presentation() {
            Presentation::Full => self.width_dips,
            Presentation::Minimal => {
                minimal_width_for(self.minimal_text.as_deref(), self.minimal_side_reserve())
            }
            Presentation::Overlay => self
                .overlay_layout
                .as_ref()
                .map_or(self.width_dips, |layout| layout.width),
        }
    }

    pub(crate) fn height_dips(&self) -> f32 {
        match self.current_presentation() {
            Presentation::Full => policy::island_height_dips(self.island.expanded),
            Presentation::Minimal => MINIMAL_HEIGHT_DIPS,
            Presentation::Overlay => self
                .overlay_layout
                .as_ref()
                .map_or(COMPACT_HEIGHT_DIPS, |layout| layout.height),
        }
    }

    pub(crate) fn corner_radius_dips(&self) -> f32 {
        match self.current_presentation() {
            Presentation::Full => {
                if self.top_flush() {
                    island_geo::BOTTOM_RADIUS_DIPS
                } else if self.island.expanded {
                    FLOATING_EXPANDED_RADIUS_DIPS
                } else {
                    COMPACT_HEIGHT_DIPS * 0.5
                }
            }
            Presentation::Minimal | Presentation::Overlay => {
                let h = self.height_dips();
                if self.top_flush() {
                    island_geo::BOTTOM_RADIUS_DIPS.min(h * 0.5)
                } else {
                    (h * 0.5).min(FLOATING_EXPANDED_RADIUS_DIPS)
                }
            }
        }
    }

    /// Pin toggle is drawn and clickable while hovered, expanded or pinned (Full only).
    pub(crate) fn pin_visible(&self) -> bool {
        self.controls_visible()
    }

    /// Navigation chevrons, page dots, expand and pin controls are hidden at
    /// rest so the widget chips own the whole capsule. The expanded detail
    /// card and a pinned island keep their controls reachable without hover.
    pub(crate) fn controls_visible(&self) -> bool {
        self.current_presentation() == Presentation::Full
            && (self.pointer_inside || self.island.expanded || self.pinned)
    }

    pub(crate) fn rebuild_page_nodes(&mut self) {
        self.dcomp.remove_all_children(&self.viewport_node.visual);
        self.page_nodes.clear();
        self.page_keys.clear();
        self.page_pos.clear();
        self.page_base.clear();
        for _ in &self.page_ids {
            if let Ok(node) = self.dcomp.create_node() {
                self.dcomp.add_child(&self.viewport_node.visual, &node);
                self.page_nodes.push(node);
                self.page_keys.push(String::new());
                self.page_pos.push((f32::NAN, f32::NAN));
                self.page_base.push((0.0, 0.0));
            }
        }
    }

    pub(crate) fn widget_widths(&self) -> Vec<f32> {
        let mut runtime = self.runtime;
        let rt = runtime.get();
        self.page_ids
            .iter()
            .map(|id| sanitize_width(rt.widget_width_dips(id)))
            .collect()
    }

    pub(crate) fn monitor_width_dips(&self) -> f32 {
        self.monitor.width() as f32 / self.dpi()
    }

    pub(crate) fn layout_mode(&self) -> DynamicIslandLayout {
        self.settings.dynamic_island_layout()
    }

    /// Widget index (into `page_ids`) the detail card / wheel / context menu target.
    pub(crate) fn current_widget_index(&self) -> Option<usize> {
        let group = self.groups.get(self.current_page)?;
        if let Some(hovered) = self.hovered_chip.filter(|idx| group.contains(idx))
            && !self.island.expanded
        {
            return Some(hovered);
        }
        group
            .get(self.focus_slot.min(group.len().saturating_sub(1)))
            .copied()
    }

    pub(crate) fn current_widget_id(&self) -> Option<&str> {
        self.current_widget_index()
            .and_then(|idx| self.page_ids.get(idx))
            .map(String::as_str)
    }

    /// Re-packs pages (Strip widths can change at runtime) and resizes the window
    /// when the island width changed. Returns `true` when the geometry changed.
    pub(crate) fn relayout(&mut self) -> bool {
        let widths = self.widget_widths();
        let groups = match self.layout_mode() {
            DynamicIslandLayout::Paged => paged_groups(widths.len()),
            DynamicIslandLayout::Strip => {
                let overhead = island_width_for_content(0.0, true, true) - sanitize_width(0.0);
                let budget = (strip_max_width_dips(self.monitor_width_dips()) - overhead).max(80.0);
                pack_strip_pages(&widths, budget, STRIP_GAP_DIPS)
            }
        };
        let mut changed = false;
        if groups != self.groups {
            let selected = self.current_widget_index();
            self.groups = groups;
            let (page, slot) = selected
                .and_then(|idx| group_position(&self.groups, idx))
                .unwrap_or((
                    self.current_page.min(self.groups.len().saturating_sub(1)),
                    0,
                ));
            self.current_page = page;
            self.focus_slot = slot;
            self.island.page_index = page;
            self.hovered_chip = None;
            self.hovered_widget_sub = None;
            self.slide_anim = None;
            changed = true;
        }
        let width = self.width_for_current_page(&widths);
        if (width - self.width_dips).abs() > 0.5 {
            self.width_dips = width;
            changed = true;
        }
        if changed {
            self.chrome_key.clear();
            self.detail_key.clear();
            if self.slide_anim.is_none() && !self.is_dragging {
                self.slide_offset_px = -(self.current_page as f32) * self.viewport_width_px();
            }
        }
        changed
    }

    pub(crate) fn width_for_current_page(&self, widths: &[f32]) -> f32 {
        let monitor_dips = self.monitor_width_dips();
        let effective_inset = island_geo::EDGE_INSET_DIPS.max(self.origin_dips().0);
        // An island with no assigned widgets stays a compact hint chip.
        if self.page_ids.is_empty() {
            return policy::clamp_window_width(
                220.0,
                monitor_dips,
                180.0,
                MAX_WIDTH_DIPS,
                effective_inset,
            );
        }
        let strip = self.layout_mode() == DynamicIslandLayout::Strip;
        let content = if strip {
            // A stable Strip width: paging never makes the pill jump.
            self.groups
                .iter()
                .map(|g| group_content_width(widths, g, STRIP_GAP_DIPS))
                .fold(0.0_f32, f32::max)
        } else {
            self.groups
                .get(self.current_page)
                .map_or(0.0, |g| group_content_width(widths, g, STRIP_GAP_DIPS))
        };
        let has_paging = self.groups.len() > 1;
        let mut width = island_width_for_content(content, has_paging, true);
        let (min, max) = if self.island.expanded {
            width = width.max(island_geo::EXPANDED_PREFERRED_MIN_DIPS);
            (island_geo::EXPANDED_MIN_WIDTH_DIPS, MAX_WIDTH_DIPS)
        } else if strip {
            (
                MIN_COMPACT_WIDTH_DIPS,
                strip_max_width_dips(monitor_dips).max(MIN_COMPACT_WIDTH_DIPS),
            )
        } else {
            (MIN_COMPACT_WIDTH_DIPS, MAX_WIDTH_DIPS)
        };
        policy::clamp_window_width(width, monitor_dips, min, max, effective_inset)
    }

    pub(crate) fn header_layout(&self) -> IslandHeaderLayout {
        let mut header = island_header_layout_with_controls(
            self.width_dips,
            COMPACT_HEIGHT_DIPS,
            self.groups.len(),
            self.current_page,
            has_expandable_content(self.page_ids.first().map(String::as_str)),
            self.controls_visible(),
        );
        if self.waveform_timer
            && self.waveform_slot_visible()
            && self.current_presentation() == Presentation::Full
        {
            header.content_left = (header.content_left + 24.0).min(header.content_right - 1.0);
        }
        header
    }

    pub(crate) fn viewport_width_dips(&self) -> f32 {
        self.header_layout().content_width()
    }

    pub(crate) fn viewport_width_px(&self) -> f32 {
        self.viewport_width_dips() * self.dpi()
    }

    /// Window size in physical pixels: the capsule plus the Floating shadow margin.
    pub(crate) fn window_size_px(&self) -> (i32, i32) {
        let dpi = self.dpi();
        let (ox, oy) = self.origin_dips();
        let w = ((self.capsule_width() + ox * 2.0) * dpi).ceil().max(1.0) as i32;
        let h = ((self.height_dips() + oy + ox) * dpi).ceil().max(1.0) as i32;
        (w, h)
    }

    pub(crate) fn hide_slide_px(&self) -> f32 {
        let (_, oy) = self.origin_dips();
        (self.height_dips() + oy + 6.0) * self.dpi()
    }

    pub(crate) fn position_window(&mut self) {
        let (win_w, win_h) = self.window_size_px();
        // One source of truth for placement: default top-center, or the saved
        // drag offset clamped inside the (possibly negative-origin) monitor.
        let (x, y) = island_settings_origin(
            &self.monitor,
            win_w,
            win_h,
            &self.settings,
            &self.position_key,
        );
        let bounds = (x, y, win_w, win_h);
        if self.window_bounds != Some(bounds)
            && unsafe {
                SetWindowPos(
                    self.hwnd as HWND,
                    HWND_TOPMOST,
                    x,
                    y,
                    win_w,
                    win_h,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )
            } != 0
        {
            self.window_bounds = Some(bounds);
        }
        self.update_viewport_clip();
        if self.slide_anim.is_none() && !self.is_dragging {
            self.slide_offset_px = -(self.current_page as f32) * self.viewport_width_px();
        }
        self.sync_glass_rect();
        self.apply_hide_offset();
    }

    /// Flat page viewport clip: sliding chips are never diagonally cut by the
    /// capsule's rounded corners. Recomputed whenever control visibility changes
    /// so the clip always matches the layout used by the renderer and hit tester.
    pub(crate) fn update_viewport_clip(&self) {
        let dpi = self.dpi();
        let header = self.header_layout();
        DcompEngine::update_rounded_clip_rect(
            &self.viewport_clip,
            header.content_left * dpi,
            0.0,
            header.content_right * dpi,
            COMPACT_HEIGHT_DIPS * dpi,
            0.0,
            0.0,
        );
    }

    pub(crate) fn sync_glass_rect(&mut self) {
        let dpi = self.dpi();
        let (ox, oy) = self.origin_dips();
        let w_px = (self.capsule_width() * dpi).ceil().max(1.0);
        let h_px = (self.height_dips() * dpi).ceil().max(1.0);
        let radius_px = self.corner_radius_dips() * dpi;
        let offset_y = -(self.hide_progress * self.hide_slide_px()).round();
        if let Some(ref mut glass) = self.spatial_glass {
            glass.sync_rect(
                (ox * dpi).round(),
                (oy * dpi).round(),
                w_px,
                h_px,
                radius_px,
                dpi,
                0.0,
                offset_y,
            );
        }
    }

    pub(crate) fn render_all(&mut self) {
        if !self.is_visible {
            // Hidden islands do zero rendering work; the keys stay stale until shown.
            return;
        }
        let presentation = self.current_presentation();
        self.sync_presentation_nodes(presentation);
        // Hover / expanded / pinned change the content viewport width; keep the
        // clip and page offsets in lockstep with the layout used for drawing.
        self.update_viewport_clip();
        if self.slide_anim.is_none() && !self.is_dragging {
            self.slide_offset_px = -(self.current_page as f32) * self.viewport_width_px();
        }
        self.render_chrome();
        match presentation {
            Presentation::Full => {
                self.render_pages(true);
                self.render_details();
            }
            Presentation::Minimal => {}
            Presentation::Overlay => {
                self.render_overlay();
            }
        }
        self.dcomp.commit_if_dirty();
    }
}

impl DynamicIslandWindow {
    pub(crate) fn render_chrome(&mut self) -> bool {
        let dpi = self.dpi();
        let header = self.header_layout();
        let animating = self.slide_anim.is_some() || self.is_dragging;
        let dividers: Vec<f32> = if animating || self.layout_mode() != DynamicIslandLayout::Strip {
            Vec::new()
        } else {
            let widths = self.widget_widths();
            let rects = self.group_chip_rects(self.current_page, &widths, &header);
            rects
                .windows(2)
                .map(|pair| {
                    let (_, left) = pair[0];
                    let (_, right) = pair[1];
                    (left.2 + right.0) * 0.5
                })
                .collect()
        };
        let fill_rgb = island_fill_rgb(&self.settings, self.is_dark);
        let border_rgb = self
            .settings
            .widget_border_color
            .as_deref()
            .and_then(design::parse_hex_rgb)
            .unwrap_or(if self.is_dark {
                (0xff, 0xff, 0xff)
            } else {
                (0x18, 0x18, 0x1b)
            });
        let border_width = self.settings.widget_border_thickness.clamp(0.0, 8.0) as f32;
        let glass_host_active = self.glass_host_active();
        let presentation = self.current_presentation();
        let controls_visible = self.controls_visible();
        let show_pin = self.pin_visible();
        let waveform_active = self.waveform_timer && self.waveform_slot_visible();
        self.wave_rect = if !waveform_active {
            None
        } else if presentation == Presentation::Minimal {
            let right = self.capsule_width() - (self.corner_radius_dips() * 0.55).clamp(10.0, 16.0);
            let h = self.height_dips();
            Some((right - 22.0, h * 0.24, right, h * 0.76))
        } else {
            let right = header.content_left - 2.0;
            Some((
                right - 22.0,
                COMPACT_HEIGHT_DIPS * 0.28,
                right,
                COMPACT_HEIGHT_DIPS * 0.72,
            ))
        };
        if waveform_active {
            let color = design::active_palette(self.is_dark).widget_accent;
            if self.wave_color != Some(color)
                && let Ok(surface) = self.dcomp.create_rounded_rect_surface(
                    8,
                    16,
                    4.0,
                    (color.0, color.1, color.2, 0.92),
                )
            {
                for node in &self.wave_nodes {
                    if node.try_set_content(Some(&surface)).is_err() {
                        return false;
                    }
                }
                self.wave_color = Some(color);
            }
        }
        self.position_waveform();
        let minimal = presentation == Presentation::Minimal;
        let lyric_pill = if minimal {
            self.minimal_text.as_deref()
        } else {
            None
        };
        let mut key = String::with_capacity(320);
        let _ = write!(
            key,
            "{presentation:?}|{controls_visible}|{show_pin}|{}|{}|{waveform_active}|{lyric_pill:?}|",
            self.pinned, self.privacy_dots,
        );
        let _ = write!(
            key,
            "{:.1}|{:.1}|{dpi}|{}|{:.3}|{:?}|{fill_rgb:?}|{}|{:.1}|{header:?}|{}|{}|{:?}|{:?}|{border_rgb:?}|{border_width:.2}|{glass_host_active}|{dividers:?}",
            self.capsule_width(),
            self.height_dips(),
            self.is_dark,
            self.settings.dynamic_island_opacity,
            self.settings.dynamic_island_background,
            self.top_flush(),
            self.corner_radius_dips(),
            self.current_page,
            self.island.expanded,
            self.hovered_btn,
            self.pressed_btn,
        );
        if key == self.chrome_key {
            return false;
        }
        let render = IslandChromeRender {
            width_dips: self.capsule_width(),
            height_dips: self.height_dips(),
            dpi,
            is_dark: self.is_dark,
            opacity: self.settings.dynamic_island_opacity as f32,
            background: self.settings.dynamic_island_background,
            fill_rgb,
            top_flush: self.top_flush(),
            radius_dips: self.corner_radius_dips(),
            layout: &header,
            current_page: self.current_page,
            expanded: self.island.expanded,
            hovered_btn: self.hovered_btn,
            pressed_btn: self.pressed_btn,
            controls_visible,
            border_rgb,
            border_width_dips: border_width,
            glass_host_active,
            dividers_dips: &dividers,
            show_pin,
            pinned: self.pinned,
            waveform_active,
            minimal,
            lyric_pill,
            bare: presentation == Presentation::Overlay,
        };
        match self.dcomp.create_island_chrome_surface(&render) {
            Ok(surf) => {
                if self.chrome_node.try_set_content(Some(&surf)).is_err() {
                    return false;
                }
                self.chrome_key = key;
                true
            }
            Err(_) => false,
        }
    }

    /// Resting chip rects (island DIPs, no slide offset) of one page.
    pub(crate) fn group_chip_rects(
        &self,
        page: usize,
        widths: &[f32],
        header: &IslandHeaderLayout,
    ) -> Vec<(usize, DipRect)> {
        let Some(group) = self.groups.get(page) else {
            return Vec::new();
        };
        let vp_w = header.content_width();
        let content_w = group_content_width(widths, group, STRIP_GAP_DIPS);
        let mut x = header.content_left + ((vp_w - content_w) * 0.5).max(0.0);
        let top = header.chip_top;
        group
            .iter()
            .map(|idx| {
                let w = widths
                    .get(*idx)
                    .copied()
                    .map_or(96.0, sanitize_width)
                    .min(vp_w);
                let rect = (x, top, x + w, top + header.chip_h);
                x += w + STRIP_GAP_DIPS;
                (*idx, rect)
            })
            .collect()
    }

    /// Positions every page and (re)draws the visible ones. `redraw == false` only
    /// draws pages that were never drawn (adjacent pages entering a slide).
    pub(crate) fn render_pages(&mut self, redraw: bool) -> bool {
        if is_modal_flyout_active() {
            return false;
        }
        let dpi = self.dpi();
        let header = self.header_layout();
        let widths = self.widget_widths();
        let vp_w_px = header.content_width() * dpi;
        let animating = self.slide_anim.is_some() || self.is_dragging;
        let border_rgb = self
            .settings
            .widget_border_color
            .as_deref()
            .and_then(design::parse_hex_rgb);
        let border_width = self.settings.widget_border_thickness.clamp(0.0, 8.0) as f32;
        let mut dirty = false;
        let mut key = String::with_capacity(256);
        for page in 0..self.groups.len() {
            let rects = self.group_chip_rects(page, &widths, &header);
            let near =
                page == self.current_page || (animating && page.abs_diff(self.current_page) <= 1);
            let page_base_px = (page as f32) * vp_w_px;
            for (idx, (l, t, r, b)) in rects {
                if idx >= self.page_nodes.len() {
                    continue;
                }
                let base = (l * dpi + page_base_px, (t * dpi).round());
                self.page_base[idx] = base;
                let pos = ((base.0 + self.slide_offset_px).round(), base.1);
                if !near {
                    if !animating && !self.page_keys[idx].is_empty() {
                        if self.page_nodes[idx].try_set_content(None).is_err() {
                            continue;
                        }
                        self.page_keys[idx].clear();
                        dirty = true;
                    }
                    // Off-screen pages stay parked; they are drawn when they slide in.
                    if self.page_pos[idx] != pos {
                        self.page_nodes[idx].set_transform(1.0, 1.0, pos.0, pos.1);
                        self.page_pos[idx] = pos;
                        dirty = true;
                    }
                    continue;
                }
                if redraw || self.page_keys[idx].is_empty() {
                    let id = &self.page_ids[idx];
                    let spec = self
                        .runtime
                        .get()
                        .chip_spec(id, &self.settings, self.is_dark);
                    let interaction = if self.pressed_chip == Some(idx) {
                        WidgetInteraction::Pressed(self.hovered_widget_sub)
                    } else if self.hovered_chip == Some(idx) {
                        WidgetInteraction::Hovered(self.hovered_widget_sub)
                    } else {
                        WidgetInteraction::Idle
                    };
                    spec.write_cache_key(&mut key);
                    let (w, h) = (r - l, b - t);
                    let _ = write!(key, "|{w:.1}|{h:.1}|{dpi}|{}|{interaction:?}", self.is_dark);
                    if key != self.page_keys[idx]
                        && let Ok(surf) = self.dcomp.create_widget_chip_surface_with_chrome(
                            &spec,
                            w,
                            h,
                            dpi,
                            self.is_dark,
                            interaction,
                            border_rgb,
                            border_width,
                            ChipChrome::Bare,
                        )
                    {
                        if self.page_nodes[idx].try_set_content(Some(&surf)).is_err() {
                            continue;
                        }
                        self.page_keys[idx].clone_from(&key);
                        dirty = true;
                    }
                }
                if self.page_pos[idx] != pos {
                    self.page_nodes[idx].set_transform(1.0, 1.0, pos.0, pos.1);
                    self.page_pos[idx] = pos;
                    dirty = true;
                }
            }
        }
        dirty
    }

    pub(crate) fn update_page_positions_only(&mut self) {
        for (idx, node) in self.page_nodes.iter().enumerate() {
            if self.page_keys[idx].is_empty() {
                continue;
            }
            let (x, y) = self.page_base[idx];
            let pos = ((x + self.slide_offset_px).round(), y);
            if self.page_pos[idx] != pos {
                node.set_transform(1.0, 1.0, pos.0, pos.1);
                self.page_pos[idx] = pos;
            }
        }
        self.dcomp.commit_if_dirty();
    }

    /// Expanded live detail card (rebuilt from `island_detail_spec` on every tick, cached
    /// by its content) or the "no widgets" hint.
    pub(crate) fn render_details(&mut self) -> bool {
        if is_modal_flyout_active() {
            return false;
        }
        let dpi = self.dpi();
        if self.island.expanded
            && let Some(id) = self.current_widget_id().map(str::to_owned)
        {
            let spec = self.runtime.get().island_detail_spec(&id, &self.settings);
            let open_full = spec.has_full_flyout && has_real_widget_flyout(&id);
            let layout = island_detail_layout(
                self.width_dips,
                COMPACT_HEIGHT_DIPS,
                EXPANDED_HEIGHT_DIPS,
                spec.rows.len(),
                spec.actions.len().min(3) + usize::from(open_full),
            );
            let mut key = String::with_capacity(512);
            let _ = write!(
                key,
                "detail|{id}|{spec:?}|{open_full}|{layout:?}|{dpi}|{}|{}|{:?}|{:?}",
                self.is_dark,
                self.glass_host_active(),
                self.hovered_action,
                self.pressed_action,
            );
            let mut dirty = false;
            if key != self.detail_key {
                let mut shown = spec.clone();
                shown.rows.truncate(4);
                shown.actions.truncate(3);
                let label = loc::t("WidgetOpenDetails");
                let render = IslandDetailRender {
                    spec: &shown,
                    layout: &layout,
                    dpi,
                    is_dark: self.is_dark,
                    glass_host_active: self.glass_host_active(),
                    hovered_button: self.hovered_action,
                    pressed_button: self.pressed_action,
                    open_full_label: &label,
                };
                match self.dcomp.create_island_detail_surface(&render) {
                    Ok(surf) => {
                        if self.details_node.try_set_content(Some(&surf)).is_err() {
                            return false;
                        }
                        self.details_node.set_opacity(1.0);
                        self.details_node.set_transform(
                            1.0,
                            1.0,
                            (layout.panel.0 * dpi).round(),
                            (layout.panel.1 * dpi).round(),
                        );
                        self.details_visible = true;
                        self.detail_key = key;
                    }
                    Err(_) => {
                        self.details_node.set_content(None);
                        self.details_node.set_opacity(0.0);
                        self.details_node.hide();
                        self.details_visible = false;
                        self.detail_key.clear();
                    }
                }
                dirty = true;
            }
            self.detail_page_id = Some(id);
            self.detail_spec = Some(spec);
            self.detail_layout = Some(layout);
            return dirty;
        }

        self.detail_page_id = None;
        self.detail_spec = None;
        self.detail_layout = None;
        if self.page_ids.is_empty() {
            let key = format!("empty|{:.1}|{dpi}|{}", self.width_dips, self.is_dark);
            if key == self.detail_key {
                return false;
            }
            let label = loc::t("DynamicIslandEmpty");
            let text_w = (self.width_dips - 28.0).max(80.0);
            let text_h = COMPACT_HEIGHT_DIPS - 10.0;
            if let Ok(text) = self.dcomp.create_widget_text_surface(
                &label,
                None,
                text_w,
                text_h,
                dpi,
                self.is_dark,
            ) {
                if self.details_node.try_set_content(Some(&text)).is_err() {
                    return false;
                }
                self.details_node.set_opacity(1.0);
                self.details_node.set_transform(
                    1.0,
                    1.0,
                    (14.0 * dpi).round(),
                    (5.0 * dpi).round(),
                );
                self.details_visible = true;
                self.detail_key = key;
            } else {
                self.details_node.set_content(None);
                self.details_node.set_opacity(0.0);
                self.details_node.hide();
                self.details_visible = false;
                self.detail_key.clear();
            }
            return true;
        }
        if self.detail_key.as_str() == "hidden" {
            // A morph timer may have re-applied a transform while this node was
            // parked; keep the parked state authoritative.
            self.details_node.set_content(None);
            self.details_node.set_opacity(0.0);
            self.details_node.hide();
            return false;
        }
        self.details_node.set_content(None);
        self.details_node.set_opacity(0.0);
        self.details_node.hide();
        self.details_visible = false;
        "hidden".clone_into(&mut self.detail_key);
        true
    }
}
