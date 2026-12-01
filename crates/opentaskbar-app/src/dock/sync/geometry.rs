// Legacy Win32/DirectComposition/GPUI FFI glue; new unsafe blocks must carry SAFETY comments.
#![allow(clippy::borrow_as_ptr, clippy::undocumented_unsafe_blocks)]
// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_untyped)]
// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(clippy::map_unwrap_or)]
use crate::dock::*;

/// Foreground is live state, not a property of a cached enumeration.
fn refresh_foreground_flags(windows: &mut [RunningWindow], foreground: usize) {
    for window in windows {
        window.is_foreground = foreground != 0 && window.hwnd == foreground;
    }
}

impl DockState {
    fn request_window_snapshot(&mut self) {
        let (tx, rx) = mpsc::channel();
        self.window_snapshot_rx = Some(rx);
        self.window_snapshot_in_flight = true;
        self.window_snapshot_dirty = false;
        tracker::enumerate_windows_async_and_notify(tx, self.hwnd, WM_APP_WINDOW_SNAPSHOT);
    }

    pub(crate) fn size_profile(&self) -> layout::SizeProfile {
        self.effective.size_profile(&self.settings)
    }

    pub(crate) fn request_window_snapshot_for_creation(&mut self) {
        if self.is_suspended() || self.light_strip {
            return;
        }
        if self.drag.is_some() {
            self.window_snapshot_dirty = true;
            return;
        }
        if self.window_snapshot_in_flight {
            // Coalesce creation bursts, but repeat the snapshot if a creation
            // event arrived after enumeration began.
            self.window_snapshot_dirty = true;
        } else {
            self.request_window_snapshot();
            // Shell reports creation before the new HWND is always enumerable.
            // One follow-up after this snapshot closes that race without polling
            // continuously or delaying the first update.
            self.window_snapshot_dirty = true;
        }
    }

    pub(crate) fn sync_slots(&mut self, animate_closes: bool) -> bool {
        if self.drag.is_some() {
            return false;
        }
        let now = Instant::now();
        // The UI thread never runs EnumWindows/OpenProcess. It only drains a
        // worker reply and starts one throttled request when none is in flight.
        if let Some(rx) = &self.window_snapshot_rx {
            match rx.try_recv() {
                Ok(windows) => {
                    self.running_windows = windows;
                    self.last_window_snapshot = Some(now);
                    self.window_snapshot_in_flight = false;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.window_snapshot_in_flight = false;
                    self.window_snapshot_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let mut pruned_closed = false;
        if animate_closes {
            let before = self.running_windows.len();
            self.running_windows
                .retain(|window| tracked_window_is_visible(window.hwnd));
            pruned_closed = self.running_windows.len() != before;
        }
        if !self.window_snapshot_in_flight
            && (self.window_snapshot_dirty
                || pruned_closed
                || layout::window_snapshot_due(self.last_window_snapshot, false, now))
        {
            self.request_window_snapshot();
        }
        if self.light_strip {
            // A shelf strip reserves space and hosts shell buttons only.
            self.running_windows.clear();
        } else if self.is_secondary
            && !self.settings.mirror_main_dock
            && !layout::secondary_apps_all_monitors(&self.settings)
        {
            let monitor_handle = self.monitor.handle;
            self.running_windows
                .retain(|window| win32::is_window_on_monitor(window.hwnd, monitor_handle));
        }
        if self.settings.current_desktop_only {
            self.running_windows
                .retain(|window| tracker::is_on_current_desktop(window.hwnd));
        }
        // A worker snapshot may have been captured before the latest activation.
        // Read the live HWND on every reconciliation, even when reusing the cache.
        // SAFETY: GetForegroundWindow only reads the current foreground HWND.
        let foreground = unsafe { GetForegroundWindow() } as usize;
        refresh_foreground_flags(&mut self.running_windows, foreground);
        let mut next = build_slots_for(
            &self.pins,
            &self.running_windows,
            &self.slots,
            &self.settings,
        );
        // DComp close motion does not use the reference UI's client-area animation APIs, so the
        // OS `SPI_GETCLIENTAREAANIMATION` flag must not veto it (it is frequently
        // off in VMs / battery-saver even when the in-app toggle is on).
        if animate_closes && self.animations_effective() {
            keep_closing_slots(
                &self.slots,
                &mut next,
                Instant::now(),
                tracked_window_is_visible,
            );
        }
        let len_changed = next.len() != self.slots.len();
        // Detect indicator changes independently of structural changes: an earlier
        // changed slot (or a changed length) must not short-circuit the animation wake.
        let indicator_or_state_changed = next.iter().zip(&self.slots).any(|(a, b)| {
            a.is_foreground != b.is_foreground
                || a.windows.is_empty() != b.windows.is_empty()
                || a.attention_active != b.attention_active
        });
        let changed = len_changed
            || indicator_or_state_changed
            || next.iter().zip(self.slots.iter()).any(|(a, b)| {
                a.key != b.key
                    || a.windows.len() != b.windows.len()
                    || a.open_started != b.open_started
                    || a.close_started != b.close_started
                    || a.badge != b.badge
                    || a.icon_source != b.icon_source
                    || a.icon_candidates != b.icon_candidates
                    || a.aumid != b.aumid
                    || a.rep_hwnd != b.rep_hwnd
                    || a.group_index != b.group_index
                    || a.secondary_icon_source != b.secondary_icon_source
            });
        // Purge cached EVENT_SYSTEM_ALERT counts for any slot that became foreground or closed
        // so stale counts cannot reappear on the next alert.
        if let Ok(mut counts) = NOTIFICATION_COUNTS.lock() {
            for slot in &next {
                if slot.is_foreground || slot.windows.is_empty() {
                    let real_exe = slot_real_exe_path(slot, &self.pins, &self.running_windows);
                    counts.retain(|(exe, _)| {
                        !exe.eq_ignore_ascii_case(&slot.launch_path)
                            && real_exe.is_none_or(|re| !exe.eq_ignore_ascii_case(re))
                            && !slot
                                .icon_candidates
                                .iter()
                                .any(|c| c.eq_ignore_ascii_case(exe))
                    });
                }
            }
        }
        // Reset icon retry backoff immediately whenever a slot's identity or candidates improved.
        for slot in &next {
            if let Some(icon_key) = slot_icon_key(slot) {
                let should_clear = self
                    .icon_retries
                    .get(icon_key.as_ref())
                    .is_some_and(|retry| {
                        let expected_sig = match self.icon_surfaces.get(icon_key.as_ref()) {
                            Some(loaded) if loaded.upgrade_prefix_len > 0 => {
                                &slot.icon_candidates
                                    [..loaded.upgrade_prefix_len.min(slot.icon_candidates.len())]
                            }
                            _ => slot.icon_candidates.as_slice(),
                        };
                        retry.signature != expected_sig
                    });
                if should_clear {
                    self.icon_retries.remove(icon_key.as_ref());
                }
            }
        }
        self.slots = next;
        if len_changed {
            self.rebuild_visual_tree();
            self.sync_window_bounds();
        }
        if changed {
            // A window set / foreground change is a genuine shell change: request
            // one overlap rescan (still gated by the 1 s minimum interval).
            self.overlap_dirty = true;
            self.update_hovered_index_from_mouse();
            self.sync_preview_hover();
        }
        if len_changed
            || indicator_or_state_changed
            || self.slots.iter().any(|slot| {
                slot.close_started.is_some()
                    || slot.open_started.is_some()
                    || slot.attention_started.is_some()
            })
        {
            self.ensure_animation();
        }
        if animate_closes && (pruned_closed || len_changed) {
            self.window_close_fast_until = Some(now + WINDOW_CLOSE_FAST_HOLD);
        }
        self.sync_window_close_timer();
        self.request_missing_icons();
        self.prune_icon_surfaces();
        changed
    }

    /// Drops DComp surfaces and retry records for icons that are no longer active.
    /// Without this, the cache grows with every icon source ever seen (each surface is
    /// 64×64 BGRA ≈ 16 KiB of VRAM).
    pub(crate) fn prune_icon_surfaces(&mut self) {
        let slot_icon_keys: Vec<String> = self
            .slots
            .iter()
            .filter_map(|slot| slot_icon_key(slot).map(Cow::into_owned))
            .collect();
        let hover_keys: Vec<String> = slot_icon_keys
            .iter()
            .map(|key| icon_cache::hover_variant_key(key, true))
            .collect();
        let keep: HashSet<&str> = slot_icon_keys
            .iter()
            .map(String::as_str)
            .chain(
                self.slots
                    .iter()
                    .filter_map(|slot| slot.secondary_icon_source.as_deref()),
            )
            .chain(hover_keys.iter().map(String::as_str))
            .chain(
                self.settings
                    .user_pinned_background_apps
                    .iter()
                    .map(String::as_str),
            )
            .chain(self.stack_visuals.iter().map(|sv| sv.path.as_str()))
            .chain(self.in_flight_icons.iter().map(String::as_str))
            .collect();
        self.icon_surfaces
            .retain(|source, _| keep.contains(source.as_str()));
        self.icon_retries
            .retain(|source, _| keep.contains(source.as_str()));
    }

    pub(crate) fn sync_window_bounds(&mut self) {
        // Feed the live resting content width (dynamic widget widths, stacks) into
        // the window sizing so the HWND always holds the whole resting strip.
        // Collapsed chips are counted fully open, so the window holds still
        // while one of them expands.
        let closed_room: f32 = self
            .widget_visuals
            .iter()
            .filter(|wv| wv.compact_dips > 0.0)
            .map(|wv| (self.widget_open_width_for(wv.id) - wv.width_dips).max(0.0))
            .sum();
        let live = self.rest_content_width_at(Instant::now()) + closed_room;
        self.effective.live_rest_content_dips = Some(live);
        self.hover_rest_sm = None;
        let rect = self.window_rect_for_layout();
        if self.last_window_rect != Some(rect) {
            self.last_window_rect = Some(rect);
            win32::reposition_dock_window(self.hwnd, rect.0, rect.1, rect.2, rect.3);
        }
        if layout::split_island_capsule(&self.settings) {
            let max = self.compute_rest_scroll_metrics(Instant::now()).max_scroll;
            if self.split_capsule_scroll_limit != Some(max) {
                let target = layout::split_capsule_scroll_target(
                    self.split_capsule_scroll_limit,
                    max,
                    self.scroll_target,
                );
                self.split_capsule_scroll_limit = Some(max);
                self.scroll_offset = target;
                self.scroll_target = target;
            }
        } else {
            self.split_capsule_scroll_limit = None;
        }
        self.refresh_shell_button_anchors();
    }

    pub(crate) fn window_rect_for_layout(&self) -> (i32, i32, i32, i32) {
        let (x, y, w, h) = compute_window_rect_with(
            &self.settings,
            self.slots.len(),
            self.monitor.clone(),
            &self.effective,
        );
        (x, y, w, h)
    }

    pub(crate) fn window_dips_for_layout(&self) -> (f32, f32) {
        let mon_w = self.mon_w_dips();
        let (w, h) = compute_window_dips_with_animations(
            &self.settings,
            &self.icon_animations,
            self.slots.len(),
            mon_w,
            &self.effective,
        );
        if layout::themed_full_width_active(&self.settings) {
            (mon_w, h)
        } else {
            (w, h)
        }
    }

    pub(crate) fn mon_w_dips(&self) -> f32 {
        self.monitor.width() as f32 / self.dpi
    }

    pub(crate) fn island_separation(&self, apps_w: f32) -> Option<(f32, f32)> {
        let trailing_start = layout::start_strip_group(&self.settings)
            != layout::StartStripGroup::Head
            && is_shell_button_visible(&self.settings, ShellButton::Start);
        layout::island_separation(
            &self.settings,
            apps_w > 0.0 || shell_lead_width(&self.settings) > 0.0,
            !self.widget_visuals.is_empty()
                || self.live_trail_section_width() > 0.0
                || trailing_start,
        )
    }

    pub(crate) fn widget_start_x(&self, sm: &ScrollMetrics, apps_w: f32) -> f32 {
        layout::widget_strip_start(
            sm.apps_start_x + apps_w,
            apps_w > 0.0,
            self.island_separation(apps_w),
        )
    }

    pub(crate) fn shell_island_spans(
        &self,
        sm: &ScrollMetrics,
        pill_left: f32,
        pill_w: f32,
        apps_w: f32,
    ) -> ((f32, f32), Option<(f32, f32)>) {
        layout::split_island_spans(
            (pill_left, pill_left + pill_w),
            (
                sm.shell_start_x,
                sm.apps_start_x + apps_w,
                sm.right_anchor_x,
            ),
            self.island_separation(apps_w),
        )
    }

    pub(crate) fn live_widgets_strip_width(&self, has_apps: bool) -> f32 {
        if self.widget_visuals.is_empty() {
            return 0.0;
        }
        let gap_before = if has_apps && self.island_separation(1.0).is_none() {
            8.0
        } else {
            0.0
        };
        let gap = widget_gap(&self.settings);
        let cards_w: f32 = self
            .widget_visuals
            .iter()
            .map(|wv| wv.width_dips + gap)
            .sum();
        gap_before + cards_w
    }

    pub(crate) fn live_trail_section_width(&self) -> f32 {
        let base_w = base_trail_width_for(&self.settings);
        if base_w > 0.0 {
            let pins = if self.settings.show_tray_button {
                self.tray_pin_visuals.len()
            } else {
                0
            };
            let pins_w = pins as f32 * tray_pin_cell(self.size_profile().cell);
            base_w + pins_w
        } else {
            0.0
        }
    }

    fn live_widgets_section_width(&self, apps_w: f32) -> f32 {
        let group = layout::start_strip_group(&self.settings);
        let start_w = if is_shell_button_visible(&self.settings, ShellButton::Start) {
            self.size_profile().cell + widget_gap(&self.settings)
        } else {
            0.0
        };
        let reserve = layout::split_island_clearance(self.island_separation(apps_w)).unwrap_or(0.0);
        reserve
            + self.live_widgets_strip_width(apps_w > 0.0)
            + self.live_trail_section_width()
            + match group {
                layout::StartStripGroup::Head => 0.0,
                layout::StartStripGroup::AfterApps | layout::StartStripGroup::InWidgets => start_w,
            }
    }

    pub(crate) fn live_pill_geometry(&self) -> (f32, f32, f32, f32) {
        self.live_pill_geometry_at(Instant::now())
    }

    pub(crate) fn live_pill_geometry_at(&self, now: Instant) -> (f32, f32, f32, f32) {
        self.pill_geometry_impl(now, false)
    }

    /// Pill geometry with every slot at rest (scale 1, no fixed-point shift).
    pub(crate) fn rest_pill_geometry_at(&self, now: Instant) -> (f32, f32, f32, f32) {
        self.pill_geometry_impl(now, true)
    }

    /// Resting content strip width including both viewport insets. This is the
    /// exact width the pill needs so `compute_scroll_metrics` reports no
    /// overflow at rest (P0-4: the old pill was 2 DIP short of its viewport).
    pub(crate) fn rest_content_width_at(&self, now: Instant) -> f32 {
        self.pill_width_for_app_strip(self.app_strip_width_at(now, true))
    }

    fn pill_width_for_app_strip(&self, apps_w: f32) -> f32 {
        pill_width_for_content(layout::content_strip_width_with_edge_pad(
            shell_lead_width(&self.settings),
            apps_w,
            self.live_widgets_section_width(apps_w),
            0.0,
            layout::content_edge_pad(&self.settings),
        ))
    }

    pub(crate) fn pill_geometry_impl(&self, now: Instant, resting: bool) -> (f32, f32, f32, f32) {
        let mon_w = self.mon_w_dips();
        let (win_w, win_h) = self.window_dips_for_layout();
        let max_w = if layout::themed_full_width_active(&self.settings) {
            mon_w
        } else {
            (mon_w - 16.0).max(200.0)
        };
        let pill_w = if layout::themed_full_width_active(&self.settings) {
            mon_w
        } else if let Some(fixed_w) = self.effective.width_dips {
            fixed_w.min(win_w).min(max_w)
        } else {
            // Match `scroll_metrics_for_pill_at` exactly through `content_strip_width`
            // (+ both viewport insets) so a dock that fits on the monitor never
            // triggers false scroll overflow chevrons.
            let icons_w = if resting {
                self.app_strip_width_at(now, true)
            } else {
                self.app_strip_width_at(now, false)
            };
            let live_content = self.pill_width_for_app_strip(icons_w);
            let floor_w = scroll_min_pill_width(&self.settings).min(live_content);
            let target = self
                .settings
                .dock_custom_width_dips
                .map_or(live_content, |custom| custom.max(floor_w));
            target.min(win_w).min(max_w)
        };
        let pill_h = self
            .effective
            .height_dips
            .unwrap_or_else(|| pill_height_dips(&self.settings));
        let mut pill_left = (win_w - pill_w) * 0.5;
        if !resting
            && !layout::themed_full_width_active(&self.settings)
            && self.fisheye_shift != 0.0
        {
            // macOS fixed-point anchoring: the whole strip moves so the point under
            // the cursor stays put, while the pill stays inside the window.
            pill_left = (pill_left + self.fisheye_shift).clamp(0.0, (win_w - pill_w).max(0.0));
        }
        let pill_top = win_h - self.effective.bottom_inset_dips() - pill_h;
        (pill_left, pill_top, pill_w, pill_h)
    }

    pub(crate) fn live_apps_width_dips(&self) -> f32 {
        self.live_apps_width_dips_at(Instant::now())
    }

    pub(crate) fn live_apps_width_dips_at(&self, now: Instant) -> f32 {
        if self.slots.is_empty() {
            return 0.0;
        }
        let widths = self.slot_widths(now);
        self.apps_width_from(&widths, now)
    }

    /// Strip width for per-slot widths, honouring closing slots' layout fraction.
    pub(crate) fn apps_width_from(&self, widths: &[f32], now: Instant) -> f32 {
        let gap = slot_gap(&self.settings);
        let mut w = 0.0;
        let mut largest_fraction = 0.0_f32;
        for (slot, width) in self.slots.iter().zip(widths) {
            let fraction = slot.layout_fraction(now);
            w += (width + gap) * fraction;
            largest_fraction = largest_fraction.max(fraction);
        }
        (w - gap * largest_fraction).max(0.0)
    }

    /// Un-magnified strip width (every slot at `base`). Never depends on the
    /// expansion budget, so the budget can be derived from it without recursion.
    pub(crate) fn rest_apps_width_at(&self, now: Instant) -> f32 {
        if self.slots.is_empty() {
            return 0.0;
        }
        let base = self.size_profile().cell;
        let gap = slot_gap(&self.settings);
        let mut width = 0.0;
        let mut largest_fraction = 0.0_f32;
        for slot in &self.slots {
            let fraction = slot.layout_fraction(now);
            width += (base + gap) * fraction;
            largest_fraction = largest_fraction.max(fraction);
        }
        (width - gap * largest_fraction).max(0.0)
    }

    pub(crate) fn app_strip_width_at(&self, now: Instant, resting: bool) -> f32 {
        let folders = self.stack_visuals.len();
        if folders == 0 {
            return if resting {
                self.rest_apps_width_at(now)
            } else {
                self.live_apps_width_dips_at(now)
            };
        }
        let gap = widget_gap(&self.settings);
        if resting {
            let apps = self.rest_apps_width_at(now);
            let stack_width = self.size_profile().cell;
            let stacks_w = stack_width * folders as f32 + gap * folders.saturating_sub(1) as f32;
            return if apps == 0.0 {
                stacks_w
            } else {
                apps + gap + stacks_w
            };
        }
        let (slot_widths, stack_widths) = self.slot_and_stack_widths(now);
        let apps = self.apps_width_from(&slot_widths, now);
        let stacks_w = stack_widths.iter().sum::<f32>() + gap * folders.saturating_sub(1) as f32;
        if apps == 0.0 {
            stacks_w
        } else {
            apps + gap + stacks_w
        }
    }

    /// Horizontal growth available to a hover arch (P0-1/P0-2).
    ///
    /// Fixed-width docks magnify in place (`0`). Expanding docks may grow up to
    /// the largest pill the window/monitor can hold, measured against the
    /// *resting* content, so a hover never overflows into scrolling and never
    /// clips the trailing Tray / Recycle Bin.
    pub(crate) fn fisheye_growth_available(&self, now: Instant) -> f32 {
        let fisheye = fisheye_enabled(&self.settings);
        let expands = magnification_expands_dock(&self.settings);
        if !fisheye || !expands || (self.slots.is_empty() && self.stack_visuals.is_empty()) {
            return 0.0;
        }
        let mon_w = self.mon_w_dips();
        let (win_w, _) = self.window_dips_for_layout();
        let max_w = (mon_w - 16.0).max(200.0);
        let rest_content = self.rest_content_width_at(now);
        let content_driven = !layout::themed_full_width_active(&self.settings)
            && self.effective.width_dips.is_none()
            && self.settings.dock_custom_width_dips.is_none();
        let max_extent = if content_driven {
            // The window keeps 12 DIP on each side for the pill's soft shadow.
            (win_w - 24.0).max(rest_content).min(max_w).min(win_w)
        } else {
            // A fixed pill never grows: only its internal slack can absorb the arch.
            self.rest_pill_geometry_at(now).2
        };
        layout::fisheye_growth_budget(expands, fisheye, max_extent, rest_content)
    }

    /// The hover session's expansion budget, computed once per frame.
    pub(crate) fn fisheye_budget_at(&self, now: Instant) -> layout::ExpansionBudget {
        let profile = self.size_profile();
        let cell = profile.cell + slot_gap(&self.settings);
        capture_expansion_budget(
            cell,
            profile.icon,
            profile_max_scale_with_animations(&self.settings, &self.icon_animations),
            self.fisheye_growth_available(now),
            0.0,
            0.0,
            self.session_max_scale,
        )
    }

    /// `DockFisheyeLayout.ComputeSlotExtras`: each slot (and folder stack) grows by
    /// at most 95% of its growth delta and the whole arch is clamped to the free budget.
    /// A fixed-width dock has a zero budget, so its slots never widen (P0-2).
    pub(crate) fn slot_and_stack_widths(&self, now: Instant) -> (Vec<f32>, Vec<f32>) {
        let base = self.size_profile().cell;
        let slot_count = self.slots.len();
        let stack_count = self.stack_visuals.len();
        let available = self.fisheye_growth_available(now);
        if available <= 0.0 {
            return (vec![base; slot_count], vec![base; stack_count]);
        }
        let total = slot_count + stack_count;
        let mut scales = Vec::with_capacity(total);
        scales.extend(self.slots.iter().map(|slot| slot.scale));
        scales.extend(self.stack_visuals.iter().map(|sv| sv.scale));
        let extras = layout::compute_uniform_slot_extras(&scales, base, available);
        let mut slot_widths = Vec::with_capacity(slot_count);
        let mut stack_widths = Vec::with_capacity(stack_count);
        for (index, extra) in extras.into_iter().enumerate() {
            if index < slot_count {
                slot_widths.push(base + extra);
            } else {
                stack_widths.push(base + extra);
            }
        }
        (slot_widths, stack_widths)
    }

    pub(crate) fn slot_widths(&self, now: Instant) -> Vec<f32> {
        let base = self.size_profile().cell;
        let scales: Vec<f32> = self.slots.iter().map(|slot| slot.scale).collect();
        layout::compute_uniform_slot_extras(&scales, base, self.fisheye_growth_available(now))
            .into_iter()
            .map(|extra| base + extra)
            .collect()
    }

    pub(crate) fn stack_widths(&self, now: Instant) -> Vec<f32> {
        let base = self.size_profile().cell;
        let scales: Vec<f32> = self.stack_visuals.iter().map(|stack| stack.scale).collect();
        layout::compute_uniform_slot_extras(&scales, base, self.fisheye_growth_available(now))
            .into_iter()
            .map(|extra| base + extra)
            .collect()
    }

    pub(crate) fn stack_lift(&self, scale: f32) -> f32 {
        let max_scale = profile_max_scale_with_animations(&self.settings, &self.icon_animations)
            .min(self.session_max_scale);
        self.icon_lift(scale, max_scale)
    }

    /// `ComputeSafeLift` unchoked by `pill_top` headroom when `!magnification_expands_dock`.
    /// Deliberately excludes transient bounce/press/attention offsets so hit-testing stays rock-solid.
    pub(crate) fn slot_lift(&self, slot: &DockSlot) -> f32 {
        let max_scale = profile_max_scale_with_animations(&self.settings, &self.icon_animations)
            .min(self.session_max_scale);
        self.icon_lift(slot.scale, max_scale)
    }

    /// How far an icon magnified to `scale` rises above the baseline.
    pub(crate) fn icon_lift(&self, scale: f32, max_scale: f32) -> f32 {
        let profile = self.size_profile();
        let (_, pill_top, _, pill_h) = self.live_pill_geometry();
        let (icon_top, _, _) = app_icon_vertical_metrics(pill_top, pill_h, profile.icon);
        let headroom = if magnification_expands_dock(&self.settings) {
            (pill_h - profile.icon - 4.0).max(0.0)
        } else {
            (icon_top - 4.0).max(0.0)
        };
        let max_lift = self.icon_animations.magnify_lift as f32 * layout::small_dock_factor(pill_h);
        layout::compute_safe_lift_with(max_lift, scale, max_scale, profile.icon, headroom)
    }

    /// Same as `live_scroll_metrics`, but reuses pill geometry the caller has already computed.
    pub(crate) fn scroll_metrics_for_pill(&self, pill_left: f32, pill_w: f32) -> ScrollMetrics {
        self.scroll_metrics_for_pill_at(pill_left, pill_w, Instant::now())
    }

    pub(crate) fn scroll_metrics_for_pill_at(
        &self,
        pill_left: f32,
        pill_w: f32,
        now: Instant,
    ) -> ScrollMetrics {
        self.scroll_metrics_impl(pill_left, pill_w, now, false)
    }

    pub(crate) fn scroll_metrics_impl(
        &self,
        pill_left: f32,
        pill_w: f32,
        now: Instant,
        resting: bool,
    ) -> ScrollMetrics {
        // Flush with the outer rounded edges of the dock pill (matching `MainWindow.xaml`).
        let apps_w = self.app_strip_width_at(now, resting);
        compute_scroll_metrics_with_edge_pad(
            pill_viewport(pill_left, pill_w),
            apps_w,
            self.live_widgets_section_width(apps_w),
            shell_lead_width(&self.settings),
            self.scroll_offset,
            self.settings.content_alignment,
            layout::content_edge_pad(&self.settings),
        )
    }

    pub(crate) fn live_scroll_metrics(&self) -> ScrollMetrics {
        let (pill_left, _, pill_w, _) = self.live_pill_geometry();
        self.scroll_metrics_for_pill(pill_left, pill_w)
    }

    /// Unmagnified layout (P0-3/P1-5): fisheye targets, hover index, keyboard
    /// focus and Start/preview anchors all read slot centers from here. The
    /// value frozen at the start of a hover session is reused while it still
    /// matches the current scroll offset, so rest centers cannot drift mid-hover.
    pub(crate) fn rest_scroll_metrics(&self) -> ScrollMetrics {
        if let Some(sm) = self.hover_rest_sm
            && (sm.offset - self.scroll_offset.clamp(0.0, sm.max_scroll)).abs() < 0.01
        {
            return sm;
        }
        self.compute_rest_scroll_metrics(Instant::now())
    }

    pub(crate) fn compute_rest_scroll_metrics(&self, now: Instant) -> ScrollMetrics {
        let (pill_left, _, pill_w, _) = self.rest_pill_geometry_at(now);
        self.scroll_metrics_impl(pill_left, pill_w, now, true)
    }

    /// Freezes the resting layout for the hover session that is starting.
    pub(crate) fn begin_hover_session(&mut self) {
        if self.hover_rest_sm.is_none() {
            self.hover_rest_sm = Some(self.compute_rest_scroll_metrics(Instant::now()));
        }
    }

    /// Slot centers in one O(N) pass. `resting` matches `resting_slot_center_x` (unscaled
    /// geometry used for hit-testing and fisheye targets); otherwise matches `live_slot_center_x`
    /// (current animated scales). Callers that iterate all slots must use this instead of calling
    /// the per-index helpers, which would rebuild scroll metrics and re-walk prefixes O(N²) times.
    pub(crate) fn slot_centers(&self, sm: &ScrollMetrics, resting: bool) -> Vec<f32> {
        let base = self.size_profile().cell;
        let gap = slot_gap(&self.settings);
        let now = Instant::now();
        let widths = if resting {
            Vec::new()
        } else {
            self.slot_widths(now)
        };
        let mut cursor = sm.apps_start_x;
        let mut centers = Vec::with_capacity(self.slots.len());
        for (idx, slot) in self.slots.iter().enumerate() {
            let w = if resting { base } else { widths[idx] };
            centers.push(cursor + w * 0.5);
            cursor += (w + gap) * slot.layout_fraction(now);
        }
        centers
    }

    /// Returns `Some(false)` for left `<` scroll button, `Some(true)` for right `>` scroll button.
    pub(crate) fn hit_scroll_button(&self, mx: f32, my: f32) -> Option<bool> {
        let (pill_left, pill_top, pill_w, pill_h) = self.live_pill_geometry();
        if my < pill_top || my > pill_top + pill_h {
            return None;
        }
        let sm = self.scroll_metrics_for_pill(pill_left, pill_w);
        if sm.can_scroll_left && mx >= sm.vp_left && mx <= sm.vp_left + SCROLL_EDGE_W_DIPS {
            return Some(false);
        }
        if sm.can_scroll_right && mx >= sm.vp_right - SCROLL_EDGE_W_DIPS && mx <= sm.vp_right {
            return Some(true);
        }
        None
    }

    pub(crate) fn scroll_by_step(&mut self, forward: bool) {
        let sm = self.live_scroll_metrics();
        if sm.max_scroll <= 0.5 {
            return;
        }
        let step = wheel_scroll_step(self.size_profile().cell, slot_gap(&self.settings));
        let base = if (self.scroll_offset - self.scroll_target).abs() > 1.0 {
            self.scroll_target
        } else {
            self.scroll_offset
        };
        let next = if forward { base + step } else { base - step };
        self.scroll_target = next.clamp(0.0, sm.max_scroll);
        self.ensure_animation();
    }

    pub(crate) fn hit_resize_edge(&self, mx: f32, my: f32) -> Option<ResizeEdge> {
        if layout::themed_full_width_active(&self.settings) {
            return None;
        }
        let (pill_left, pill_top, pill_w, pill_h) = self.live_pill_geometry();
        if layout::is_vertical(effective_edge(&self.settings)) {
            if mx < pill_left || mx > pill_left + pill_w {
                return None;
            }
            if my >= pill_top - 2.0 && my <= pill_top + RESIZE_EDGE_DIPS {
                return Some(ResizeEdge::Top);
            }
            if my >= pill_top + pill_h - RESIZE_EDGE_DIPS && my <= pill_top + pill_h + 2.0 {
                return Some(ResizeEdge::Bottom);
            }
            return None;
        }
        if my < pill_top || my > pill_top + pill_h {
            return None;
        }
        if mx >= pill_left - 2.0 && mx <= pill_left + RESIZE_EDGE_DIPS {
            return Some(ResizeEdge::Left);
        }
        if mx >= pill_left + pill_w - RESIZE_EDGE_DIPS && mx <= pill_left + pill_w + 2.0 {
            return Some(ResizeEdge::Right);
        }
        None
    }

    pub(crate) fn live_slot_center_x(&self, idx: usize) -> f32 {
        let gap = slot_gap(&self.settings);
        let sm = self.live_scroll_metrics();
        let now = Instant::now();
        let widths = self.slot_widths(now);
        let mut cursor = sm.apps_start_x;
        for (i, &width) in widths.iter().enumerate().take(idx.min(self.slots.len())) {
            let slot = &self.slots[i];
            cursor += (width + gap) * slot.layout_fraction(now);
        }
        let w = widths.get(idx).copied().unwrap_or(self.size_profile().cell);
        cursor + w * 0.5
    }

    /// Draw, hit-test and the Start anchor all resolve the same center. `End`
    /// places Start immediately before the trailing tray/bin group; `InWidgets`
    /// inserts it at `StartWidgetIndex` inside the widget strip.
    pub(crate) fn shell_center_x_in(&self, kind: ShellButton, sm: &ScrollMetrics) -> f32 {
        self.shell_center_x_with(kind, sm, self.app_strip_width_at(Instant::now(), false))
    }

    /// Same as `shell_center_x_in` for an explicit apps width (resting layouts
    /// pass the unmagnified width so `InWidgets` Start matches its rest slot).
    pub(crate) fn shell_center_x_with(
        &self,
        kind: ShellButton,
        sm: &ScrollMetrics,
        apps_w: f32,
    ) -> f32 {
        let base = self.size_profile().cell;
        if !is_shell_button_visible(&self.settings, kind) {
            return sm.shell_start_x + base * 0.5;
        }
        let group = layout::start_strip_group(&self.settings);
        if kind == ShellButton::Start && group != layout::StartStripGroup::Head {
            match group {
                layout::StartStripGroup::AfterApps => {
                    sm.right_anchor_x - self.live_trail_section_width() - base * 0.5 - 2.0
                }
                layout::StartStripGroup::InWidgets => {
                    let mut wx = self.widget_start_x(sm, apps_w);
                    let index = layout::resolved_start_widget_index(
                        &self.settings,
                        self.widget_visuals.len(),
                    );
                    for wv in self.widget_visuals.iter().take(index) {
                        wx += wv.width_dips + widget_gap(&self.settings);
                    }
                    wx + base * 0.5
                }
                layout::StartStripGroup::Head => sm.shell_start_x + base * 0.5,
            }
        } else {
            let slot = ShellButton::ALL
                .iter()
                .take_while(|&&k| k != kind)
                .filter(|&&k| is_lead_shell_button(&self.settings, k))
                .count();
            sm.shell_start_x + (slot as f32) * (base + shell_gap(&self.settings)) + base * 0.5
        }
    }

    pub(crate) fn live_shell_center_x(&self, kind: ShellButton) -> f32 {
        let sm = self.live_scroll_metrics();
        self.shell_center_x_in(kind, &sm)
    }

    pub(crate) fn widget_rects_in<I>(
        &self,
        sm: &ScrollMetrics,
        (apps_w, pill_top, pill_h): (f32, f32, f32),
        widths: I,
    ) -> impl Iterator<Item = DipRect> + use<I>
    where
        I: Iterator<Item = f32>,
    {
        let gap = widget_gap(&self.settings);
        let start_in_widgets = layout::start_strip_group(&self.settings)
            == layout::StartStripGroup::InWidgets
            && is_shell_button_visible(&self.settings, ShellButton::Start);
        let inserted_start = start_in_widgets.then(|| {
            (
                layout::resolved_start_widget_index(&self.settings, self.widget_visuals.len()),
                self.size_profile().cell + gap,
            )
        });
        layout::widget_chip_rects(
            (self.widget_start_x(sm, apps_w), pill_top, pill_h),
            self.size_profile().cell,
            gap,
            inserted_start,
            self.dpi,
            widths,
        )
    }

    pub(crate) fn right_widget_rects_dips(
        &self,
    ) -> (
        Option<DipRect>,
        Option<DipRect>,
        Vec<(&'static str, DipRect)>,
    ) {
        let now = Instant::now();
        let (pill_left, pill_top, pill_w, pill_h) = self.live_pill_geometry_at(now);
        let sm = self.scroll_metrics_for_pill_at(pill_left, pill_w, now);
        let inset = layout::cell_inset_dips(pill_h);
        // Widgets live in the same main strip right after the apps (matching `RebuildDockOrder`),
        // while Background Apps (`tray`) and Recycle Bin (`bin`) stay pinned to the trailing edge.
        let apps_w = self.app_strip_width_at(now, false);
        let widgets = self.widget_visuals.iter();
        let widget_rects = widgets
            .clone()
            .map(|wv| wv.id)
            .zip(self.widget_rects_in(
                &sm,
                (apps_w, pill_top, pill_h),
                widgets.map(|wv| wv.width_dips),
            ))
            .collect();
        let gap = widget_gap(&self.settings);
        let mut right_cursor = sm.right_anchor_x;
        let bin = if self.settings.show_recycle_bin {
            let bw = self.size_profile().cell;
            let l = right_cursor - bw;
            let r = right_cursor;
            right_cursor -= bw + gap;
            Some((l, pill_top + inset, r, pill_top + pill_h - inset))
        } else {
            None
        };
        let tray = if self.settings.show_tray_button {
            let tw = self.size_profile().cell;
            let l = right_cursor - tw;
            let r = right_cursor;
            Some((l, pill_top + inset, r, pill_top + pill_h - inset))
        } else {
            None
        };
        (tray, bin, widget_rects)
    }

    /// Folder-stack cells, left to right in `stack_visuals` order (`0..len`).
    /// Trailing layout: `| [Folder...] [PinnedTray...] [Tray] [Bin]`.
    pub(crate) fn stack_rects_dips(&self) -> Vec<DipRect> {
        let count = self.stack_visuals.len();
        if count == 0 {
            return Vec::new();
        }
        let (_, pill_top, _, pill_h) = self.live_pill_geometry();
        let sm = self.live_scroll_metrics();
        self.stack_rects_in(&sm, pill_top, pill_h)
    }

    pub(crate) fn stack_rects_in(
        &self,
        sm: &ScrollMetrics,
        pill_top: f32,
        pill_h: f32,
    ) -> Vec<DipRect> {
        let count = self.stack_visuals.len();
        if count == 0 {
            return Vec::new();
        }
        let now = Instant::now();
        let (slot_widths, widths) = self.slot_and_stack_widths(now);
        let gap = widget_gap(&self.settings);
        let apps_width = self.apps_width_from(&slot_widths, now);
        let mut left_cursor = sm.apps_start_x + apps_width;
        if !self.slots.is_empty() {
            left_cursor += gap;
        }
        let inset = layout::cell_inset_dips(pill_h);
        let mut rects = Vec::with_capacity(count);
        for w in widths.into_iter().take(count) {
            rects.push((
                left_cursor,
                pill_top + inset,
                left_cursor + w,
                pill_top + pill_h - inset,
            ));
            left_cursor += w + gap;
        }
        rects
    }

    /// Resting (unmagnified) folder-stack horizontal centers for stable fisheye targets.
    pub(crate) fn rest_stack_centers(&self, rest_sm: &ScrollMetrics, now: Instant) -> Vec<f32> {
        let count = self.stack_visuals.len();
        if count == 0 {
            return Vec::new();
        }
        let base = self.size_profile().cell;
        let gap = widget_gap(&self.settings);
        let mut left_cursor = rest_sm.apps_start_x + self.rest_apps_width_at(now);
        if !self.slots.is_empty() {
            left_cursor += gap;
        }
        let mut centers = Vec::with_capacity(count);
        for _ in 0..count {
            centers.push(left_cursor + base * 0.5);
            left_cursor += base + gap;
        }
        centers
    }

    /// Resting (unmagnified) folder-stack horizontal `(left, width)` spans for stable drag reorder.
    pub(crate) fn rest_stack_spans_dips(&self) -> Vec<(f32, f32)> {
        let rest_sm = self.rest_scroll_metrics();
        let base = self.size_profile().cell.max(1.0);
        self.rest_stack_centers(&rest_sm, Instant::now())
            .into_iter()
            .map(|center| (center - base * 0.5, base))
            .collect()
    }

    pub(crate) fn hit_stack(&self, mx: f32, my: f32) -> Option<usize> {
        if self.stack_visuals.is_empty() {
            return None;
        }
        let (pill_left, pill_top, pill_w, pill_h) = self.live_pill_geometry();
        let sm = self.scroll_metrics_for_pill(pill_left, pill_w);
        if mx < sm.vp_left || mx > sm.vp_right {
            return None;
        }
        let in_pill_y = my >= pill_top && my <= pill_top + pill_h;
        let in_fitts_y =
            !layout::is_vertical(effective_edge(&self.settings)) && my > pill_top + pill_h;
        let icon_size = self.size_profile().icon;
        let (_, icon_base_bottom, _) = app_icon_vertical_metrics(pill_top, pill_h, icon_size);
        let artwork_size = if self.icon_bubble.is_some() {
            icon_container_size_dips(&self.settings)
        } else {
            icon_size
        };
        let rects = self.stack_rects_in(&sm, pill_top, pill_h);
        for (idx, &(l, _, r, _)) in rects.iter().enumerate() {
            if mx < l || mx > r {
                continue;
            }
            if in_pill_y || in_fitts_y {
                return Some(idx);
            }
            if let Some(sv) = self.stack_visuals.get(idx) {
                let scale = sv.scale.max(1.0);
                let dim = artwork_size * scale;
                let top = icon_base_bottom - (icon_size * scale + dim) * 0.5;
                if my >= top && my <= icon_base_bottom {
                    return Some(idx);
                }
            }
        }
        None
    }

    /// DIP rect of a shell button, resolved from the *resting* layout so the
    /// Start/Search anchors (and their flyouts) never follow a magnified,
    /// shifted strip (P1-7). `None` means the button is hidden.
    pub(crate) fn shell_button_anchor_dips(&self, kind: ShellButton) -> Option<DipRect> {
        if !is_shell_button_visible(&self.settings, kind) {
            return None;
        }
        let base = self.size_profile().cell;
        let now = Instant::now();
        let (pill_left, pill_top, pill_w, pill_h) = self.rest_pill_geometry_at(now);
        let rest_sm = self.rest_scroll_metrics();
        let center_x = self
            .shell_center_x_with(kind, &rest_sm, self.app_strip_width_at(now, true))
            .clamp(
                pill_left + 1.0,
                (pill_left + pill_w - 1.0).max(pill_left + 1.0),
            );
        Some(centered_shell_rect(
            center_x,
            base,
            pill_top + 4.0,
            pill_top + pill_h - 4.0,
        ))
    }

    /// DIP rect of the shell button under the *live* (possibly magnified)
    /// layout. Unlike `shell_button_anchor_dips` this follows the same geometry
    /// that hit-testing uses at press time, so a flyout lands on the cell the
    /// user actually clicked. The press scale shrinks the cell symmetrically
    /// around its center; we fold it in so the anchor matches the pressed cell.
    pub(crate) fn live_shell_button_anchor_dips(&self, kind: ShellButton) -> Option<DipRect> {
        if !is_shell_button_visible(&self.settings, kind) {
            return None;
        }
        let base = self.size_profile().cell;
        let now = Instant::now();
        let (pill_left, pill_top, pill_w, pill_h) = self.live_pill_geometry_at(now);
        let sm = self.live_scroll_metrics();
        let center_x = self
            .shell_center_x_with(kind, &sm, self.app_strip_width_at(now, false))
            .clamp(
                pill_left + 1.0,
                (pill_left + pill_w - 1.0).max(pill_left + 1.0),
            );
        let pressed = self.pressed_shell == Some(kind);
        let scale = if pressed {
            self.shell_press_scales[kind.index()]
        } else {
            1.0
        };
        let half = base * 0.5 * scale;
        Some((
            center_x - half,
            pill_top + 4.0,
            center_x + half,
            pill_top + pill_h - 4.0,
        ))
    }

    /// Physical screen rect of the shell button under the live layout, for the
    /// dock that owns this state. Used to capture the clicked button at press
    /// time (P-start-anchor) so `on_opened` never falls back to the resting
    /// whole-window rect.
    pub(crate) fn live_shell_button_screen_anchor(
        &self,
        kind: ShellButton,
    ) -> (i32, i32, i32, i32) {
        let mut win_rc: RECT = unsafe { std::mem::zeroed() };
        unsafe {
            GetWindowRect(self.hwnd as HWND, &mut win_rc);
        }
        let window = (win_rc.left, win_rc.top, win_rc.right, win_rc.bottom);
        self.live_shell_button_anchor_dips(kind)
            .map(|button| anchor_from_window_rect(window, button, self.dpi))
            .unwrap_or((0, 0, 0, 0))
    }

    /// Publishes the screen rects of the dock's Start, Search and tray/notification
    /// buttons. Start feeds the `on_opened` hook; Search and Control Center are
    /// resolved from the same registry when their flyouts open. All three use the
    /// live shell-button layout, so a flyout lands above the button that was clicked.
    pub(crate) fn refresh_shell_button_anchors(&self) {
        let mut win_rc: RECT = unsafe { std::mem::zeroed() };
        unsafe {
            GetWindowRect(self.hwnd as HWND, &mut win_rc);
        }
        let window = (win_rc.left, win_rc.top, win_rc.right, win_rc.bottom);

        for (shell, kind) in [
            (ShellButton::Start, FlyoutKind::Start),
            (ShellButton::Search, FlyoutKind::Search),
        ] {
            let anchor = self
                .shell_button_anchor_dips(shell)
                .map(|button| anchor_from_window_rect(window, button, self.dpi))
                .unwrap_or((0, 0, 0, 0));
            publish_shell_button_anchor(self.hwnd, kind, anchor);
        }

        // Control Center follows the tray/notification button at the trailing
        // edge of the pill (the same rect used for tray hit testing).
        let (tray, _, _) = self.right_widget_rects_dips();
        let anchor = tray
            .map(|rc| anchor_from_window_rect(window, rc, self.dpi))
            .unwrap_or((0, 0, 0, 0));
        publish_shell_button_anchor(self.hwnd, FlyoutKind::ControlCenter, anchor);
    }

    /// Non-blocking flyout trigger: open paths only post a message, leaving the
    /// anchor lookup and worker spawn to the UI thread's normal message pump.
    pub(crate) fn request_flyout_anchor(&self, kind: FlyoutKind) {
        unsafe {
            let _ = PostMessageW(self.hwnd as HWND, WM_APP_SHELL_FLYOUT, flyout_code(kind), 0);
        }
    }

    /// Visible dock pill in physical screen pixels: excludes the transparent
    /// magnification/tooltip headroom and follows the auto-hide slide, so menus
    /// and flyouts attach to what the user actually sees.
    pub(crate) fn visible_pill_screen_rect(&self) -> Option<windows::Win32::Foundation::RECT> {
        use opentaskbar_core::settings::DockEdge;
        let mut bounds = RECT::default();
        if unsafe { GetWindowRect(self.hwnd as HWND, &mut bounds) } == 0
            || bounds.right <= bounds.left
            || bounds.bottom <= bounds.top
        {
            return None;
        }
        let px = |v: f32| (v * self.dpi).round() as i32;
        let (x, y, w, h) = self.live_pill_geometry();
        let edge = effective_edge(&self.settings);
        let slide = px(self.hide_progress * hide_offset(edge, h + VERTICAL_EDGE_GAP + 10.0));
        let headroom = if magnification_expands_dock(&self.settings) {
            0
        } else {
            px(layout::HEADROOM_DIPS)
        };
        let (left, top, right, bottom) = match edge {
            DockEdge::Left => (
                bounds.left + slide.min(0),
                bounds.top,
                (bounds.right - headroom + slide).max(bounds.left + 1),
                bounds.bottom,
            ),
            DockEdge::Right => (
                (bounds.left + headroom + slide).min(bounds.right - 1),
                bounds.top,
                bounds.right + slide.max(0),
                bounds.bottom,
            ),
            DockEdge::Bottom => (
                bounds.left + px(x),
                (bounds.top + px(y) + slide).min(bounds.bottom - 1),
                bounds.left + px(x + w),
                (bounds.top + px(y + h) + slide).min(bounds.bottom),
            ),
        };
        Some(windows::Win32::Foundation::RECT {
            left,
            top,
            right: right.max(left + 1),
            bottom: bottom.max(top + 1),
        })
    }

    /// Popup-menu anchor for every dock context menu: the visible pill plus the
    /// dock edge, so menus open beside the dock instead of at the raw cursor.
    pub(crate) fn dock_menu_anchor(&self) -> Option<menu::MenuAnchor> {
        use opentaskbar_core::settings::DockEdge;
        let edge = match effective_edge(&self.settings) {
            DockEdge::Bottom => menu::MenuEdge::Bottom,
            DockEdge::Left => menu::MenuEdge::Left,
            DockEdge::Right => menu::MenuEdge::Right,
        };
        Some(menu::MenuAnchor {
            visible_rect: self.visible_pill_screen_rect()?,
            edge: Some(edge),
        })
    }

    /// Which way dock flyouts open (away from the dock's screen edge).
    pub(crate) fn dock_flyout_edge(&self) -> FlyoutEdge {
        use opentaskbar_core::settings::DockEdge;
        match effective_edge(&self.settings) {
            DockEdge::Bottom => FlyoutEdge::Bottom,
            DockEdge::Left => FlyoutEdge::Left,
            DockEdge::Right => FlyoutEdge::Right,
        }
    }

    /// Screen anchor for a flyout opened from the dock item `rect` (DIPs).
    /// Bottom docks anchor above the visible pill, centered on the item; side
    /// docks anchor beside the pill.
    pub(crate) fn flyout_anchor_px(&self, rect: DipRect) -> (i32, i32) {
        let gap = (8.0 * self.dpi).round() as i32;
        let edge = self.dock_flyout_edge();
        let (pill_left, pill_top, pill_w, pill_h) = self.live_pill_geometry();
        let Some(pill) = self.visible_pill_screen_rect() else {
            let (win_x, win_y, _, _) = self.dock_screen_rect();
            return match edge {
                FlyoutEdge::Left => {
                    let center_y = ((rect.1 + rect.3) * 0.5).clamp(pill_top, pill_top + pill_h);
                    (
                        win_x + ((pill_left + pill_w) * self.dpi).round() as i32 + gap,
                        win_y + (center_y * self.dpi).round() as i32,
                    )
                }
                FlyoutEdge::Right => {
                    let center_y = ((rect.1 + rect.3) * 0.5).clamp(pill_top, pill_top + pill_h);
                    (
                        win_x + (pill_left * self.dpi).round() as i32 - gap,
                        win_y + (center_y * self.dpi).round() as i32,
                    )
                }
                FlyoutEdge::Bottom | FlyoutEdge::Top => {
                    let sm = self.live_scroll_metrics();
                    let center_x = ((rect.0 + rect.2) * 0.5).clamp(sm.vp_left, sm.vp_right);
                    (
                        win_x + (center_x * self.dpi).round() as i32,
                        win_y + ((pill_top - 8.0) * self.dpi).round() as i32,
                    )
                }
            };
        };
        match edge {
            FlyoutEdge::Left => {
                let center_y = ((rect.1 + rect.3) * 0.5).clamp(pill_top, pill_top + pill_h);
                (
                    pill.right + gap,
                    pill.top + ((center_y - pill_top) * self.dpi).round() as i32,
                )
            }
            FlyoutEdge::Right => {
                let center_y = ((rect.1 + rect.3) * 0.5).clamp(pill_top, pill_top + pill_h);
                (
                    pill.left - gap,
                    pill.top + ((center_y - pill_top) * self.dpi).round() as i32,
                )
            }
            FlyoutEdge::Bottom | FlyoutEdge::Top => {
                let sm = self.live_scroll_metrics();
                let center = ((rect.0 + rect.2) * 0.5).clamp(sm.vp_left, sm.vp_right);
                (
                    pill.left + ((center - pill_left) * self.dpi).round() as i32,
                    pill.top - gap,
                )
            }
        }
    }

    /// Flyout anchor at the middle of the visible pill (group flyouts).
    pub(crate) fn flyout_anchor_center_px(&self) -> (i32, i32) {
        let (pill_left, pill_top, pill_w, pill_h) = self.live_pill_geometry();
        self.flyout_anchor_px((pill_left, pill_top, pill_left + pill_w, pill_top + pill_h))
    }

    pub(crate) fn hit_rect(rc: Option<(f32, f32, f32, f32)>, mx: f32, my: f32) -> bool {
        rc.is_some_and(|(l, t, r, b)| mx >= l && mx <= r && my >= t && my <= b)
    }

    pub(crate) fn hit_rect_in_vp(
        sm: &ScrollMetrics,
        rc: Option<(f32, f32, f32, f32)>,
        mx: f32,
        my: f32,
    ) -> bool {
        mx >= sm.vp_left && mx <= sm.vp_right && Self::hit_rect(rc, mx, my)
    }

    pub(crate) fn hit_tray_pin(&self, tray: Option<DipRect>, mx: f32, my: f32) -> Option<usize> {
        let sm = self.live_scroll_metrics();
        if mx < sm.vp_left || mx > sm.vp_right {
            return None;
        }
        let tray = tray?;
        let cell = tray_pin_cell(self.size_profile().cell);
        let count = self.tray_pin_visuals.len();
        (0..count).find(|&index| {
            Self::hit_rect(
                Some(tray_pin_rect(
                    tray,
                    cell,
                    widget_gap(&self.settings),
                    count,
                    index,
                )),
                mx,
                my,
            )
        })
    }

    pub(crate) fn hit_test_dips(&self, mx: f32, my: f32) -> bool {
        // A hidden dock is fully transparent to input: no bottom HTCLIENT band.
        // Reveal is driven by the WH_MOUSE_LL hook (WM_APP_EDGE_REVEAL), not by
        // this window receiving a mouse message at the screen edge.
        let any_drag =
            self.drag.is_some() || self.stack_drag.is_some() || self.widget_drag.is_some();
        if crate::dock::autohide::dock_input_transparent(
            self.target_hidden,
            any_drag,
            self.resize_drag.is_some(),
            self.scroll_pan.is_some(),
        ) {
            return false;
        }
        if any_drag {
            return true;
        }
        let now = Instant::now();
        let (pill_left, pill_top, pill_w, pill_h) = self.live_pill_geometry_at(now);
        let sm = self.scroll_metrics_for_pill_at(pill_left, pill_w, now);
        let apps_w = self.app_strip_width_at(now, false);
        let (apps, tray) = self.shell_island_spans(&sm, pill_left, pill_w, apps_w);
        if tray.is_some_and(|tray| mx > apps.1 && mx < tray.0) {
            return false;
        }
        if mx >= pill_left && mx <= pill_left + pill_w && my >= pill_top && my <= pill_top + pill_h
        {
            return true;
        }
        if mx < sm.vp_left || mx > sm.vp_right {
            return false;
        }
        // Fitts's law: the strip between the pill and the screen edge (bottom
        // inset) still belongs to the app icons above it, so slamming the
        // pointer to the edge keeps the app under it hoverable and clickable.
        if !layout::is_vertical(effective_edge(&self.settings))
            && apps_w > 0.0
            && my > pill_top + pill_h
            && mx >= sm.apps_start_x
            && mx <= sm.apps_start_x + apps_w
        {
            return true;
        }
        let icon_size = self.size_profile().icon;
        let (_, icon_base_bottom, _) = app_icon_vertical_metrics(pill_top, pill_h, icon_size);
        let artwork_size = if self.icon_bubble.is_some() {
            icon_container_size_dips(&self.settings)
        } else {
            icon_size
        };
        let centers = self.slot_centers(&sm, false);
        for (idx, slot) in self.slots.iter().enumerate() {
            if slot.is_exiting() {
                continue;
            }
            let dim = artwork_size * slot.scale;
            let cx = centers[idx];
            let lift = self.slot_lift(slot);
            let top = icon_base_bottom - lift - (icon_size * slot.scale + dim) * 0.5;
            if mx >= cx - dim * 0.5 && mx <= cx + dim * 0.5 && my >= top && my <= icon_base_bottom {
                return true;
            }
        }
        if !self.stack_visuals.is_empty() {
            let stack_rects = self.stack_rects_in(&sm, pill_top, pill_h);
            for (sv, &(l, _, r, _)) in self.stack_visuals.iter().zip(stack_rects.iter()) {
                let scale = sv.scale.max(1.0);
                let dim = artwork_size * scale;
                let cx = (l + r) * 0.5;
                let top = icon_base_bottom - (icon_size * scale + dim) * 0.5;
                if mx >= cx - dim * 0.5
                    && mx <= cx + dim * 0.5
                    && my >= top
                    && my <= icon_base_bottom
                {
                    return true;
                }
            }
        }
        false
    }

    /// Magnification must start on visible app artwork, not on the empty
    /// pill padding or the invisible window reserved for the animation.
    pub(crate) fn app_fisheye_hit(&self, mx: f32, my: f32) -> bool {
        let (pill_left, pill_top, pill_w, pill_h) = self.live_pill_geometry();
        let sm = self.scroll_metrics_for_pill(pill_left, pill_w);
        if mx < sm.vp_left || mx > sm.vp_right {
            return false;
        }
        let icon_size = self.size_profile().icon;
        let (_, bottom, _) = app_icon_vertical_metrics(pill_top, pill_h, icon_size);
        let artwork = if self.icon_bubble.is_some() {
            icon_container_size_dips(&self.settings)
        } else {
            icon_size
        };
        let centers = self.slot_centers(&sm, false);
        self.slots.iter().enumerate().any(|(idx, slot)| {
            if slot.is_exiting() {
                return false;
            }
            let dim = artwork * slot.scale;
            let icon_bottom = bottom - self.slot_lift(slot);
            let top = icon_bottom - (icon_size * slot.scale + dim) * 0.5;
            mx >= centers[idx] - dim * 0.5
                && mx <= centers[idx] + dim * 0.5
                && my >= top
                && my <= icon_bottom
        })
    }

    pub(crate) fn hit_shell_button(&self, mx: f32, my: f32) -> Option<ShellButton> {
        let base = self.size_profile().cell;
        let (pill_left, pill_top, pill_w, pill_h) = self.live_pill_geometry();
        let sm = self.scroll_metrics_for_pill(pill_left, pill_w);
        if my < pill_top || my > pill_top + pill_h {
            return None;
        }
        for kind in ShellButton::ALL {
            if !is_shell_button_visible(&self.settings, kind) {
                continue;
            }
            let center = self.shell_center_x_in(kind, &sm);
            let left = center - base * 0.5;
            if mx >= sm.vp_left.max(left) && mx <= sm.vp_right.min(left + base) {
                return Some(kind);
            }
        }
        None
    }

    pub(crate) fn update_hovered_index_from_mouse(&mut self) {
        self.hovered_idx = self.hover_mouse_x.and_then(|mx| self.slot_index_at(mx));
    }

    /// App slot whose *resting* cell contains `mx`. Rest space equals pointer
    /// space under fixed-point anchoring (`f(p) == p`), so this is the icon that
    /// is visually under the cursor in both fisheye modes.
    pub(crate) fn slot_index_at(&self, mx: f32) -> Option<usize> {
        let sm = self.rest_scroll_metrics();
        if mx < sm.vp_left || mx > sm.vp_right {
            return None;
        }
        let base = self.size_profile().cell;
        let gap = slot_gap(&self.settings);
        let max_dist = (base + gap) * 0.55;
        let centers = self.slot_centers(&sm, true);
        self.slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| !slot.is_exiting())
            .map(|(i, _)| {
                let cx = centers[i];
                (i, cx, (mx - cx).abs())
            })
            .filter(|(_, cx, _)| *cx >= sm.vp_left - base * 0.4 && *cx <= sm.vp_right + base * 0.4)
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .filter(|(_, _, d)| *d <= max_dist)
            .map(|(i, _, _)| i)
    }

    /// Resting (unmagnified, unshifted) center of slot `idx` (P1-4 keyboard
    /// focus, P2 preview anchor).
    pub(crate) fn rest_slot_center_x(&self, idx: usize) -> f32 {
        let sm = self.rest_scroll_metrics();
        self.slot_centers(&sm, true)
            .get(idx)
            .copied()
            .unwrap_or(sm.apps_start_x)
    }

    /// Raised-cosine target for a resting center. `budget` is computed once per
    /// frame (not per slot). Fixed-width docks have no budget, so the peak is the
    /// no-overlap scale (`compute_no_overlap_max_scale`).
    pub(crate) fn target_scale_with(&self, center_x: f32, budget: &layout::ExpansionBudget) -> f32 {
        if self.drag.is_some_and(|d| d.active)
            || self.stack_drag.is_some_and(|d| d.active)
            || self.widget_drag.is_some_and(|d| d.active)
        {
            return 1.0;
        }
        if !fisheye_enabled(&self.settings) || self.hover_mouse_x.is_none() {
            return 1.0;
        }
        layout::fisheye_target_scale_with_animations(
            &self.settings,
            &self.icon_animations,
            self.hover_mouse_x,
            center_x,
            budget.effective_max_scale,
            budget.fraction,
        )
    }

    /// Updates the macOS fixed-point shift so the resting point under the cursor
    /// maps onto itself (`f(p) == p`) and growth splits to both sides.
    pub(crate) fn update_fisheye_shift(&mut self, rest_sm: &ScrollMetrics) {
        let expands = magnification_expands_dock(&self.settings);
        let anchor = self.hover_mouse_x.or(self.fisheye_anchor_x);
        let Some(pointer) = anchor.filter(|_| expands && fisheye_enabled(&self.settings)) else {
            self.fisheye_shift = 0.0;
            return;
        };
        let rest_centers = self.slot_centers(rest_sm, true);
        let (win_w, _) = self.window_dips_for_layout();
        let (pill_left, _, pill_w, _) = self.live_pill_geometry();
        let live_sm = self.scroll_metrics_for_pill(pill_left, pill_w);
        // The shift actually applied this frame (after the in-window clamp).
        let unshifted_left = (win_w - pill_w) * 0.5;
        let applied = pill_left - unshifted_left;
        let live_centers: Vec<f32> = self
            .slot_centers(&live_sm, false)
            .into_iter()
            .map(|center| center - applied)
            .collect();
        let target = layout::fisheye_fixed_point_shift(&rest_centers, &live_centers, pointer);
        // Keep the shifted pill inside the window (the reserve covers one full arch).
        let min_shift = -unshifted_left;
        let max_shift = (win_w - pill_w - unshifted_left).max(min_shift);
        self.fisheye_shift = target.clamp(min_shift, max_shift);
        if self.fisheye_shift.abs() < 0.05 {
            self.fisheye_shift = 0.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(hwnd: usize, is_foreground: bool) -> RunningWindow {
        RunningWindow {
            hwnd,
            pid: 1,
            title: String::new(),
            exe_path: String::new(),
            aumid: String::new(),
            is_foreground,
        }
    }

    #[test]
    fn live_focus_overrides_stale_snapshot_flags() {
        let mut windows = [window(10, true), window(20, false)];
        refresh_foreground_flags(&mut windows, 20);
        assert!(!windows[0].is_foreground);
        assert!(windows[1].is_foreground);

        refresh_foreground_flags(&mut windows, 10);
        assert!(windows[0].is_foreground);
        assert!(!windows[1].is_foreground);
    }

    #[test]
    fn untracked_or_empty_foreground_clears_all_flags() {
        let mut windows = [window(10, true), window(20, false)];
        refresh_foreground_flags(&mut windows, 99);
        assert!(windows.iter().all(|window| !window.is_foreground));

        refresh_foreground_flags(&mut windows, 20);
        refresh_foreground_flags(&mut windows, 0);
        assert!(windows.iter().all(|window| !window.is_foreground));
    }
}
