//! Transient, click-through visual feedback for a cross-surface widget drag.
//!
//! The ghost is deliberately independent from `DockState` and the Dynamic
//! Island renderer. It is a small layered popup owned by the current UI
//! thread, so starting a drag does not create a worker, timer, or compositor
//! surface. The widget snapshot is painted once at drag start with the same
//! chip renderers as the source surface (see
//! [`DcompEngine::render_widget_drag_bitmap`]); pointer moves only reposition
//! the already-painted window.
#![allow(clippy::borrow_as_ptr, clippy::undocumented_unsafe_blocks)]

use std::cell::RefCell;

use opentaskbar_core::settings::DockSettings;
use opentaskbar_core::wide;
use opentaskbar_design as design;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION, MONITOR_DEFAULTTONEAREST, MonitorFromPoint,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetWindowRect, HTTRANSPARENT, HWND_TOPMOST,
    IsWindowVisible, MA_NOACTIVATE, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
    SetWindowPos, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WM_MOUSEACTIVATE, WM_NCHITTEST,
    WM_SETCURSOR, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP,
};

use super::dcomp::{ChipSkin, DcompEngine, WidgetChipSpec};
use crate::widgets::island_system::SystemPill;

const CLASS_NAME: &str = "OpenTaskBarWidgetDragGhost";
/// The snapshot is presented opaque so the source widget's colours, theme
/// surface and text keep their exact values over any backdrop.
const SURFACE_ALPHA: u8 = 255;

thread_local! {
    static GHOST: RefCell<Option<WidgetDragGhost>> = const { RefCell::new(None) };
}

/// What the ghost depicts for a dragged widget.
#[derive(Clone)]
pub(crate) enum WidgetGhostContent {
    /// The chip painter used by the Dock (horizontal or side strip) and the Island.
    Chip {
        spec: WidgetChipSpec,
        vertical: bool,
    },
    /// The Island's compact System & Controls capsule.
    SystemPill(SystemPill),
}

/// Everything needed to repaint the dragged widget at another monitor DPI.
#[derive(Clone)]
pub(crate) struct WidgetGhostFrame {
    pub(crate) widget_id: String,
    pub(crate) grab_offset_dips: (f32, f32),
    pub(crate) content: WidgetGhostContent,
    /// Surface box in DIPs, before the horizontal Dock fit scale.
    pub(crate) size_dips: (f32, f32),
    /// Effective DPI of the source surface (monitor scale × user scale).
    pub(crate) dpi: f32,
    /// Raw monitor scale at the source, so another monitor's effective DPI can
    /// be derived from the same user scale.
    pub(crate) raw_dpi: f32,
    /// Horizontal Dock chip fit scale; `1.0` for the Island and vertical Docks.
    pub(crate) fit: f32,
    pub(crate) is_dark: bool,
    pub(crate) skin: ChipSkin,
    pub(crate) border_rgb: Option<design::Rgb>,
    pub(crate) border_width_dips: f32,
    /// Only the vertical chip needs the settings for its icon resolution.
    pub(crate) settings: DockSettings,
}

/// Snapshot of a cached app icon for the global cross-monitor drag popup.
/// `grab_offset_dips` is the pointer-to-icon-center offset in screen axes,
/// expressed in the source surface's effective DIPs. Keeping it with the
/// snapshot lets the popup apply the same offset after a monitor/DPI change.
#[derive(Clone)]
pub(crate) struct AppGhostFrame {
    pub(crate) icon: opentaskbar_platform::icon_cache::RawIcon,
    pub(crate) size_dips: f32,
    pub(crate) dpi: f32,
    pub(crate) raw_dpi: f32,
    pub(crate) grab_offset_dips: (f32, f32),
    pub(crate) source_hwnd: usize,
}

enum GhostFrame {
    Widget(Box<WidgetGhostFrame>),
    App(AppGhostFrame),
}

pub(crate) fn begin(point: POINT, engine: &DcompEngine, frame: WidgetGhostFrame) -> bool {
    begin_frame(point, engine, GhostFrame::Widget(Box::new(frame)))
}

fn begin_frame(point: POINT, engine: &DcompEngine, frame: GhostFrame) -> bool {
    GHOST.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return false;
        };
        if slot.is_some() {
            return false;
        }
        let Some(mut ghost) = WidgetDragGhost::create() else {
            return false;
        };
        ghost.frame = Some(frame);
        let Some((dpi, raw)) = ghost.frame_dpi() else {
            return false;
        };
        ghost.monitor_dpi = raw;
        if !ghost.render(engine, dpi) || !ghost.position(point, Some(engine)) {
            return false;
        }
        *slot = Some(ghost);
        true
    })
}

/// Only the source Dock may transfer an app preview out of its viewport.
/// Do not build a bitmap until the pointer actually leaves that viewport.
pub(crate) fn track_app(
    source: usize,
    point: POINT,
    engine: &DcompEngine,
    snapshot: impl FnOnce() -> Option<AppGhostFrame>,
) -> bool {
    let outside = !source_window_contains(source as HWND, point);
    let existing = GHOST.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return Some(false);
        };
        let ghost = slot.as_mut()?;
        if ghost.app_source_hwnd() != Some(source as HWND) {
            return Some(false);
        }
        let show = outside && ghost.position(point, Some(engine));
        ghost.set_visible(show);
        Some(show)
    });
    if let Some(visible) = existing {
        return visible;
    }
    if outside
        && let Some(frame) = snapshot()
        && begin_frame(point, engine, GhostFrame::App(frame))
    {
        set_visible(true);
        return true;
    }
    false
}

pub(crate) fn end_app(source: usize) {
    GHOST.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut()
            && slot.as_ref().and_then(WidgetDragGhost::app_source_hwnd) == Some(source as HWND)
        {
            slot.take();
        }
    });
}

/// Moves the existing ghost to a physical screen point without rebuilding its
/// bitmap, unless the pointer entered a monitor with another DPI. Returns
/// `false` when no ghost is active or the native move fails.
pub(crate) fn update(point: POINT, engine: Option<&DcompEngine>) -> bool {
    GHOST.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return false;
        };
        slot.as_mut()
            .is_some_and(|ghost| ghost.position(point, engine))
    })
}

/// Shows or hides the ghost while keeping its snapshot for the next surface.
pub(crate) fn set_visible(visible: bool) {
    GHOST.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut()
            && let Some(ghost) = slot.as_mut()
        {
            ghost.set_visible(visible);
        }
    });
}

/// Destroys the transient popup and releases its native HWND and bitmap.
pub(crate) fn end() {
    GHOST.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut() {
            slot.take();
        }
    });
}

struct WidgetDragGhost {
    hwnd: HWND,
    image: Option<super::dcomp::ChipDragBitmap>,
    size: SIZE,
    /// Raw monitor scale of the current bitmap, before the user's Dock/Island scale.
    monitor_dpi: f32,
    /// Raw scale whose repaint already failed; retried only on another monitor.
    failed_dpi: Option<f32>,
    origin: POINT,
    monitor: usize,
    frame: Option<GhostFrame>,
    visible: bool,
}

impl WidgetDragGhost {
    fn create() -> Option<Self> {
        let class_name = wide(CLASS_NAME);
        let title = wide("");
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        crate::ui::register_popup_class(CLASS_NAME, widget_drag_ghost_wnd_proc, instance, 0);
        let window = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT
                    | WS_EX_LAYERED,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        if window.is_null() {
            opentaskbar_core::log::debug("Widget drag ghost window could not be created.");
            return None;
        }
        Some(Self {
            hwnd: window,
            image: None,
            size: SIZE { cx: 1, cy: 1 },
            monitor_dpi: 0.0,
            failed_dpi: None,
            origin: POINT {
                x: i32::MIN,
                y: i32::MIN,
            },
            monitor: 0,
            frame: None,
            visible: false,
        })
    }

    fn render(&mut self, engine: &DcompEngine, surface_dpi: f32) -> bool {
        let Some(frame) = self.frame.as_ref() else {
            return false;
        };
        let image = match frame {
            GhostFrame::Widget(frame) => engine.render_widget_drag_bitmap(frame, surface_dpi).ok(),
            GhostFrame::App(frame) => {
                let size = (frame.size_dips.max(1.0) * surface_dpi.max(0.5))
                    .ceil()
                    .max(1.0) as u32;
                engine.render_app_drag_bitmap(&frame.icon, size).ok()
            }
        };
        let Some(image) = image else {
            return false;
        };
        let (width, height) = image.size();
        let size = SIZE {
            cx: width.min(i32::MAX as u32) as i32,
            cy: height.min(i32::MAX as u32) as i32,
        };
        // Present first: a failed upload must keep the previous bitmap/size
        // pair so the window never resizes around stale content.
        if !self.present(&image, size) {
            return false;
        }
        self.image = Some(image);
        self.size = size;
        self.origin = POINT {
            x: i32::MIN,
            y: i32::MIN,
        };
        true
    }

    fn set_visible(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        unsafe {
            ShowWindow(self.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }

    fn present(&self, image: &super::dcomp::ChipDragBitmap, size: SIZE) -> bool {
        let source = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: SURFACE_ALPHA,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: the DIB DC and its selected bitmap are owned by `image` and
        // stay alive for this call; `size` is their exact pixel size.
        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                std::ptr::null_mut(),
                std::ptr::null(),
                &size,
                image.hdc(),
                &source,
                0,
                &blend,
                ULW_ALPHA,
            ) != 0
        }
    }

    fn position(&mut self, point: POINT, engine: Option<&DcompEngine>) -> bool {
        // SAFETY: physical desktop coordinates, no retained monitor reference.
        let monitor = unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST) } as usize;
        if monitor != 0 && monitor != self.monitor {
            match decide_monitor_dpi(
                self.monitor_dpi,
                self.failed_dpi,
                monitor_dpi_raw(monitor),
                engine.is_some(),
                self.frame_dpi().is_some(),
            ) {
                MonitorDpiDecision::KeepUnmarked => {}
                MonitorDpiDecision::MarkSame => self.monitor = monitor,
                MonitorDpiDecision::Reframe(raw) => {
                    if let Some(engine) = engine
                        && let Some((frame_dpi, frame_raw_dpi)) = self.frame_dpi()
                    {
                        let surface_dpi = raw * (frame_dpi / frame_raw_dpi.max(0.01));
                        if self.render(engine, surface_dpi) {
                            self.monitor_dpi = raw;
                            self.failed_dpi = None;
                        } else {
                            self.failed_dpi = Some(raw);
                        }
                    }
                    self.monitor = monitor;
                }
            }
        }

        // A layered popup can span two displays. Clamping its rectangle to
        // either monitor would jump by a full icon at the shared edge.
        let (offset_x, offset_y) = self.frame_offset_px();
        let origin = POINT {
            x: point
                .x
                .saturating_sub(self.size.cx / 2)
                .saturating_sub(offset_x),
            y: point
                .y
                .saturating_sub(self.size.cy / 2)
                .saturating_sub(offset_y),
        };
        if origin.x == self.origin.x && origin.y == self.origin.y {
            return true;
        }
        // SAFETY: the popup belongs to this thread; the size is its bitmap's.
        let moved = unsafe {
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                origin.x,
                origin.y,
                self.size.cx,
                self.size.cy,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            ) != 0
        };
        if moved {
            self.origin = origin;
        }
        moved
    }

    fn frame_dpi(&self) -> Option<(f32, f32)> {
        self.frame.as_ref().map(|frame| match frame {
            GhostFrame::Widget(frame) => (frame.dpi, frame.raw_dpi),
            GhostFrame::App(frame) => (frame.dpi, frame.raw_dpi),
        })
    }

    fn frame_offset_px(&self) -> (i32, i32) {
        let offset = match self.frame.as_ref() {
            Some(GhostFrame::Widget(frame)) => frame.grab_offset_dips,
            Some(GhostFrame::App(frame)) => frame.grab_offset_dips,
            None => return (0, 0),
        };
        let Some((dpi, raw)) = self.frame_dpi() else {
            return (0, 0);
        };
        let effective_dpi = self.monitor_dpi * dpi / raw.max(0.01);
        (
            (offset.0 * effective_dpi).round() as i32,
            (offset.1 * effective_dpi).round() as i32,
        )
    }

    fn app_source_hwnd(&self) -> Option<HWND> {
        match self.frame.as_ref() {
            Some(GhostFrame::App(frame)) if frame.source_hwnd != 0 => {
                Some(frame.source_hwnd as HWND)
            }
            _ => None,
        }
    }
}

impl Drop for WidgetDragGhost {
    fn drop(&mut self) {
        self.image = None;
        if !self.hwnd.is_null() {
            unsafe {
                DestroyWindow(self.hwnd);
            }
            self.hwnd = std::ptr::null_mut();
        }
    }
}

/// Queries a monitor's effective DPI (`None` when the query fails).
fn monitor_dpi_raw(monitor: usize) -> Option<u32> {
    let (mut x, mut y) = (0, 0);
    // SAFETY: the monitor is live and both DPI outputs are local.
    let status =
        unsafe { GetDpiForMonitor(monitor as _, MDT_EFFECTIVE_DPI, &raw mut x, &raw mut y) };
    (status == 0 && x > 0).then_some(x)
}

/// Outcome of a pointer move onto another monitor.
#[derive(Clone, Copy, Debug, PartialEq)]
enum MonitorDpiDecision {
    /// Leave the monitor unmarked so a later move retries the query or repaint.
    KeepUnmarked,
    /// The new monitor matches the current bitmap scale; mark it.
    MarkSame,
    /// Repaint the bitmap at the new monitor's raw scale and then mark the monitor.
    Reframe(f32),
}

fn decide_monitor_dpi(
    current_raw_dpi: f32,
    failed_dpi: Option<f32>,
    queried_dpi: Option<u32>,
    can_render: bool,
    has_frame_dpi: bool,
) -> MonitorDpiDecision {
    // A failed DPI query must not mark the monitor, or the scale would stay
    // stale for the rest of the visit even after later queries succeed.
    let Some(raw) = queried_dpi.filter(|&x| x > 0).map(|x| x as f32 / 96.0) else {
        return MonitorDpiDecision::KeepUnmarked;
    };
    // Sub-pixel tolerance: the stored raw scale can differ from the monitor
    // query by float rounding, but real DPI steps never do.
    if (raw - current_raw_dpi).abs() <= 0.01 {
        return MonitorDpiDecision::MarkSame;
    }
    if !can_render {
        // Release path: a later move with an engine retries.
        return MonitorDpiDecision::KeepUnmarked;
    }
    if failed_dpi == Some(raw) {
        // Already failed for this monitor: keep the last good bitmap instead
        // of repainting on every pointer move.
        return MonitorDpiDecision::MarkSame;
    }
    if !has_frame_dpi {
        return MonitorDpiDecision::KeepUnmarked;
    }
    MonitorDpiDecision::Reframe(raw)
}

fn source_window_contains(hwnd: HWND, point: POINT) -> bool {
    if hwnd.is_null() || unsafe { IsWindowVisible(hwnd) == 0 } {
        return false;
    }
    let mut rect = RECT::default();
    (unsafe { GetWindowRect(hwnd, &raw mut rect) } != 0)
        && point.x >= rect.left
        && point.x < rect.right
        && point.y >= rect.top
        && point.y < rect.bottom
}

unsafe extern "system" fn widget_drag_ghost_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_SETCURSOR => 1,
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_dpi_query_leaves_the_monitor_unmarked_for_a_retry() {
        // Query failure: keep the old monitor marked so the next move queries again.
        assert_eq!(
            decide_monitor_dpi(1.5, None, None, true, true),
            MonitorDpiDecision::KeepUnmarked
        );
        // A zero DPI result is also treated as a query failure.
        assert_eq!(
            decide_monitor_dpi(1.5, None, Some(0), true, true),
            MonitorDpiDecision::KeepUnmarked
        );
        // A successful query for another scale requests a repaint at the new scale.
        assert_eq!(
            decide_monitor_dpi(1.5, None, Some(192), true, true),
            MonitorDpiDecision::Reframe(2.0)
        );
    }

    #[test]
    fn matching_dpi_and_failed_repaint_do_not_repeat_every_move() {
        assert_eq!(
            decide_monitor_dpi(1.5, None, Some(144), true, true),
            MonitorDpiDecision::MarkSame
        );
        assert_eq!(
            decide_monitor_dpi(1.5, Some(2.0), Some(192), true, true),
            MonitorDpiDecision::MarkSame
        );
        // The release path defers the switch instead of marking the monitor.
        assert_eq!(
            decide_monitor_dpi(1.5, None, Some(192), false, true),
            MonitorDpiDecision::KeepUnmarked
        );
    }

    #[test]
    fn failed_query_recovers_on_a_later_move() {
        let mut monitor = 10usize;
        let mut monitor_dpi = 1.5f32;
        let mut failed_dpi = None;

        // First visit: query failed. The monitor must remain unmarked.
        let decision = decide_monitor_dpi(monitor_dpi, failed_dpi, None, true, true);
        assert_eq!(decision, MonitorDpiDecision::KeepUnmarked);

        // Later move: the query succeeds and the ghost reframes to the new scale.
        let next = 11usize;
        let decision = decide_monitor_dpi(monitor_dpi, failed_dpi, Some(192), true, true);
        if let MonitorDpiDecision::Reframe(raw) = decision {
            monitor_dpi = raw;
            failed_dpi = None;
            monitor = next;
        }
        assert_eq!(monitor, next);
        assert_eq!(monitor_dpi, 2.0);
        assert_eq!(failed_dpi, None);
    }
}
