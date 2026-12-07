//! Clipboard History widget: the opt-in, RAM-only history of recent text clips.
//!
//! Privacy model (also documented in `PRIVACY.md`):
//! - Nothing is read, and no clipboard listener exists, until the user explicitly grants
//!   [`DockSettings::clipboard_history_consent`] and the widget is enabled.
//! - Capture is event-driven (`WM_CLIPBOARDUPDATE`); there is no polling timer.
//! - Clips live only in process memory ([`telemetry::ClipboardHistory`]) and are wiped when
//!   consent is withdrawn, the widget is disabled or the app exits.
//!
//! This module owns the listener lifecycle ([`ClipboardCapture`]), the copy-back action and
//! the flyout / chip builders. The history store and its limits live in
//! `opentaskbar_widgets::telemetry`.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use opentaskbar_core::i18n as loc;
use opentaskbar_core::settings::DockSettings;
use opentaskbar_platform::clipboard::{ClipboardListener, WriteError, windows_history_enabled};

use super::telemetry::{
    ClipboardKind, MAX_CLIPBOARD_PINNED, capture_enabled, handle_clipboard_update,
    set_capture_enabled, with_history,
};
use crate::design::Rgb;
use crate::dock::dynamic_island::SurfaceAtmosphere;
use crate::ui::flyout::{FlyoutBlock, FlyoutSpec, LiveUpdateHandle};

/// Segoe Fluent Icons "Paste" glyph shared by the chip, flyout and settings card.
pub const CLIPBOARD_GLYPH: u16 = 0xE77F;
pub const CLIPBOARD_GLYPH_STR: &str = "\u{E77F}";
/// Segoe Fluent Icons "Lock" glyph shown while permission is pending.
pub const LOCK_GLYPH: u16 = 0xE72E;
pub const LOCK_GLYPH_STR: &str = "\u{E72E}";
const CHECK_GLYPH: u16 = 0xE73E;
const INFO_GLYPH: u16 = 0xE946;
const LINK_GLYPH: u16 = 0xE71B;
const CODE_GLYPH: u16 = 0xE943;
const TEXT_GLYPH: u16 = 0xE8C8;
/// Windows' own clipboard history page (`Win+V`).
pub const WINDOWS_CLIPBOARD_SETTINGS_URI: &str = "ms-settings:clipboard";

/// Flyout action IDs; clip rows use [`row_action_ids`].
pub const ACTION_ALLOW: u32 = 1;
pub const ACTION_WIN_SETTINGS: u32 = 2;
pub const ACTION_CLEAR: u32 = 3;
pub const ACTION_PAUSE: u32 = 4;
const ROW_ACTION_BASE: u32 = 1000;
/// Largest entry id whose two row action ids still fit in `u32`.
const MAX_ROW_ENTRY_ID: u64 = (u32::MAX as u64 - ROW_ACTION_BASE as u64) / 2 - 1;
/// How long a failed listener registration waits before the next attempt.
const LISTENER_RETRY: Duration = Duration::from_secs(30);

/// Visual mood shared by the dock chip, Dynamic Island and flyout atmosphere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClipboardMood {
    /// Awaiting the user's explicit consent: nothing is captured.
    Locked,
    /// Consent granted, no clips yet.
    ListeningEmpty,
    /// Clips present; `has_pinned` adds the golden pin glint.
    Active { has_pinned: bool },
}

impl ClipboardMood {
    #[must_use]
    pub fn from_state(consent: bool, count: usize, pinned: usize) -> Self {
        if !consent {
            Self::Locked
        } else if count == 0 {
            Self::ListeningEmpty
        } else {
            Self::Active {
                has_pinned: pinned > 0,
            }
        }
    }

    /// Strength of the accent bloom behind the emblem on cached surfaces.
    #[must_use]
    pub fn bloom_alpha(self, is_dark: bool) -> f32 {
        match (self, is_dark) {
            (Self::Active { .. }, true) => 0.30,
            (Self::Active { .. }, false) => 0.22,
            (_, true) => 0.22,
            (_, false) => 0.16,
        }
    }
}

/// Current mood from the persisted consent and the process-wide history.
#[must_use]
pub fn current_mood(settings: &DockSettings) -> ClipboardMood {
    let (count, pinned) = with_history(|history| (history.len(), history.pinned_count()));
    ClipboardMood::from_state(settings.clipboard_history_consent(), count, pinned)
}

/// Mood accent used for the chip glyph and flyout icon well; the same accent the surface
/// atmosphere uses, so chip, island and flyout always agree.
#[must_use]
pub fn mood_accent(mood: ClipboardMood, is_dark: bool) -> Rgb {
    SurfaceAtmosphere::Clipboard(mood).palette(is_dark).accent
}

/// Chip glyph: a padlock while locked, the clipboard otherwise.
#[must_use]
pub fn chip_glyph(mood: ClipboardMood) -> &'static str {
    if mood == ClipboardMood::Locked {
        LOCK_GLYPH_STR
    } else {
        CLIPBOARD_GLYPH_STR
    }
}

/// Chip label: `Locked`, `No clips` or the clip count. Never contains clip text.
#[must_use]
pub fn chip_label(mood: ClipboardMood, count: usize) -> String {
    match mood {
        ClipboardMood::Locked => loc::t("WidgetClipboardChipLocked"),
        ClipboardMood::ListeningEmpty => loc::t("WidgetClipboardChipEmpty"),
        ClipboardMood::Active { .. } => count.to_string(),
    }
}

/// Count and mood for the dock chip, read in one lock.
#[must_use]
pub fn chip_state(settings: &DockSettings) -> (ClipboardMood, usize) {
    let consent = settings.clipboard_history_consent();
    let (count, pinned) = with_history(|history| (history.len(), history.pinned_count()));
    (ClipboardMood::from_state(consent, count, pinned), count)
}

/// `(copy, pin)` action ids of a clip row, or `None` for an id too large to encode.
#[must_use]
pub fn row_action_ids(entry_id: u64) -> Option<(u32, u32)> {
    if entry_id == 0 || entry_id > MAX_ROW_ENTRY_ID {
        return None;
    }
    let base = ROW_ACTION_BASE + u32::try_from(entry_id).ok()? * 2;
    Some((base, base + 1))
}

/// What a clicked clip-row action id means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    Copy(u64),
    TogglePin(u64),
}

#[must_use]
pub fn decode_row_action(action: u32) -> Option<RowAction> {
    let offset = action.checked_sub(ROW_ACTION_BASE)?;
    let entry_id = u64::from(offset / 2);
    if entry_id == 0 {
        return None;
    }
    Some(if offset % 2 == 0 {
        RowAction::Copy(entry_id)
    } else {
        RowAction::TogglePin(entry_id)
    })
}

/// Everything a flyout needs about one clip, copied out of the store so the spec builder
/// never holds the history lock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipRowView {
    pub id: u64,
    pub preview: String,
    pub kind: ClipboardKind,
    pub color: Option<Rgb>,
    pub pinned: bool,
    pub truncated: bool,
}

/// Point-in-time view of the widget state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipboardSnapshot {
    pub consent: bool,
    pub mood: ClipboardMood,
    pub rows: Vec<ClipRowView>,
    pub pinned: usize,
    pub added_seq: u64,
    /// `Win+V` history state from the registry; `None` when it was never configured.
    pub windows_history: Option<bool>,
}

impl ClipboardSnapshot {
    /// Reads the consent and the history. The registry is read only for an open flyout.
    #[must_use]
    pub fn capture(settings: &DockSettings, with_windows_state: bool) -> Self {
        let consent = settings.clipboard_history_consent();
        let (rows, pinned, added_seq) = with_history(|history| {
            let rows = if consent {
                history
                    .entries()
                    .iter()
                    .map(|entry| ClipRowView {
                        id: entry.id,
                        preview: entry.preview(),
                        kind: entry.kind,
                        color: entry.color(),
                        pinned: entry.pinned,
                        truncated: entry.truncated,
                    })
                    .collect()
            } else {
                Vec::new()
            };
            (rows, history.pinned_count(), history.added_seq())
        });
        Self {
            consent,
            mood: ClipboardMood::from_state(consent, rows.len(), pinned),
            rows,
            pinned,
            added_seq,
            windows_history: with_windows_state.then(windows_history_enabled).flatten(),
        }
    }
}

fn windows_history_label(state: Option<bool>) -> String {
    loc::t(if state == Some(true) {
        "WidgetClipboardOn"
    } else {
        "WidgetClipboardOff"
    })
}

/// Status line under the flyout title: permission, `Win+V` state or the clip count.
#[must_use]
pub fn status_subtitle(snapshot: &ClipboardSnapshot) -> String {
    match snapshot.mood {
        ClipboardMood::Locked => loc::t("WidgetClipboardStatusLocked"),
        ClipboardMood::ListeningEmpty => loc::t_fmt(
            "WidgetClipboardWinVStatus",
            &[&windows_history_label(snapshot.windows_history)],
        ),
        ClipboardMood::Active { .. } => loc::t_fmt(
            "WidgetClipboardStatusActive",
            &[&clip_count_text(snapshot.rows.len())],
        ),
    }
}

pub fn clip_count_text(count: usize) -> String {
    if count == 1 {
        loc::t("ClipboardClipCountOne")
    } else {
        loc::t_fmt("ClipboardClipCountMany", &[&count.to_string()])
    }
}

fn kind_glyph(kind: ClipboardKind) -> u16 {
    match kind {
        ClipboardKind::Text | ClipboardKind::ColorHex => TEXT_GLYPH,
        ClipboardKind::Url => LINK_GLYPH,
        ClipboardKind::Code => CODE_GLYPH,
    }
}

fn kind_label(kind: ClipboardKind) -> String {
    loc::t(match kind {
        ClipboardKind::Text => "WidgetClipboardKindText",
        ClipboardKind::Url => "WidgetClipboardKindLink",
        ClipboardKind::Code => "WidgetClipboardKindCode",
        ClipboardKind::ColorHex => "WidgetClipboardKindColor",
    })
}

/// Transient flyout state that is not part of the history itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FlyoutUi {
    /// Entry that was just copied, with the history's `added_seq` at that moment. The
    /// highlight lapses as soon as a genuinely new clip arrives.
    pub copied: Option<(u64, u64)>,
    /// A pin was refused because [`MAX_CLIPBOARD_PINNED`] clips are already pinned.
    pub pin_limit_hit: bool,
}

fn clip_row(row: &ClipRowView, copied: bool) -> Option<FlyoutBlock> {
    let (id, pin_id) = row_action_ids(row.id)?;
    let subtitle = if row.truncated {
        format!(
            "{} · {}",
            kind_label(row.kind),
            loc::t("WidgetClipboardTruncated")
        )
    } else {
        kind_label(row.kind)
    };
    let badge = if copied {
        Some(loc::t("WidgetClipboardCopied"))
    } else if row.pinned {
        Some(loc::t("WidgetClipboardPinned"))
    } else {
        None
    };
    Some(FlyoutBlock::ClipRow {
        id,
        pin_id,
        glyph: kind_glyph(row.kind),
        swatch: row.color,
        title: row.preview.clone(),
        subtitle: Some(subtitle),
        badge,
        pinned: row.pinned,
        copied,
    })
}

fn bullet(glyph: Option<u16>, color: Rgb, key: &str) -> FlyoutBlock {
    FlyoutBlock::Bullet {
        glyph,
        glyph_color: color,
        text: loc::t(key),
    }
}

/// Builds the Clipboard History flyout for `snapshot`.
#[must_use]
pub fn build_clipboard_flyout(
    snapshot: &ClipboardSnapshot,
    ui: FlyoutUi,
    is_dark: bool,
) -> FlyoutSpec {
    let mood = snapshot.mood;
    let accent = mood_accent(mood, is_dark);
    let mut blocks = Vec::new();
    match mood {
        ClipboardMood::Locked => {
            blocks.push(FlyoutBlock::HeroHeader {
                glyph: LOCK_GLYPH,
                glyph_color: accent,
                title: loc::t("WidgetClipboardConsentTitle"),
                subtitle: Some(status_subtitle(snapshot)),
                right_value: None,
            });
            blocks.push(bullet(None, accent, "WidgetClipboardConsentIntro"));
            for key in [
                "WidgetClipboardPointRam",
                "WidgetClipboardPointLimit",
                "WidgetClipboardPointPasswords",
                "WidgetClipboardPointCompat",
            ] {
                blocks.push(bullet(Some(CHECK_GLYPH), accent, key));
            }
            blocks.push(FlyoutBlock::ButtonBar(vec![(
                ACTION_ALLOW,
                loc::t("WidgetClipboardAllow"),
                true,
            )]));
            blocks.push(FlyoutBlock::ButtonBar(vec![(
                ACTION_WIN_SETTINGS,
                loc::t("WidgetClipboardWinSettings"),
                false,
            )]));
        }
        ClipboardMood::ListeningEmpty => {
            blocks.push(FlyoutBlock::HeroHeader {
                glyph: CLIPBOARD_GLYPH,
                glyph_color: accent,
                title: loc::t("WidgetClipboard"),
                subtitle: Some(status_subtitle(snapshot)),
                right_value: None,
            });
            blocks.push(bullet(Some(INFO_GLYPH), accent, "WidgetClipboardEmptyHint"));
            blocks.push(FlyoutBlock::ButtonBar(vec![
                (
                    ACTION_WIN_SETTINGS,
                    loc::t("WidgetClipboardWinVSettings"),
                    false,
                ),
                (ACTION_PAUSE, loc::t("WidgetClipboardPause"), false),
            ]));
        }
        ClipboardMood::Active { .. } => {
            blocks.push(FlyoutBlock::HeroHeader {
                glyph: CLIPBOARD_GLYPH,
                glyph_color: accent,
                title: loc::t("WidgetClipboard"),
                subtitle: Some(status_subtitle(snapshot)),
                right_value: None,
            });
            let copied_id = ui
                .copied
                .filter(|(_, seq)| *seq == snapshot.added_seq)
                .map(|(id, _)| id);
            blocks.extend(
                snapshot
                    .rows
                    .iter()
                    .filter_map(|row| clip_row(row, copied_id == Some(row.id))),
            );
            if ui.pin_limit_hit {
                blocks.push(FlyoutBlock::Bullet {
                    glyph: Some(INFO_GLYPH),
                    glyph_color: accent,
                    text: loc::t_fmt(
                        "WidgetClipboardPinLimit",
                        &[&MAX_CLIPBOARD_PINNED.to_string()],
                    ),
                });
            }
            blocks.push(FlyoutBlock::Separator);
            blocks.push(FlyoutBlock::ButtonBar(vec![(
                ACTION_CLEAR,
                loc::t(if snapshot.pinned > 0 {
                    "WidgetClipboardClearUnpinned"
                } else {
                    "WidgetClipboardClearAll"
                }),
                false,
            )]));
            blocks.push(FlyoutBlock::ButtonBar(vec![
                (
                    ACTION_WIN_SETTINGS,
                    loc::t("WidgetClipboardWinVSettings"),
                    false,
                ),
                (ACTION_PAUSE, loc::t("WidgetClipboardPause"), false),
            ]));
            blocks.push(FlyoutBlock::StatRow {
                label: loc::t("WidgetClipboardWinV"),
                value: windows_history_label(snapshot.windows_history),
            });
            blocks.push(bullet(None, accent, "WidgetClipboardRowHint"));
        }
    }
    FlyoutSpec {
        atmosphere: Some(SurfaceAtmosphere::Clipboard(mood)),
        title: String::new(),
        subtitle: None,
        width_dips: 318.0,
        blocks,
    }
}

/// Result of a copy-back request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CopyOutcome {
    /// Written to the clipboard and promoted to the top of its section.
    Copied,
    /// The entry no longer exists.
    Missing,
    /// No capture window to own the clipboard, or another app held it.
    Failed,
}

/// Copies entry `id` back onto the clipboard. The write echoes through the capture listener,
/// which deduplicates by content, so the entry is promoted exactly once and never duplicated.
pub fn copy_entry(owner: Option<usize>, id: u64) -> CopyOutcome {
    let Some(text) = with_history(|history| history.get(id).map(|entry| entry.text().to_owned()))
    else {
        return CopyOutcome::Missing;
    };
    let Some(owner) = owner else {
        return CopyOutcome::Failed;
    };
    match opentaskbar_platform::clipboard::write_text(owner, &text) {
        Ok(()) => {
            with_history(|history| history.promote_id(id));
            CopyOutcome::Copied
        }
        Err(WriteError::Busy | WriteError::Failed) => CopyOutcome::Failed,
    }
}

static LIVE: Mutex<Option<LiveUpdateHandle>> = Mutex::new(None);

/// Registers (or clears) the open flyout's wake-up handle, so a new clip refreshes it.
pub fn set_live_handle(handle: Option<LiveUpdateHandle>) {
    *LIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = handle;
}

fn notify_live() {
    if let Some(handle) = LIVE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
    {
        handle.notify();
    }
}

fn on_clipboard_update() {
    if handle_clipboard_update() {
        notify_live();
    }
}

/// Whether capture is wanted: the clipboard widget is configured as enabled (unaffected by
/// temporary Focus Mode hiding) and the user explicitly granted consent.
#[must_use]
pub fn capture_wanted(settings: &DockSettings) -> bool {
    settings.clipboard_history_consent()
        && settings
            .enabled_widgets
            .iter()
            .any(|id| crate::widgets::canonical_widget_id(id) == "clipboard")
}

/// Owns the clipboard listener and enforces the consent gate on every transition.
/// Lives on the dock UI thread inside `WidgetRuntime`; the settings preview runtime never
/// calls [`Self::sync`], so it never listens.
#[derive(Default)]
pub struct ClipboardCapture {
    listener: Option<ClipboardListener>,
    retry_at: Option<Instant>,
}

impl ClipboardCapture {
    /// Starts or stops listening so it matches [`capture_wanted`]. Cheap when unchanged.
    pub fn sync(&mut self, settings: &DockSettings, now: Instant) {
        match (capture_wanted(settings), self.listener.is_some()) {
            (true, false) => self.start(now),
            (true, true) => {
                if !capture_enabled() {
                    set_capture_enabled(true);
                }
            }
            (false, true) => self.stop(),
            (false, false) => {
                self.retry_at = None;
                if capture_enabled() {
                    set_capture_enabled(false);
                }
            }
        }
    }

    fn start(&mut self, now: Instant) {
        if self.retry_at.is_some_and(|at| now < at) {
            return;
        }
        if let Some(listener) = ClipboardListener::start(on_clipboard_update) {
            self.listener = Some(listener);
            self.retry_at = None;
            set_capture_enabled(true);
        } else {
            opentaskbar_core::log::warn("Clipboard history: could not register the listener");
            self.retry_at = Some(now + LISTENER_RETRY);
        }
    }

    /// Unregisters the listener and wipes RAM history on explicit consent revocation or disable.
    pub fn stop(&mut self) {
        self.listener = None;
        self.retry_at = None;
        set_capture_enabled(false);
    }

    #[must_use]
    pub fn is_listening(&self) -> bool {
        self.listener.is_some() && capture_enabled()
    }

    /// Window that owns the clipboard for copy-back writes.
    #[must_use]
    pub fn owner(&self) -> Option<usize> {
        self.listener.as_ref().map(ClipboardListener::owner)
    }
}

impl Drop for ClipboardCapture {
    fn drop(&mut self) {
        // Only release this dock's Win32 sink window on teardown/rebuild so changing scale,
        // display topology, or auto-hide never wipes the user's RAM history or pinned clips.
        self.listener = None;
    }
}

#[cfg(test)]
mod tests;
