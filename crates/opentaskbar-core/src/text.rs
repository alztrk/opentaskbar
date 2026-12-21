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

/// True for Unicode bidi format controls that can spoof text order in inputs.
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
pub fn sanitize_input_text(text: &str) -> String {
    text.chars()
        .filter(|&ch| !ch.is_control() && !is_bidi_control(ch))
        .collect()
}

/// Normalizes ASCII or Unicode decimal digits (fullwidth, Arabic-Indic,
/// Devanagari, Tamil, etc.) to ASCII `'0'..='9'`.
pub fn normalize_decimal_digit(ch: char) -> Option<char> {
    if ch.is_ascii_digit() {
        return Some(ch);
    }
    let code = ch as u32;
    let digit = match code {
        0x0660..=0x0669 => code - 0x0660, // Arabic-Indic
        0x06F0..=0x06F9 => code - 0x06F0, // Extended Arabic-Indic
        0x0966..=0x096F => code - 0x0966, // Devanagari
        0x0BE6..=0x0BEF => code - 0x0BE6, // Tamil
        0x0DE6..=0x0DEF => code - 0x0DE6, // Sinhala Lith
        0xFF10..=0xFF19 => code - 0xFF10, // Fullwidth
        _ => return None,
    };
    char::from_u32(u32::from(b'0') + digit)
}

/// True for Indic virama/halant linkers used in UAX #29 GB9c conjuncts.
#[inline]
const fn is_indic_linker(ch: char) -> bool {
    matches!(
        ch,
        '\u{094D}' // Devanagari
            | '\u{09CD}' // Bengali
            | '\u{0A4D}' // Gurmukhi
            | '\u{0ACD}' // Gujarati
            | '\u{0B4D}' // Oriya
            | '\u{0BCD}' // Tamil
            | '\u{0C4D}' // Telugu
            | '\u{0CCD}' // Kannada
            | '\u{0D4D}' // Malayalam
            | '\u{0DCA}' // Sinhala Al-Lakuna
    )
}

/// True for Indic consonants eligible to participate in GB9c conjunct clusters.
#[inline]
const fn is_indic_consonant(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0915..=0x0939 | 0x0958..=0x095F // Devanagari
            | 0x0995..=0x09B9 | 0x09DC..=0x09DF // Bengali
            | 0x0A15..=0x0A39 | 0x0A59..=0x0A5E // Gurmukhi
            | 0x0A95..=0x0AB9 // Gujarati
            | 0x0B15..=0x0B39 // Oriya
            | 0x0B95..=0x0BB9 // Tamil
            | 0x0C15..=0x0C39 // Telugu
            | 0x0C95..=0x0CB9 // Kannada
            | 0x0D15..=0x0D3A // Malayalam
            | 0x0D9A..=0x0DC6 // Sinhala
    )
}

#[inline]
const fn is_regional_indicator(ch: char) -> bool {
    matches!(ch, '\u{1F1E6}'..='\u{1F1FF}')
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hangul {
    L,
    V,
    T,
    Lv,
    Lvt,
}

fn hangul_class(ch: char) -> Option<Hangul> {
    match ch as u32 {
        0x1100..=0x115F | 0xA960..=0xA97C => Some(Hangul::L),
        0x1160..=0x11A7 | 0xD7B0..=0xD7C6 => Some(Hangul::V),
        0x11A8..=0x11FF | 0xD7CB..=0xD7FB => Some(Hangul::T),
        0xAC00..=0xD7A3 => Some(if (ch as u32 - 0xAC00).is_multiple_of(28) {
            Hangul::Lv
        } else {
            Hangul::Lvt
        }),
        _ => None,
    }
}

fn hangul_continues(previous: char, ch: char) -> bool {
    let (Some(previous), Some(next)) = (hangul_class(previous), hangul_class(ch)) else {
        return false;
    };
    matches!(
        (previous, next),
        (Hangul::L, Hangul::L | Hangul::V | Hangul::Lv | Hangul::Lvt)
            | (Hangul::Lv | Hangul::V, Hangul::V | Hangul::T)
            | (Hangul::Lvt | Hangul::T, Hangul::T)
    )
}

/// True for code points that extend a preceding grapheme cluster (GB9).
#[inline]
fn is_extending_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{200C}' | '\u{200D}'                       // ZWNJ / ZWJ
            | '\u{FE00}'..='\u{FE0F}'                 // variation selectors
            | '\u{E0100}'..='\u{E01EF}'               // supplementary variation selectors (IVS)
            | '\u{1F3FB}'..='\u{1F3FF}'               // emoji skin-tone modifiers
            | '\u{1F9B0}'..='\u{1F9B3}'               // emoji hair components
            | '\u{E0020}'..='\u{E007F}'               // emoji tag sequences
            | '\u{0300}'..='\u{036F}'                 // combining diacritical marks
            | '\u{0483}'..='\u{0489}'                 // Cyrillic
            | '\u{0591}'..='\u{05BD}' | '\u{05BF}' | '\u{05C1}'..='\u{05C2}'
            | '\u{05C4}'..='\u{05C5}' | '\u{05C7}'     // Hebrew
            | '\u{0610}'..='\u{061A}' | '\u{064B}'..='\u{065F}' | '\u{0670}'
            | '\u{06D6}'..='\u{06DC}' | '\u{06DF}'..='\u{06E4}'
            | '\u{06E7}'..='\u{06E8}' | '\u{06EA}'..='\u{06ED}'
            | '\u{08D3}'..='\u{08E1}' | '\u{08E3}'..='\u{08FF}' // Arabic + Extended-A marks
            | '\u{0900}'..='\u{0903}' | '\u{093A}'..='\u{093C}'
            | '\u{093E}'..='\u{094F}' | '\u{0951}'..='\u{0957}'
            | '\u{0962}'..='\u{0963}'                 // Devanagari
            | '\u{0981}'..='\u{0983}' | '\u{09BC}' | '\u{09BE}'..='\u{09CD}'
            | '\u{09D7}' | '\u{09E2}'..='\u{09E3}'     // Bengali
            | '\u{0A01}'..='\u{0A03}' | '\u{0A3C}' | '\u{0A3E}'..='\u{0A4D}'
            | '\u{0A51}'                             // Gurmukhi
            | '\u{0A81}'..='\u{0A83}' | '\u{0ABC}' | '\u{0ABE}'..='\u{0ACD}'
            | '\u{0AE2}'..='\u{0AE3}'                 // Gujarati
            | '\u{0B01}'..='\u{0B03}' | '\u{0B3C}' | '\u{0B3E}'..='\u{0B4D}'
            | '\u{0B56}'..='\u{0B57}'                 // Oriya
            | '\u{0B82}' | '\u{0B83}' | '\u{0BBE}'..='\u{0BCD}' | '\u{0BD7}' // Tamil (incl. Aytham)
            | '\u{0C00}'..='\u{0C04}' | '\u{0C3E}'..='\u{0C56}' // Telugu
            | '\u{0C81}'..='\u{0C83}' | '\u{0CBC}' | '\u{0CBE}'..='\u{0CD6}'
            | '\u{0CE2}'..='\u{0CE3}'                 // Kannada
            | '\u{0D00}'..='\u{0D03}' | '\u{0D3B}'..='\u{0D4D}' | '\u{0D57}'
            | '\u{0D62}'..='\u{0D63}'                 // Malayalam
            | '\u{0D81}'..='\u{0D83}' | '\u{0DCA}' | '\u{0DCF}'..='\u{0DDF}'
            | '\u{0DF2}'..='\u{0DF3}'                 // Sinhala (incl. long vowel signs)
            | '\u{0E31}' | '\u{0E33}' | '\u{0E34}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}' // Thai
            | '\u{0EB1}' | '\u{0EB3}' | '\u{0EB4}'..='\u{0EBC}' | '\u{0EC8}'..='\u{0ECD}' // Lao
            | '\u{0F18}'..='\u{0F19}' | '\u{0F35}' | '\u{0F37}' | '\u{0F39}'
            | '\u{0F3E}'..='\u{0F3F}' | '\u{0F71}'..='\u{0F84}'
            | '\u{0F86}'..='\u{0F87}'                 // Tibetan
            | '\u{102B}'..='\u{103E}' | '\u{1056}'..='\u{1059}' // Myanmar
            | '\u{135D}'..='\u{135F}'                 // Ethiopic
            | '\u{1712}'..='\u{1715}' | '\u{1732}'..='\u{1734}' // Tagalog
            | '\u{17B4}'..='\u{17D3}'                 // Khmer
            | '\u{180B}'..='\u{180F}'                 // Mongolian
            | '\u{18A9}'                             // Limbu
            | '\u{1920}'..='\u{192B}' | '\u{1930}'..='\u{193B}' // Lontara
            | '\u{1A17}'..='\u{1A1B}'                 // Buginese
            | '\u{1AB0}'..='\u{1AFF}'                 // combining extended
            | '\u{1B00}'..='\u{1B04}' | '\u{1B34}'..='\u{1B44}' // Balinese
            | '\u{1B6B}'..='\u{1B73}'                 // musical
            | '\u{1DC0}'..='\u{1DFF}'                 // combining supplement
            | '\u{20D0}'..='\u{20FF}'                 // combining for symbols
            | '\u{2CEF}'..='\u{2CF1}' | '\u{2D7F}' | '\u{2DE0}'..='\u{2DFF}' // Coptic/Cyrillic
            | '\u{302A}'..='\u{302F}'                 // Chinese tone marks
            | '\u{3099}'..='\u{309A}'                 // Japanese voicing
            | '\u{A66F}' | '\u{A674}'..='\u{A67D}' | '\u{A69E}'..='\u{A69F}' // Cyrillic extended
            | '\u{A6F0}'..='\u{A6F1}' | '\u{A802}' | '\u{A806}' | '\u{A80B}'
            | '\u{A823}'..='\u{A827}' | '\u{A880}'..='\u{A881}' // Syloti/Kaithi
            | '\u{A8B4}'..='\u{A8C5}' | '\u{A8E0}'..='\u{A8F1}' // Devanagari extended
            | '\u{A926}'..='\u{A92D}' | '\u{A947}'..='\u{A953}' // Kayah
            | '\u{A980}'..='\u{A983}' | '\u{A9B3}'..='\u{A9C0}' // Javanese
            | '\u{AA29}'..='\u{AA36}' | '\u{AA43}' | '\u{AA4C}'..='\u{AA4D}' // Cham
            | '\u{AAB0}' | '\u{AAB2}'..='\u{AAB4}' | '\u{AAB7}'..='\u{AAB8}'
            | '\u{AABE}'..='\u{AABF}' | '\u{AAC1}'    // Tai Viet
            | '\u{AAEB}'..='\u{AAEF}' | '\u{AAF5}'..='\u{AAF6}' // Meetei
            | '\u{ABE3}'..='\u{ABEA}' | '\u{ABEC}'..='\u{ABED}' // Meetei ext
            | '\u{FB1E}' | '\u{FE20}'..='\u{FE2F}'    // Hebrew/Arabic + combining half marks
            | '\u{101FD}' | '\u{102E0}' | '\u{10376}'..='\u{1037A}' // ancient marks
            | '\u{10A01}'..='\u{10A03}' | '\u{10A05}'..='\u{10A06}'
            | '\u{10A0C}'..='\u{10A0F}' | '\u{10A38}'..='\u{10A3A}'
            | '\u{10A3F}'                            // Kharoshthi
            | '\u{11000}'..='\u{11002}' | '\u{11038}'..='\u{11046}' // Brahmi
            | '\u{11080}'..='\u{11082}' | '\u{110B0}'..='\u{110BA}' // Kaithi
            | '\u{11100}'..='\u{11102}' | '\u{11127}'..='\u{11134}' // Chakma
            | '\u{1122C}'..='\u{11237}' | '\u{1123E}' // Khojki
            | '\u{11300}'..='\u{11303}' | '\u{1133B}'..='\u{11340}' // Grantha
            | '\u{114B0}'..='\u{114BD}' | '\u{115AF}'..='\u{115B5}' // Newa/Siddham
            | '\u{1D165}'..='\u{1D169}' | '\u{1D16D}'..='\u{1D172}' // musical symbols
            | '\u{1E000}'..='\u{1E02A}'               // Glagolitic supplement
    )
}

/// Byte offsets where a grapheme cluster may start, including `0` and `text.len()`.
///
/// Covers CRLF, Hangul L/V/T, regional-indicator flag pairs, ZWJ emoji/Sinhala
/// sequences (without over-joining whitespace or control chars), common combining
/// marks, supplementary variation selectors, and UAX #29 GB9c Indic conjuncts.
pub fn grapheme_boundaries(text: &str) -> Vec<usize> {
    let mut boundaries = Vec::with_capacity(text.len().min(64) + 1);
    boundaries.push(0);
    let mut previous: Option<char> = None;
    let mut regional_run = 0_usize;
    let mut indic_state = 0_u8; // 0 = none, 1 = consonant (+ extend), 2 = consonant + linker (+ extend)

    for (index, ch) in text.char_indices() {
        let mut continues = false;
        if let Some(prev) = previous {
            if prev == '\r' && ch == '\n' {
                continues = true;
            } else if is_regional_indicator(prev) && is_regional_indicator(ch) {
                continues = regional_run % 2 == 1;
            } else if hangul_continues(prev, ch) {
                continues = true;
            } else if prev == '\u{200D}' && !ch.is_whitespace() && !ch.is_control() {
                // Join non-whitespace ZWJ sequences (emoji & Sinhala conjuncts)
                // without gluing a following space or control character.
                continues = true;
            } else if is_extending_mark(ch) {
                continues = true;
            } else if indic_state == 2 && is_indic_consonant(ch) {
                // UAX #29 GB9c: Consonant [Extend* Linker] Extend* x Consonant.
                continues = true;
            }
        }
        if !continues && previous.is_some() {
            boundaries.push(index);
        }
        regional_run = if is_regional_indicator(ch) {
            regional_run + 1
        } else {
            0
        };
        indic_state = if is_indic_consonant(ch) {
            1
        } else if is_indic_linker(ch) && indic_state >= 1 {
            2
        } else if is_extending_mark(ch) {
            indic_state
        } else {
            0
        };
        previous = Some(ch);
    }
    if boundaries.last() != Some(&text.len()) {
        boundaries.push(text.len());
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
