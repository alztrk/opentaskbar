// Legacy Win32/DirectComposition/GPUI FFI glue; new unsafe blocks must carry SAFETY comments.
#![allow(clippy::borrow_as_ptr)]
// Best-effort filesystem/registration cleanup; failures are intentionally ignored.
#![allow(clippy::let_underscore_untyped)]
// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(
    clippy::cast_lossless,
    clippy::duration_suboptimal_units,
    clippy::fn_params_excessive_bools
)]
use crate::dock::dynamic_island::*;

pub const COMPACT_HEIGHT_DIPS: f32 = island_geo::COMPACT_HEIGHT_DIPS;
pub const EXPANDED_HEIGHT_DIPS: f32 = island_geo::EXPANDED_HEIGHT_DIPS;
pub const MAX_WIDTH_DIPS: f32 = island_geo::MAX_WIDTH_DIPS;
/// Chip height when the header has no page dots (single page).
pub const CHIP_H_DIPS: f32 = 38.0;
/// Chip height when the bottom of the header carries the page dots.
pub const PAGED_CHIP_H_DIPS: f32 = 34.0;
/// Narrowest compact island: a single small chip plus symmetric padding.
pub const MIN_COMPACT_WIDTH_DIPS: f32 = 150.0;
/// Horizontal space between two packed Strip widgets (the hairline sits in its middle).
pub const STRIP_GAP_DIPS: f32 = 13.0;
/// Absolute Strip pill cap and its share of the monitor width.
pub const STRIP_MAX_WIDTH_DIPS: f32 = 760.0;
pub const STRIP_MONITOR_FRACTION: f32 = 0.72;
/// `Floating` style: gap between the monitor top and the capsule, plus the transparent
/// margin that gives the glass drop shadow room instead of a DWM-clipped box.
pub const FLOATING_GAP_DIPS: f32 = 8.0;
pub const FLOATING_MARGIN_DIPS: f32 = 12.0;
pub const FLOATING_EXPANDED_RADIUS_DIPS: f32 = 24.0;
/// Symmetric header geometry.
pub const HEADER_PAD_X_DIPS: f32 = 10.0;
pub const NAV_BUTTON_DIPS: f32 = 28.0;
pub const EXPAND_BUTTON_DIPS: f32 = 24.0;
pub const CONTROL_GAP_DIPS: f32 = 4.0;
pub const DOT_DIPS: f32 = 6.0;
pub const ACTIVE_DOT_W_DIPS: f32 = 14.0;
pub const DOT_GAP_DIPS: f32 = 5.0;
pub const MAX_VISIBLE_DOTS: usize = 9;
pub const SLIDE_DURATION_SECS: f32 = 0.190;
/// Gap between the island's bottom edge and a flyout opened below it
/// (`FlyoutEdge::Top` opens downward directly from the anchor).
pub const FLYOUT_GAP_DIPS: f32 = 8.0;
/// `EnumWindows`-based fullscreen detection runs at most once per this interval.
pub const FULLSCREEN_SCAN_INTERVAL: Duration = Duration::from_millis(1000);
/// Trackpads emit bursts of horizontal wheel notches; one page per burst.
pub const WHEEL_PAGE_DEBOUNCE: Duration = Duration::from_millis(220);
pub const WM_MOUSELEAVE: u32 = 0x02A3;
pub const WM_MOUSEHWHEEL: u32 = 0x020E;
pub const MK_SHIFT: usize = 0x0004;
/// `WH_MOUSE_LL` wheel route for island windows (posted by `dock::mouse_wheel_hook`
/// with the same payload as the dock's own route), so wheel input reaches the
/// `WS_EX_NOACTIVATE` island even when "scroll inactive windows" is off.
pub const WM_APP_ISLAND_WHEEL_ROUTE: u32 =
    windows_sys::Win32::UI::WindowsAndMessaging::WM_APP + 0x20;

pub const TIMER_VISIBILITY: usize = 1;
/// 1 s tick, armed only while the visible page is time-sensitive (seconds clock,
/// running stopwatch/countdown/focus) or the detail card is expanded. Everything
/// else follows the dock's own 2 s widget tick through `DynamicIslandManager::tick`.
pub const TIMER_WIDGETS: usize = 2;
pub const TIMER_ANIM: usize = 3;
pub const TIMER_HIDE_ANIM: usize = 4;
/// One-shot: expires the active HUD / notification overlay.
pub const TIMER_OVERLAY: usize = 5;
/// One-shot: hover-to-expand delay (`DynamicIslandHoverDelayMs`).
pub const TIMER_HOVER_EXPAND: usize = 6;
/// One-shot: auto-collapse after the pointer left (`DynamicIslandAutoCloseSecs`).
pub const TIMER_AUTO_CLOSE: usize = 7;
/// 15 Hz waveform, armed only while a visible waveform slot has a playing session.
pub const TIMER_WAVEFORM: usize = 8;
/// Short "gulp" bounce after files were dropped on the island.
pub const TIMER_GULP: usize = 9;
/// Advances both the entrance fade and the expand/collapse morph.
pub const TIMER_TRANSITION: usize = 10;

pub const WAVEFORM_INTERVAL_MS: u32 = 66;
/// Minimal (slim resting) capsule geometry.
pub const MINIMAL_HEIGHT_DIPS: f32 = 30.0;
pub const MINIMAL_MIN_WIDTH_DIPS: f32 = 120.0;
pub const MINIMAL_MAX_WIDTH_DIPS: f32 = 340.0;
/// Overlay capsule sizes `(width, height)` in DIPs.
pub const HUD_OVERLAY_SIZE: (f32, f32) = (320.0, 50.0);
pub const NOTIFICATION_OVERLAY_SIZE: (f32, f32) = (380.0, 66.0);
/// `Closed` idle mode: a pointer this close to the monitor top reveals the island.
pub const EDGE_REVEAL_DIPS: f32 = 6.0;
/// The owner island polls HUD / notifications / privacy at most this often.
pub const SERVICES_POLL_INTERVAL: Duration = Duration::from_millis(250);
/// Auto-hide close delay once the pointer leaves the island (matches dock `AUTOHIDE_DELAY_MS`).
pub const AUTO_HIDE_CLOSE_MS: u32 = 400;
/// Collapse delay for an unexpanded hover-reveal in Minimal/Closed idle mode.
pub const REVEAL_CLOSE_MS: u32 = 600;

/// Computes how long to wait after pointer exit before collapsing `expanded` / `revealed`.
pub fn compute_auto_close_delay_ms(
    pinned: bool,
    flyout_open: bool,
    auto_hide: bool,
    revealed: bool,
    expanded: bool,
    auto_close_secs: u32,
) -> Option<u32> {
    if pinned || flyout_open || (!revealed && !expanded) {
        return None;
    }
    if auto_hide {
        return Some(AUTO_HIDE_CLOSE_MS);
    }
    if !expanded {
        return Some(REVEAL_CLOSE_MS);
    }
    if auto_close_secs == 0 {
        revealed.then_some(REVEAL_CLOSE_MS)
    } else {
        Some(auto_close_secs.saturating_mul(1000))
    }
}
/// An expiring overlay under the pointer is checked again after this delay.
pub const OVERLAY_HOVER_RECHECK_MS: u32 = 800;
pub const GULP_DURATION_SECS: f32 = 0.32;
pub const GULP_SCALE: f32 = 0.08;
pub const MORPH_DURATION_SECS: f32 = 0.20;
pub const CLOSE_AFTER_MORPH_MS: u32 = (MORPH_DURATION_SECS * 1000.0) as u32 + 24;
/// Lower-priority overlays waiting behind the active one.
pub const MAX_QUEUED_OVERLAYS: usize = 4;
pub const WM_DROPFILES: u32 = 0x0233;
/// Manager key of the single follow-mouse island (never a device name).
pub const FOLLOW_MOUSE_KEY: &str = "*follow-mouse";
/// Minimum pointer travel (in DIPs) before a press becomes an island move instead of a click.
pub const ISLAND_MOVE_THRESHOLD_DIPS: f32 = 9.0;

/// The island's default order is the registry's catalog order, not a second
/// hand-maintained list: adding a catalog widget makes it appear automatically.
pub const fn catalog_widget_count() -> usize {
    let mut count = 0;
    let mut i = 0;
    while i < registry::BUILTINS.len() {
        if registry::BUILTINS[i].catalog {
            count += 1;
        }
        i += 1;
    }
    count
}

pub const fn build_default_widget_order() -> [&'static str; catalog_widget_count()] {
    let mut order = [""; catalog_widget_count()];
    let mut i = 0;
    let mut j = 0;
    while i < registry::BUILTINS.len() {
        if registry::BUILTINS[i].catalog {
            order[j] = registry::BUILTINS[i].id;
            j += 1;
        }
        i += 1;
    }
    order
}

pub const DEFAULT_WIDGET_ORDER_ARRAY: [&str; catalog_widget_count()] = build_default_widget_order();
pub const DEFAULT_WIDGET_ORDER: &[&str] = &DEFAULT_WIDGET_ORDER_ARRAY;

use opentaskbar_core::wide;

pub fn loword_i16(v: isize) -> f32 {
    (v as u32 & 0xffff) as i16 as f32
}

pub fn hiword_i16(v: isize) -> f32 {
    ((v as u32 >> 16) & 0xffff) as i16 as f32
}

/// Island-local rectangle in DIPs: `(left, top, right, bottom)`.
pub type DipRect = (f32, f32, f32, f32);

pub fn rect_contains(rect: DipRect, x: f32, y: f32) -> bool {
    (rect.0..=rect.2).contains(&x) && (rect.1..=rect.3).contains(&y)
}

/// Returns `true` while any dock or Dynamic Island modal flyout is pumping a
/// nested Win32 message loop on this UI thread.
pub fn is_modal_flyout_active() -> bool {
    MODAL_FLYOUT_DEPTH.with(std::cell::Cell::get) > 0
}

/// RAII guard that tracks active modal flyouts on the UI thread so timers and
/// cross-window callbacks never alias `&mut WidgetRuntime` or `&mut DynamicIslandWindow`.
pub struct ModalFlyoutGuard {
    pub(crate) _private: (),
}

impl ModalFlyoutGuard {
    pub(crate) fn enter() -> Self {
        MODAL_FLYOUT_DEPTH.with(|depth| depth.set(depth.get().saturating_add(1)));
        Self { _private: () }
    }
}

impl Drop for ModalFlyoutGuard {
    fn drop(&mut self) {
        MODAL_FLYOUT_DEPTH.with(|depth| {
            let next = depth.get().saturating_sub(1);
            depth.set(next);
            // The outermost guard released: every modal flyout on this UI thread
            // just closed. Drop the flyout's transient cover bitmaps and give back
            // its D2D/DComp/GDI working-set pages (throttled, so nested or bursty
            // closes cannot trim-thrash).
            if next == 0 {
                crate::design::d2d::release_transient_covers();
                crate::dock::maybe_trim_working_set();
            }
        });
    }
}

/// RAII re-entrancy guard for `island_wnd_proc` (mirrors `DockWndProcGuard`).
pub struct IslandWndProcGuard {
    pub(crate) _private: (),
}

impl IslandWndProcGuard {
    pub(crate) fn try_enter() -> Option<Self> {
        IN_ISLAND_WNDPROC.with(|active| {
            if active.replace(true) {
                None
            } else {
                Some(Self { _private: () })
            }
        })
    }
}

impl Drop for IslandWndProcGuard {
    fn drop(&mut self) {
        IN_ISLAND_WNDPROC.with(|active| active.set(false));
    }
}

/// Re-bases a slide offset across a viewport width change so `prev_page` starts
/// at the same visual drag delta (`0.0` when resting) in the new viewport metric.
pub fn rebase_slide_offset(
    slide_offset_px: f32,
    prev_page: usize,
    prev_vp_px: f32,
    new_vp_px: f32,
) -> f32 {
    let drag_delta = slide_offset_px + (prev_page as f32) * prev_vp_px;
    -(prev_page as f32) * new_vp_px + drag_delta
}

/// Non-owning handle to the dock's single `WidgetRuntime`.
///
/// The dock keeps its runtime in a `Box` (stable heap address) for as long as its
/// `DynamicIslandManager` lives and drops the manager first; dock and islands run on the
/// same UI thread. Re-entrant modal flyout loops are guarded by `ModalFlyoutGuard` and
/// `IslandWndProcGuard` so no timer or callback aliases `&mut WidgetRuntime` while a
/// flyout holds it.
#[derive(Clone, Copy)]
pub struct SharedRuntime(pub std::ptr::NonNull<WidgetRuntime>);

impl SharedRuntime {
    /// # Safety
    /// `runtime` must stay at the same address and outlive every island that receives
    /// this handle, and must only be used from the thread that owns those windows.
    pub unsafe fn new(runtime: &mut WidgetRuntime) -> Self {
        Self(std::ptr::NonNull::from(runtime))
    }

    pub(crate) fn get(&mut self) -> &mut WidgetRuntime {
        // SAFETY: guaranteed by the `SharedRuntime::new` contract (single UI thread,
        // runtime outlives the islands).
        unsafe { self.0.as_mut() }
    }
}

/// Saved island position: offset of the capsule's top-left from its monitor's
/// top-left, in DIPs. DIPs keep the drop position stable when the monitor DPI
/// changes; the monitor itself is stored alongside this in settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IslandPositionOffset {
    pub dx_dips: f32,
    pub dy_dips: f32,
}

impl IslandPositionOffset {
    pub fn new(dx_dips: f32, dy_dips: f32) -> Self {
        Self { dx_dips, dy_dips }
    }

    pub fn is_finite(self) -> bool {
        self.dx_dips.is_finite() && self.dy_dips.is_finite()
    }
}

/// Single source of truth for the island's window origin. `win_w`/`win_h` are
/// physical pixels; the saved offset (when present) is relative to the monitor
/// in DIPs. Without a saved position the island stays top-centered, as before.
/// Negative virtual-desktop monitor origins are handled by clamping against
/// the monitor's signed edges rather than against zero.
pub fn island_window_origin(
    monitor: &MonitorInfo,
    win_w: i32,
    win_h: i32,
    saved_offset: Option<IslandPositionOffset>,
) -> (i32, i32) {
    let dpi = monitor.dpi_scale.max(0.5);
    let (x, y) = match saved_offset.filter(|o| o.is_finite()) {
        Some(offset) => (
            monitor.left + (offset.dx_dips * dpi).round() as i32,
            monitor.top + (offset.dy_dips * dpi).round() as i32,
        ),
        None => (monitor.left + (monitor.width() - win_w) / 2, monitor.top),
    };
    // Keep the whole window inside the monitor (its work area is a subset of
    // this rect). `max` guards tiny monitors where the window is larger than
    // the display: the origin still lands on the monitor's top-left.
    (
        x.clamp(monitor.left, (monitor.right - win_w).max(monitor.left)),
        y.clamp(monitor.top, (monitor.bottom - win_h).max(monitor.top)),
    )
}

/// Resolve the settings editor's normalized horizontal position, falling back
/// to the legacy freely dragged DIP offset when no ratio is saved.
pub(crate) fn island_settings_origin(
    monitor: &MonitorInfo,
    win_w: i32,
    win_h: i32,
    settings: &DockSettings,
    key: &str,
) -> (i32, i32) {
    let saved = settings
        .dynamic_island_custom_position(key)
        .map(|(_, dx, dy)| IslandPositionOffset::new(dx, dy));
    let (x, y) = island_window_origin(monitor, win_w, win_h, saved);
    let x = settings
        .dynamic_island_horizontal_ratio(key)
        .map_or(x, |ratio| {
            monitor.left + ((monitor.width() - win_w).max(0) as f32 * ratio).round() as i32
        });
    (x, y)
}

/// Whether a pointer travel passed the move threshold on either axis.
pub fn island_move_threshold_reached(dx: i32, dy: i32, threshold_px: i32) -> bool {
    dx.abs() >= threshold_px.max(1) || dy.abs() >= threshold_px.max(1)
}

/// Offset (DIPs) of a window origin from a monitor's top-left, used when the
/// island is dropped on a possibly different monitor.
pub fn island_move_offset_dips(origin: (i32, i32), monitor: &MonitorInfo) -> (f32, f32) {
    let dpi = monitor.dpi_scale.max(0.5);
    (
        (origin.0 - monitor.left) as f32 / dpi,
        (origin.1 - monitor.top) as f32 / dpi,
    )
}

/// Pure monitor hit test used while dragging: first monitor whose signed rect
/// contains the point, in enumeration order.
pub fn island_monitor_at_point(monitors: &[MonitorInfo], x: i32, y: i32) -> Option<&MonitorInfo> {
    monitors
        .iter()
        .find(|m| x >= m.left && x < m.right && y >= m.top && y < m.bottom)
}

/// Screen anchor for an island flyout. Flyouts open with `FlyoutEdge::Top`
/// (downward from the anchor), so the anchor sits a small gap below the
/// island's *visible* bottom edge, horizontally centered on the island.
/// The rect comes from `visible_island_rect()`, so a dragged island keeps its
/// flyout attached instead of falling back to the monitor's top-center.
pub fn island_flyout_anchor(
    island_left: i32,
    island_width: i32,
    island_bottom_y: i32,
    dpi: f32,
) -> (i32, i32) {
    let x = island_left + island_width / 2;
    let y = island_bottom_y + (FLYOUT_GAP_DIPS * dpi.max(0.5)).round() as i32;
    (x, y)
}

/// Returns whether `widget_id` is enabled and placed on at least one connected display.
pub fn is_widget_placed_on_connected_display(
    settings: &DockSettings,
    widget_id: &str,
    monitors: &[MonitorInfo],
) -> bool {
    // A disabled island must not suppress widgets in the dock.
    if !settings.dynamic_island_enable {
        return false;
    }
    // Focus Mode keeps only Clock/Focus in the island, and only when the user opted in;
    // anything else returns to the dock instead of vanishing with the island.
    if settings.focus_mode
        && (!is_focus_mode_widget(widget_id) || !settings.dynamic_island_show_focus_widgets())
    {
        return false;
    }
    if !settings.is_widget_enabled(widget_id) {
        return false;
    }
    let names: Vec<&str> = monitors.iter().map(|m| m.device_name.as_str()).collect();
    policy::is_assigned_to_any_display(&settings.dynamic_island_placements, widget_id, &names)
}

/// Returns whether Island placement allows the widget to remain visible on the dock.
pub fn is_widget_visible_on_dock(
    settings: &DockSettings,
    widget_id: &str,
    monitors: &[MonitorInfo],
) -> bool {
    settings
        .dynamic_island_placements
        .iter()
        .any(|(id, target)| {
            policy::same_widget_id(id, widget_id) && policy::placement_includes_dock(target)
        })
        || !is_widget_placed_on_connected_display(settings, widget_id, monitors)
}

/// Which transient overlay the island shows. HUDs preempt mirrored notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandOverlayKind {
    Hud,
    Notification,
}

impl IslandOverlayKind {
    pub fn priority(self) -> u8 {
        match self {
            Self::Hud => 2,
            Self::Notification => 1,
        }
    }
}

/// `true` when an incoming overlay replaces the active one right away (equal or higher
/// priority); otherwise it waits in the overlay queue.
pub fn overlay_preempts(active: Option<IslandOverlayKind>, incoming: IslandOverlayKind) -> bool {
    active.is_none_or(|kind| incoming.priority() >= kind.priority())
}

/// One transient island overlay.
#[derive(Clone, Debug, PartialEq)]
pub enum IslandOverlay {
    Hud(HudEvent),
    Notification(IslandNotification),
}

impl IslandOverlay {
    pub fn kind(&self) -> IslandOverlayKind {
        match self {
            Self::Hud(_) => IslandOverlayKind::Hud,
            Self::Notification(_) => IslandOverlayKind::Notification,
        }
    }

    /// On-screen time.
    pub fn duration_ms(&self, settings: &DockSettings) -> Option<u32> {
        match self {
            Self::Hud(event) => Some(event.duration_ms.max(500)),
            Self::Notification(_) => Some(settings.island_notifications_duration_ms()),
        }
    }

    pub(crate) fn has_progress(&self) -> bool {
        matches!(self, Self::Hud(event) if event.progress.is_some())
    }
}

/// Overlay geometry shared by the renderer and the hit tester (capsule-local DIPs).
#[derive(Clone, Debug, PartialEq)]
pub struct IslandOverlayLayout {
    pub width: f32,
    pub height: f32,
    pub icon: DipRect,
    /// Small secondary line (app name) or the HUD value / badge.
    pub subtitle: DipRect,
    pub title: DipRect,
    pub body: DipRect,
    /// HUD level bar.
    pub progress: Option<DipRect>,
    pub buttons: Vec<(IslandOverlayButton, DipRect)>,
}

/// Overlay capsule layout, narrowed to `max_width` on small monitors.
pub fn island_overlay_layout(
    kind: IslandOverlayKind,
    has_progress: bool,
    max_width: f32,
) -> IslandOverlayLayout {
    let fit = |preferred: f32| {
        if max_width.is_finite() && max_width > 200.0 {
            preferred.min(max_width)
        } else {
            preferred
        }
    };
    match kind {
        IslandOverlayKind::Hud => {
            let (width, height) = (fit(HUD_OVERLAY_SIZE.0), HUD_OVERLAY_SIZE.1);
            let text_l = 56.0;
            let text_r = (width - 18.0).max(text_l + 40.0);
            let (title, subtitle, progress) = if has_progress {
                let value_l = (text_r - 52.0).max(text_l + 20.0);
                (
                    (text_l, 6.0, value_l, 26.0),
                    (value_l, 6.0, text_r, 26.0),
                    Some((text_l, 31.0, text_r, 37.0)),
                )
            } else {
                (
                    (text_l, 6.0, text_r, 25.0),
                    (text_l, 26.0, text_r, 43.0),
                    None,
                )
            };
            IslandOverlayLayout {
                width,
                height,
                icon: (14.0, 9.0, 46.0, 41.0),
                subtitle,
                title,
                body: subtitle,
                progress,
                buttons: Vec::new(),
            }
        }
        IslandOverlayKind::Notification => {
            let (width, height) = (
                fit(NOTIFICATION_OVERLAY_SIZE.0),
                NOTIFICATION_OVERLAY_SIZE.1,
            );
            let text_l = 60.0;
            let text_r = (width - 44.0).max(text_l + 40.0);
            let dismiss = (width - 38.0, 10.0, width - 14.0, 34.0);
            IslandOverlayLayout {
                width,
                height,
                icon: (14.0, 15.0, 50.0, 51.0),
                subtitle: (text_l, 7.0, text_r, 21.0),
                title: (text_l, 21.0, text_r, 40.0),
                body: (text_l, 40.0, (width - 18.0).max(text_l + 40.0), 58.0),
                progress: None,
                buttons: vec![(IslandOverlayButton::Dismiss, dismiss)],
            }
        }
    }
}

/// N6: the album-art square at the leading edge of a Media chip (`dcomp` draws it at
/// `x = 7 DIP`, `min(28, h - 8)` DIP wide). A click there cycles the SMTC session.
pub fn media_album_art_hit(widget_id: &str, rel_x: f32, chip_h: f32) -> bool {
    if registry::canonical_widget_id(widget_id) != "media" {
        return false;
    }
    let art = 28.0_f32.min(chip_h - 8.0).max(20.0);
    (3.0..=art + 10.0).contains(&rel_x)
}

/// Cycles the active SMTC media session off the UI thread (`cycle_media_session` joins a
/// cross-process WinRT call).
pub fn cycle_media_session_async() {
    let spawned = std::thread::Builder::new()
        .name("opentaskbar-media-cycle".to_owned())
        .spawn(|| {
            let _ = widgets::media_ext::cycle_media_session();
        });
    if let Err(err) = spawned {
        opentaskbar_core::log::warn(format!("Media session cycle spawn failed: {err}"));
    }
}

/// Minimal capsule width for its line of text (`None` = bare slim line).
pub fn minimal_width_for(text: Option<&str>, side_reserve_dips: f32) -> f32 {
    let text_w = text.map_or(0.0, |t| t.chars().count().min(64) as f32 * 6.6);
    let side = if side_reserve_dips.is_finite() {
        side_reserve_dips.max(0.0)
    } else {
        0.0
    };
    (text_w + 2.0 * (side + 18.0)).clamp(MINIMAL_MIN_WIDTH_DIPS, MINIMAL_MAX_WIDTH_DIPS)
}

/// Page index after `delta` steps with wrap-around (`Ctrl+Left` / `Ctrl+Right`).
pub fn cycle_page_index(current: usize, count: usize, delta: isize) -> usize {
    if count == 0 {
        return 0;
    }
    let count = count as isize;
    (current as isize + delta).rem_euclid(count) as usize
}

/// `Ctrl+1..9`: virtual key `'1'..='9'` to a zero-based page index.
pub fn ctrl_digit_page(vk: u16) -> Option<usize> {
    (u16::from(b'1')..=u16::from(b'9'))
        .contains(&vk)
        .then(|| usize::from(vk - u16::from(b'1')))
}

pub fn truncate_line(text: &str, max_chars: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}

/// Localized string with an English fallback while a catalog lacks the key.
pub fn localized_or(key: &str, fallback: &str) -> String {
    let text = loc::t(key);
    if text == key || text.trim().is_empty() {
        fallback.to_owned()
    } else {
        text
    }
}

pub fn cursor_pos() -> Option<POINT> {
    let mut pt = POINT { x: 0, y: 0 };
    // SAFETY: `pt` is a valid out pointer.
    (unsafe { GetCursorPos(&mut pt) } != 0).then_some(pt)
}

/// `HMONITOR` (as `usize`) under the cursor, `0` when unknown.
pub fn cursor_monitor_handle() -> usize {
    cursor_pos().map_or(0, |pt| {
        // SAFETY: plain value query.
        unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) as usize }
    })
}

/// Brings a notification window to the foreground (restores it if minimized).
pub fn focus_target_window(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let target = hwnd as HWND;
    // SAFETY: value queries / show on a validated top-level window handle.
    unsafe {
        if IsWindow(target) == 0 {
            return;
        }
        if IsIconic(target) != 0 {
            ShowWindow(target, SW_RESTORE);
        }
    }
    crate::dock::restore_app_foreground(hwnd as usize, 0);
}

/// Expanded detail card geometry shared by the renderer and the hit tester.
#[derive(Clone, Debug, PartialEq)]
pub struct IslandDetailLayout {
    pub panel: DipRect,
    pub title: DipRect,
    pub headline: DipRect,
    pub subtitle: DipRect,
    pub rows: Vec<DipRect>,
    pub buttons: Vec<DipRect>,
}

/// Cycles an optional keyboard-focused control index forward or backward across `0..count`.
pub fn island_key_cycle_index(
    current: Option<usize>,
    count: usize,
    backwards: bool,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(match (current, backwards) {
        (None, false) => 0,
        (None, true) => count - 1,
        (Some(i), false) => (i + 1) % count,
        (Some(i), true) => {
            if i == 0 {
                count - 1
            } else {
                i - 1
            }
        }
    })
}

/// `[title / bold headline / subtitle | up to 4 stat rows]` above a row of buttons.
pub fn island_detail_layout(
    width_dips: f32,
    header_h: f32,
    total_h: f32,
    rows: usize,
    buttons: usize,
) -> IslandDetailLayout {
    let width = if width_dips.is_finite() {
        width_dips.max(80.0)
    } else {
        island_geo::EXPANDED_PREFERRED_MIN_DIPS
    };
    let px = island_geo::DETAILS_PADDING_X_DIPS;
    let top = header_h + island_geo::DETAILS_PADDING_TOP_DIPS;
    let bottom = (total_h - island_geo::DETAILS_PADDING_BOTTOM_DIPS).max(top + 40.0);
    let panel = (px, top, (width - px).max(px + 40.0), bottom);
    let inner_l = panel.0 + 14.0;
    let inner_r = (panel.2 - 14.0).max(inner_l + 20.0);
    let inner_t = panel.1 + 12.0;
    let inner_b = (panel.3 - 12.0).max(inner_t + 20.0);
    let inner_w = inner_r - inner_l;

    let rows = rows.min(4);
    let buttons = buttons.min(4);
    let btn_h = 28.0;
    let gap = 8.0;
    let mut button_rects = Vec::with_capacity(buttons);
    let content_b = if buttons > 0 {
        // Wrap buttons into 2 rows when a single row at 40 DIP min width would overflow inner_w.
        let single_row_min = buttons as f32 * 40.0 + gap * buttons.saturating_sub(1) as f32;
        if buttons > 2 && single_row_min > inner_w {
            let cols = buttons.div_ceil(2);
            let btn_rows = 2usize;
            let total_btn_h = btn_rows as f32 * btn_h + gap;
            let start_top = (inner_b - total_btn_h).max(inner_t + 10.0);
            let bw = ((inner_w - gap * cols.saturating_sub(1) as f32) / cols as f32).max(1.0);
            for i in 0..buttons {
                let r = i / cols;
                let c = i % cols;
                let x = inner_l + c as f32 * (bw + gap);
                let y = start_top + r as f32 * (btn_h + gap);
                button_rects.push((x, y, (x + bw).min(inner_r), (y + btn_h).min(inner_b)));
            }
            (start_top - 10.0).max(inner_t + 10.0)
        } else {
            let btn_top = (inner_b - btn_h).max(inner_t + 10.0);
            let bw = ((inner_w - gap * buttons.saturating_sub(1) as f32) / buttons as f32)
                .clamp(1.0, 150.0);
            let mut x = inner_l;
            for _ in 0..buttons {
                button_rects.push((
                    x,
                    btn_top,
                    (x + bw).min(inner_r),
                    (btn_top + btn_h).min(inner_b),
                ));
                x += bw + gap;
            }
            (btn_top - 10.0).max(inner_t + 10.0)
        }
    } else {
        inner_b
    };

    // Below 360 DIP, stack title/headline/subtitle above full-width stat rows so the right
    // column never collapses on narrow / high-DPI monitors.
    let single_column = width < 360.0 || inner_w < 260.0;
    let left_w = if rows > 0 && !single_column {
        (inner_w * 0.38).clamp(120.0, 220.0).min(inner_w)
    } else {
        inner_w
    };
    let title = (
        inner_l,
        inner_t,
        inner_l + left_w,
        (inner_t + 16.0).min(content_b),
    );
    let headline = (
        inner_l,
        (inner_t + 18.0).min(content_b),
        inner_l + left_w,
        (inner_t + 48.0).min(content_b),
    );
    let subtitle_t = (inner_t + 50.0).min(content_b);
    let subtitle = (
        inner_l,
        subtitle_t,
        inner_l + left_w,
        (inner_t + 68.0).min(content_b).max(subtitle_t),
    );
    let mut row_rects = Vec::with_capacity(rows);
    if rows > 0 {
        if single_column {
            let rows_top = (subtitle.3 + 6.0).min(content_b);
            let avail_h = (content_b - rows_top).max(rows as f32 * 10.0);
            let row_h = (avail_h / rows as f32).clamp(10.0, 26.0);
            for i in 0..rows {
                let t = rows_top + i as f32 * row_h;
                let b = (t + row_h - 2.0).min(content_b).max(t);
                row_rects.push((inner_l, t, inner_r, b));
            }
        } else {
            let col_l = (inner_l + left_w + 18.0).min(inner_r - 10.0);
            let row_h = ((content_b - inner_t) / rows as f32).clamp(18.0, 30.0);
            for i in 0..rows {
                let t = inner_t + i as f32 * row_h;
                row_rects.push((col_l, t, inner_r, (t + row_h - 2.0).min(content_b).max(t)));
            }
        }
    }
    IslandDetailLayout {
        panel,
        title,
        headline,
        subtitle,
        rows: row_rects,
        buttons: button_rects,
    }
}

/// Hover/press sub-zone inside a chip, mirroring the dock (`media` transport buttons,
/// Quick Settings toggles, timer play/pause).
pub fn chip_sub_zone(widget_id: &str, rel_x: f32, width: f32) -> Option<u8> {
    match registry::canonical_widget_id(widget_id) {
        "media" => {
            let controls_l = width - 116.0;
            if rel_x < controls_l {
                None
            } else if rel_x < controls_l + 26.0 {
                Some(0)
            } else if rel_x < controls_l + 55.0 {
                Some(1)
            } else if rel_x < controls_l + 82.0 {
                Some(2)
            } else {
                Some(3)
            }
        }
        "quicksettings" => Some(crate::dock::layout::quick_settings_zone(rel_x, width)),
        "focus" | "stopwatch" | "countdown" => Some(u8::from(rel_x >= width - 36.0)),
        _ => None,
    }
}

/// Whether a chip must refresh every second (seconds clock, running timers).
pub fn chip_is_time_sensitive(spec: &WidgetChipSpec, settings: &DockSettings) -> bool {
    match spec {
        WidgetChipSpec::Timed { running, .. } => *running,
        WidgetChipSpec::Clock { .. } => settings.clock_show_seconds,
        _ => false,
    }
}

/// Custom island colour from `DynamicIslandBackgroundColor` (`#RRGGBB` / `#AARRGGBB`).
pub fn custom_island_rgb(settings: &DockSettings) -> Option<Rgb> {
    settings
        .dynamic_island_background_hex()
        .and_then(design::parse_hex_rgb)
        .or_else(|| {
            settings
                .dynamic_island_background_color
                .as_deref()
                .and_then(design::parse_hex_rgb)
        })
}

/// `(glass tint, rim)` for the island. `UseTheme` follows the active theme surface
/// (`DockMaterial`/`DockBorderMaterial`, then `WidgetIsland`/`WidgetIslandStroke`);
/// otherwise the custom background colour tints the glass.
pub fn island_theme_tint(settings: &DockSettings) -> (Option<Rgb>, Option<Rgb>) {
    if settings.dynamic_island_use_theme {
        let (tint, rim) = design::theme::theme_surface_tint("DockMaterial", "DockBorderMaterial");
        if tint.is_some() && rim.is_some() {
            return (tint, rim);
        }
        let (island_tint, island_rim) =
            design::theme::theme_surface_tint("WidgetIsland", "WidgetIslandStroke");
        (tint.or(island_tint), rim.or(island_rim))
    } else {
        (custom_island_rgb(settings), None)
    }
}

/// Solid / glass-fallback fill colour of the island capsule.
pub fn island_fill_rgb(settings: &DockSettings, is_dark: bool) -> Rgb {
    let neutral = if is_dark {
        (0x2b, 0x2b, 0x30)
    } else {
        (0xf7, 0xf7, 0xfa)
    };
    if settings.dynamic_island_use_theme {
        island_theme_tint(settings)
            .0
            .unwrap_or_else(|| design::active_palette(is_dark).dock_pill)
    } else {
        custom_island_rgb(settings).unwrap_or(neutral)
    }
}

/// A single line of the 246px details panel (`WidgetChipDetails` / `GetDetails()`).
#[derive(Clone, Debug, PartialEq)]
pub struct DetailLine {
    pub label: String,
    pub value: String,
    pub accent: bool,
}

impl DetailLine {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            accent: false,
        }
    }

    pub fn accent(mut self) -> Self {
        self.accent = true;
        self
    }
}

/// Per-widget details provider result (`GetDetails()` on TimedWidgetTile / Clock / etc.).
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetDetails {
    pub widget_id: String,
    pub title: String,
    pub lines: Vec<DetailLine>,
}

impl WidgetDetails {
    pub fn new(widget_id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            widget_id: widget_id.into(),
            title: title.into(),
            lines: Vec::new(),
        }
    }

    pub fn line(mut self, label: impl Into<String>, value: impl Into<String>) -> Self {
        self.lines.push(DetailLine::new(label, value));
        self
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }
}

/// Global input pre-process outcome. `Consumed` means the dock must not forward
/// the key to the focused widget or the shell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputDisposition {
    PassThrough,
    Consumed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IslandInput {
    Escape,
    Left,
    Right,
    Other,
}

/// Island page specification: collapsed chip width and optional expanded width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageWidth {
    pub collapsed: f32,
    pub expanded: f32,
}

pub const STANDARD_PAGE: PageWidth = PageWidth {
    collapsed: 168.0,
    expanded: island_geo::EXPANDED_PREFERRED_MIN_DIPS,
};
pub const TIMED_PAGE: PageWidth = PageWidth {
    collapsed: 196.0,
    expanded: island_geo::EXPANDED_PREFERRED_MIN_DIPS,
};
pub const MEDIA_PAGE: PageWidth = PageWidth {
    collapsed: 314.0,
    expanded: 560.0,
};
