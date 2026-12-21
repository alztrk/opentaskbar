//! Embedded UI localization catalogs (25 languages, `LanguageCatalog` parity).
//!
//! The JSON files live in `crates/opentaskbar-core/locales` and are compiled into
//! the binary (deflated by `build.rs`, inflated lazily for the one active locale),
//! so no loose resource files are needed at runtime. Lookup order
//! mirrors `LanguageCatalog.Get`: exact culture, a locale alias (script or
//! region variants that share one catalog), other cultures with the same
//! two-letter language code, then `en-US`, then the key itself. Product names,
//! keyboard shortcuts, URI schemes and OS identifiers stay untranslated.
//!
//! This module is also the single source of truth for the UI writing direction:
//! [`Direction`] derives from the active locale (or from the first strong
//! character for user-provided text) so no renderer hard-codes a language check.
//!
//! The catalogs only carry keys referenced from Rust code. Keys without a call
//! site are pruned so dead translations do not accumulate; key-set parity across
//! the 25 languages is enforced by `cargo xtask gate locale`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

/// BCP 47 tag and native display name, in the order shown by the language picker.
macro_rules! languages {
    ($(($tag:literal, $name:literal)),+ $(,)?) => {
        /// BCP 47 tag and native display name, in the order shown by the language picker.
        pub const LANGUAGES: &[(&str, &str)] = &[$(($tag, $name)),+];

        const CATALOG_SOURCES: &[(&str, &[u8])] =
            &[$(($tag, include_bytes!(concat!(env!("OUT_DIR"), "/", $tag, ".json.deflate")))),+];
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

    /// Direction implied by a locale's language or script subtag.
    ///
    /// The script subtag wins when present (`az-Arab` is RTL, `sr-Latn` is
    /// LTR); otherwise a small table of RTL languages decides.
    pub fn from_locale(culture: &str) -> Self {
        let lowered = culture.trim().to_ascii_lowercase().replace('_', "-");
        let mut parts = lowered.split('-');
        let language = parts.next().unwrap_or_default();
        let script =
            parts.find(|part| part.len() == 4 && part.chars().all(|ch| ch.is_ascii_alphabetic()));
        if let Some(script) = script {
            return if RTL_SCRIPTS.contains(&script) {
                Self::Rtl
            } else {
                Self::Ltr
            };
        }
        if RTL_LANGUAGES.contains(&language) {
            Self::Rtl
        } else {
            Self::Ltr
        }
    }

    /// Paragraph direction of `text`, following the Unicode Bidirectional
    /// Algorithm's P2/P3 rule: the first strong character decides, defaulting
    /// to LTR when there is none. Explicit marks and isolates are honoured.
    pub fn for_text(text: &str) -> Self {
        for ch in text.chars() {
            match ch {
                '\u{200E}' | '\u{2066}' => return Self::Ltr,
                '\u{200F}' | '\u{2067}' => return Self::Rtl,
                _ if is_rtl_strong(ch) => return Self::Rtl,
                _ if ch.is_alphabetic() => return Self::Ltr,
                _ => {}
            }
        }
        Self::Ltr
    }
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

/// Strong right-to-left characters from the scripts Windows can shape.
fn is_rtl_strong(ch: char) -> bool {
    let code = ch as u32;
    ch.is_alphabetic()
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
            | 0x08A0..=0x08FF // Arabic Extended-A
            | 0xFB1D..=0xFDFF // Hebrew/Arabic presentation forms
            | 0xFE70..=0xFEFF // Arabic presentation forms-B
            | 0x10840..=0x1085F // Imperial Aramaic
            | 0x10900..=0x1091F // Phoenician
            | 0x10A60..=0x10A7F // Old South Arabian
            | 0x10E80..=0x10EBF // Yezidi
            | 0x1E900..=0x1E95F // Adlam
        )
}

/// Direction of the active UI language, cached when the language changes.
pub fn direction() -> Direction {
    if CURRENT_DIRECTION.load(Ordering::Relaxed) == 1 {
        Direction::Rtl
    } else {
        Direction::Ltr
    }
}

/// Direction implied by `culture`, including regional and script variants.
pub fn direction_for(culture: &str) -> Direction {
    Direction::from_locale(culture)
}

static CURRENT_DIRECTION: AtomicU8 = AtomicU8::new(0);

/// Nested catalog: `category -> key -> translated value`.
type Catalog = HashMap<String, HashMap<String, String>>;

/// Resolves `"category.Key"` in a nested catalog. Legacy flat keys are also accepted
/// during migration so a partially converted catalog set keeps working.
fn catalog_lookup(catalog: &Catalog, key: &str) -> Option<String> {
    if let Some((category, leaf)) = key.split_once('.')
        && let Some(value) = catalog.get(category).and_then(|group| group.get(leaf))
    {
        return Some(value.clone());
    }
    for group in catalog.values() {
        if let Some(value) = group.get(key) {
            return Some(value.clone());
        }
    }
    None
}

fn flatten(catalog: &Catalog) -> Vec<String> {
    let mut keys: Vec<String> = catalog
        .iter()
        .flat_map(|(category, group)| {
            group
                .keys()
                .map(|key| format!("{category}.{key}"))
                .collect::<Vec<_>>()
        })
        .collect();
    keys.sort();
    keys
}

struct Catalogs {
    /// Parsed on demand. Keeping every catalog alive would cost several MiB of
    /// heap for a process that only ever displays one language.
    by_culture: RwLock<HashMap<&'static str, Arc<Catalog>>>,
}

static CATALOGS: OnceLock<Catalogs> = OnceLock::new();
static CURRENT: OnceLock<RwLock<&'static str>> = OnceLock::new();

fn catalogs() -> &'static Catalogs {
    CATALOGS.get_or_init(|| Catalogs {
        by_culture: RwLock::new(HashMap::with_capacity(2)),
    })
}

fn catalog_for(culture: &str) -> Option<Arc<Catalog>> {
    let tag = resolve(culture)?;
    let by_culture = &catalogs().by_culture;
    if let Some(catalog) = by_culture
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(tag)
    {
        return Some(Arc::clone(catalog));
    }
    let (_, source) = CATALOG_SOURCES
        .iter()
        .find(|(candidate, _)| *candidate == tag)?;
    let source = match miniz_oxide::inflate::decompress_to_vec_zlib(source) {
        Ok(source) => source,
        Err(error) => {
            // A broken catalog must never take down the dock; callers fall back to en-US.
            if tag == DEFAULT_LANGUAGE {
                eprintln!("localization: invalid en-US catalog: {error}");
            }
            return None;
        }
    };
    let parsed: Catalog = match serde_json::from_slice(&source) {
        Ok(catalog) => catalog,
        Err(error) => {
            // A broken catalog must never take down the dock; callers fall back to en-US.
            if tag == DEFAULT_LANGUAGE {
                eprintln!("localization: invalid en-US catalog: {error}");
            }
            return None;
        }
    };
    let catalog = {
        let mut guard = by_culture
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(guard.entry(tag).or_insert_with(|| Arc::new(parsed)))
    };
    Some(catalog)
}

fn current_slot() -> &'static RwLock<&'static str> {
    CURRENT.get_or_init(|| RwLock::new(DEFAULT_LANGUAGE))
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

/// Resolves a BCP 47 tag (or a legacy Windows locale name) to an embedded catalog.
///
/// Exact tags win, then aliases by progressively shorter prefixes, then the
/// first catalog of the same primary language. Case and `_` separators are
/// normalized.
fn resolve(culture: &str) -> Option<&'static str> {
    let normalized = culture.trim().replace('_', "-");
    if normalized.is_empty() {
        return None;
    }
    if let Some((tag, _)) = LANGUAGES
        .iter()
        .find(|(tag, _)| tag.eq_ignore_ascii_case(&normalized))
    {
        return Some(tag);
    }
    let lowered = normalized.to_ascii_lowercase();
    let mut prefix = lowered.as_str();
    loop {
        if let Some((_, tag)) = LOCALE_ALIASES.iter().find(|(alias, _)| *alias == prefix) {
            return Some(tag);
        }
        let Some((head, _)) = prefix.rsplit_once('-') else {
            break;
        };
        prefix = head;
    }
    let language = lowered.split('-').next().unwrap_or_default();
    LANGUAGES
        .iter()
        .find(|(tag, _)| two_letter(tag).eq_ignore_ascii_case(language))
        .map(|(tag, _)| *tag)
}

/// True when a catalog (or a locale alias served by one) exists for this BCP 47 tag.
pub fn is_supported(culture: &str) -> bool {
    resolve(culture).is_some()
}

/// The currently active BCP 47 tag, e.g. `"tr-TR"`.
pub fn language() -> &'static str {
    *current_slot()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Switch the UI language. Returns false for unsupported tags.
///
/// Aliases are stored in their resolved form (`ar-EG` becomes `ar`) so the
/// persisted choice always names an embedded catalog.
pub fn set_language(culture: &str) -> bool {
    let Some(tag) = resolve(culture) else {
        return false;
    };
    *current_slot()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = tag;
    CURRENT_DIRECTION.store(u8::from(direction_for(tag).is_rtl()), Ordering::Relaxed);
    true
}

/// Initialize from a persisted settings value, falling back to the Windows UI language.
pub fn init(culture: Option<&str>) {
    if let Some(tag) = culture.and_then(resolve) {
        set_language(tag);
        return;
    }
    set_language(&system_language());
}

pub fn display_name(culture: &str) -> String {
    resolve(culture)
        .and_then(|tag| {
            LANGUAGES
                .iter()
                .find(|(t, _)| *t == tag)
                .map(|(_, name)| *name)
        })
        .map_or_else(|| culture.to_owned(), str::to_owned)
}

/// Windows UI language mapped to the closest bundled catalog.
pub fn system_language() -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::{
            GetUserDefaultLocaleName, GetUserDefaultUILanguage,
        };
        // `GetUserDefaultLocaleName` keeps the script and region subtags
        // (`sr-Latn-RS`, `zh-HK`, `ar-SA`) that a bare LANGID would collapse.
        let mut buffer = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH
        // SAFETY: the buffer is valid for `buffer.len()` UTF-16 units and the
        // API only writes the locale name plus a terminator into it.
        let length = unsafe { GetUserDefaultLocaleName(buffer.as_mut_ptr(), buffer.len() as i32) };
        if length > 1 {
            let name = String::from_utf16_lossy(&buffer[..length as usize - 1]);
            if let Some(tag) = resolve(&name) {
                return tag.to_owned();
            }
        }
        // SAFETY: `GetUserDefaultUILanguage` is a parameterless Win32 query
        // with no preconditions; it only reads the thread/UI language.
        language_for_langid(unsafe { GetUserDefaultUILanguage() }).to_owned()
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
        0x241a => return "sr-Latn-RS",
        0x281a => return "sr-Cyrl-RS",
        _ => {}
    }
    let primary = match id & 0xff {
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

fn lookup(culture: &str, key: &str) -> Option<String> {
    if let Some(catalog) = resolve(culture).and_then(catalog_for)
        && let Some(value) = catalog_lookup(&catalog, key)
    {
        return Some(value.clone());
    }
    let prefix = two_letter(culture);
    for (tag, _) in CATALOG_SOURCES {
        if tag.eq_ignore_ascii_case(culture) || !two_letter(tag).eq_ignore_ascii_case(prefix) {
            continue;
        }
        if let Some(catalog) = catalog_for(tag)
            && let Some(value) = catalog_lookup(&catalog, key)
        {
            return Some(value.clone());
        }
    }
    if let Some(catalog) = catalog_for(DEFAULT_LANGUAGE)
        && let Some(value) = catalog_lookup(&catalog, key)
    {
        return Some(value.clone());
    }
    None
}

/// Translate `key` using the active language.
pub fn t(key: &str) -> String {
    lookup(language(), key).unwrap_or_else(|| key.to_owned())
}

/// Translate `key` using an explicit culture (useful for previews/list boxes).
pub fn tr(culture: &str, key: &str) -> String {
    lookup(culture, key).unwrap_or_else(|| key.to_owned())
}

/// Abbreviated weekday in the requested culture (Sunday = 0).
pub fn weekday_short(culture: &str, day_of_week: u32) -> String {
    tr(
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
}

/// Sorted catalog keys for `culture`; empty when the tag is unsupported.
///
/// Exposed so the integration key-parity tests can assert that all embedded
/// catalogs share one identical key set (§C3 / DoD #3).
pub fn keys(culture: &str) -> Vec<String> {
    catalog_for(culture)
        .map(|catalog| flatten(&catalog))
        .unwrap_or_default()
}

/// Number of entries in a catalog (0 for an unsupported culture).
pub fn key_count(culture: &str) -> usize {
    catalog_for(culture).map_or(0, |catalog| catalog.values().map(HashMap::len).sum())
}

/// Single-pass `{0}`, `{1}`, ... substitution shared with `log::resolve_message`.
///
/// Inserted argument text is never rescanned, so an argument containing `"{1}"` (or a template
/// with `{10}` and more) keeps its literal value.
pub fn substitute_placeholders(template: &str, args: &[&str]) -> String {
    if args.is_empty() {
        return template.to_owned();
    }
    let mut result = String::with_capacity(template.len() + args.len() * 8);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        result.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            result.push('{');
            rest = after;
            continue;
        };
        if let Ok(index) = after[..end].parse::<usize>() {
            if let Some(value) = args.get(index) {
                result.push_str(value);
            } else {
                result.push_str(&after[..=end]);
            }
        } else {
            result.push('{');
            result.push_str(&after[..=end]);
        }
        rest = &after[end + 1..];
    }
    result.push_str(rest);
    result
}

/// Translate `key` with an explicit culture and fill its placeholders.
///
/// In right-to-left locales each substituted argument is wrapped in Unicode
/// isolates (FSI … PDI) so a Latin app name, a number or a time inside an
/// Arabic sentence keeps its own direction instead of reordering the
/// surrounding punctuation. Left-to-right output is byte-identical to the
/// template substitution.
pub fn t_fmt_culture(culture: &str, key: &str, args: &[&str]) -> String {
    let template = tr(culture, key);
    if direction_for(culture).is_rtl() && !args.is_empty() {
        let isolated: Vec<String> = args
            .iter()
            .map(|arg| format!("\u{2068}{arg}\u{2069}"))
            .collect();
        let refs: Vec<&str> = isolated.iter().map(String::as_str).collect();
        return substitute_placeholders(&template, &refs);
    }
    substitute_placeholders(&template, args)
}

/// Translate and replace `{0}`, `{1}`, ... placeholders with `args` using the active language.
pub fn t_fmt(key: &str, args: &[&str]) -> String {
    t_fmt_culture(language(), key, args)
}

#[cfg(test)]
#[path = "../tests/unit/i18n_tests.rs"]
mod tests;
