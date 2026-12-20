use super::*;

#[test]
fn snapshot_expires_after_one_second() {
    let now = Instant::now();
    let snap = WidgetPollSnapshot::with_samples(Vec::new(), "TR".to_owned(), now);
    assert!(snap.is_fresh(now));
    assert!(snap.is_fresh(now + Duration::from_millis(999)));
    assert!(!snap.is_fresh(now + Duration::from_secs(1)));
}

#[test]
fn empty_snapshot_is_never_fresh() {
    assert!(!WidgetPollSnapshot::default().is_fresh(Instant::now()));
}

#[test]
fn gated_refresh_skips_unneeded_inputs_and_releases_readings() {
    let now = Instant::now();
    let mut snap = WidgetPollSnapshot::with_samples(Vec::new(), "EN".to_owned(), now);
    snap.refresh_for(false, false);
    assert_eq!(snap.drives.len(), 0);
    assert_eq!(snap.fixed_drives().len(), 0);
    assert_eq!(snap.keyboard_code, "");
    assert!(
        snap.is_fresh(Instant::now()),
        "still stamped so tick stays gated"
    );
}

#[test]
fn refresh_stamps_the_snapshot() {
    let mut snap = WidgetPollSnapshot::default();
    snap.refresh();
    assert!(snap.is_fresh(Instant::now()));
    assert!(snap.sampled_at().is_some());
}

#[test]
fn shared_refresh_reuses_fresh_inputs_and_keeps_unrequested_ones() {
    let now = Instant::now();
    let mut snap = WidgetPollSnapshot::with_samples(
        vec![DriveSpace {
            letter: 'Q',
            free_gb: 3.0,
            total_gb: 9.0,
        }],
        "TR".to_owned(),
        now,
    );
    let letters = |snap: &WidgetPollSnapshot| {
        snap.drives
            .iter()
            .map(|drive| drive.letter)
            .collect::<Vec<_>>()
    };

    // Within the TTL another dock reuses the reading instead of resampling it.
    snap.refresh_shared_for(true, true, now + Duration::from_millis(500));
    assert_eq!(letters(&snap), ['Q']);
    assert_eq!(snap.keyboard_code, "TR");
    assert_eq!(snap.sampled_at(), Some(now));

    // A dock that needs neither input never erases the shared reading, even after the TTL.
    snap.refresh_shared_for(false, false, now + Duration::from_secs(5));
    assert_eq!(letters(&snap), ['Q']);
    assert_eq!(snap.keyboard_code, "TR");
    assert_eq!(snap.sampled_at(), Some(now));
}

#[test]
fn shared_refresh_samples_a_stale_input_once() {
    let now = Instant::now();
    let mut snap = WidgetPollSnapshot::with_samples(Vec::new(), String::new(), now);
    let later = now + POLL_TTL;

    // Drive sampling is real, so only the shared stamp is asserted: the first
    // caller refreshes, the second one reuses that sample.
    snap.refresh_shared_for(true, false, later);
    assert_eq!(snap.sampled_at(), Some(later));
    snap.refresh_shared_for(true, false, later + Duration::from_millis(200));
    assert_eq!(snap.sampled_at(), Some(later));
}
