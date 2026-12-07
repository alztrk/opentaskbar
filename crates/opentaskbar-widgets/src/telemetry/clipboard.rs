//! RAM-only clipboard history for the opt-in Clipboard widget.
//!
//! Privacy contract, enforced here and covered by tests:
//! - nothing is read from the clipboard unless the user granted consent
//!   ([`capture_update`] never calls its reader without it);
//! - history lives only in process memory: it is never serialized or written to disk, and
//!   [`ClipboardHistory::clear_all`] releases the backing allocation;
//! - the history is bounded: [`MAX_CLIPBOARD_ITEMS`] entries of at most
//!   [`MAX_CLIPBOARD_ITEM_BYTES`] UTF-8 bytes each, cut on a character boundary.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

pub use opentaskbar_platform::clipboard::{ReadOutcome, SkipReason};

/// Most entries kept at once (pinned entries included).
pub const MAX_CLIPBOARD_ITEMS: usize = 20;
/// Most entries that may be pinned at once.
pub const MAX_CLIPBOARD_PINNED: usize = 5;
/// Per-entry cap in UTF-8 bytes; longer text is cut on a character boundary.
pub const MAX_CLIPBOARD_ITEM_BYTES: usize = 4096;
/// Characters shown in a one-line row preview.
pub const CLIPBOARD_PREVIEW_CHARS: usize = 64;

/// Content class used to pick the row glyph and to render color swatches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClipboardKind {
    Text,
    Url,
    Code,
    /// `#RGB` or `#RRGGBB`.
    ColorHex,
}

/// One remembered clip. Text is private to the store; the UI reads previews.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardEntry {
    pub id: u64,
    text: String,
    pub kind: ClipboardKind,
    pub pinned: bool,
    /// The original text exceeded [`MAX_CLIPBOARD_ITEM_BYTES`] and was cut.
    pub truncated: bool,
}

impl ClipboardEntry {
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Single-line preview with whitespace collapsed, ellipsized at
    /// [`CLIPBOARD_PREVIEW_CHARS`] characters.
    #[must_use]
    pub fn preview(&self) -> String {
        preview_line(&self.text, CLIPBOARD_PREVIEW_CHARS)
    }

    /// RGB value of a [`ClipboardKind::ColorHex`] entry.
    #[must_use]
    pub fn color(&self) -> Option<(u8, u8, u8)> {
        if self.kind == ClipboardKind::ColorHex {
            parse_hex_color(&self.text)
        } else {
            None
        }
    }
}

/// What [`ClipboardHistory::push`] did with a new clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushOutcome {
    /// A new entry was stored.
    Added,
    /// An identical entry existed and moved to the top (pin state preserved).
    Promoted,
    /// Empty or whitespace-only text was dropped.
    Ignored,
}

/// Bounded, deduplicated, pin-aware history. Order: pinned entries first, then unpinned
/// newest-first.
#[derive(Debug, Default)]
pub struct ClipboardHistory {
    items: Vec<ClipboardEntry>,
    next_id: u64,
    /// Count of genuinely new entries; lets the UI tell an echo of its own copy from news.
    added_seq: u64,
}

impl ClipboardHistory {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            items: Vec::new(),
            next_id: 1,
            added_seq: 0,
        }
    }

    #[must_use]
    pub fn entries(&self) -> &[ClipboardEntry] {
        &self.items
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[must_use]
    pub fn pinned_count(&self) -> usize {
        self.items.iter().filter(|entry| entry.pinned).count()
    }

    #[must_use]
    pub fn added_seq(&self) -> u64 {
        self.added_seq
    }

    #[must_use]
    pub fn get(&self, id: u64) -> Option<&ClipboardEntry> {
        self.items.iter().find(|entry| entry.id == id)
    }

    /// Stores `text`, or promotes an identical entry. Returns the outcome and the entry id.
    pub fn push(&mut self, text: &str) -> (PushOutcome, Option<u64>) {
        if text.trim().is_empty() {
            return (PushOutcome::Ignored, None);
        }
        let (text, truncated) = truncate_utf8(text, MAX_CLIPBOARD_ITEM_BYTES);
        if let Some(index) = self.items.iter().position(|entry| entry.text == text) {
            let id = self.items[index].id;
            self.promote(index);
            return (PushOutcome::Promoted, Some(id));
        }
        let id = self.next_id;
        self.next_id += 1;
        self.added_seq += 1;
        let entry = ClipboardEntry {
            id,
            kind: classify(&text),
            text,
            pinned: false,
            truncated,
        };
        let first_unpinned = self.pinned_count();
        self.items.insert(first_unpinned, entry);
        self.evict_overflow();
        (PushOutcome::Added, Some(id))
    }

    /// Moves the entry at `index` to the top of its section (pinned or unpinned).
    fn promote(&mut self, index: usize) {
        let section_start = if self.items[index].pinned {
            0
        } else {
            self.pinned_count()
        };
        if index > section_start {
            self.items[section_start..=index].rotate_right(1);
        }
    }

    /// Drops the oldest unpinned entries beyond [`MAX_CLIPBOARD_ITEMS`].
    fn evict_overflow(&mut self) {
        while self.items.len() > MAX_CLIPBOARD_ITEMS {
            match self.items.iter().rposition(|entry| !entry.pinned) {
                Some(index) => {
                    self.items.remove(index);
                }
                None => {
                    self.items.truncate(MAX_CLIPBOARD_ITEMS);
                }
            }
        }
    }

    /// Pins or unpins an entry. Pinning is refused (returns `false`) past
    /// [`MAX_CLIPBOARD_PINNED`] pinned entries or for an unknown id.
    pub fn toggle_pin(&mut self, id: u64) -> bool {
        let Some(index) = self.items.iter().position(|entry| entry.id == id) else {
            return false;
        };
        let pinning = !self.items[index].pinned;
        if pinning && self.pinned_count() >= MAX_CLIPBOARD_PINNED {
            return false;
        }
        let mut entry = self.items.remove(index);
        entry.pinned = pinning;
        // A newly pinned entry joins the end of the pinned block; an unpinned one returns
        // to the top of the unpinned block.
        let target = self.pinned_count();
        self.items.insert(target, entry);
        true
    }

    /// Promotes an entry to the top of its section; `false` for an unknown id.
    pub fn promote_id(&mut self, id: u64) -> bool {
        match self.items.iter().position(|entry| entry.id == id) {
            Some(index) => {
                self.promote(index);
                true
            }
            None => false,
        }
    }

    /// Removes every unpinned entry.
    pub fn clear_unpinned(&mut self) {
        self.items.retain(|entry| entry.pinned);
        self.items.shrink_to_fit();
    }

    /// Removes every entry and releases the backing allocation.
    pub fn clear_all(&mut self) {
        self.items.clear();
        self.items.shrink_to_fit();
    }
}

/// Cuts `text` to at most `max_bytes` bytes without splitting a character.
/// Returns the text and whether it was shortened.
#[must_use]
pub fn truncate_utf8(text: &str, max_bytes: usize) -> (String, bool) {
    if text.len() <= max_bytes {
        return (text.to_owned(), false);
    }
    let end = text.floor_char_boundary(max_bytes);
    (text[..end].to_owned(), true)
}

/// Whitespace-collapsed single line of at most `max_chars` characters, with an ellipsis
/// when shortened. Counts characters, so CJK and emoji never split.
#[must_use]
pub fn preview_line(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    let mut pending_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }
        if count + usize::from(pending_space) + 1 > max_chars {
            out.push('\u{2026}');
            return out;
        }
        if pending_space {
            out.push(' ');
            count += 1;
            pending_space = false;
        }
        out.push(ch);
        count += 1;
    }
    out
}

/// Parses `#RGB` / `#RRGGBB` (hex digits only) into an RGB triple.
#[must_use]
pub fn parse_hex_color(text: &str) -> Option<(u8, u8, u8)> {
    let digits = text.trim().strip_prefix('#')?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let nibble = |b: u8| {
        char::from(b)
            .to_digit(16)
            .and_then(|d| u8::try_from(d).ok())
    };
    let bytes = digits.as_bytes();
    match bytes.len() {
        3 => {
            let (r, g, b) = (nibble(bytes[0])?, nibble(bytes[1])?, nibble(bytes[2])?);
            Some((r * 17, g * 17, b * 17))
        }
        6 => {
            let pair = |i: usize| Some(nibble(bytes[i])? * 16 + nibble(bytes[i + 1])?);
            Some((pair(0)?, pair(2)?, pair(4)?))
        }
        _ => None,
    }
}

fn is_url(text: &str) -> bool {
    let lower_prefix = |prefix: &str| {
        text.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    };
    (lower_prefix("http://") || lower_prefix("https://"))
        && !text.chars().any(char::is_whitespace)
        && text.contains('.')
}

fn looks_like_code(text: &str) -> bool {
    text.lines().filter(|line| !line.trim().is_empty()).count() > 1
        || (text.contains('{') && text.contains('}'))
        || ["=>", "fn ", "def ", "const ", "import "]
            .iter()
            .any(|token| text.contains(token))
}

/// Classifies a clip. Order matters: a color or URL is never mistaken for code.
#[must_use]
pub fn classify(text: &str) -> ClipboardKind {
    let trimmed = text.trim();
    if parse_hex_color(trimmed).is_some() {
        ClipboardKind::ColorHex
    } else if is_url(trimmed) {
        ClipboardKind::Url
    } else if looks_like_code(trimmed) {
        ClipboardKind::Code
    } else {
        ClipboardKind::Text
    }
}

static HISTORY: Mutex<ClipboardHistory> = Mutex::new(ClipboardHistory::new());
static CAPTURE_ENABLED: AtomicBool = AtomicBool::new(false);

/// Runs `f` on the process-wide history (poison-tolerant).
pub fn with_history<R>(f: impl FnOnce(&mut ClipboardHistory) -> R) -> R {
    let mut guard: MutexGuard<'_, ClipboardHistory> = HISTORY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    f(&mut guard)
}

/// Arms or disarms capture. Disarming also wipes the history so nothing lingers.
pub fn set_capture_enabled(enabled: bool) {
    CAPTURE_ENABLED.store(enabled, Ordering::Release);
    if !enabled {
        with_history(ClipboardHistory::clear_all);
    }
}

#[must_use]
pub fn capture_enabled() -> bool {
    CAPTURE_ENABLED.load(Ordering::Acquire)
}

/// Result of handling one clipboard-change notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureResult {
    /// No consent: the clipboard was not touched.
    Blocked,
    /// A password manager (or similar) opted out; the content was not read.
    Skipped(SkipReason),
    /// Not text, or the clipboard was busy; nothing stored.
    Nothing,
    Stored(PushOutcome),
}

/// Handles one clipboard-change notification. `read` is only called when `consent` is
/// granted, so a revoked or never-granted consent cannot reach the clipboard at all. The
/// clipboard is read before `store` runs, so no lock is held while it is open.
pub fn capture_update(
    consent: bool,
    read: impl FnOnce() -> ReadOutcome,
    store: impl FnOnce(&str) -> PushOutcome,
) -> CaptureResult {
    if !consent {
        return CaptureResult::Blocked;
    }
    match read() {
        ReadOutcome::Text(text) => CaptureResult::Stored(store(&text)),
        ReadOutcome::Skipped(reason) => CaptureResult::Skipped(reason),
        ReadOutcome::NoText | ReadOutcome::Busy => CaptureResult::Nothing,
    }
}

/// Listener callback: captures the current clipboard into the process-wide history.
/// Returns `true` when the visible history changed.
pub fn handle_clipboard_update() -> bool {
    let result = capture_update(
        capture_enabled(),
        opentaskbar_platform::clipboard::read_text,
        |text| with_history(|history| history.push(text).0),
    );
    matches!(
        result,
        CaptureResult::Stored(PushOutcome::Added | PushOutcome::Promoted)
    )
}

#[cfg(test)]
mod tests;
