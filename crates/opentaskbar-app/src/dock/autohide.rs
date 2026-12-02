// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(clippy::ref_as_ptr)]
// Legacy Win32/DirectComposition/GPUI FFI glue; new unsafe blocks must carry SAFETY comments.
#![allow(clippy::borrow_as_ptr, clippy::undocumented_unsafe_blocks)]
// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(clippy::fn_params_excessive_bools)]
use crate::dock::*;

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Number of hidden docks eligible for edge reveal. Fullscreen-suppressed docks
/// are excluded so mouse motion in a video/game does not wake the dock UI.
static HIDDEN_DOCK_COUNT: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// Per-HWND edge-reveal set on the dock UI thread. Repeated evaluations and
    /// fullscreen transitions must not desync or leak `HIDDEN_DOCK_COUNT`.
    static HIDDEN_DOCK_HWNDS: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
}

pub(crate) fn hidden_dock_count() -> usize {
    HIDDEN_DOCK_COUNT.load(Ordering::Relaxed)
}

pub(crate) fn reset_hidden_dock_count() {
    HIDDEN_DOCK_HWNDS.with(|set| set.borrow_mut().clear());
    HIDDEN_DOCK_COUNT.store(0, Ordering::Relaxed);
}

fn sync_hidden_dock_count(hwnd: usize, hidden: bool) {
    if hwnd == 0 {
        if hidden {
            HIDDEN_DOCK_COUNT.fetch_add(1, Ordering::Relaxed);
        } else {
            HIDDEN_DOCK_COUNT
                .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    Some(n.saturating_sub(1))
                })
                .ok();
        }
        return;
    }
    let count = HIDDEN_DOCK_HWNDS.with(|set| {
        let mut set = set.borrow_mut();
        if hidden {
            set.insert(hwnd);
        } else {
            set.remove(&hwnd);
        }
        set.len()
    });
    HIDDEN_DOCK_COUNT.store(count, Ordering::Relaxed);
}

/// Pure auto-hide decision combining fullscreen suppression, Start-menu fallback,
/// Win-key reveal, edge hover, and Smart overlap.
///
/// - `win_key_hold` always reveals the dock, overriding both fullscreen and
///   `start_menu_fallback` so pressing Win when "Show dock on Windows key" is ON
///   reliably brings the dock back.
/// - Fullscreen owns the monitor's pointer input. Only the explicit Win-key
///   reveal can override it; passive edge/hover/drag state must not.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_auto_hide_should_hide(
    auto_hide: AutoHideMode,
    fullscreen_on_own_monitor: bool,
    start_menu_fallback: bool,
    pointer_busy: bool,
    at_edge: bool,
    overlap: bool,
    start_menu_open: bool,
    interaction_locked: bool,
    win_key_hold: bool,
) -> bool {
    if win_key_hold {
        return false;
    }
    if fullscreen_on_own_monitor {
        return true;
    }
    if start_menu_fallback {
        return true;
    }
    revealed_guard_should_hide(
        auto_hide,
        pointer_busy,
        at_edge,
        overlap,
        start_menu_open,
        interaction_locked,
        win_key_hold,
    )
}

/// Checks whether a maximized window (`IsZoomed`) belongs to the dock's monitor.
/// Prevents a maximized window on Monitor 1 from falsely triggering Smart overlap
/// on Monitor 2. When `monitor_handle == 0` (synthetic single-monitor fallback),
/// all windows are treated as belonging to that monitor.
#[must_use]
pub(crate) const fn zoomed_window_matches_monitor(
    window_monitor: usize,
    dock_monitor: usize,
) -> bool {
    dock_monitor == 0 || window_monitor == dock_monitor
}

/// Edge reveal band check for both primary and secondary monitors (including
/// negative coordinates on monitors left of or above the primary display).
#[must_use]
pub(crate) fn cursor_at_monitor_edge(
    edge: DockEdge,
    monitor: MonitorInfo,
    x: i32,
    y: i32,
    dpi: f32,
) -> bool {
    layout::is_at_edge_trigger(edge, monitor, x, y, dpi.max(0.5))
}

/// Pure hit-test policy. A dock that is hiding / hidden must be completely
/// transparent to pointer input - including the screen-edge band that the old
/// `hide_progress > 0.5` branch kept as `HTCLIENT`. Using the target flag (not
/// the slide progress) also makes the dock hittable again the instant a reveal
/// starts. An interactive drag that began while the dock was still visible
/// keeps its grab so drag/hover behaviour is unchanged.
#[must_use]
pub(crate) const fn dock_input_transparent(
    target_hidden: bool,
    drag_active: bool,
    resize_active: bool,
    scroll_pan_active: bool,
) -> bool {
    target_hidden && !(drag_active || resize_active || scroll_pan_active)
}

/// True when the native dock HWND should be hidden with `ShowWindow(SW_HIDE)` so
/// it is completely removed from cross-process hit testing.
///
/// Fullscreen suppression hides the HWND immediately; normal auto-hide hides it
/// once the tuck animation completes (`hide_progress >= 0.99`), while
/// `WS_EX_TRANSPARENT` keeps the HWND click-through during the tuck itself.
#[must_use]
pub(crate) fn dock_native_window_should_hide(
    target_hidden: bool,
    fullscreen_on_own_monitor: bool,
    hide_progress: f32,
    interaction_locked: bool,
) -> bool {
    if !target_hidden || interaction_locked {
        return false;
    }
    fullscreen_on_own_monitor || hide_progress >= 0.99
}

/// Pure policy for the low-level `WH_MOUSE_LL` edge reveal: a pointer moving in
/// the monitor's trigger band asks a hidden dock to come back. A dock that is
/// already revealed needs no work, so the UI-thread handler can skip it.
#[must_use]
pub(crate) const fn edge_reveal_requested(
    at_edge: bool,
    target_hidden: bool,
    fullscreen_on_own_monitor: bool,
) -> bool {
    at_edge && target_hidden && !fullscreen_on_own_monitor
}

impl DockState {
    pub(crate) fn evaluate_auto_hide(&mut self) {
        self.evaluate_auto_hide_inner(true);
    }

    /// 200 ms revealed-guard tick: only cached shell data may be read here.
    /// No overlap rescan, no Start-process validation (WS-2 hot path).
    pub(crate) fn evaluate_auto_hide_guard(&mut self) {
        self.evaluate_auto_hide_inner(false);
    }

    /// Reads `is_anchored()` at most once every `ANCHOR_CACHE_TTL`, and never from
    /// the 200 ms guard tick. WS-3 owns the >=2 s PID -> exe cache inside the
    /// shell API; this snapshot keeps its process query off the guard tick too.
    pub(crate) fn anchored_for_decision(
        &mut self,
        now: Instant,
        allow_cross_process: bool,
    ) -> bool {
        if !allow_cross_process {
            return self.cached_anchored.is_some_and(|(_, value)| value);
        }
        let stale = self
            .cached_anchored
            .is_none_or(|(at, _)| now.saturating_duration_since(at) >= layout::ANCHOR_CACHE_TTL);
        if stale {
            let anchored = opentaskbar_shell::flyout_reposition::is_anchored();
            self.cached_anchored = Some((now, anchored));
        }
        self.cached_anchored.is_some_and(|(_, value)| value)
    }

    /// A dock hides for a fullscreen app on **its own** monitor. Scans are throttled
    /// with the same 1 s budget as the overlap scan and never run from the 200 ms
    /// revealed-guard tick.
    pub(crate) fn refresh_fullscreen_state(&mut self, now: Instant) {
        if self
            .last_fullscreen_scan
            .is_none_or(|t| now.saturating_duration_since(t) >= layout::OVERLAP_SCAN_MIN_INTERVAL)
        {
            self.last_fullscreen_scan = Some(now);
            let was_hidden = self.fullscreen_on_own_monitor;
            self.fullscreen_on_own_monitor = win32::is_any_fullscreen_on_monitor(&self.monitor);
            if self.fullscreen_on_own_monitor && !was_hidden {
                // A modal picker covers the game while its window is alive.
                window_picker::request_close_all();
            }
        }
    }

    /// Arms the one Win-key grace window. Every producer (low-level hook, direct
    /// Win32 key path, keyboard navigation) goes through this gate, so the
    /// `reveal_dock_on_win_key` / auto-hide settings can never be bypassed.
    pub(crate) fn arm_win_key_reveal(&mut self) {
        if win_key_reveal_enabled(
            self.settings.reveal_dock_on_win_key,
            self.settings.auto_hide,
        ) {
            self.win_key_reveal_until =
                Some(Instant::now() + Duration::from_millis(layout::WIN_KEY_GRACE_MS));
        }
    }

    pub(crate) fn evaluate_auto_hide_inner(&mut self, allow_cross_process: bool) {
        let now = Instant::now();
        if allow_cross_process {
            self.refresh_fullscreen_state(now);
        }
        let pointer_busy = self.tracking_mouse
            || self.drag.is_some()
            || self.stack_drag.is_some()
            || self.widget_drag.is_some()
            || self
                .preview
                .as_deref()
                .and_then(|p| p.try_borrow().ok())
                .is_some_and(|p| p.is_visible() || p.is_pointer_inside());

        let win_key_hold = win_key_reveal_enabled(
            self.settings.reveal_dock_on_win_key,
            self.settings.auto_hide,
        ) && self
            .win_key_reveal_until
            .is_some_and(|until| Instant::now() < until);
        let edge = effective_edge(&self.settings);
        let mut pt = POINT { x: 0, y: 0 };
        let at_edge = unsafe { GetCursorPos(&mut pt) != 0 }
            && cursor_at_monitor_edge(edge, self.monitor.clone(), pt.x, pt.y, self.dpi);
        let overlap = if self.settings.auto_hide == AutoHideMode::Smart {
            if allow_cross_process {
                // `dirty` comes only from a real shell/foreground change; even then
                // it cannot shorten the 1 s minimum between cross-process scans.
                let periodic_due = self.last_overlap_scan.is_none_or(|t| {
                    now.saturating_duration_since(t) >= layout::OVERLAP_SCAN_MIN_INTERVAL
                });
                if layout::overlap_scan_due(
                    self.last_overlap_scan,
                    self.overlap_dirty,
                    periodic_due,
                    now,
                ) {
                    self.overlap_dirty = false;
                    self.last_overlap_scan = Some(now);
                    self.cached_overlap = self.is_overlapped_by_window();
                }
            }
            // The 200 ms guard tick deliberately reuses the cached result.
            self.cached_overlap
        } else {
            false
        };
        // Cached state only: `is_open_now()` walks windows and is reserved for
        // the WinEvent hook, where it does not block the UI thread.
        let start_menu_open = crate::platform::start_menu_state::is_open();
        let anchor_pending = opentaskbar_shell::flyout_reposition::anchor_pending();
        if allow_cross_process
            && (anchor_pending != self.last_anchor_pending
                || start_menu_open != self.last_start_menu_open)
        {
            // An attempt concluded or Start visibility changed: the cached
            // answer is stale and must be re-read on this (non-guard) scan.
            self.last_anchor_pending = anchor_pending;
            self.last_start_menu_open = start_menu_open;
            self.cached_anchored = None;
        }
        let anchored = self.anchored_for_decision(now, allow_cross_process);
        // If the shell's reposition attempt finished without anchoring Start,
        // hiding the dock is the only way to guarantee no overlap remains.
        // While the attempt is pending the dock must stay put (no ~800 ms flicker).
        let interaction_locked = self.drag.is_some()
            || self.stack_drag.is_some()
            || self.widget_drag.is_some()
            || self.resize_drag.is_some()
            || self.scroll_pan.is_some();
        let start_fallback = start_menu_hide_fallback(
            start_menu_open,
            anchored,
            anchor_pending,
            self.settings.auto_hide,
        );
        let should_hide = resolve_auto_hide_should_hide(
            self.settings.auto_hide,
            self.fullscreen_on_own_monitor,
            start_fallback,
            pointer_busy,
            at_edge,
            overlap,
            start_menu_open,
            interaction_locked,
            win_key_hold,
        );

        // Keep `HIDDEN_DOCK_COUNT` synchronized even if a caller toggled
        // `target_hidden` directly before re-evaluating auto-hide.
        self.set_target_hidden(should_hide);
        self.sync_window_input_and_visibility();
        // 200 ms revealed guard: catches missed WM_MOUSELEAVE and foreground shifts.
        unsafe {
            if self.settings.auto_hide != AutoHideMode::Disabled && !self.target_hidden {
                SetTimer(
                    self.hwnd as HWND,
                    TIMER_REVEALED_GUARD,
                    layout::REVEALED_GUARD_MS as u32,
                    None,
                );
            } else {
                KillTimer(self.hwnd as HWND, TIMER_REVEALED_GUARD);
            }
        }
    }

    /// DirectComposition opacity/translation and `WM_NCHITTEST -> HTTRANSPARENT` do
    /// not pass clicks through a topmost HWND to other processes in Win32.
    ///
    /// Apply `WS_EX_TRANSPARENT` immediately whenever the dock is hiding/hidden so
    /// pointer input reaches underlying apps during the tuck slide, and hide the
    /// native HWND with `SW_HIDE` once tucked (or immediately on fullscreen
    /// suppression). Global `WH_MOUSE_LL` edge-reveal and `WM_APP_*` messages still
    /// deliver to a hidden HWND and restore it with `SW_SHOWNOACTIVATE`.
    pub(crate) fn sync_window_input_and_visibility(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GetWindowLongPtrW, SW_HIDE, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowPos, ShowWindow,
            WS_EX_TRANSPARENT,
        };

        if let Some(corner) = &self.show_desktop_corner {
            corner
                .set_visible(self.settings.show_desktop_button && !self.fullscreen_on_own_monitor);
        }
        if self.hwnd == 0 {
            return;
        }
        let hwnd = self.hwnd as HWND;
        let drag_active =
            self.drag.is_some() || self.stack_drag.is_some() || self.widget_drag.is_some();
        let resize_active = self.resize_drag.is_some();
        let scroll_pan_active = self.scroll_pan.is_some();
        let interaction_locked = drag_active || resize_active || scroll_pan_active;

        let passthrough = dock_input_transparent(
            self.target_hidden,
            drag_active,
            resize_active,
            scroll_pan_active,
        );
        // SAFETY: `self.hwnd` is this dock's live HWND on the owning UI thread.
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let next = if passthrough {
                ex | WS_EX_TRANSPARENT
            } else {
                ex & !WS_EX_TRANSPARENT
            };
            if next != ex {
                crate::platform::win32_helpers::set_window_long_ptr(
                    hwnd,
                    GWL_EXSTYLE,
                    next as isize,
                );
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED,
                );
            }
        }

        let hide_hwnd = dock_native_window_should_hide(
            self.target_hidden,
            self.fullscreen_on_own_monitor,
            self.hide_progress,
            interaction_locked,
        );
        // SAFETY: hwnd is the dock's live HWND on the owning UI thread.
        let visible = unsafe { IsWindowVisible(hwnd) != 0 };
        if visible != hide_hwnd {
            return;
        }

        if hide_hwnd {
            cancel_capture_for_dock(hwnd);
            self.cancel_widget_or_stack_drag();
            self.resize_drag = None;
            self.scroll_pan = None;
            self.pressed_idx = None;
            self.pressed_shell = None;
            self.pressed_stack = None;
            self.pressed_scroll = None;
            self.pressed_tray = false;
            self.pressed_tray_pin = None;
            self.pressed_bin = false;
            self.hide_preview_now();
            self.disarm_hover_intent();
            self.hover_flyout_pending = None;
            self.tracking_mouse = false;
            self.last_mouse_move = None;
        }
        // SAFETY: hwnd remains live; showing without activation preserves app focus.
        unsafe {
            ShowWindow(
                hwnd,
                if hide_hwnd {
                    SW_HIDE
                } else {
                    SW_SHOWNOACTIVATE
                },
            );
        }
    }

    /// Updates `self.target_hidden` while keeping `HIDDEN_DOCK_COUNT` synchronized.
    /// Returns `true` when the hidden state transitioned.
    pub(crate) fn set_target_hidden(&mut self, hidden: bool) -> bool {
        let changed = self.target_hidden != hidden;
        if self.hwnd != 0 || changed {
            sync_hidden_dock_count(self.hwnd, hidden && !self.fullscreen_on_own_monitor);
        }
        if !changed {
            return false;
        }
        self.target_hidden = hidden;
        self.sync_window_input_and_visibility();
        self.ensure_animation();
        true
    }

    /// Checks whether any visible non-minimized, non-cloaked application window overlaps
    /// this monitor's dock shelf (`DockAutoHideController.EvaluateWindowOverlap`).
    /// Uses `DWMWA_EXTENDED_FRAME_BOUNDS` for the true visible frame and filters shell
    /// overlays (Start/Alt+Tab/Task View) via `platform::win32_ex::is_shell_overlay` parity.
    pub(crate) fn is_overlapped_by_window(&self) -> bool {
        let rect = compute_window_rect_with(
            &self.settings,
            self.slots.len(),
            self.monitor.clone(),
            &self.effective,
        );
        let edge = effective_edge(&self.settings);
        let headroom_px = (layout::HEADROOM_DIPS * self.dpi).round() as i32;
        let (dl, dt, dr, db) = match edge {
            opentaskbar_core::settings::DockEdge::Bottom => (
                rect.0,
                rect.1 + headroom_px,
                rect.0 + rect.2,
                rect.1 + rect.3,
            ),
            opentaskbar_core::settings::DockEdge::Left => (
                rect.0,
                rect.1,
                rect.0 + rect.2 - headroom_px,
                rect.1 + rect.3,
            ),
            opentaskbar_core::settings::DockEdge::Right => (
                rect.0 + headroom_px,
                rect.1,
                rect.0 + rect.2,
                rect.1 + rect.3,
            ),
        };
        // Reuse the snapshot taken by `sync_slots`; a second full EnumWindows + OpenProcess pass
        // per 800 ms poll was the single most expensive part of idle auto-hide evaluation.
        for win in &self.running_windows {
            let hwnd = win.hwnd as HWND;
            unsafe {
                if hwnd as usize == self.hwnd
                    || IsWindowVisible(hwnd) == 0
                    || IsIconic(hwnd) != 0
                    || win.pid == std::process::id()
                {
                    continue;
                }
                let mut cloaked: i32 = 0;
                if DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_CLOAKED as u32,
                    (&mut cloaked as *mut i32).cast(),
                    size_of::<i32>() as u32,
                ) == 0
                    && cloaked != 0
                {
                    continue;
                }
                // Single source of truth (WS-B): class list plus exe/PID check
                // for CoreWindow hosts, so a random UWP overlay is not ignored.
                // The snapshot already holds the exe path, avoiding a second query.
                if crate::platform::win32_ex::is_shell_overlay_for(win.hwnd, &win.exe_path) {
                    continue;
                }
                let mut rc: RECT = std::mem::zeroed();
                let hr = DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                    (&mut rc as *mut RECT).cast(),
                    size_of::<RECT>() as u32,
                );
                if hr != 0 && GetWindowRect(hwnd, &mut rc) == 0 {
                    continue;
                }
                let window_monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) as usize;
                let on_this_monitor =
                    zoomed_window_matches_monitor(window_monitor, self.monitor.handle);
                if is_full_screen_on_monitor(
                    (rc.left, rc.top, rc.right - rc.left, rc.bottom - rc.top),
                    self.monitor.clone(),
                    2,
                ) || (on_this_monitor && IsZoomed(hwnd) != 0)
                {
                    return true;
                }
                if rc.right > dl && rc.left < dr && rc.bottom > dt && rc.top < db {
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(handle: usize, left: i32, top: i32, right: i32, bottom: i32) -> MonitorInfo {
        MonitorInfo {
            handle,
            device_name: "DISPLAY".to_owned(),
            left,
            top,
            right,
            bottom,
            dpi_scale: 1.0,
            is_primary: left == 0 && top == 0,
        }
    }

    #[test]
    fn win_key_hold_overrides_start_fallback_and_fullscreen() {
        assert!(!resolve_auto_hide_should_hide(
            AutoHideMode::Always,
            false,
            true,
            false,
            false,
            true,
            true,
            false,
            true,
        ));
        assert!(!resolve_auto_hide_should_hide(
            AutoHideMode::Smart,
            true,
            false,
            false,
            false,
            true,
            false,
            false,
            true,
        ));
    }

    #[test]
    fn fullscreen_owns_pointer_input_in_every_auto_hide_mode() {
        for mode in [
            AutoHideMode::Disabled,
            AutoHideMode::Always,
            AutoHideMode::Smart,
        ] {
            for (pointer_busy, at_edge, interaction_locked) in [
                (false, false, false),
                (false, true, false),
                (true, false, false),
                (true, true, true),
            ] {
                assert!(resolve_auto_hide_should_hide(
                    mode,
                    true,
                    false,
                    pointer_busy,
                    at_edge,
                    true,
                    false,
                    interaction_locked,
                    false,
                ));
            }
        }
    }

    #[test]
    fn edge_reveals_again_after_fullscreen_exits() {
        for mode in [AutoHideMode::Always, AutoHideMode::Smart] {
            assert!(!resolve_auto_hide_should_hide(
                mode, false, false, false, true, true, false, false, false,
            ));
        }
    }

    #[test]
    fn zoomed_window_check_is_scoped_to_own_monitor() {
        assert!(zoomed_window_matches_monitor(10, 10));
        assert!(!zoomed_window_matches_monitor(10, 20));
        assert!(zoomed_window_matches_monitor(10, 0));
    }

    #[test]
    fn edge_trigger_handles_primary_and_negative_secondary_monitors() {
        let primary = monitor(1, 0, 0, 1920, 1080);
        let left_secondary = monitor(2, -1920, 0, 0, 1080);
        let top_secondary = monitor(3, 0, -1080, 1920, 0);

        assert!(cursor_at_monitor_edge(
            DockEdge::Bottom,
            primary.clone(),
            960,
            1079,
            1.0
        ));
        assert!(!cursor_at_monitor_edge(
            DockEdge::Bottom,
            primary,
            960,
            900,
            1.0
        ));
        assert!(cursor_at_monitor_edge(
            DockEdge::Bottom,
            left_secondary.clone(),
            -960,
            1077,
            1.0
        ));
        assert!(cursor_at_monitor_edge(
            DockEdge::Left,
            left_secondary,
            -1918,
            540,
            1.0
        ));
        assert!(cursor_at_monitor_edge(
            DockEdge::Bottom,
            top_secondary,
            960,
            -2,
            1.0
        ));
    }

    #[test]
    fn hidden_dock_count_stays_in_sync_without_leaking() {
        reset_hidden_dock_count();
        sync_hidden_dock_count(0x101, true);
        sync_hidden_dock_count(0x101, true);
        assert_eq!(hidden_dock_count(), 1);
        sync_hidden_dock_count(0x202, true);
        assert_eq!(hidden_dock_count(), 2);
        sync_hidden_dock_count(0x101, false);
        sync_hidden_dock_count(0x101, false);
        assert_eq!(hidden_dock_count(), 1);
        sync_hidden_dock_count(0x202, false);
        assert_eq!(hidden_dock_count(), 0);
    }
}
