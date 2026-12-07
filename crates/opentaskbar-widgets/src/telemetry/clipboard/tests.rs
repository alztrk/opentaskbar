use super::*;
use std::cell::Cell;

fn texts(history: &ClipboardHistory) -> Vec<&str> {
    history.entries().iter().map(ClipboardEntry::text).collect()
}

fn fill(history: &mut ClipboardHistory, count: usize) {
    for n in 0..count {
        history.push(&format!("clip {n}"));
    }
}

#[test]
fn capture_is_blocked_without_consent_and_never_touches_the_clipboard() {
    let reads = Cell::new(0);
    let stores = Cell::new(0);
    let result = capture_update(
        false,
        || {
            reads.set(reads.get() + 1);
            ReadOutcome::Text("secret".to_owned())
        },
        |_| {
            stores.set(stores.get() + 1);
            PushOutcome::Added
        },
    );
    assert_eq!(result, CaptureResult::Blocked);
    assert_eq!((reads.get(), stores.get()), (0, 0), "reader must not run");
}

#[test]
fn consented_capture_stores_text_and_reports_the_outcome() {
    let mut history = ClipboardHistory::new();
    let result = capture_update(
        true,
        || ReadOutcome::Text("hello".to_owned()),
        |text| history.push(text).0,
    );
    assert_eq!(result, CaptureResult::Stored(PushOutcome::Added));
    assert_eq!(texts(&history), ["hello"]);
}

#[test]
fn excluded_busy_and_non_text_clipboards_store_nothing() {
    for (outcome, expected) in [
        (
            ReadOutcome::Skipped(SkipReason::Excluded),
            CaptureResult::Skipped(SkipReason::Excluded),
        ),
        (
            ReadOutcome::Skipped(SkipReason::NotInHistory),
            CaptureResult::Skipped(SkipReason::NotInHistory),
        ),
        (ReadOutcome::Busy, CaptureResult::Nothing),
        (ReadOutcome::NoText, CaptureResult::Nothing),
    ] {
        let mut history = ClipboardHistory::new();
        let result = capture_update(true, || outcome.clone(), |text| history.push(text).0);
        assert_eq!(result, expected);
        assert!(history.is_empty(), "{outcome:?}");
    }
}

#[test]
fn disarming_capture_wipes_the_process_wide_history() {
    set_capture_enabled(true);
    assert!(capture_enabled());
    with_history(|history| {
        history.push("temporary");
    });
    assert!(with_history(|history| !history.is_empty()));
    set_capture_enabled(false);
    assert!(!capture_enabled());
    assert!(with_history(|history| history.is_empty()));
}

#[test]
fn truncation_never_splits_turkish_cjk_or_emoji() {
    for sample in ["ığüşöçİĞÜŞÖÇ", "漢字かな交じり文", "😀🎉🚀👩‍👩‍👧‍👦", "aé漢😀"]
    {
        let long = sample.repeat(MAX_CLIPBOARD_ITEM_BYTES);
        let (cut, truncated) = truncate_utf8(&long, MAX_CLIPBOARD_ITEM_BYTES);
        assert!(truncated, "{sample}");
        assert!(cut.len() <= MAX_CLIPBOARD_ITEM_BYTES, "{sample}");
        // A split character would not survive the lossless round trip through `str`.
        assert!(long.starts_with(&cut), "{sample}");
        assert!(long.is_char_boundary(cut.len()), "{sample}");
        // The cut is as long as the character boundary rule allows.
        assert!(MAX_CLIPBOARD_ITEM_BYTES - cut.len() < 8, "{sample}");
    }
    assert_eq!(truncate_utf8("kısa", 100), ("kısa".to_owned(), false));
    // A 4-byte emoji straddling the limit is dropped whole, not cut.
    assert_eq!(truncate_utf8("ab😀", 4), ("ab".to_owned(), true));
    assert_eq!(truncate_utf8("😀", 0), (String::new(), true));
}

#[test]
fn oversized_clips_are_stored_truncated_and_flagged() {
    let mut history = ClipboardHistory::new();
    history.push(&"ş".repeat(MAX_CLIPBOARD_ITEM_BYTES));
    let entry = &history.entries()[0];
    assert!(entry.truncated);
    assert!(entry.text().len() <= MAX_CLIPBOARD_ITEM_BYTES);
    assert!(entry.text().chars().all(|c| c == 'ş'));
    history.push("small");
    assert!(!history.entries()[0].truncated);
}

#[test]
fn blank_text_is_ignored() {
    let mut history = ClipboardHistory::new();
    assert_eq!(history.push("").0, PushOutcome::Ignored);
    assert_eq!(history.push(" \n\t ").0, PushOutcome::Ignored);
    assert!(history.is_empty());
}

#[test]
fn recopying_promotes_instead_of_duplicating() {
    let mut history = ClipboardHistory::new();
    history.push("one");
    history.push("two");
    history.push("three");
    assert_eq!(texts(&history), ["three", "two", "one"]);
    let seq = history.added_seq();
    assert_eq!(history.push("one").0, PushOutcome::Promoted);
    assert_eq!(texts(&history), ["one", "three", "two"]);
    assert_eq!(history.len(), 3);
    assert_eq!(history.added_seq(), seq, "a promotion is not news");
    // Already on top: nothing moves.
    assert_eq!(history.push("one").0, PushOutcome::Promoted);
    assert_eq!(texts(&history), ["one", "three", "two"]);
}

#[test]
fn promotion_preserves_pin_state_and_section() {
    let mut history = ClipboardHistory::new();
    history.push("a");
    history.push("b");
    history.push("c");
    let b = history
        .entries()
        .iter()
        .find(|e| e.text() == "b")
        .unwrap()
        .id;
    assert!(history.toggle_pin(b));
    assert_eq!(texts(&history), ["b", "c", "a"]);
    // Re-copying an unpinned clip lands directly below the pinned block.
    history.push("a");
    assert_eq!(texts(&history), ["b", "a", "c"]);
    // Re-copying the pinned clip keeps it pinned and on top.
    history.push("b");
    let top = &history.entries()[0];
    assert!(top.pinned && top.text() == "b");
    assert_eq!(history.pinned_count(), 1);
}

#[test]
fn pinned_entries_stay_on_top_and_pinning_is_capped() {
    let mut history = ClipboardHistory::new();
    fill(&mut history, 8);
    let ids: Vec<u64> = history.entries().iter().map(|e| e.id).collect();
    for &id in ids.iter().take(MAX_CLIPBOARD_PINNED) {
        assert!(history.toggle_pin(id));
    }
    assert!(
        !history.toggle_pin(ids[MAX_CLIPBOARD_PINNED]),
        "sixth pin is refused"
    );
    assert_eq!(history.pinned_count(), MAX_CLIPBOARD_PINNED);
    assert!(
        history.entries()[..MAX_CLIPBOARD_PINNED]
            .iter()
            .all(|e| e.pinned)
    );
    // New clips go below the pinned block.
    history.push("fresh");
    assert_eq!(history.entries()[MAX_CLIPBOARD_PINNED].text(), "fresh");
    // Unpinning returns the entry to the top of the unpinned block.
    assert!(history.toggle_pin(ids[0]));
    assert_eq!(history.pinned_count(), MAX_CLIPBOARD_PINNED - 1);
    assert_eq!(history.entries()[MAX_CLIPBOARD_PINNED - 1].id, ids[0]);
    assert!(!history.toggle_pin(u64::MAX), "unknown id");
}

#[test]
fn history_is_bounded_and_evicts_the_oldest_unpinned_first() {
    let mut history = ClipboardHistory::new();
    history.push("pinned-oldest");
    let pinned = history.entries()[0].id;
    assert!(history.toggle_pin(pinned));
    fill(&mut history, MAX_CLIPBOARD_ITEMS + 10);
    assert_eq!(history.len(), MAX_CLIPBOARD_ITEMS);
    assert_eq!(history.entries()[0].text(), "pinned-oldest", "pins survive");
    assert!(history.entries()[0].pinned);
    // The newest clip is retained, the oldest unpinned ones are gone.
    assert_eq!(history.entries()[1].text(), "clip 29");
    assert!(texts(&history).iter().all(|t| *t != "clip 0"));
    assert_eq!(
        history.entries().last().map(ClipboardEntry::text),
        Some("clip 11")
    );
}

#[test]
fn clear_unpinned_keeps_pins_and_clear_all_releases_memory() {
    let mut history = ClipboardHistory::new();
    fill(&mut history, 12);
    let keep = history.entries()[3].id;
    assert!(history.toggle_pin(keep));
    history.clear_unpinned();
    assert_eq!(history.len(), 1);
    assert!(history.entries()[0].pinned);
    fill(&mut history, MAX_CLIPBOARD_ITEMS);
    assert!(history.items.capacity() > 0);
    history.clear_all();
    assert!(history.is_empty());
    assert_eq!(history.items.capacity(), 0, "clear shrinks the allocation");
}

#[test]
fn promote_id_moves_within_its_section_only() {
    let mut history = ClipboardHistory::new();
    fill(&mut history, 4);
    let oldest = history.entries()[3].id;
    assert!(history.promote_id(oldest));
    assert_eq!(history.entries()[0].id, oldest);
    assert!(!history.promote_id(u64::MAX));
}

#[test]
fn classification_covers_color_url_code_and_text() {
    assert_eq!(classify("#fff"), ClipboardKind::ColorHex);
    assert_eq!(classify("#1D4ED8"), ClipboardKind::ColorHex);
    assert_eq!(classify("  #38bdf8\n"), ClipboardKind::ColorHex);
    for not_color in ["#ff", "#ffff", "#12345", "#1234567", "#ggg", "fff", "# 123"] {
        assert_ne!(classify(not_color), ClipboardKind::ColorHex, "{not_color}");
    }
    assert_eq!(classify("https://example.com/a?b=1"), ClipboardKind::Url);
    assert_eq!(classify("HTTP://Example.org"), ClipboardKind::Url);
    assert_eq!(
        classify("https://example.com is great"),
        ClipboardKind::Text
    );
    assert_eq!(classify("ftp://example.com"), ClipboardKind::Text);
    assert_eq!(classify("line one\nline two"), ClipboardKind::Code);
    assert_eq!(classify("if x { y }"), ClipboardKind::Code);
    assert_eq!(classify("let f = x => x + 1"), ClipboardKind::Code);
    assert_eq!(classify("pub fn main()"), ClipboardKind::Code);
    assert_eq!(classify("def run():"), ClipboardKind::Code);
    assert_eq!(classify("const A = 1"), ClipboardKind::Code);
    assert_eq!(classify("import os"), ClipboardKind::Code);
    assert_eq!(classify("merhaba dünya"), ClipboardKind::Text);
    assert_eq!(classify("single line\n\n"), ClipboardKind::Text);
}

#[test]
fn color_entries_expose_their_rgb_value() {
    assert_eq!(parse_hex_color("#fff"), Some((255, 255, 255)));
    assert_eq!(parse_hex_color("#1d4ed8"), Some((0x1d, 0x4e, 0xd8)));
    assert_eq!(parse_hex_color("#0a0"), Some((0, 0xaa, 0)));
    assert_eq!(parse_hex_color("1d4ed8"), None);
    let mut history = ClipboardHistory::new();
    history.push("#38bdf8");
    history.push("plain");
    assert_eq!(history.entries()[1].color(), Some((0x38, 0xbd, 0xf8)));
    assert_eq!(history.entries()[0].color(), None);
}

#[test]
fn previews_collapse_whitespace_and_cut_on_characters() {
    assert_eq!(preview_line("a  b\n\tc", 20), "a b c");
    assert_eq!(preview_line("abcdef", 4), "abcd\u{2026}");
    assert_eq!(preview_line("abcd", 4), "abcd");
    assert_eq!(preview_line("😀😀😀😀", 2), "😀😀\u{2026}");
    assert_eq!(preview_line("漢字漢字 漢字", 5), "漢字漢字\u{2026}");
    assert_eq!(preview_line("   ", 5), "");
    let mut history = ClipboardHistory::new();
    history.push(&format!("{}\nsecond", "x".repeat(200)));
    let preview = history.entries()[0].preview();
    assert_eq!(preview.chars().count(), CLIPBOARD_PREVIEW_CHARS + 1);
    assert!(preview.ends_with('\u{2026}'));
}
