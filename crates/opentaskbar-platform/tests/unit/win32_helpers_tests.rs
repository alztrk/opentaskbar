#![allow(clippy::cast_lossless)]
use super::*;

#[test]
fn wide_is_null_terminated_and_preserves_non_ascii() {
    assert_eq!(wide(""), vec![0]);
    assert_eq!(wide("AB"), vec![b'A' as u16, b'B' as u16, 0]);
    assert_eq!(wide("ğ"), vec![0x011F, 0]);
}

#[test]
fn hkcu_dword_requires_reg_dword_type_and_four_bytes() {
    use windows_sys::Win32::System::Registry::{REG_BINARY, REG_DWORD, REG_SZ};
    const ERROR_SUCCESS: u32 = 0;
    assert_eq!(accept_reg_dword(ERROR_SUCCESS, REG_DWORD, 4, 0), Some(0));
    assert_eq!(accept_reg_dword(ERROR_SUCCESS, REG_DWORD, 4, 1), Some(1));
    // A four-byte REG_BINARY or REG_SZ payload is not the DWORD preference.
    assert_eq!(accept_reg_dword(ERROR_SUCCESS, REG_BINARY, 4, 1), None);
    assert_eq!(accept_reg_dword(ERROR_SUCCESS, REG_SZ, 4, 1), None);
    // Wrong size, query failure, and missing values all default to None.
    assert_eq!(accept_reg_dword(ERROR_SUCCESS, REG_DWORD, 8, 1), None);
    assert_eq!(accept_reg_dword(ERROR_SUCCESS, REG_DWORD, 0, 1), None);
    assert_eq!(accept_reg_dword(2, REG_DWORD, 4, 1), None);
    // Reading a value that does not exist returns None.
    assert_eq!(
        read_hkcu_dword(
            "Software\\OpenTaskbar\\ReviewProbeMissing",
            "MissingValue"
        ),
        None
    );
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
