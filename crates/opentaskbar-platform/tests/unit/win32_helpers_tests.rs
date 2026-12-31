#![allow(clippy::cast_lossless)]
use super::*;

#[test]
fn wide_is_null_terminated_and_preserves_non_ascii() {
    assert_eq!(wide(""), vec![0]);
    assert_eq!(wide("AB"), vec![b'A' as u16, b'B' as u16, 0]);
    assert_eq!(wide("ğ"), vec![0x011F, 0]);
}

#[test]
fn wm_char_joins_surrogate_pairs_and_drops_lone_halves() {
    let mut pending = None;
    let units: Vec<u16> = "📅".encode_utf16().collect();
    assert_eq!(units.len(), 2);
    assert_eq!(decode_wm_char(&mut pending, u32::from(units[0])), None);
    assert_eq!(
        decode_wm_char(&mut pending, u32::from(units[1])),
        Some('📅')
    );
    assert_eq!(pending, None);

    // A low half on its own is not a character.
    assert_eq!(decode_wm_char(&mut pending, u32::from(units[1])), None);
    // An interrupted pair is dropped; the next character is unaffected.
    assert_eq!(decode_wm_char(&mut pending, u32::from(units[0])), None);
    assert_eq!(decode_wm_char(&mut pending, u32::from('ş')), Some('ş'));
    assert_eq!(decode_wm_char(&mut pending, u32::from(units[1])), None);
}

#[test]
fn round_region_diameter_matches_outer_radius_and_guards_invalid_inputs() {
    assert_eq!(round_region_diameter_px(8.0, 1.0), 16);
    assert_eq!(round_region_diameter_px(14.0, 1.0), 28);
    assert_eq!(round_region_diameter_px(14.0, 1.5), 42);
    assert_eq!(round_region_diameter_px(8.0, 0.5), 16);
    assert_eq!(round_region_diameter_px(f32::NAN, 1.25), 2);
    assert_eq!(round_region_diameter_px(-4.0, f32::INFINITY), 2);
}
