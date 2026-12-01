// Legacy Win32/DirectComposition/GPUI FFI glue; new unsafe blocks must carry SAFETY comments.
#![allow(clippy::borrow_as_ptr, clippy::undocumented_unsafe_blocks)]
// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)]
// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(
    clippy::case_sensitive_file_extension_comparisons,
    clippy::implicit_clone,
    clippy::map_unwrap_or
)]
use crate::dock::*;

impl DockState {
    /// Handles Win32 `"SHELLHOOK"` messages (`HSHELL_WINDOWDESTROYED` / `HSHELL_FLASH` /
    /// `HSHELL_WINDOWACTIVATED` / `HSHELL_RUDEAPPACTIVATED`) for instant close detection,
    /// app attention blink, and auto-clear on focus.
    pub(crate) fn handle_shell_hook(&mut self, event: usize, target_hwnd: usize) {
        if target_hwnd == 0
            && !matches!(
                event,
                HSHELL_WINDOWACTIVATED_CODE | HSHELL_RUDEAPPACTIVATED_CODE
            )
        {
            return;
        }
        match event {
            HSHELL_WINDOWCREATED_CODE => {
                self.request_window_snapshot_for_creation();
            }
            HSHELL_WINDOWDESTROYED_CODE => {
                if self.is_suspended() || self.drag.is_some() {
                    return;
                }
                let tracked = self.running_windows.iter().any(|w| w.hwnd == target_hwnd)
                    || self
                        .slots
                        .iter()
                        .any(|slot| slot.windows.iter().any(|w| w.hwnd == target_hwnd));
                if !tracked {
                    return;
                }
                self.window_close_fast_until = Some(Instant::now() + WINDOW_CLOSE_FAST_HOLD);
                if self.sync_slots(true) {
                    self.update_visuals();
                } else {
                    self.sync_window_close_timer();
                }
            }
            HSHELL_FLASH_CODE => {
                // Ignore if the flashing window is already the foreground window.
                if unsafe { GetForegroundWindow() } as usize == target_hwnd {
                    return;
                }
                let Some(idx) = self.find_slot_index_for_hwnd(target_hwnd) else {
                    return;
                };
                let animate = self.animations_effective();
                if let Some(slot) = self.slots.get_mut(idx) {
                    if slot.is_foreground {
                        return;
                    }
                    slot.attention_active = true;
                    slot.attention_started = if animate { Some(Instant::now()) } else { None };
                }
                if !self.is_suspended() {
                    self.ensure_animation();
                    self.update_visuals();
                }
            }
            HSHELL_WINDOWACTIVATED_CODE | HSHELL_RUDEAPPACTIVATED_CODE => {
                // Activation must update both the old and new active slots, even
                // when the new foreground window is not represented in the dock.
                if self.is_suspended() {
                    return;
                }
                let mut changed = self.sync_slots(true);
                // A queued activation can be stale by the time it is handled.
                // SAFETY: GetForegroundWindow only reads the live foreground HWND.
                if target_hwnd != unsafe { GetForegroundWindow() } as usize {
                    if changed {
                        self.ensure_animation();
                        self.update_visuals();
                    }
                    return;
                }
                let Some(idx) = self.find_slot_index_for_hwnd(target_hwnd) else {
                    if changed {
                        self.ensure_animation();
                        self.update_visuals();
                    }
                    return;
                };
                let (launch_path, real_exe, candidates) = {
                    let slot = &self.slots[idx];
                    (
                        slot.launch_path.clone(),
                        slot_real_exe_path(slot, &self.pins, &self.running_windows)
                            .map(str::to_owned),
                        slot.icon_candidates.clone(),
                    )
                };
                if let Some(slot) = self.slots.get_mut(idx)
                    && (slot.attention_started.is_some()
                        || slot.attention_active
                        || slot.alert_badge > 0)
                {
                    slot.attention_started = None;
                    slot.attention_active = false;
                    slot.alert_badge = 0;
                    let title_badge = title_badge_for_previews(&slot.windows);
                    let next_badge = merge_slot_badge(title_badge, 0);
                    if slot.badge != next_badge {
                        slot.badge = next_badge;
                    }
                    changed = true;
                }
                if let Ok(mut counts) = NOTIFICATION_COUNTS.lock() {
                    counts.retain(|(exe, _)| {
                        !exe.eq_ignore_ascii_case(&launch_path)
                            && real_exe
                                .as_deref()
                                .is_none_or(|re| !exe.eq_ignore_ascii_case(re))
                            && !candidates.iter().any(|c| c.eq_ignore_ascii_case(exe))
                    });
                }
                if changed && !self.is_suspended() {
                    self.ensure_animation();
                    self.update_visuals();
                }
            }
            _ => {}
        }
    }

    /// Entry point for notification aggregation (`RunningAppProjection.HasNotification`).
    /// Matches by HWND first, then executable/launch/candidate path.
    pub(crate) fn set_notification_badge_for(
        &mut self,
        launch_path: &str,
        hwnd: usize,
        count: u32,
    ) {
        let idx = (hwnd != 0)
            .then(|| self.find_slot_index_for_hwnd(hwnd))
            .flatten()
            .or_else(|| self.find_slot_index_for_path(launch_path));
        let mut updated = false;
        if let Some(idx) = idx
            && let Some(slot) = self.slots.get_mut(idx)
        {
            if slot.is_foreground {
                return;
            }
            slot.alert_badge = count;
            let title_badge = title_badge_for_previews(&slot.windows);
            slot.badge = merge_slot_badge(title_badge, count);
            updated = true;
        }
        if updated && !self.is_suspended() {
            self.update_visuals();
        }
    }

    #[allow(dead_code)]
    pub(crate) fn set_notification_badge(&mut self, launch_path: &str, count: u32) {
        self.set_notification_badge_for(launch_path, 0, count);
    }

    /// O5 portable fallback: forwards flashing / alerting background windows to the
    /// Dynamic Island as notification pills (only the primary dock owns the island).
    pub(crate) fn forward_island_alerts(&mut self) {
        let alerts: Vec<(String, isize)> = ISLAND_ALERTS
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default();
        if alerts.is_empty() || !self.settings.island_notifications_enabled() {
            return;
        }
        let Some(island) = self.dynamic_island.as_mut() else {
            return;
        };
        let mut seen: HashSet<isize> = HashSet::new();
        for (path, hwnd) in alerts {
            if hwnd == 0 || !seen.insert(hwnd) {
                continue;
            }
            let app_name = Path::new(&path)
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default();
            island.push_shell_alert(app_name, window_title_text(hwnd), hwnd);
        }
    }

    /// Global `IslandToggleHotkey`.
    pub(crate) fn toggle_island_from_hotkey(&mut self) {
        match self.dynamic_island.as_mut() {
            Some(island) if island.has_islands() => island.toggle_open(),
            _ => opentaskbar_core::log::info(
                "Island toggle hotkey ignored: the Dynamic Island is disabled",
            ),
        }
    }

    /// Drains EVENT_SYSTEM_ALERT posts on the UI thread. Even when badges are
    /// disabled the queue is cleared so it cannot grow across a long session.
    pub(crate) fn drain_notification_badges(&mut self) {
        if self.dynamic_island.is_some() {
            self.forward_island_alerts();
        }
        let alerts: Vec<(String, usize)> = NOTIFICATION_ALERTS
            .lock()
            .map(|mut queue| std::mem::take(&mut *queue))
            .unwrap_or_default();
        if alerts.is_empty() {
            return;
        }
        if !self.settings.notification_badges_enabled
            || !layout::notification_badges_enabled(&self.settings)
        {
            return;
        }
        let counts_snapshot: Vec<(String, u32)> = NOTIFICATION_COUNTS
            .lock()
            .map(|entries| entries.clone())
            .unwrap_or_default();
        let mut seen: HashSet<(String, usize)> = HashSet::new();
        for (path, alert_hwnd) in alerts {
            if !seen.insert((path.clone(), alert_hwnd)) {
                continue;
            }
            let count = counts_snapshot
                .iter()
                .find(|(exe, _)| exe.eq_ignore_ascii_case(&path))
                .map(|(_, count)| *count)
                .unwrap_or(1);
            self.set_notification_badge_for(&path, alert_hwnd, count);
        }
    }

    pub(crate) fn set_dock_pin(&mut self, path: &str, pinned: bool) {
        if pinned && pins::pin_from_path(path).is_none() {
            tray::show_action_error(
                self.hwnd,
                "Could not pin the app. Its executable or shortcut is unavailable.",
            );
            return;
        }
        let settings_path = settings::settings_path();
        let mut next = settings::load_from(&settings_path);
        let (add, remove) = if pinned {
            (&mut next.user_pinned_apps, &mut next.user_unpinned_apps)
        } else {
            (&mut next.user_unpinned_apps, &mut next.user_pinned_apps)
        };
        remove.retain(|entry| !entry.eq_ignore_ascii_case(path));
        if !add.iter().any(|entry| entry.eq_ignore_ascii_case(path)) {
            add.push(path.to_owned());
        }
        self.save_pin_change(&next);
    }

    pub(crate) fn set_background_pin(&mut self, path: &str, pinned: bool) {
        // Pin keys can be `guid:` / `path:` / AppsFolder specs, not just existing files.
        if path.trim().is_empty() {
            tray::show_action_error(
                self.hwnd,
                "Could not pin the background app. The pin target is empty.",
            );
            return;
        }
        let mut next = settings::load_from(&settings::settings_path());
        update_background_pin(&mut next, path, pinned);
        self.save_pin_change(&next);
    }

    pub(crate) fn save_pin_change(&mut self, next: &DockSettings) {
        if settings::save_to(&settings::settings_path(), next).is_err() {
            tray::show_action_error(
                self.hwnd,
                "Could not save the dock pin. Check that the settings folder is writable and try again.",
            );
            return;
        }

        self.reload_settings_live();
        if self.settings.show_on_all_monitors && self.reload_msg != 0 {
            unsafe { PostMessageW(HWND_BROADCAST, self.reload_msg, self.hwnd, 0) };
        }
    }

    pub(crate) fn handle_drop_files(&mut self, hdrop: usize) {
        let files = win32::extract_dropped_files(hdrop);
        if files.is_empty() {
            return;
        }

        // Dropping files on the Win11 Show Desktop corner moves (or Ctrl+copies) them
        // to the Desktop through a real SHFileOperation with Explorer undo support.
        let mut screen_pt = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut screen_pt);
        }
        let over_desktop_corner = self.settings.show_desktop_button
            && (self.monitor.right - screen_pt.x).unsigned_abs() <= 24
            && (self.monitor.bottom - screen_pt.y).unsigned_abs() <= 48;
        if over_desktop_corner {
            let copy = win32::is_ctrl_down();
            let paths: Vec<String> = files.to_vec();
            if let Err(error) = shell_files::transfer_to_desktop(&paths, copy) {
                opentaskbar_core::log::warn(format!("Desktop drop failed: {error}"));
            }
            return;
        }

        let mut pt = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut pt);
            ScreenToClient(self.hwnd as HWND, &mut pt);
        }
        let mx = pt.x as f32 / self.dpi;
        let my = pt.y as f32 / self.dpi;
        self.hover_mouse_x = Some(mx);
        self.update_hovered_index_from_mouse();

        // Dropping files onto the Recycle Bin deletes them (move to bin, not permanent).
        let sm = self.live_scroll_metrics();
        let (_, bin_rc, _) = self.right_widget_rects_dips();
        if drop_targets_recycle_bin(Self::hit_rect_in_vp(&sm, bin_rc, mx, my), &files)
            && delete_files_to_recycle_bin(self.hwnd, &files)
        {
            self.bin_is_full = widgets::is_recycle_bin_non_empty();
            self.refresh_widgets_throttled();
            self.update_visuals();
            return;
        }

        // Dropping files onto a folder stack moves them into that folder
        // (Ctrl = copy) through a real shell operation with undo support.
        if let Some(index) = self.hit_stack(mx, my)
            && let Some(folder) = self.stack_visuals.get(index).map(|sv| sv.path.clone())
        {
            let sources: Vec<String> = files
                .iter()
                .filter(|file| {
                    !file.eq_ignore_ascii_case(&folder)
                        && Path::new(file.as_str()).parent().is_none_or(|parent| {
                            !parent
                                .to_string_lossy()
                                .trim_end_matches(['\\', '/'])
                                .eq_ignore_ascii_case(folder.trim_end_matches(['\\', '/']))
                        })
                })
                .cloned()
                .collect();
            if !sources.is_empty() {
                let destination = [folder.clone()];
                let outcome = if win32::is_ctrl_down() {
                    shell_files::copy_files(
                        &sources,
                        &destination,
                        shell_files::UIOption::AllDialogs,
                    )
                } else {
                    shell_files::move_files(
                        &sources,
                        &destination,
                        shell_files::UIOption::AllDialogs,
                    )
                };
                if let shell_files::FileOperationOutcome::Failed(code) = outcome {
                    opentaskbar_core::log::warn(format!(
                        "Folder stack drop failed (0x{code:08X})."
                    ));
                }
            }
            self.folder_snapshots.invalidate(&folder);
            self.refresh_folder_snapshot_async(&folder);
            self.tooltip_cache = None;
            self.update_visuals();
            return;
        }

        // If dropped directly onto an app icon, open the dropped files with that app.
        if let Some(idx) = self.hovered_idx
            && let Some(slot) = self.slots.get(idx)
        {
            let target = drop_launch_target(slot, &self.pins, &self.running_windows);
            let args = layout::build_quoted_arguments(&files);
            pins::launch_with_args(target, args);
            return;
        }

        // Otherwise pin dropped executables and shortcuts to the dock, and pin
        // dropped folders as individual folder stacks.
        let mut added = false;
        let mut stacks_added = false;
        for path in files {
            if Path::new(&path).is_dir() {
                stacks_added |= layout::add_stack_folder(&mut self.settings.stack_folders, &path);
                continue;
            }
            let lower = path.to_lowercase();
            if (lower.ends_with(".exe") || lower.ends_with(".lnk") || lower.ends_with(".url"))
                && !self
                    .settings
                    .user_pinned_apps
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(&path))
            {
                self.settings.user_pinned_apps.push(path);
                added = true;
            }
        }
        if stacks_added {
            // New stack icons need a visual-tree rebuild; the full reload also
            // picks up any app pins added in the same drop.
            self.save_and_reload_settings();
        } else if added {
            let _ = opentaskbar_core::settings::save_to(
                &opentaskbar_core::settings::settings_path(),
                &self.settings,
            );
            self.pins = load_effective_pins(&self.settings);
            self.sync_slots(false);
            self.update_visuals();
        }
    }
}
