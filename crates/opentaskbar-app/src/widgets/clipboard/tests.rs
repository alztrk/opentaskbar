use super::*;
use crate::dock::dynamic_island::SurfaceAtmosphere;
use std::sync::Mutex;

/// Serializes tests that touch the process-wide clipboard history or capture flag.
static TEST_LOCK: Mutex<()> = Mutex::new(());

fn lock_state() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[test]
fn mood_transitions_follow_consent_count_and_pins() {
    assert_eq!(
        ClipboardMood::from_state(false, 0, 0),
        ClipboardMood::Locked
    );
    assert_eq!(
        ClipboardMood::from_state(false, 5, 2),
        ClipboardMood::Locked
    );
    assert_eq!(
        ClipboardMood::from_state(true, 0, 0),
        ClipboardMood::ListeningEmpty
    );
    assert_eq!(
        ClipboardMood::from_state(true, 3, 0),
        ClipboardMood::Active { has_pinned: false }
    );
    assert_eq!(
        ClipboardMood::from_state(true, 3, 1),
        ClipboardMood::Active { has_pinned: true }
    );
}

#[test]
fn chip_glyph_and_label_match_mood_and_never_leak_clip_text() {
    assert_eq!(chip_glyph(ClipboardMood::Locked), LOCK_GLYPH_STR);
    assert_eq!(
        chip_glyph(ClipboardMood::ListeningEmpty),
        CLIPBOARD_GLYPH_STR
    );
    assert_eq!(
        chip_glyph(ClipboardMood::Active { has_pinned: false }),
        CLIPBOARD_GLYPH_STR
    );
    assert_eq!(
        chip_glyph(ClipboardMood::Active { has_pinned: true }),
        CLIPBOARD_GLYPH_STR
    );

    assert_eq!(
        chip_label(ClipboardMood::Locked, 0),
        loc::t("WidgetClipboardChipLocked")
    );
    assert_eq!(
        chip_label(ClipboardMood::ListeningEmpty, 0),
        loc::t("WidgetClipboardChipEmpty")
    );
    assert_eq!(
        chip_label(ClipboardMood::Active { has_pinned: false }, 7),
        "7"
    );
}

#[test]
fn row_action_ids_round_trip_and_reject_invalid_bounds() {
    assert_eq!(row_action_ids(0), None);
    assert_eq!(row_action_ids(MAX_ROW_ENTRY_ID + 1), None);
    assert_eq!(decode_row_action(0), None);
    assert_eq!(decode_row_action(ACTION_ALLOW), None);
    assert_eq!(decode_row_action(ROW_ACTION_BASE), None);
    assert_eq!(decode_row_action(ROW_ACTION_BASE + 1), None);

    for id in [1u64, 2, 42, MAX_ROW_ENTRY_ID] {
        let (copy_id, pin_id) = row_action_ids(id).expect("valid row entry id");
        assert_ne!(copy_id, pin_id);
        assert_eq!(decode_row_action(copy_id), Some(RowAction::Copy(id)));
        assert_eq!(decode_row_action(pin_id), Some(RowAction::TogglePin(id)));
    }
}

#[test]
fn capture_wanted_requires_both_widget_enabled_and_explicit_consent() {
    let mut settings = DockSettings::default();
    assert!(!capture_wanted(&settings));

    // Enabling the widget alone never starts capture.
    settings.set_widget_enabled("clipboard", true);
    assert!(!capture_wanted(&settings));

    // Legacy flag alone never starts capture.
    settings.set_clipboard_history_enabled(true);
    assert!(!capture_wanted(&settings));

    // Granting explicit consent while enabled arms capture.
    settings.set_clipboard_history_consent(true);
    assert!(capture_wanted(&settings));

    // Disabling the widget disarms capture even if consent stayed true.
    settings.set_widget_enabled("clipboard", false);
    assert!(!capture_wanted(&settings));
}

#[test]
fn locked_flyout_renders_consent_gate_and_locked_atmosphere() {
    let snapshot = ClipboardSnapshot {
        consent: false,
        mood: ClipboardMood::Locked,
        rows: Vec::new(),
        pinned: 0,
        added_seq: 0,
        windows_history: Some(false),
    };
    let spec = build_clipboard_flyout(&snapshot, FlyoutUi::default(), true);
    assert_eq!(
        spec.atmosphere,
        Some(SurfaceAtmosphere::Clipboard(ClipboardMood::Locked))
    );
    assert!(matches!(
        spec.blocks.first(),
        Some(FlyoutBlock::HeroHeader { glyph, .. }) if *glyph == LOCK_GLYPH
    ));
    let has_allow = spec.blocks.iter().any(|block| {
        matches!(
            block,
            FlyoutBlock::ButtonBar(buttons)
                if buttons.iter().any(|(id, _, primary)| *id == ACTION_ALLOW && *primary)
        )
    });
    let has_win_settings = spec.blocks.iter().any(|block| {
        matches!(
            block,
            FlyoutBlock::ButtonBar(buttons)
                if buttons.iter().any(|(id, _, _)| *id == ACTION_WIN_SETTINGS)
        )
    });
    assert!(has_allow, "locked flyout must offer primary consent CTA");
    assert!(
        has_win_settings,
        "locked flyout must offer Windows Clipboard Settings button"
    );
}

#[test]
fn listening_empty_flyout_renders_empty_hint_and_controls() {
    let snapshot = ClipboardSnapshot {
        consent: true,
        mood: ClipboardMood::ListeningEmpty,
        rows: Vec::new(),
        pinned: 0,
        added_seq: 0,
        windows_history: Some(true),
    };
    let spec = build_clipboard_flyout(&snapshot, FlyoutUi::default(), false);
    assert_eq!(
        spec.atmosphere,
        Some(SurfaceAtmosphere::Clipboard(ClipboardMood::ListeningEmpty))
    );
    assert!(matches!(
        spec.blocks.first(),
        Some(FlyoutBlock::HeroHeader { glyph, .. }) if *glyph == CLIPBOARD_GLYPH
    ));
    let has_pause = spec.blocks.iter().any(|block| {
        matches!(
            block,
            FlyoutBlock::ButtonBar(buttons)
                if buttons.iter().any(|(id, _, _)| *id == ACTION_PAUSE)
        )
    });
    assert!(has_pause, "empty flyout must offer Pause & Clear");
}

#[test]
fn active_flyout_renders_rows_copied_highlight_pin_limit_and_clear_label() {
    let rows = vec![
        ClipRowView {
            id: 1,
            preview: "#38bdf8".to_owned(),
            kind: ClipboardKind::ColorHex,
            color: Some((0x38, 0xbd, 0xf8)),
            pinned: true,
            truncated: false,
        },
        ClipRowView {
            id: 2,
            preview: "https://example.com".to_owned(),
            kind: ClipboardKind::Url,
            color: None,
            pinned: false,
            truncated: true,
        },
    ];
    let snapshot = ClipboardSnapshot {
        consent: true,
        mood: ClipboardMood::Active { has_pinned: true },
        rows,
        pinned: 1,
        added_seq: 4,
        windows_history: Some(false),
    };
    let ui = FlyoutUi {
        copied: Some((2, 4)),
        pin_limit_hit: true,
    };
    let spec = build_clipboard_flyout(&snapshot, ui, true);
    assert_eq!(
        spec.atmosphere,
        Some(SurfaceAtmosphere::Clipboard(ClipboardMood::Active {
            has_pinned: true
        }))
    );

    let clip_rows: Vec<_> = spec
        .blocks
        .iter()
        .filter(|block| matches!(block, FlyoutBlock::ClipRow { .. }))
        .collect();
    assert_eq!(clip_rows.len(), 2);
    assert!(matches!(
        clip_rows[0],
        FlyoutBlock::ClipRow {
            swatch: Some((0x38, 0xbd, 0xf8)),
            pinned: true,
            copied: false,
            ..
        }
    ));
    assert!(matches!(
        clip_rows[1],
        FlyoutBlock::ClipRow {
            swatch: None,
            pinned: false,
            copied: true,
            subtitle: Some(sub),
            ..
        } if sub.contains(&loc::t("WidgetClipboardTruncated"))
    ));

    // When a newer clip arrives (`added_seq` advances), the copied highlight must lapse.
    let stale_ui = FlyoutUi {
        copied: Some((2, 3)),
        pin_limit_hit: false,
    };
    let stale_spec = build_clipboard_flyout(&snapshot, stale_ui, true);
    assert!(
        stale_spec
            .blocks
            .iter()
            .all(|block| { !matches!(block, FlyoutBlock::ClipRow { copied: true, .. }) })
    );

    // With pinned items present, the clear CTA says "Clear Unpinned".
    let clear_unpinned = spec.blocks.iter().any(|block| {
        matches!(
            block,
            FlyoutBlock::ButtonBar(buttons)
                if buttons
                    .iter()
                    .any(|(id, label, _)| *id == ACTION_CLEAR && label == &loc::t("WidgetClipboardClearUnpinned"))
        )
    });
    assert!(clear_unpinned);
}

#[test]
fn capture_lifecycle_enforces_consent_and_wipes_ram_on_revoke() {
    let _guard = lock_state();
    set_capture_enabled(false);

    std::thread::spawn(|| {
        let mut capture = ClipboardCapture::default();
        let mut settings = DockSettings::default();
        let now = Instant::now();

        // Neither enabled nor consented -> never starts.
        capture.sync(&settings, now);
        assert!(!capture.is_listening());
        assert!(capture.owner().is_none());

        // Enabled without consent -> still never starts.
        settings.set_widget_enabled("clipboard", true);
        capture.sync(&settings, now);
        assert!(!capture.is_listening());

        // Enabled + consented -> registers passive sink window and arms capture.
        settings.set_clipboard_history_consent(true);
        capture.sync(&settings, now);
        assert!(capture.is_listening());
        assert!(capture.owner().is_some());

        // Store a clip in RAM and verify Focus Mode + dock rebuild (Drop) preserve history.
        with_history(|history| {
            history.push("ephemeral secret");
        });
        assert_eq!(with_history(|history| history.len()), 1);

        settings.focus_mode = true;
        capture.sync(&settings, now);
        assert!(
            capture.is_listening(),
            "temporary Focus Mode hiding must not wipe or stop consented clipboard history"
        );
        assert_eq!(with_history(|history| history.len()), 1);
        settings.focus_mode = false;

        // Dropping a dock's ClipboardCapture during a topology/scale rebuild must not wipe RAM.
        drop(capture);
        assert_eq!(
            with_history(|history| history.len()),
            1,
            "dock rebuild Drop must preserve in-memory clipboard history"
        );

        // New dock instance re-attaches cleanly, then revoking consent wipes RAM immediately.
        let mut rebuilt = ClipboardCapture::default();
        rebuilt.sync(&settings, now);
        assert!(rebuilt.is_listening());

        settings.set_clipboard_history_consent(false);
        rebuilt.sync(&settings, now);
        assert!(!rebuilt.is_listening());
        assert!(rebuilt.owner().is_none());
        assert!(
            with_history(|history| history.is_empty()),
            "revoking consent must wipe RAM history immediately"
        );
    })
    .join()
    .expect("clipboard capture lifecycle thread");
}

#[test]
fn atmosphere_palettes_and_bloom_alpha_stay_in_bounds() {
    for dark in [false, true] {
        for mood in [
            ClipboardMood::Locked,
            ClipboardMood::ListeningEmpty,
            ClipboardMood::Active { has_pinned: false },
            ClipboardMood::Active { has_pinned: true },
        ] {
            let alpha = mood.bloom_alpha(dark);
            assert!((0.0..=1.0).contains(&alpha));
            let pal = SurfaceAtmosphere::Clipboard(mood).palette(dark);
            assert_eq!(mood_accent(mood, dark), pal.accent);
        }
    }
}
