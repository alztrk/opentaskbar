//! Embedded UI localization catalogs — Engine V2 (25 languages, zero-alloc lookup).
//!
//! Canonical JSON files live in `crates/opentaskbar-core/locales` and are
//! compiled at build time (`build.rs`) into one deduplicated, immutable binary
//! table (`catalogs.bin`) embedded in read-only executable memory (`.rdata`),
//! plus a typed [`Key`] enum.
//!
//! Runtime lookup (`t_key`, `t_str`, `t_cow`, and compatible `t`) performs zero
//! JSON parsing, zero decompression, zero locking, and zero heap allocation on
//! every hit. The active locale tag index and its writing direction are packed
//! into a single `AtomicU16`, eliminating torn reads across concurrent threads.
//!
//! This module is also the single source of truth for the UI writing direction:
//! [`Direction`] derives from the active locale (or from the first strong
//! character for user-provided text) so no renderer hard-codes a language check.

use std::borrow::Cow;
use std::sync::atomic::{AtomicU16, Ordering};

mod generated {
    include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));
}

pub use generated::{DEFAULT_LOCALE_INDEX, Key, LANG_TAGS, NUM_KEYS, NUM_LANGS};

/// BCP 47 tag and native display name, in the order shown by the language picker.
///
/// The `languages!` macro invocation syntax is parsed by `cargo xtask gate i18n`.
macro_rules! languages {
    ($(($tag:literal, $name:literal)),+ $(,)?) => {
        /// BCP 47 tag and native display name, in the order shown by the language picker.
        pub const LANGUAGES: &[(&str, &str)] = &[$(($tag, $name)),+];
    };
}

languages! {
    ("ar", "العربية"),
    ("bg-BG", "Български"),
    ("de-DE", "Deutsch"),
    ("en-US", "English"),
    ("es-ES", "Español"),
    ("fr-FR", "Français"),
    ("hi-IN", "हिन्दी"),
    ("id-ID", "Bahasa Indonesia"),
    ("it-IT", "Italiano"),
    ("ja-JP", "日本語"),
    ("ko-KR", "한국어"),
    ("nl-NL", "Nederlands"),
    ("pl-PL", "Polski"),
    ("pt-BR", "Português (Brasil)"),
    ("ru-RU", "Русский"),
    ("si-LK", "සිංහල"),
    ("sr-Cyrl-RS", "Српски (ћирилица)"),
    ("sr-Latn-RS", "Srpski (latinica)"),
    ("sv-SE", "Svenska"),
    ("ta-LK", "தமிழ்"),
    ("tr-TR", "Türkçe"),
    ("uk-UA", "Українська"),
    ("yue-Hant-HK", "粵語 (香港)"),
    ("zh-CN", "中文(简体)"),
    ("zh-TW", "中文(台灣)"),
}

pub const DEFAULT_LANGUAGE: &str = "en-US";

/// Compact immutable handle for one embedded catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LocaleId(u8);

impl LocaleId {
    pub const fn index(self) -> usize {
        self.0 as usize
    }

    pub const fn tag(self) -> &'static str {
        LANGUAGES[self.0 as usize].0
    }

    pub const fn native_name(self) -> &'static str {
        LANGUAGES[self.0 as usize].1
    }

    pub fn direction(self) -> Direction {
        Direction::from_locale(self.tag())
    }
}

/// Embedded immutable catalog table (`catalogs.bin`, magic `OTL2`).
static CATALOG_BIN: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/catalogs.bin"));

#[inline]
fn read_u16_le(bytes: &[u8], pos: usize) -> Option<u16> {
    let end = pos.checked_add(2)?;
    let slice = bytes.get(pos..end)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

#[inline]
fn read_u32_le(bytes: &[u8], pos: usize) -> Option<u32> {
    let end = pos.checked_add(4)?;
    let slice = bytes.get(pos..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[derive(Clone, Copy)]
struct TableHeader {
    num_langs: usize,
    num_keys: usize,
    offsets_pos: usize,
    lens_pos: usize,
    values_blob_pos: usize,
    values_blob_len: usize,
    full_keys_pos: usize,
    leaf_keys_pos: usize,
    keys_blob_pos: usize,
    keys_blob_len: usize,
}

#[inline]
fn table_header() -> Option<TableHeader> {
    if CATALOG_BIN.get(0..4)? != b"OTL2" {
        return None;
    }
    let default_lang_index = read_u32_le(CATALOG_BIN, 40)? as usize;
    if default_lang_index != DEFAULT_LOCALE_INDEX {
        return None;
    }
    Some(TableHeader {
        num_langs: usize::from(read_u16_le(CATALOG_BIN, 4)?),
        num_keys: usize::from(read_u16_le(CATALOG_BIN, 6)?),
        offsets_pos: read_u32_le(CATALOG_BIN, 8)? as usize,
        lens_pos: read_u32_le(CATALOG_BIN, 12)? as usize,
        values_blob_pos: read_u32_le(CATALOG_BIN, 16)? as usize,
        values_blob_len: read_u32_le(CATALOG_BIN, 20)? as usize,
        full_keys_pos: read_u32_le(CATALOG_BIN, 24)? as usize,
        leaf_keys_pos: read_u32_le(CATALOG_BIN, 28)? as usize,
        keys_blob_pos: read_u32_le(CATALOG_BIN, 32)? as usize,
        keys_blob_len: read_u32_le(CATALOG_BIN, 36)? as usize,
    })
}

/// Returns the borrowed UTF-8 value for `(locale_idx, key_id)` directly from `.rdata`.
#[inline]
fn value_at(locale_idx: usize, key_id: usize) -> Option<&'static str> {
    let hdr = table_header()?;
    if locale_idx >= hdr.num_langs || key_id >= hdr.num_keys {
        return None;
    }
    let entry = locale_idx.checked_mul(hdr.num_keys)?.checked_add(key_id)?;
    let off_pos = hdr.offsets_pos.checked_add(entry.checked_mul(4)?)?;
    let len_pos = hdr.lens_pos.checked_add(entry.checked_mul(2)?)?;
    let off = read_u32_le(CATALOG_BIN, off_pos)? as usize;
    let len = usize::from(read_u16_le(CATALOG_BIN, len_pos)?);
    let end = off.checked_add(len)?;
    if end > hdr.values_blob_len {
        return None;
    }
    let blob_start = hdr.values_blob_pos.checked_add(off)?;
    let blob_end = hdr.values_blob_pos.checked_add(end)?;
    let slice = CATALOG_BIN.get(blob_start..blob_end)?;
    std::str::from_utf8(slice).ok()
}

/// Binary-searches a sorted key-record table (`offset: u32, len: u16, id: u16`).
fn find_key_in_table(
    table_pos: usize,
    count: usize,
    keys_blob: &[u8],
    query: &[u8],
) -> Option<usize> {
    let mut lo = 0usize;
    let mut hi = count;
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let rec = table_pos + mid * 8;
        let off = read_u32_le(CATALOG_BIN, rec)? as usize;
        let len = usize::from(read_u16_le(CATALOG_BIN, rec + 4)?);
        let id = usize::from(read_u16_le(CATALOG_BIN, rec + 6)?);
        let name = keys_blob.get(off..off.checked_add(len)?)?;
        match name.cmp(query) {
            std::cmp::Ordering::Equal => return Some(id),
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
        }
    }
    None
}

/// Zero-allocation lookup of either `"category.Key"` or legacy flat `"Key"`.
fn resolve_key_id(key: &str) -> Option<usize> {
    let hdr = table_header()?;
    let keys_blob = CATALOG_BIN.get(hdr.keys_blob_pos..hdr.keys_blob_pos + hdr.keys_blob_len)?;
    let query = key.as_bytes();
    if key.contains('.') {
        find_key_in_table(hdr.full_keys_pos, hdr.num_keys, keys_blob, query)
    } else {
        find_key_in_table(hdr.leaf_keys_pos, hdr.num_keys, keys_blob, query)
    }
}

/// Writing direction of a locale or of a run of text.
///
/// Layout code must branch on this value (or on [`direction`]) instead of
/// checking language tags directly, so adding Hebrew, Persian or Urdu later
/// needs no renderer changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Direction {
    #[default]
    Ltr,
    Rtl,
}

impl Direction {
    pub const fn is_rtl(self) -> bool {
        matches!(self, Self::Rtl)
    }

    pub const fn is_ltr(self) -> bool {
        matches!(self, Self::Ltr)
    }

    /// True when the inline start edge is the left edge (LTR only).
    pub const fn start_is_left(self) -> bool {
        self.is_ltr()
    }

    /// Allocation-free direction derived from a BCP 47 locale's language or
    /// script subtag (strictly position 2 per RFC 5646, so Unicode extension
    /// tokens like `-u-nu-latn` are never mistaken for a script subtag).
    pub fn from_locale(culture: &str) -> Self {
        let trimmed = culture.trim();
        let mut parts = trimmed.split(['-', '_']);
        let language = parts.next().unwrap_or_default();
        // Per BCP 47, the script subtag (4 alpha letters) only occupies the
        // position immediately after the primary language subtag.
        if let Some(second) = parts.next()
            && second.len() == 4
            && second.bytes().all(|b| b.is_ascii_alphabetic())
        {
            return if RTL_SCRIPTS.iter().any(|s| s.eq_ignore_ascii_case(second)) {
                Self::Rtl
            } else {
                Self::Ltr
            };
        }
        if RTL_LANGUAGES
            .iter()
            .any(|lang| lang.eq_ignore_ascii_case(language))
        {
            Self::Rtl
        } else {
            Self::Ltr
        }
    }

    /// Paragraph direction of `text`, following Unicode Bidirectional Algorithm
    /// P2/P3: skips isolate spans (`LRI`/`RLI`/`FSI` ... matching `PDI`), honors
    /// explicit `LRM`/`RLM`/`ALM` marks, ignores non-spacing combining marks,
    /// and selects the first strong character (defaulting to LTR).
    pub fn for_text(text: &str) -> Self {
        let mut isolate_depth = 0usize;
        for ch in text.chars() {
            match ch {
                '\u{2066}' | '\u{2067}' | '\u{2068}' => {
                    isolate_depth = isolate_depth.saturating_add(1);
                }
                '\u{2069}' => {
                    isolate_depth = isolate_depth.saturating_sub(1);
                }
                _ if isolate_depth > 0 => {}
                '\u{200E}' => return Self::Ltr,
                '\u{200F}' | '\u{061C}' => return Self::Rtl,
                _ if is_rtl_strong(ch) => return Self::Rtl,
                _ if is_ltr_strong(ch) => return Self::Ltr,
                _ => {}
            }
        }
        Self::Ltr
    }
}

/// True if `text` contains any strong RTL character anywhere inside it
/// (used to isolate mixed-direction arguments embedded inside LTR templates).
pub fn contains_rtl_strong(text: &str) -> bool {
    text.chars()
        .any(|ch| ch == '\u{200F}' || ch == '\u{061C}' || is_rtl_strong(ch))
}

/// Languages whose default script is right-to-left (BCP 47 primary subtags).
const RTL_LANGUAGES: &[&str] = &[
    "ar", "arc", "ckb", "dv", "fa", "he", "iw", "khw", "ks", "lrc", "mzn", "nqo", "prs", "ps",
    "sd", "syr", "ug", "ur", "yi",
];

/// ISO 15924 script subtags written right-to-left.
const RTL_SCRIPTS: &[&str] = &[
    "adlm", "arab", "hebr", "mand", "nkoo", "rohg", "samr", "syrc", "thaa", "yezi",
];

/// Strong LTR letter excluding combining non-spacing marks (`Other_Alphabetic` NSM).
fn is_ltr_strong(ch: char) -> bool {
    ch.is_alphabetic()
        && !matches!(
            ch as u32,
            0x0345 | 0x0591..=0x05C7 | 0x0610..=0x061A | 0x064B..=0x065F | 0x0670
        )
}

/// Strong right-to-left characters from scripts supported by DirectWrite/Unicode.
fn is_rtl_strong(ch: char) -> bool {
    let code = ch as u32;
    matches!(
        code,
        0x05BE | 0x05C0 | 0x05C3 | 0x05C6 | 0x05F3 | 0x05F4 // Hebrew strong punct
            | 0x0860..=0x086F // Syriac Supplement
            | 0x10A00..=0x10A5F // Kharoshthi
    ) || (ch.is_alphabetic()
        && matches!(
            code,
            0x0590..=0x05FF // Hebrew
            | 0x0600..=0x06FF // Arabic
            | 0x0700..=0x074F // Syriac
            | 0x0750..=0x077F // Arabic Supplement
            | 0x0780..=0x07BF // Thaana
            | 0x07C0..=0x07FF // NKo
            | 0x0800..=0x083F // Samaritan
            | 0x0840..=0x085F // Mandaic
            | 0x0870..=0x089F // Arabic Extended-B
            | 0x08A0..=0x08FF // Arabic Extended-A
            | 0xFB1D..=0xFDFF // Hebrew/Arabic presentation forms
            | 0xFE70..=0xFEFF // Arabic presentation forms-B
            | 0x10840..=0x1085F // Imperial Aramaic
            | 0x10900..=0x1091F // Phoenician
            | 0x10A60..=0x10A7F // Old South Arabian
            | 0x10D00..=0x10D3F // Hanifi Rohingya
            | 0x10E80..=0x10EBF // Yezidi
            | 0x10F70..=0x10FAF // Old Uyghur
            | 0x1E900..=0x1E95F // Adlam
            | 0x1EE00..=0x1EEFF // Arabic Mathematical Alphabetic Symbols
        ))
}

/// Single atomic word packing `(locale_index: u8) | ((is_rtl: u8) << 8)` so
/// concurrent readers never observe a new language paired with an old direction.
static CURRENT_STATE: AtomicU16 = AtomicU16::new(DEFAULT_LOCALE_INDEX as u16);

#[inline]
fn pack_state(locale_idx: usize, rtl: bool) -> u16 {
    (locale_idx as u16 & 0x00FF) | (u16::from(rtl) << 8)
}

#[inline]
fn current_state() -> (usize, Direction) {
    let raw = CURRENT_STATE.load(Ordering::Relaxed);
    let idx = (raw & 0x00FF) as usize;
    let safe_idx = if idx < LANGUAGES.len() {
        idx
    } else {
        DEFAULT_LOCALE_INDEX
    };
    let dir = if (raw >> 8) != 0 {
        Direction::Rtl
    } else {
        Direction::Ltr
    };
    (safe_idx, dir)
}

/// Active compact locale handle (one atomic load, zero locks).
#[inline]
pub fn current_locale() -> LocaleId {
    LocaleId(current_state().0 as u8)
}

/// Direction of the active UI language, read atomically with the active locale.
#[inline]
pub fn direction() -> Direction {
    current_state().1
}

/// Direction implied by `culture`, including regional and script variants.
pub fn direction_for(culture: &str) -> Direction {
    Direction::from_locale(culture)
}

/// Case-insensitive BCP 47 comparison treating `_` and `-` identically, with
/// zero heap allocation.
#[inline]
fn tag_eq_norm(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    ab.iter().zip(bb).all(|(&x, &y)| {
        let nx = if x == b'_' {
            b'-'
        } else {
            x.to_ascii_lowercase()
        };
        let ny = if y == b'_' {
            b'-'
        } else {
            y.to_ascii_lowercase()
        };
        nx == ny
    })
}

fn two_letter(culture: &str) -> &str {
    culture.split(['-', '_']).next().unwrap_or(culture)
}

/// Explicit aliases for tags whose language subtag alone is ambiguous.
///
/// Everything else is resolved by primary language: `ar-EG`, `en-GB`,
/// `es-MX`, `pt-PT` or `de-AT` reuse the one catalog of their language, so
/// regional variants never need a duplicated catalog. Chinese and Serbian are
/// script-sensitive and are listed here instead; Hong Kong Chinese resolves to
/// the Cantonese catalog while `zh-TW` keeps the Traditional Mandarin one.
const LOCALE_ALIASES: &[(&str, &str)] = &[
    ("sr-rs", "sr-Cyrl-RS"),
    ("sr-cyrl", "sr-Cyrl-RS"),
    ("sr-latn", "sr-Latn-RS"),
    ("zh-hans", "zh-CN"),
    ("zh-hant", "zh-TW"),
    ("zh-sg", "zh-CN"),
    ("zh-hk", "yue-Hant-HK"),
    ("zh-mo", "yue-Hant-HK"),
    ("zh-hant-hk", "yue-Hant-HK"),
    ("yue", "yue-Hant-HK"),
    ("ta-in", "ta-LK"),
];

/// Read-only view of alias mappings for validation gates and contract tests.
pub const fn locale_aliases() -> &'static [(&'static str, &'static str)] {
    LOCALE_ALIASES
}

fn find_locale_index(tag: &str) -> Option<usize> {
    LANGUAGES
        .iter()
        .position(|(candidate, _)| *candidate == tag)
}

/// Allocation-free resolver returning the index into [`LANGUAGES`].
fn resolve_index(culture: &str) -> Option<usize> {
    let trimmed = culture.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(idx) = LANGUAGES
        .iter()
        .position(|(tag, _)| tag_eq_norm(tag, trimmed))
    {
        return Some(idx);
    }
    let mut prefix = trimmed;
    loop {
        if let Some((_, target)) = LOCALE_ALIASES
            .iter()
            .find(|(alias, _)| tag_eq_norm(alias, prefix))
        {
            return find_locale_index(target);
        }
        let Some((head, _)) = prefix.rsplit_once(['-', '_']) else {
            break;
        };
        prefix = head;
    }
    let primary = two_letter(trimmed);
    LANGUAGES
        .iter()
        .position(|(tag, _)| two_letter(tag).eq_ignore_ascii_case(primary))
}

/// Resolves a BCP 47 tag (or a legacy Windows locale name) to an embedded catalog.
///
/// Exact tags win, then aliases by progressively shorter prefixes, then the
/// first catalog of the same primary language. Case and `_` separators are
/// normalized without allocating.
pub fn resolve(culture: &str) -> Option<&'static str> {
    resolve_index(culture).map(|idx| LANGUAGES[idx].0)
}

/// Resolves `culture` to a compact [`LocaleId`].
pub fn resolve_locale(culture: &str) -> Option<LocaleId> {
    resolve_index(culture).map(|idx| LocaleId(idx as u8))
}

/// True when a catalog (or a locale alias served by one) exists for this BCP 47 tag.
pub fn is_supported(culture: &str) -> bool {
    resolve_index(culture).is_some()
}

/// The currently active BCP 47 tag, e.g. `"tr-TR"`.
#[inline]
pub fn language() -> &'static str {
    LANGUAGES[current_state().0].0
}

/// Switch the UI language atomically with its writing direction. Returns false
/// for unsupported tags.
///
/// Aliases are stored in their resolved form (`ar-EG` becomes `ar`) so the
/// persisted choice always names an embedded catalog.
pub fn set_language(culture: &str) -> bool {
    let Some(idx) = resolve_index(culture) else {
        return false;
    };
    let rtl = Direction::from_locale(LANGUAGES[idx].0).is_rtl();
    CURRENT_STATE.store(pack_state(idx, rtl), Ordering::Relaxed);
    true
}

/// Initialize from a persisted settings value, falling back to the Windows UI language.
pub fn init(culture: Option<&str>) {
    if let Some(idx) = culture.and_then(resolve_index) {
        let rtl = Direction::from_locale(LANGUAGES[idx].0).is_rtl();
        CURRENT_STATE.store(pack_state(idx, rtl), Ordering::Relaxed);
        return;
    }
    let system = system_language();
    let _: bool = set_language(&system);
}

pub fn display_name(culture: &str) -> String {
    resolve_index(culture)
        .map(|idx| LANGUAGES[idx].1)
        .map_or_else(|| culture.to_owned(), str::to_owned)
}

/// Windows UI language mapped to the closest bundled catalog.
///
/// Prefers `GetUserDefaultUILanguage` so a user whose regional format differs
/// from their display language still gets the OS UI language on first run.
/// When `GetUserDefaultLocaleName` shares the same primary language, it is used
/// to preserve script/region distinctions (`sr-Latn-RS`, `zh-HK`, `zh-TW`).
pub fn system_language() -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{
            GetUserDefaultLocaleName, GetUserDefaultUILanguage,
        };
        // SAFETY: `GetUserDefaultUILanguage` is a parameterless Win32 query.
        let ui_langid = unsafe { GetUserDefaultUILanguage() };
        let ui_tag = language_for_langid(ui_langid);
        let ui_primary = two_letter(ui_tag);

        let mut buffer = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
        // SAFETY: `buffer` holds `buffer.len()` UTF-16 code units; the API writes
        // a null-terminated locale name within that capacity.
        let length = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
        if length > 1 {
            let name = String::from_utf16_lossy(&buffer[..length as usize - 1]);
            if let Some(locale_tag) = resolve(&name)
                && two_letter(locale_tag).eq_ignore_ascii_case(ui_primary)
            {
                return locale_tag.to_owned();
            }
        }
        ui_tag.to_owned()
    }
    #[cfg(not(windows))]
    {
        DEFAULT_LANGUAGE.to_owned()
    }
}

fn language_for_langid(id: u16) -> &'static str {
    // Script-sensitive Chinese and Serbian variants from the full LANGID.
    match id {
        // Chinese (Taiwan) keeps Traditional Mandarin; Hong Kong and Macau
        // Chinese select the Cantonese catalog.
        0x0404 => return "zh-TW",
        0x0c04 | 0x1404 => return "yue-Hant-HK",
        // Chinese (PRC and Singapore) use Simplified Chinese.
        0x0804 | 0x1004 => return "zh-CN",
        // Serbian Cyrillic / Latin variants.
        0x081a | 0x181a | 0x241a | 0x2c1a => return "sr-Latn-RS",
        0x281a => return "sr-Cyrl-RS",
        _ => {}
    }
    let primary = match id & 0x03ff {
        0x01 => "ar",
        0x02 => "bg",
        0x04 => "zh",
        0x07 => "de",
        0x09 => "en",
        0x0a => "es",
        0x0c => "fr",
        0x10 => "it",
        0x11 => "ja",
        0x12 => "ko",
        0x13 => "nl",
        0x15 => "pl",
        0x16 => "pt",
        0x19 => "ru",
        0x1a => "sr",
        0x1d => "sv",
        0x1f => "tr",
        0x21 => "id",
        0x22 => "uk",
        0x39 => "hi",
        0x49 => "ta",
        0x5b => "si",
        _ => "en",
    };
    LANGUAGES
        .iter()
        .find(|(tag, _)| two_letter(tag).eq_ignore_ascii_case(primary))
        .map_or(DEFAULT_LANGUAGE, |(tag, _)| tag)
}

/// Zero-allocation, lock-free O(1) lookup by compile-time [`Key`] for `locale`.
#[inline]
pub fn tr_key(locale: LocaleId, key: Key) -> &'static str {
    let key_id = key.id();
    value_at(locale.index(), key_id)
        .or_else(|| value_at(DEFAULT_LOCALE_INDEX, key_id))
        .unwrap_or("")
}

/// Zero-allocation, lock-free O(1) lookup by compile-time [`Key`] for the active locale.
#[inline]
pub fn t_key(key: Key) -> &'static str {
    tr_key(current_locale(), key)
}

/// Zero-allocation borrowed lookup for an explicit locale and string key.
///
/// Returns a `'static` slice from `.rdata` on hit, or `key` itself on miss.
pub fn tr_str<'a>(culture: &str, key: &'a str) -> &'a str {
    let Some(key_id) = resolve_key_id(key) else {
        return key;
    };
    let locale_idx = resolve_index(culture).unwrap_or(DEFAULT_LOCALE_INDEX);
    value_at(locale_idx, key_id)
        .or_else(|| value_at(DEFAULT_LOCALE_INDEX, key_id))
        .unwrap_or(key)
}

/// Zero-allocation borrowed lookup for the active locale and string key.
#[inline]
pub fn t_str(key: &str) -> &str {
    let Some(key_id) = resolve_key_id(key) else {
        return key;
    };
    let (locale_idx, _) = current_state();
    value_at(locale_idx, key_id)
        .or_else(|| value_at(DEFAULT_LOCALE_INDEX, key_id))
        .unwrap_or(key)
}

/// Borrowed-first lookup returning `Cow::Borrowed` on hit and `Cow::Owned` only on miss.
pub fn t_cow(key: &str) -> Cow<'static, str> {
    let Some(key_id) = resolve_key_id(key) else {
        return Cow::Owned(key.to_owned());
    };
    let (locale_idx, _) = current_state();
    value_at(locale_idx, key_id)
        .or_else(|| value_at(DEFAULT_LOCALE_INDEX, key_id))
        .map_or_else(|| Cow::Owned(key.to_owned()), Cow::Borrowed)
}

/// Returns `Some(&'static str)` when `key` exists in `culture` (with fallback to `en-US`).
pub fn lookup_static(culture: &str, key: &str) -> Option<&'static str> {
    let key_id = resolve_key_id(key)?;
    let locale_idx = resolve_index(culture).unwrap_or(DEFAULT_LOCALE_INDEX);
    value_at(locale_idx, key_id).or_else(|| value_at(DEFAULT_LOCALE_INDEX, key_id))
}

/// Translate `key` using the active language (owned `String` wrapper for existing callers).
pub fn t(key: &str) -> String {
    t_str(key).to_owned()
}

/// Translate `key` using an explicit culture (useful for previews/list boxes).
pub fn tr(culture: &str, key: &str) -> String {
    tr_str(culture, key).to_owned()
}

/// Abbreviated weekday in the requested culture (Sunday = 0).
pub fn weekday_short(culture: &str, day_of_week: u32) -> String {
    tr_str(
        culture,
        match day_of_week % 7 {
            0 => "WidgetWeekdayShortSun",
            1 => "WidgetWeekdayShortMon",
            2 => "WidgetWeekdayShortTue",
            3 => "WidgetWeekdayShortWed",
            4 => "WidgetWeekdayShortThu",
            5 => "WidgetWeekdayShortFri",
            _ => "WidgetWeekdayShortSat",
        },
    )
    .to_owned()
}

/// Sorted catalog keys for `culture`; empty when the tag is unsupported.
///
/// Exposed so integration key-parity tests can assert that all embedded
/// catalogs share one identical key set.
pub fn keys(culture: &str) -> Vec<String> {
    if resolve_index(culture).is_none() {
        return Vec::new();
    }
    let Some(hdr) = table_header() else {
        return Vec::new();
    };
    let Some(keys_blob) = CATALOG_BIN.get(hdr.keys_blob_pos..hdr.keys_blob_pos + hdr.keys_blob_len)
    else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(hdr.num_keys);
    for i in 0..hdr.num_keys {
        let rec = hdr.full_keys_pos + i * 8;
        let (Some(off), Some(len)) = (
            read_u32_le(CATALOG_BIN, rec),
            read_u16_le(CATALOG_BIN, rec + 4),
        ) else {
            break;
        };
        let start = off as usize;
        let end = start.saturating_add(usize::from(len));
        if let Some(name) = keys_blob
            .get(start..end)
            .and_then(|b| std::str::from_utf8(b).ok())
        {
            out.push(name.to_owned());
        }
    }
    out
}

/// Number of entries in a catalog (0 for an unsupported culture).
pub fn key_count(culture: &str) -> usize {
    if resolve_index(culture).is_none() {
        return 0;
    }
    table_header().map_or(0, |hdr| hdr.num_keys)
}

/// Writes an argument safely for interpolation.
///
/// When `isolate` is true, wraps in `FSI..PDI` and strips ALL embedding,
/// override, and isolate format controls (`U+202A..=U+202E`, `U+2066..=U+2069`)
/// so untrusted data cannot close or nest the outer isolate (UAX #9 BD9).
/// When `isolate` is false, strips unsafe embedding/override controls
/// (`U+202A..=U+202E`) while preserving legitimate directional marks.
#[inline]
fn push_interp_arg(out: &mut String, value: &str, isolate: bool) {
    if isolate {
        out.push('\u{2068}');
        for ch in value.chars() {
            if !crate::text::is_bidi_embedding_or_isolate(ch) {
                out.push(ch);
            }
        }
        out.push('\u{2069}');
    } else {
        for ch in value.chars() {
            if !crate::text::is_bidi_embedding_or_override(ch) {
                out.push(ch);
            }
        }
    }
}

/// Single-pass `{0}`, `{1}`, ... substitution into `out`, with optional inline
/// Unicode FSI/PDI isolation (zero intermediate `Vec`/`String` allocations).
///
/// Handles consecutive/nested braces (`{{0}}`, `{foo {0}}`) cleanly, preserves
/// out-of-range placeholders verbatim (`{5}`), and rejects signed prefixes (`{+0}`).
pub fn substitute_placeholders_into(
    out: &mut String,
    template: &str,
    args: &[&str],
    isolate: bool,
) {
    if args.is_empty() {
        out.push_str(template);
        return;
    }
    let extra: usize = args
        .iter()
        .map(|a| a.len() + if isolate { 6 } else { 0 })
        .sum();
    out.reserve(template.len() + extra);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            out.push('{');
            rest = after;
            continue;
        };
        let token = &after[..end];
        if let Some(inner) = token.find('{') {
            out.push('{');
            out.push_str(&after[..inner]);
            rest = &after[inner..];
            continue;
        }
        let is_ascii_index = !token.is_empty() && token.bytes().all(|b| b.is_ascii_digit());
        if is_ascii_index
            && let Ok(index) = token.parse::<usize>()
            && let Some(value) = args.get(index)
        {
            push_interp_arg(out, value, isolate);
        } else {
            out.push('{');
            out.push_str(&after[..=end]);
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
}

/// Single-pass `{0}`, `{1}`, ... substitution shared with `log::resolve_message`.
///
/// Inserted argument text is never rescanned, so an argument containing `"{1}"`
/// keeps its literal value.
pub fn substitute_placeholders(template: &str, args: &[&str]) -> String {
    if args.is_empty() {
        return template.to_owned();
    }
    let mut result = String::new();
    substitute_placeholders_into(&mut result, template, args, false);
    result
}

/// Single-pass `{0}`, `{1}`, ... substitution with inline FSI/PDI isolation.
pub fn substitute_placeholders_isolated(template: &str, args: &[&str]) -> String {
    if args.is_empty() {
        return template.to_owned();
    }
    let mut result = String::new();
    substitute_placeholders_into(&mut result, template, args, true);
    result
}

/// Named placeholder substitution (`{name}`) into `out`, supporting arbitrary
/// translator reordering and optional RTL FSI/PDI isolation.
pub fn substitute_named_into(
    out: &mut String,
    template: &str,
    args: &[(&str, &str)],
    isolate: bool,
) {
    if args.is_empty() {
        out.push_str(template);
        return;
    }
    out.reserve(template.len() + args.len() * 8);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            out.push('{');
            rest = after;
            continue;
        };
        let token = &after[..end];
        if let Some(inner) = token.find('{') {
            out.push('{');
            out.push_str(&after[..inner]);
            rest = &after[inner..];
            continue;
        }
        if let Some((_, value)) = args.iter().find(|(name, _)| *name == token) {
            push_interp_arg(out, value, isolate);
        } else {
            out.push('{');
            out.push_str(&after[..=end]);
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
}

/// Translate `key` with an explicit culture and fill its `{N}` placeholders.
///
/// In right-to-left locales each substituted argument is wrapped in Unicode
/// isolates (FSI ... PDI) inline without intermediate `Vec`/`String` allocations.
/// In LTR locales, any argument that itself contains strong RTL characters is
/// also isolated so mixed-direction names do not reorder surrounding punctuation.
pub fn t_fmt_culture(culture: &str, key: &str, args: &[&str]) -> String {
    let mut out = String::new();
    let template = tr_str(culture, key);
    let isolate =
        direction_for(culture).is_rtl() || args.iter().any(|arg| contains_rtl_strong(arg));
    substitute_placeholders_into(&mut out, template, args, isolate && !args.is_empty());
    out
}

/// Translate and format into a caller-owned buffer using the active language
/// (reads cached packed state directly with no locale resolution).
pub fn t_fmt_into(out: &mut String, key: &str, args: &[&str]) {
    let (locale_idx, dir) = current_state();
    let template = resolve_key_id(key)
        .and_then(|key_id| {
            value_at(locale_idx, key_id).or_else(|| value_at(DEFAULT_LOCALE_INDEX, key_id))
        })
        .unwrap_or(key);
    let isolate = dir.is_rtl() || args.iter().any(|arg| contains_rtl_strong(arg));
    substitute_placeholders_into(out, template, args, isolate && !args.is_empty());
}

/// Translate and replace `{0}`, `{1}`, ... placeholders with `args` using the active language.
pub fn t_fmt(key: &str, args: &[&str]) -> String {
    let mut out = String::new();
    t_fmt_into(&mut out, key, args);
    out
}

/// Translate and replace `{0}`, `{1}`, ... placeholders using a typed [`Key`].
pub fn t_fmt_key(key: Key, args: &[&str]) -> String {
    let (locale_idx, dir) = current_state();
    let template = tr_key(LocaleId(locale_idx as u8), key);
    let isolate = dir.is_rtl() || args.iter().any(|arg| contains_rtl_strong(arg));
    let mut out = String::new();
    substitute_placeholders_into(&mut out, template, args, isolate && !args.is_empty());
    out
}

/// Translate `key` with named `{name}` placeholders using an explicit culture.
pub fn t_fmt_named_culture(culture: &str, key: &str, args: &[(&str, &str)]) -> String {
    let template = tr_str(culture, key);
    let isolate =
        direction_for(culture).is_rtl() || args.iter().any(|(_, v)| contains_rtl_strong(v));
    let mut out = String::new();
    substitute_named_into(&mut out, template, args, isolate && !args.is_empty());
    out
}

/// Translate `key` with named `{name}` placeholders using the active language.
pub fn t_fmt_named(key: &str, args: &[(&str, &str)]) -> String {
    let (locale_idx, dir) = current_state();
    let template = resolve_key_id(key)
        .and_then(|key_id| {
            value_at(locale_idx, key_id).or_else(|| value_at(DEFAULT_LOCALE_INDEX, key_id))
        })
        .unwrap_or(key);
    let isolate = dir.is_rtl() || args.iter().any(|(_, v)| contains_rtl_strong(v));
    let mut out = String::new();
    substitute_named_into(&mut out, template, args, isolate && !args.is_empty());
    out
}

#[cfg(test)]
#[path = "../tests/unit/i18n_tests.rs"]
mod tests;
