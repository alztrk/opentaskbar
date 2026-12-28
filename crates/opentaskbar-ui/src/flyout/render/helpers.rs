use crate::flyout::*;

/// Edge-relative `(x, y)` translation for a `FlyoutEdge` slide of `n` DIPs.
pub fn slide_offset(edge: FlyoutEdge, n: i32) -> (i32, i32) {
    match edge {
        FlyoutEdge::Bottom => (0, n),
        FlyoutEdge::Top => (0, -n),
        FlyoutEdge::Left => (-n, 0),
        FlyoutEdge::Right => (n, 0),
    }
}

/// `m:ss` caption for `FlyoutBlock::SeekSlider`.
pub fn format_clock(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}
