//! Pure placement math for native flyouts.

use opentaskbar_core::placement::{
    PlacementRequest, PlacementResult, PopupAlignment, PopupSide, ScreenRect, place_popup,
};
use opentaskbar_core::settings::DockEdge;

use super::model::{Anchor, FlyoutKind};

// ---- Pure geometry / protocol helpers ------------------------------------------

fn clamp(value: i32, min: i32, max: i32) -> i32 {
    value.clamp(min, max)
}

fn scale_px(dips: i32, dpi: u32) -> i32 {
    (f64::from(dips) * f64::from(dpi.max(1)) / 96.0).round() as i32
}

/// True when the reported window is the monitor-sized Windows 11 Start canvas
/// rather than a discrete Windows 10 popup.
#[must_use]
pub fn is_full_screen_canvas(flyout_width: i32, work_width: i32) -> bool {
    work_width > 0 && flyout_width >= work_width - 100
}

/// Vertical placement for a flyout beside a left/right dock: track the Start
/// button near the top/bottom and center it in the middle third so it never
/// clips outside the monitor's work area.
#[must_use]
pub fn side_flyout_y(anchor: Anchor, flyout_height: i32, work: Anchor, dpi: u32) -> i32 {
    let margin = scale_px(8, dpi);
    let min_y = work.top + margin;
    let max_y = max(min_y, work.bottom - flyout_height - margin);
    let work_height = work.height().max(1);
    let center = i32::midpoint(anchor.top, anchor.bottom);
    let relative = f64::from(center - work.top) / f64::from(work_height);
    let desired = if relative <= 0.33 {
        anchor.top
    } else if relative >= 0.67 {
        anchor.bottom - flyout_height
    } else {
        center - flyout_height / 2
    };
    clamp(desired, min_y, max_y)
}

fn side_flyout_alignment(anchor: Anchor, work: Anchor) -> PopupAlignment {
    let work_height = work.height().max(1);
    let center = i32::midpoint(anchor.top, anchor.bottom);
    let relative = f64::from(center - work.top) / f64::from(work_height);
    if relative <= 0.33 {
        PopupAlignment::Start
    } else if relative >= 0.67 {
        PopupAlignment::End
    } else {
        PopupAlignment::Center
    }
}

/// Geometry inputs shared by every native flyout placement path. Bundling them
/// keeps `place_dock_popup` within clippy's argument limit without weakening the
/// placement contract.
#[derive(Clone, Copy, Debug)]
struct DockPopupPlacement {
    anchor: Anchor,
    width: i32,
    height: i32,
    work: Anchor,
    edge: DockEdge,
    dpi: u32,
    gap_dips: i32,
    bottom_alignment: PopupAlignment,
}

fn place_dock_popup(placement: DockPopupPlacement) -> PlacementResult {
    let DockPopupPlacement {
        anchor,
        width,
        height,
        work,
        edge,
        dpi,
        gap_dips,
        bottom_alignment,
    } = placement;
    let margin = scale_px(8, dpi);
    let gap = scale_px(
        if edge == DockEdge::Bottom {
            gap_dips
        } else {
            12
        },
        dpi,
    );
    let work_area = ScreenRect {
        left: work.left,
        top: work.top,
        right: work.right,
        bottom: work.bottom,
    };
    let alignment = match edge {
        DockEdge::Bottom => bottom_alignment,
        DockEdge::Left | DockEdge::Right => side_flyout_alignment(anchor, work),
    };
    place_popup(PlacementRequest {
        anchor: ScreenRect {
            left: anchor.left,
            top: anchor.top,
            right: anchor.right,
            bottom: anchor.bottom,
        },
        work_area,
        popup_width: width,
        popup_height: height,
        preferred_side: PopupSide::outward_from(edge),
        alignment,
        gap,
        margin,
        flip_when_needed: false,
    })
}
pub(crate) fn visible_panel_y(
    anchor: Anchor,
    height: i32,
    work: Anchor,
    edge: DockEdge,
    dpi: u32,
) -> i32 {
    place_dock_popup(DockPopupPlacement {
        anchor,
        width: 1, // With side flipping disabled, width cannot affect the panel's y.
        height,
        work,
        edge,
        dpi,
        gap_dips: 12,
        bottom_alignment: PopupAlignment::Center,
    })
    .rect
    .top
}
/// Position the visible Start panel using the same placement rules as a discrete popup.
#[must_use]
pub(crate) fn visible_start_panel_target(
    anchor: Anchor,
    width: i32,
    height: i32,
    work: Anchor,
    edge: DockEdge,
    dpi: u32,
) -> (i32, i32) {
    let rect = place_dock_popup(DockPopupPlacement {
        anchor,
        width,
        height,
        work,
        edge,
        dpi,
        gap_dips: 12,
        bottom_alignment: PopupAlignment::Center,
    })
    .rect;
    (rect.left, rect.top)
}

/// Start host-window origin relative to the dock Start button.
///
/// `work` is the monitor work area containing the anchor, in physical pixels;
/// `flyout_width`/`flyout_height` come from `GetWindowRect`. DPI-scaled 8 px
/// margins and 12 px gaps match the other dock flyouts. The Windows 11
/// full-screen canvas stays at the work area's horizontal origin.
#[must_use]
pub fn compute_target(
    anchor: Anchor,
    flyout_width: i32,
    flyout_height: i32,
    work: Anchor,
    edge: DockEdge,
    dpi: u32,
) -> (i32, i32) {
    if is_full_screen_canvas(flyout_width, work.width()) {
        let panel_h = scale_px(724, dpi);
        let local_y = work.height() - panel_h - scale_px(12, dpi);
        let panel_y = visible_panel_y(anchor, panel_h, work, edge, dpi);
        return (work.left, panel_y - local_y);
    }
    let visible = place_dock_popup(DockPopupPlacement {
        anchor,
        width: flyout_width,
        height: flyout_height,
        work,
        edge,
        dpi,
        gap_dips: 12,
        bottom_alignment: PopupAlignment::Center,
    });
    let y = if edge == DockEdge::Bottom {
        visible.rect.top
    } else {
        side_flyout_y(anchor, flyout_height, work, dpi)
    };
    (visible.rect.left, y)
}
/// Horizontal offset of a panel inside the Windows 11 monitor-sized canvas.
#[must_use]
pub fn canvas_local_x(work_width: i32, panel_width: i32, gap: i32, left_aligned: bool) -> i32 {
    if left_aligned {
        gap
    } else {
        (work_width - panel_width) / 2
    }
}
fn max(a: i32, b: i32) -> i32 {
    a.max(b)
}
/// `ComputeSearchPosition` parity. Search uses the margin (not the larger
/// flyout gap) for its bottom-edge vertical offset and tracks the button's
/// horizontal position on a bottom dock.
#[must_use]
pub fn compute_search_target(
    anchor: Anchor,
    flyout_width: i32,
    flyout_height: i32,
    work: Anchor,
    edge: DockEdge,
    dpi: u32,
) -> (i32, i32) {
    let margin = scale_px(8, dpi);
    let placement_anchor = if edge == DockEdge::Bottom {
        Anchor {
            left: anchor.left - margin,
            right: anchor.right - margin,
            ..anchor
        }
    } else {
        anchor
    };
    let visible = place_dock_popup(DockPopupPlacement {
        anchor: placement_anchor,
        width: flyout_width,
        height: flyout_height,
        work,
        edge,
        dpi,
        gap_dips: 8,
        bottom_alignment: PopupAlignment::Start,
    });
    let y = if edge == DockEdge::Bottom {
        visible.rect.top
    } else {
        side_flyout_y(anchor, flyout_height, work, dpi)
    };
    (visible.rect.left, y)
}
/// `RepositionControlCenterAsync` parity: the panel is centered on the
/// anchor for a bottom dock, or centered vertically beside a side dock.
#[must_use]
pub fn compute_control_center_target(
    anchor: Anchor,
    flyout_width: i32,
    flyout_height: i32,
    work: Anchor,
    edge: DockEdge,
    dpi: u32,
) -> (i32, i32) {
    let visible = place_dock_popup(DockPopupPlacement {
        anchor,
        width: flyout_width,
        height: flyout_height,
        work,
        edge,
        dpi,
        gap_dips: 12,
        bottom_alignment: PopupAlignment::Center,
    });
    (visible.rect.left, visible.rect.top)
}
/// Geometry for a specific flyout kind, including Start's full-screen canvas.
#[must_use]
pub fn compute_flyout_target(
    kind: FlyoutKind,
    anchor: Anchor,
    width: i32,
    height: i32,
    work: Anchor,
    edge: DockEdge,
    dpi: u32,
) -> (i32, i32) {
    match kind {
        FlyoutKind::Start => compute_target(anchor, width, height, work, edge, dpi),
        FlyoutKind::Search => compute_search_target(anchor, width, height, work, edge, dpi),
        FlyoutKind::ControlCenter => {
            compute_control_center_target(anchor, width, height, work, edge, dpi)
        }
    }
}
/// Pure part of HWND validation; the Win32 part is [`is_valid_hwnd`].
#[must_use]
pub fn hwnd_is_usable(hwnd: usize, is_window: bool, visible: bool, cloaked: bool) -> bool {
    hwnd != 0 && is_window && visible && !cloaked
}
