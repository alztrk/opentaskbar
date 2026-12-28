//! Shared geometry for horizontal progress indicators across native surfaces.

/// Returns the visible horizontal fill span for a progress bar.
///
/// `min_fill` controls whether a value is large enough to display. Once it is,
/// `min_visible_width` preserves a readable minimum fill; both widths are
/// clamped to the available track. `reverse` fills from the right edge (RTL).
/// A NaN ratio or invalid track produces no fill, while infinite ratios clamp
/// to the corresponding endpoint.
pub fn horizontal_fill_span(
    left: f32,
    right: f32,
    ratio: f32,
    min_fill: f32,
    min_visible_width: f32,
    reverse: bool,
) -> Option<(f32, f32)> {
    let width = right - left;
    if !left.is_finite()
        || !right.is_finite()
        || !width.is_finite()
        || width <= 0.0
        || ratio.is_nan()
        || !min_fill.is_finite()
        || !min_visible_width.is_finite()
    {
        return None;
    }

    let raw_fill_width = width * ratio.clamp(0.0, 1.0);
    if raw_fill_width <= 0.0 || raw_fill_width < min_fill.max(0.0) {
        return None;
    }

    let fill_width = raw_fill_width.max(min_visible_width.max(0.0)).min(width);
    if reverse {
        Some((right - fill_width, right))
    } else {
        Some((left, (left + fill_width).min(right)))
    }
}

#[cfg(test)]
mod tests {
    use super::horizontal_fill_span;

    #[test]
    fn progress_fill_respects_direction_clamps_and_minimum_width() {
        assert_eq!(
            horizontal_fill_span(10.0, 110.0, 0.25, 1.0, 0.0, false),
            Some((10.0, 35.0))
        );
        assert_eq!(
            horizontal_fill_span(10.0, 110.0, 0.25, 1.0, 0.0, true),
            Some((85.0, 110.0))
        );
        assert_eq!(
            horizontal_fill_span(10.0, 110.0, 0.001, 1.0, 8.0, false),
            None
        );
        assert_eq!(
            horizontal_fill_span(10.0, 110.0, 0.02, 1.0, 8.0, false),
            Some((10.0, 18.0))
        );
        assert_eq!(
            horizontal_fill_span(10.0, 110.0, 0.01, 1.0, 200.0, true),
            Some((10.0, 110.0))
        );
    }

    #[test]
    fn progress_fill_handles_invalid_and_out_of_range_inputs() {
        assert_eq!(
            horizontal_fill_span(10.0, 110.0, f32::NAN, 1.0, 0.0, false),
            None
        );
        assert_eq!(
            horizontal_fill_span(110.0, 10.0, 0.5, 1.0, 0.0, false),
            None
        );
        assert_eq!(
            horizontal_fill_span(10.0, 110.0, f32::NEG_INFINITY, 1.0, 0.0, false),
            None
        );
        assert_eq!(
            horizontal_fill_span(10.0, 110.0, f32::INFINITY, 1.0, 0.0, true),
            Some((10.0, 110.0))
        );
        assert_eq!(
            horizontal_fill_span(10.0, 110.0, -0.5, 1.0, 0.0, false),
            None
        );
    }
}
