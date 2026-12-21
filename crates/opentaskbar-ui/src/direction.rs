//! Direction-aware layout primitives shared by every OpenTaskbar renderer.
//!
//! [`Direction`] is owned by [`opentaskbar_core::i18n`], which derives it from
//! the active locale or from the first strong character of user text. Renderers
//! must resolve logical edges through these helpers instead of branching on a
//! language tag: adding Hebrew, Persian or Urdu later then needs no layout
//! change.
//!
//! Physical concepts stay physical: monitor coordinates, the user's chosen dock
//! edge, window placement and pointer positions are never mirrored here.

pub use opentaskbar_core::i18n::{Direction, direction, direction_for};

/// Picks `ltr` or `rtl` for `direction`.
pub const fn pick<T: Copy>(direction: Direction, ltr: T, rtl: T) -> T {
    if direction.is_rtl() { rtl } else { ltr }
}

/// Resolves a logical `(start, end)` inline pair to physical `(left, right)`.
pub const fn inline_edges(direction: Direction, start: f32, end: f32) -> (f32, f32) {
    pick(direction, (start, end), (end, start))
}

/// Resolves logical insets to physical `(left, top, right, bottom)`.
pub const fn logical_insets(
    direction: Direction,
    start: f32,
    top: f32,
    end: f32,
    bottom: f32,
) -> (f32, f32, f32, f32) {
    let (left, right) = inline_edges(direction, start, end);
    (left, top, right, bottom)
}

/// Horizontal offset of an element in a container, measured from the inline
/// start edge (`offset` is the LTR distance from the left edge).
pub const fn inline_offset(
    direction: Direction,
    container_width: f32,
    element_width: f32,
    offset: f32,
) -> f32 {
    match direction {
        Direction::Ltr => offset,
        Direction::Rtl => container_width - element_width - offset,
    }
}

/// Mirror pairs for horizontally directional glyphs (left/right only).
///
/// Vertical chevrons, media transport, clocks, numbers, brand marks and
/// application icons are intentionally absent: they must not mirror.
const MIRRORED_GLYPHS: &[(&str, &str)] = &[
    ("\u{E76B}", "\u{E76C}"), // ChevronLeft -> ChevronRight
    ("\u{E76C}", "\u{E76B}"), // ChevronRight -> ChevronLeft
    ("\u{E72B}", "\u{E72A}"), // Back -> Forward
    ("\u{E72A}", "\u{E72B}"), // Forward -> Back
    ("\u{2039}", "\u{203A}"), // single guillemets
    ("\u{203A}", "\u{2039}"),
];

/// Mirrors a directional glyph, returning it unchanged when it is not
/// direction-sensitive. Pure: callers decide whether the layout is RTL.
pub fn mirrored(glyph: &str) -> &str {
    MIRRORED_GLYPHS
        .iter()
        .find(|(ltr, _)| *ltr == glyph)
        .map_or(glyph, |(_, rtl)| *rtl)
}

/// Mirrors a directional glyph for the active direction.
pub fn glyph(glyph: &str) -> &str {
    if direction().is_rtl() {
        mirrored(glyph)
    } else {
        glyph
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logical_edges_flip_only_in_rtl() {
        assert_eq!(inline_edges(Direction::Ltr, 4.0, 12.0), (4.0, 12.0));
        assert_eq!(inline_edges(Direction::Rtl, 4.0, 12.0), (12.0, 4.0));
        assert_eq!(
            logical_insets(Direction::Rtl, 3.0, 5.0, 7.0, 9.0),
            (7.0, 5.0, 3.0, 9.0)
        );
        assert_eq!(inline_offset(Direction::Ltr, 100.0, 20.0, 8.0), 8.0);
        assert_eq!(inline_offset(Direction::Rtl, 100.0, 20.0, 8.0), 72.0);
        assert_eq!(pick(Direction::Ltr, "a", "b"), "a");
        assert_eq!(pick(Direction::Rtl, "a", "b"), "b");
    }

    #[test]
    fn only_horizontal_semantic_glyphs_mirror() {
        assert_eq!(mirrored("\u{E76B}"), "\u{E76C}");
        assert_eq!(mirrored("\u{E76C}"), "\u{E76B}");
        assert_eq!(mirrored("\u{E72B}"), "\u{E72A}");
        // Vertical chevrons, media transport and app icons stay unchanged.
        assert_eq!(mirrored("\u{E70D}"), "\u{E70D}");
        assert_eq!(mirrored("\u{E768}"), "\u{E768}");
        assert_eq!(mirrored("\u{E721}"), "\u{E721}");
    }
}
