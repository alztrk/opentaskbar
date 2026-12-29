//! Unicode-aware text folding, grapheme segmentation (including UAX #29 GB9c
//! Indic conjunct linking), truncation, secret masking, and input sanitization
//! shared across every OpenTaskbar crate.
//!
//! Display strings are never rewritten by [`fold_search_text`]: callers keep the
//! original label and only compare folded copies.

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// Folds one string for case- and accent-insensitive matching.
pub fn fold_search_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars().flat_map(char::to_lowercase).nfkd() {
        if !is_combining_mark(ch) {
            push_folded(&mut out, ch);
        }
    }
    out
}

fn push_folded(out: &mut String, ch: char) {
    match ch {
        'ı' | 'İ' => out.push('i'),
        'ß' => out.push_str("ss"),
        'æ' => out.push_str("ae"),
        'œ' => out.push_str("oe"),
        'ø' => out.push('o'),
        'đ' | 'ð' => out.push('d'),
        'ł' => out.push('l'),
        'þ' => out.push_str("th"),
        'ħ' => out.push('h'),
        'ŋ' => out.push('n'),
        'ŧ' => out.push('t'),
        'ſ' => out.push('s'),
        'ĳ' => out.push_str("ij"),
        'ĸ' => out.push('k'),
        'ς' => out.push('σ'),
        _ => out.push(ch),
    }
}

/// True for Unicode bidi embedding/override controls (`LRE`, `RLE`, `PDF`, `LRO`, `RLO`).
#[inline]
pub const fn is_bidi_embedding_or_override(ch: char) -> bool {
    matches!(ch, '\u{202A}'..='\u{202E}')
}

/// True for Unicode bidi controls that can break out of or spoof directional isolates.
#[inline]
pub const fn is_bidi_embedding_or_isolate(ch: char) -> bool {
    matches!(ch, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// True for all Unicode bidi format controls (embedding, override, isolate, LRM, RLM, ALM).
#[inline]
pub const fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// Strips control characters and bidi spoofing format controls from user input.
///
/// Use [`strip_unsafe_bidi_controls`] instead when legitimate `LRM`/`RLM`/`ALM`
/// marks in multilingual display text should be preserved.
pub fn sanitize_input_text(text: &str) -> String {
    text.chars()
        .filter(|&ch| !ch.is_control() && !is_bidi_control(ch))
        .collect()
}

/// Strips embedding/override controls (`U+202A..=U+202E`) while preserving
/// legitimate directional marks (`LRM`/`RLM`/`ALM`) and balanced content.
pub fn strip_unsafe_bidi_controls(text: &str) -> String {
    text.chars()
        .filter(|&ch| !is_bidi_embedding_or_override(ch))
        .collect()
}

/// Unicode 18 decimal-digit block starts (`General_Category=Nd`).
const DECIMAL_DIGIT_ZEROES: &[u32] = &[
    0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6, 0x0D66,
    0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90,
    0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0, 0xFF10,
    0x104A0, 0x10D30, 0x10D40, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0,
    0x11650, 0x116C0, 0x116D0, 0x116DA, 0x11730, 0x118E0, 0x11950, 0x11BF0, 0x11C50, 0x11D50,
    0x11DA0, 0x11DE0, 0x11F50, 0x16130, 0x16A60, 0x16AC0, 0x16B50, 0x16D70, 0x1CCF0, 0x1D7CE,
    0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E5F1, 0x1E950, 0x1FBF0,
];

/// Normalizes every Unicode 18 decimal digit (`General_Category=Nd`) to ASCII
/// `'0'..='9'`.
pub fn normalize_decimal_digit(ch: char) -> Option<char> {
    if ch.is_ascii_digit() {
        return Some(ch);
    }
    let code = ch as u32;
    let index = DECIMAL_DIGIT_ZEROES.partition_point(|&zero| zero <= code);
    let zero = *DECIMAL_DIGIT_ZEROES.get(index.checked_sub(1)?)?;
    let digit = code.checked_sub(zero).filter(|digit| *digit <= 9)?;
    char::from_u32(u32::from(b'0') + digit)
}

/// Editing-only conjunct linkers tailored for Gurmukhi (U+0A4D), Tamil
/// (U+0BCD), Kannada (U+0CCD) and Sinhala (U+0DCA). These are outside
/// standard `InCB=Linker` handling (for example Devanagari U+094D is handled by
/// GB9c in [`grapheme_boundaries_standard`]). Kept separate from that function
/// so UAX #29 conformance and interactive Indic/Sinhala editing tailoring
/// (`hi-IN`, `ta-LK`, `si-LK`) never mix.
#[inline]
const fn is_editing_tailoring_linker(ch: char) -> bool {
    matches!(
        ch,
        '\u{0A4D}' // Gurmukhi Virama
            | '\u{0BCD}' // Tamil Virama
            | '\u{0CCD}' // Kannada Virama
            | '\u{0DCA}' // Sinhala Al-Lakuna
    )
}

/// Consonants paired with [`is_editing_tailoring_linker`] for interactive editing.
#[inline]
const fn is_editing_tailoring_consonant(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0A15..=0x0A39 | 0x0A59..=0x0A5E // Gurmukhi
            | 0x0B95..=0x0BB9 // Tamil
            | 0x0C95..=0x0CB9 // Kannada
            | 0x0D9A..=0x0DC6 // Sinhala
    )
}

/// Strict Unicode UAX #29 extended grapheme cluster boundaries backed by
/// `unicode-segmentation` 1.14.0 (Unicode 18.0.0 tables).
///
/// Includes `0` and `text.len()`. Use [`grapheme_boundaries`] when applying
/// OpenTaskbar's interactive Gurmukhi/Tamil/Kannada/Sinhala editing tailoring.
pub fn grapheme_boundaries_standard(text: &str) -> Vec<usize> {
    let mut boundaries = Vec::with_capacity(text.len().min(64) + 1);
    for (idx, _) in unicode_segmentation::UnicodeSegmentation::grapheme_indices(text, true) {
        boundaries.push(idx);
    }
    if boundaries.is_empty() {
        boundaries.push(0);
    }
    if boundaries.last() != Some(&text.len()) {
        boundaries.push(text.len());
    }
    boundaries
}

/// Byte offsets where an interactive grapheme cluster may start, including `0`
/// and `text.len()`.
///
/// Delegates to [`grapheme_boundaries_standard`] (Unicode 18.0.0 UAX #29) and
/// then applies OpenTaskbar's separate editing tailoring for Gurmukhi, Tamil,
/// Kannada, and Sinhala virama/al-lakuna conjuncts (`Consonant + Linker [+ ZWJ]
/// + Consonant`) so cursor movement and deletion keep visible ligatures intact.
pub fn grapheme_boundaries(text: &str) -> Vec<usize> {
    let mut boundaries = grapheme_boundaries_standard(text);
    if text.is_ascii() || boundaries.len() <= 2 {
        return boundaries;
    }
    // Remove a standard boundary only when the preceding cluster ends with
    // `Consonant + tailoring linker [+ ZWJ]` and the next starts with a
    // matching script consonant.
    let mut i = 1usize;
    while i + 1 < boundaries.len() {
        let prev_start = boundaries[i - 1];
        let cut = boundaries[i];
        let Some(next_ch) = text[cut..].chars().next() else {
            break;
        };
        if is_editing_tailoring_consonant(next_ch) {
            let mut rev = text[prev_start..cut].chars().rev();
            let last = rev.next();
            let linker_candidate = if last == Some('\u{200D}') {
                rev.next()
            } else {
                last
            };
            if let Some(linker) = linker_candidate
                && is_editing_tailoring_linker(linker)
                && rev.next().is_some_and(is_editing_tailoring_consonant)
            {
                boundaries.remove(i);
                continue;
            }
        }
        i += 1;
    }
    boundaries
}

/// Previous grapheme-cluster boundary before `byte` (clamped to 0).
#[must_use]
pub fn prev_grapheme_boundary(text: &str, byte: usize) -> usize {
    let byte = byte.min(text.len());
    grapheme_boundaries(text)
        .into_iter()
        .rev()
        .find(|&boundary| boundary < byte)
        .unwrap_or(0)
}

/// Next grapheme-cluster boundary after `byte` (clamped to the text length).
#[must_use]
pub fn next_grapheme_boundary(text: &str, byte: usize) -> usize {
    let byte = byte.min(text.len());
    grapheme_boundaries(text)
        .into_iter()
        .find(|&boundary| boundary > byte)
        .unwrap_or(text.len())
}

/// Number of extended grapheme clusters in `text`.
#[must_use]
pub fn grapheme_count(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }
    grapheme_boundaries(text).len().saturating_sub(1)
}

/// Returns the prefix of `text` containing at most `max_graphemes` clusters,
/// never splitting a combining mark, Indic conjunct, ZWJ sequence, or surrogate.
#[must_use]
pub fn truncate_graphemes(text: &str, max_graphemes: usize) -> &str {
    if max_graphemes == 0 || text.is_empty() {
        return "";
    }
    let bounds = grapheme_boundaries(text);
    let end = bounds.get(max_graphemes).copied().unwrap_or(text.len());
    &text[..end]
}

/// Masks secret text with one `bullet` per grapheme cluster (consistent across
/// paint, accessibility, and input surfaces).
#[must_use]
pub fn mask_secret_graphemes(text: &str, bullet: char) -> String {
    let count = grapheme_count(text);
    let mut out = String::with_capacity(count * bullet.len_utf8());
    for _ in 0..count {
        out.push(bullet);
    }
    out
}

#[cfg(test)]
#[path = "../tests/unit/text_tests.rs"]
mod tests;
