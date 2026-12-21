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

/// True for UAX #29 `Grapheme_Cluster_Break=Control` (includes format chars
/// outside `char::is_control()` such as `U+200B`, `U+200E/F`, `U+202A..=202E`,
/// `U+2060..=206F`, `U+FEFF`).
#[inline]
const fn is_gcb_control(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch as u32,
            0x00AD
                | 0x061C
                | 0x180E
                | 0x200B
                | 0x200E
                | 0x200F
                | 0x2028
                | 0x2029
                | 0x202A..=0x202E
                | 0x2060..=0x206F
                | 0xFEFF
        )
}

/// True for UAX #29 `Grapheme_Cluster_Break=Prepend` (GB9b: `Prepend ×`).
#[inline]
const fn is_gcb_prepend(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0600..=0x0605
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x0D4E
            | 0x110BD
            | 0x110CD
            | 0x111C2..=0x111C3
            | 0x113D1
            | 0x1193F
            | 0x11941
            | 0x11A3A
            | 0x11A84..=0x11A89
            | 0x11D46
            | 0x11F02
    )
}

/// True for UAX #29 `Grapheme_Cluster_Break=SpacingMark` (GB9a: `× SpacingMark`).
/// Kept distinct from `Extend` so spacing vowel signs never falsely continue GB9c.
#[inline]
const fn is_gcb_spacing_mark(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0903 | 0x093B | 0x093E..=0x0940 | 0x0949..=0x094C | 0x094E..=0x094F // Devanagari
            | 0x0982..=0x0983 | 0x09BF..=0x09C0 | 0x09C7..=0x09C8 | 0x09CB..=0x09CC // Bengali
            | 0x0A03 | 0x0A3E..=0x0A40 // Gurmukhi
            | 0x0A83 | 0x0ABE..=0x0AC0 | 0x0AC9 | 0x0ACB..=0x0ACC // Gujarati
            | 0x0B02..=0x0B03 | 0x0B40 | 0x0B47..=0x0B48 | 0x0B4B..=0x0B4C // Oriya
            | 0x0B83 | 0x0BBF | 0x0BC1..=0x0BC2 | 0x0BC6..=0x0BC8 | 0x0BCA..=0x0BCC // Tamil
            | 0x0C01..=0x0C03 | 0x0C41..=0x0C44 // Telugu
            | 0x0C82..=0x0C83 | 0x0CBE | 0x0CC0..=0x0CC1 | 0x0CC3..=0x0CC4 | 0x0CC7..=0x0CC8 | 0x0CCA..=0x0CCB // Kannada
            | 0x0D02..=0x0D03 | 0x0D3F..=0x0D40 | 0x0D46..=0x0D48 | 0x0D4A..=0x0D4C // Malayalam
            | 0x0D82..=0x0D83 | 0x0DD8..=0x0DDE | 0x0DF2..=0x0DF3 // Sinhala
            | 0x0E33 | 0x0EB3 // Thai / Lao SARA AM
            | 0x1084 // Myanmar
    )
}

/// True for UAX #29 `Extended_Pictographic` ranges used by GB11 emoji ZWJ sequences.
#[inline]
const fn is_extended_pictographic(ch: char) -> bool {
    matches!(
        ch as u32,
        0x00A9 | 0x00AE | 0x203C | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x2199 | 0x21A9..=0x21AA
            | 0x231A..=0x231B | 0x2328 | 0x23CF | 0x23E9..=0x23F3 | 0x23F8..=0x23FA | 0x24C2
            | 0x25AA..=0x25AB | 0x25B6 | 0x25C0 | 0x25FB..=0x25FE | 0x2600..=0x27BF | 0x2934..=0x2935
            | 0x2B05..=0x2B07 | 0x2B1B..=0x2B1C | 0x2B50 | 0x2B55 | 0x3030 | 0x303D | 0x3297 | 0x3299
            | 0x1F000..=0x1FAFF
    )
}

/// True for code points that extend a preceding grapheme cluster (GB9 `× (Extend | ZWJ)`).
/// Excludes `U+1F9B0..=1F9B3` (emoji hair components, `GCB=Other`) and keeps
/// `SpacingMark` separate via [`is_gcb_spacing_mark`].
#[inline]
fn is_extending_mark(ch: char) -> bool {
    matches!(
        ch,
        '\u{200C}' | '\u{200D}'                       // ZWNJ / ZWJ
            | '\u{FE00}'..='\u{FE0F}'                 // variation selectors
            | '\u{E0100}'..='\u{E01EF}'               // supplementary variation selectors (IVS)
            | '\u{1F3FB}'..='\u{1F3FF}'               // emoji skin-tone modifiers
            | '\u{E0020}'..='\u{E007F}'               // emoji tag sequences
            | '\u{0300}'..='\u{036F}'                 // combining diacritical marks
            | '\u{0483}'..='\u{0489}'                 // Cyrillic
            | '\u{0591}'..='\u{05BD}' | '\u{05BF}' | '\u{05C1}'..='\u{05C2}'
            | '\u{05C4}'..='\u{05C5}' | '\u{05C7}'     // Hebrew
            | '\u{0610}'..='\u{061A}' | '\u{064B}'..='\u{065F}' | '\u{0670}'
            | '\u{06D6}'..='\u{06DC}' | '\u{06DF}'..='\u{06E4}'
            | '\u{06E7}'..='\u{06E8}' | '\u{06EA}'..='\u{06ED}'
            | '\u{0898}'..='\u{089F}' | '\u{08D3}'..='\u{08E1}' | '\u{08E3}'..='\u{08FF}' // Arabic Ext-A/B
            | '\u{0900}'..='\u{0902}' | '\u{093A}' | '\u{093C}'
            | '\u{0941}'..='\u{0948}' | '\u{094D}' | '\u{0951}'..='\u{0957}'
            | '\u{0962}'..='\u{0963}'                 // Devanagari Extend
            | '\u{0981}' | '\u{09BC}' | '\u{09BE}' | '\u{09C1}'..='\u{09C4}'
            | '\u{09CD}' | '\u{09D7}' | '\u{09E2}'..='\u{09E3}' // Bengali Extend
            | '\u{0A01}'..='\u{0A02}' | '\u{0A3C}' | '\u{0A41}'..='\u{0A4D}'
            | '\u{0A51}' | '\u{0A70}'..='\u{0A71}' | '\u{0A75}' // Gurmukhi Extend
            | '\u{0A81}'..='\u{0A82}' | '\u{0ABC}' | '\u{0AC1}'..='\u{0AC8}'
            | '\u{0ACD}' | '\u{0AE2}'..='\u{0AE3}'    // Gujarati Extend
            | '\u{0B01}' | '\u{0B3C}' | '\u{0B3E}' | '\u{0B3F}' | '\u{0B41}'..='\u{0B44}'
            | '\u{0B4D}' | '\u{0B56}'..='\u{0B57}'    // Oriya Extend
            | '\u{0B82}' | '\u{0BBE}' | '\u{0BC0}' | '\u{0BCD}' | '\u{0BD7}' // Tamil Extend
            | '\u{0C00}' | '\u{0C04}' | '\u{0C3C}' | '\u{0C3E}'..='\u{0C40}'
            | '\u{0C46}'..='\u{0C56}' | '\u{0C62}'..='\u{0C63}' // Telugu Extend
            | '\u{0C81}' | '\u{0CBC}' | '\u{0CBF}' | '\u{0CC2}' | '\u{0CC6}'
            | '\u{0CCC}'..='\u{0CD6}' | '\u{0CE2}'..='\u{0CE3}' // Kannada Extend
            | '\u{0D00}'..='\u{0D01}' | '\u{0D3B}'..='\u{0D3E}' | '\u{0D41}'..='\u{0D44}'
            | '\u{0D4D}' | '\u{0D57}' | '\u{0D62}'..='\u{0D63}' // Malayalam Extend
            | '\u{0D81}' | '\u{0DCA}' | '\u{0DCF}' | '\u{0DD2}'..='\u{0DD6}' | '\u{0DDF}' // Sinhala Extend
            | '\u{0E31}' | '\u{0E34}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}' // Thai
            | '\u{0EB1}' | '\u{0EB4}'..='\u{0EBC}' | '\u{0EC8}'..='\u{0ECD}' // Lao
            | '\u{0F18}'..='\u{0F19}' | '\u{0F35}' | '\u{0F37}' | '\u{0F39}'
            | '\u{0F3E}'..='\u{0F3F}' | '\u{0F71}'..='\u{0F84}' | '\u{0F86}'..='\u{0F87}' // Tibetan
            | '\u{102B}'..='\u{103E}' | '\u{1056}'..='\u{1059}' // Myanmar
            | '\u{135D}'..='\u{135F}'                 // Ethiopic
            | '\u{1712}'..='\u{1715}' | '\u{1732}'..='\u{1734}' // Tagalog
            | '\u{17B4}'..='\u{17D3}'                 // Khmer
            | '\u{180B}'..='\u{180F}'                 // Mongolian
            | '\u{18A9}'                             // Limbu
            | '\u{1920}'..='\u{192B}' | '\u{1930}'..='\u{193B}' // Lontara
            | '\u{1A17}'..='\u{1A1B}'                 // Buginese
            | '\u{1A55}'..='\u{1A7F}'                 // Tai Tham
            | '\u{1AB0}'..='\u{1AFF}'                 // combining extended
            | '\u{1B00}'..='\u{1B04}' | '\u{1B34}'..='\u{1B44}' // Balinese
            | '\u{1B6B}'..='\u{1B73}'                 // musical
            | '\u{1B80}'..='\u{1B82}' | '\u{1BA1}'..='\u{1BAD}' // Sundanese
            | '\u{1C24}'..='\u{1C37}'                 // Lepcha
            | '\u{1CD0}'..='\u{1CF9}'                 // Vedic extensions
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
            | '\u{10D69}'..='\u{10D6D}'              // Garay
            | '\u{11000}'..='\u{11002}' | '\u{11038}'..='\u{11046}' // Brahmi
            | '\u{11080}'..='\u{11082}' | '\u{110B0}'..='\u{110BA}' // Kaithi
            | '\u{11100}'..='\u{11102}' | '\u{11127}'..='\u{11134}' // Chakma
            | '\u{1122C}'..='\u{11237}' | '\u{1123E}' // Khojki
            | '\u{11300}'..='\u{11303}' | '\u{1133B}'..='\u{11340}' // Grantha
            | '\u{114B0}'..='\u{114BD}' | '\u{115AF}'..='\u{115B5}' // Newa/Siddham
            | '\u{1D165}'..='\u{1D169}' | '\u{1D16D}'..='\u{1D172}' // musical symbols
            | '\u{1E000}'..='\u{1E02A}'              // Glagolitic supplement
            | '\u{1E944}'..='\u{1E94A}'              // Adlam combining marks
    )
}

/// Byte offsets where a grapheme cluster may start, including `0` and `text.len()`.
///
/// Implements UAX #29 GB3 (`CRLF`), GB4/GB5 (`Control`/`CR`/`LF`), GB6-GB8
/// (`Hangul`), GB9 (`Extend`/`ZWJ`), GB9a (`SpacingMark`), GB9b (`Prepend`),
/// GB9c (`InCB` Indic conjuncts, with Sinhala ZWJ conjunct preservation),
/// GB11 (`Extended_Pictographic Extend* ZWJ × Extended_Pictographic`), and
/// GB12-GB13 (regional-indicator pairs).
pub fn grapheme_boundaries(text: &str) -> Vec<usize> {
    let mut boundaries = Vec::with_capacity(text.len().min(64) + 1);
    boundaries.push(0);
    let mut previous: Option<char> = None;
    let mut regional_run = 0_usize;
    let mut indic_state = 0_u8; // 0 = none, 1 = consonant (+ InCB=Extend), 2 = consonant + linker (+ InCB=Extend)
    let mut picto_state = 0_u8; // 0 = none, 1 = ExtPict (+ Extend), 2 = ExtPict Extend* ZWJ

    for (index, ch) in text.char_indices() {
        let mut continues = false;
        let ch_ctrl = is_gcb_control(ch);
        if let Some(prev) = previous {
            let prev_ctrl = is_gcb_control(prev);
            if prev == '\r' && ch == '\n' {
                // GB3: CR × LF.
                continues = true;
            } else if prev_ctrl || ch_ctrl {
                // GB4 / GB5: always break around Control, CR, LF.
                continues = false;
            } else if is_gcb_prepend(prev) {
                // GB9b: Prepend ×.
                continues = true;
            } else if is_regional_indicator(prev) && is_regional_indicator(ch) {
                // GB12 / GB13: pair consecutive regional indicators.
                continues = regional_run % 2 == 1;
            } else if hangul_continues(prev, ch) {
                // GB6 / GB7 / GB8.
                continues = true;
            } else if is_extending_mark(ch) {
                // GB9: × (Extend | ZWJ).
                continues = true;
            } else if is_gcb_spacing_mark(ch) {
                // GB9a: × SpacingMark.
                continues = true;
            } else if picto_state == 2 && is_extended_pictographic(ch) {
                // GB11: ExtPict Extend* ZWJ × ExtPict.
                continues = true;
            } else if indic_state == 2 && is_indic_consonant(ch) {
                // GB9c: InCB=Consonant [Extend Linker]* Linker [Extend Linker]* × Consonant.
                // Also keeps Sinhala ZWJ conjuncts (`Consonant + Al-Lakuna + ZWJ + Consonant`) intact.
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
        indic_state = if ch_ctrl || is_gcb_spacing_mark(ch) {
            0
        } else if is_indic_consonant(ch) {
            1
        } else if is_indic_linker(ch) && indic_state >= 1 {
            2
        } else if is_extending_mark(ch) {
            // Only true Extend/ZWJ keeps the GB9c sequence alive; SpacingMark broke above.
            indic_state
        } else {
            0
        };
        picto_state = if ch_ctrl {
            0
        } else if is_extended_pictographic(ch) {
            1
        } else if ch == '\u{200D}' && picto_state == 1 {
            2
        } else {
            u8::from(is_extending_mark(ch) && picto_state == 1)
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
