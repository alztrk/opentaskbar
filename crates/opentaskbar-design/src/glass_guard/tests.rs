use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicU32;

use super::policy::State;
use super::*;

const DAY: u64 = 24 * 60 * 60;
const NOW: u64 = 1_800_000_000;
const HERE: Session = Session {
    boot: NOW - 3600,
    id: 1,
};
const NEXT_SIGN_IN: Session = Session { id: 2, ..HERE };
const AFTER_REBOOT: Session = Session { boot: NOW, id: 1 };

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "opentaskbar-glass-guard-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn store(&self) -> Store {
        Store::new(self.0.clone())
    }

    /// One more process of the same user.
    fn process(&self, session: Session, compositor: u32) -> Guard {
        Guard::open(self.store(), session, compositor, || {})
    }

    fn markers(&self) -> usize {
        fs::read_dir(&self.0)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("trial-"))
            .count()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sample_at(at: Instant, compositor: u32) -> Sample {
    Sample {
        at,
        compositor,
        display: (false, 1),
        device: Some(1),
    }
}

fn after(start: Instant, millis: u64) -> Instant {
    start + Duration::from_millis(millis)
}

fn crash(dead: u32, in_trial: bool) -> Restarted {
    Restarted {
        dead,
        in_trial,
        system_event: false,
    }
}

/// Polls a guard once a second until `seconds` have passed.
fn run_for(guard: &Guard, start: Instant, seconds: u64, compositor: u32) {
    for second in 1..=seconds {
        guard.poll(sample_at(after(start, second * 1000), compositor));
    }
}

#[test]
fn healthy_look_is_proven_and_its_marker_removed() {
    let dir = TempDir::new();
    let guard = dir.process(HERE, 10);
    let start = Instant::now();

    guard.try_look(7, sample_at(start, 10)).unwrap();
    assert_eq!(dir.markers(), 1, "the marker exists before the tree");
    run_for(&guard, start, 19, 10);
    assert_eq!(dir.markers(), 1, "still on trial");
    run_for(&guard, after(start, 19_000), 1, 10);

    assert_eq!(dir.markers(), 0);
    assert!(!guard.is_held());
    assert!(dir.store().load().unwrap().is_proven(7));
}

#[test]
fn proven_look_needs_no_second_trial_but_a_new_one_does() {
    let dir = TempDir::new();
    let guard = dir.process(HERE, 10);
    let start = Instant::now();
    guard.try_look(7, sample_at(start, 10)).unwrap();
    run_for(&guard, start, 20, 10);

    let later = after(start, 21_000);
    guard.try_look(7, sample_at(later, 10)).unwrap();
    assert_eq!(dir.markers(), 0);
    guard.try_look(8, sample_at(later, 10)).unwrap();
    assert_eq!(dir.markers(), 1);
}

#[test]
fn one_restart_of_a_new_look_stops_glass_until_retry() {
    let dir = TempDir::new();
    let guard = dir.process(HERE, 10);
    let start = Instant::now();
    guard.try_look(7, sample_at(start, 10)).unwrap();

    assert_eq!(guard.poll(sample_at(after(start, 1000), 11)), None);

    assert!(guard.is_held());
    assert_eq!(dir.markers(), 0);
    // A new sign-in, a reboot and an app restart all stay plain.
    for session in [HERE, NEXT_SIGN_IN, AFTER_REBOOT] {
        assert!(dir.process(session, 11).is_held());
    }
    assert!(guard.retry());
    assert!(!dir.process(HERE, 11).is_held());
}

#[test]
fn missing_compositor_is_not_a_restart_until_a_new_one_appears() {
    let start = Instant::now();
    let mut watch = Watch::new(sample_at(start, 10));
    let step =
        |watch: &mut Watch, millis, pid| watch.step(sample_at(after(start, millis), pid), true);
    assert_eq!(step(&mut watch, 250, 0), Verdict::Healthy);
    assert_eq!(step(&mut watch, 500, 0), Verdict::Healthy);
    assert_eq!(step(&mut watch, 750, 11), Verdict::Detach(crash(10, true)));
    assert_eq!(step(&mut watch, 1000, 11), Verdict::Healthy);
}

#[test]
fn single_restart_of_a_proven_look_only_lasts_for_the_session() {
    let mut state = State::default();
    state.prove(&[7]);
    state.note_restart(crash(10, false), NOW, HERE);

    assert!(state.is_held(HERE));
    assert!(!state.is_held(NEXT_SIGN_IN));
    assert!(!state.is_held(AFTER_REBOOT));
    assert!(!state.is_proven(7), "the look has to prove itself again");
}

#[test]
fn second_restart_within_a_day_stops_glass_until_retry() {
    let mut state = State::default();
    state.note_restart(crash(10, false), NOW, HERE);
    state.note_restart(crash(11, false), NOW + 3600, NEXT_SIGN_IN);
    assert!(state.is_held(AFTER_REBOOT));
    assert_eq!(state.restart_count(NOW + 3600), 2);

    let mut rare = State::default();
    rare.note_restart(crash(10, false), NOW, HERE);
    rare.note_restart(crash(11, false), NOW + DAY + 1, NEXT_SIGN_IN);
    assert!(rare.is_held(NEXT_SIGN_IN));
    assert!(!rare.is_held(AFTER_REBOOT));
    assert_eq!(rare.restart_count(NOW + DAY + 1), 1);
}

#[test]
fn two_processes_report_one_restart_once() {
    let mut state = State::default();
    state.note_restart(crash(10, false), NOW, HERE);
    state.note_restart(crash(10, false), NOW + 1, HERE);
    assert_eq!(state.restart_count(NOW), 1);
    assert!(!state.is_held(NEXT_SIGN_IN));

    // The process that was testing a new look knows more than the other one.
    state.note_restart(crash(10, true), NOW + 2, HERE);
    assert_eq!(state.restart_count(NOW), 1);
    assert!(state.is_held(NEXT_SIGN_IN));
}

#[test]
fn a_later_report_never_weakens_a_stop() {
    let mut state = State::default();
    state.note_restart(crash(10, true), NOW, HERE);
    state.note_restart(crash(10, false), NOW + 1, HERE);
    assert!(state.is_held(AFTER_REBOOT));
}

#[test]
fn session_switch_excuses_one_restart_and_not_a_loop() {
    let start = Instant::now();
    let mut watch = Watch::new(sample_at(start, 10));
    let remote = |millis, pid| Sample {
        display: (true, 1),
        ..sample_at(after(start, millis), pid)
    };
    assert_eq!(watch.step(remote(1000, 10), false), Verdict::Healthy);
    assert_eq!(watch.step(remote(2000, 11), false), Verdict::TryAgain);
    assert_eq!(
        watch.step(remote(6000, 12), true),
        Verdict::Detach(crash(11, true))
    );
}

#[test]
fn old_session_switch_excuses_nothing() {
    let start = Instant::now();
    let mut watch = Watch::new(sample_at(start, 10));
    let remote = |second: u64, pid| Sample {
        display: (true, 1),
        ..sample_at(after(start, second * 1000), pid)
    };
    for second in 1..=17 {
        assert_eq!(watch.step(remote(second, 10), false), Verdict::Healthy);
    }
    assert_eq!(
        watch.step(remote(18, 11), false),
        Verdict::Detach(crash(10, false))
    );
}

#[test]
fn session_switch_tests_the_live_look_again() {
    let dir = TempDir::new();
    let guard = dir.process(HERE, 10);
    let start = Instant::now();
    guard.try_look(7, sample_at(start, 10)).unwrap();
    let remote = |millis, pid| Sample {
        display: (true, 1),
        ..sample_at(after(start, millis), pid)
    };

    assert_eq!(guard.poll(remote(1000, 11)), Some(TRIAL_POLL));
    assert!(!guard.is_held());
    // A normal exit now compares with the new compositor.
    guard.shutdown(11);
    assert_eq!(dir.markers(), 0);
}

#[test]
fn wake_up_and_lost_device_soften_a_trial_restart() {
    let start = Instant::now();
    let softened = Verdict::Detach(Restarted {
        system_event: true,
        ..crash(10, true)
    });

    let mut slept = Watch::new(sample_at(start, 10));
    assert_eq!(
        slept.step(sample_at(after(start, 60_000), 11), true),
        softened
    );

    let mut driver = Watch::new(sample_at(start, 10));
    let lost = Sample {
        device: None,
        ..sample_at(after(start, 1000), 11)
    };
    assert_eq!(driver.step(lost, true), softened);

    // Creating the first device is not a loss.
    let mut first = Watch::new(Sample {
        device: Some(0),
        ..sample_at(start, 10)
    });
    assert_eq!(
        first.step(sample_at(after(start, 1000), 11), true),
        Verdict::Detach(crash(10, true))
    );

    let mut state = State::default();
    state.note_restart(
        Restarted {
            system_event: true,
            ..crash(10, true)
        },
        NOW,
        HERE,
    );
    assert!(state.is_held(HERE));
    assert!(!state.is_held(NEXT_SIGN_IN));
}

#[test]
fn normal_exit_leaves_no_marker() {
    let dir = TempDir::new();
    let guard = dir.process(HERE, 10);
    guard.try_look(7, sample_at(Instant::now(), 10)).unwrap();
    guard.shutdown(10);
    assert_eq!(dir.markers(), 0);
    assert!(!dir.process(HERE, 10).is_held());
}

#[test]
fn exit_right_after_a_restart_still_stops_the_next_start() {
    let dir = TempDir::new();
    let guard = dir.process(HERE, 10);
    guard.try_look(7, sample_at(Instant::now(), 10)).unwrap();
    guard.shutdown(11);
    drop(guard);
    assert!(dir.process(HERE, 11).is_held());
}

#[test]
fn killed_process_under_a_living_compositor_is_harmless() {
    let dir = TempDir::new();
    let guard = dir.process(HERE, 10);
    guard.try_look(7, sample_at(Instant::now(), 10)).unwrap();
    drop(guard);
    assert_eq!(dir.markers(), 1);

    assert!(!dir.process(HERE, 10).is_held());
    assert_eq!(dir.markers(), 0, "the judged marker is removed");
}

#[test]
fn killed_process_whose_compositor_died_stops_glass() {
    let dir = TempDir::new();
    let guard = dir.process(HERE, 10);
    guard.try_look(7, sample_at(Instant::now(), 10)).unwrap();
    drop(guard);
    assert!(dir.process(HERE, 11).is_held());
    assert_eq!(dir.markers(), 0);
}

#[test]
fn reboot_during_a_trial_only_stops_an_unproven_look() {
    let marker = |proven| {
        Some(Marker {
            session: HERE,
            compositor: 10,
            proven,
        })
    };
    assert!(policy::leftover_stops_glass(
        marker(false),
        AFTER_REBOOT,
        10
    ));
    assert!(!policy::leftover_stops_glass(
        marker(true),
        AFTER_REBOOT,
        20
    ));
    // A small clock correction is still the same start.
    let corrected = Session {
        boot: HERE.boot + 5,
        ..HERE
    };
    assert!(!policy::leftover_stops_glass(marker(false), corrected, 10));
}

#[test]
fn power_cut_after_a_proven_look_keeps_glass() {
    let dir = TempDir::new();
    let start = Instant::now();
    let first = dir.process(HERE, 10);
    first.try_look(7, sample_at(start, 10)).unwrap();
    run_for(&first, start, 20, 10);

    let second = dir.process(HERE, 10);
    second.try_look(7, sample_at(start, 10)).unwrap();
    drop(second);
    assert!(!dir.process(AFTER_REBOOT, 20).is_held());

    // One unproven look in the same trial is enough to doubt it.
    let third = dir.process(HERE, 10);
    third.try_look(7, sample_at(start, 10)).unwrap();
    third.try_look(8, sample_at(start, 10)).unwrap();
    drop(third);
    assert!(dir.process(AFTER_REBOOT, 20).is_held());
}

#[test]
fn corrupt_files_stop_glass_and_retry_repairs_them() {
    for name in ["trial-1-0.json", "state.json"] {
        for content in ["", "{", "\0\0\0\0", "[]"] {
            let dir = TempDir::new();
            fs::write(dir.0.join(name), content).unwrap();
            let guard = dir.process(HERE, 10);
            assert!(guard.is_held(), "{name} with {content:?}");
            assert_eq!(dir.markers(), 0);
            assert!(guard.retry());
            assert!(!dir.process(HERE, 10).is_held());
        }
    }
}

#[test]
fn marker_of_a_running_process_is_left_alone() {
    let dir = TempDir::new();
    let dock = dir.process(HERE, 10);
    let start = Instant::now();
    dock.try_look(7, sample_at(start, 10)).unwrap();

    // The compositor already restarted, but the dock itself has to judge that.
    let settings = dir.process(HERE, 11);
    assert!(!settings.is_held());
    assert_eq!(dir.markers(), 1);
    settings.try_look(9, sample_at(start, 11)).unwrap();
    assert_eq!(dir.markers(), 2);

    assert_eq!(dock.poll(sample_at(after(start, 250), 11)), None);
    assert_eq!(dir.markers(), 1, "only the dock's marker is removed");
    assert!(!settings.is_held());
    assert!(settings.refresh(), "Settings follows the shared stop");
    assert_eq!(dir.markers(), 0);
}

#[test]
fn retry_in_one_process_reaches_the_other() {
    let dir = TempDir::new();
    let start = Instant::now();
    let dock = dir.process(HERE, 10);
    dock.try_look(7, sample_at(start, 10)).unwrap();
    dock.poll(sample_at(after(start, 250), 11));
    let settings = dir.process(HERE, 11);
    assert!(settings.is_held());

    assert!(settings.retry());
    assert!(dock.is_held(), "nothing changes before the reload");
    assert!(!dock.refresh());
    // The look starts over with a marker.
    dock.try_look(7, sample_at(after(start, 60_000), 11))
        .unwrap();
    assert_eq!(dir.markers(), 1);
}

#[test]
fn pinned_process_ignores_the_shared_state() {
    let dir = TempDir::new();
    let safe_mode = dir.process(HERE, 10);
    safe_mode.pin();
    assert!(safe_mode.refresh());
    assert!(!dir.process(HERE, 10).is_held());
}

#[test]
fn closing_process_starts_no_trial() {
    let dir = TempDir::new();
    let guard = dir.process(HERE, 10);
    guard.shutdown(10);
    assert!(guard.try_look(7, sample_at(Instant::now(), 10)).is_err());
    assert_eq!(dir.markers(), 0);
}

#[test]
fn slider_steps_share_one_trial_and_extend_it() {
    let dir = TempDir::new();
    let guard = dir.process(HERE, 10);
    let start = Instant::now();
    for step in 0..10 {
        let at = after(start, step * 1000);
        guard.try_look(100 + step, sample_at(at, 10)).unwrap();
    }
    assert_eq!(dir.markers(), 1);
    run_for(&guard, start, 28, 10);
    assert_eq!(dir.markers(), 1);
    run_for(&guard, after(start, 28_000), 1, 10);
    assert_eq!(dir.markers(), 0);
    assert!(dir.store().load().unwrap().is_proven(109));
}

#[test]
fn proven_list_keeps_the_newest_looks() {
    let mut state = State::default();
    state.prove(&(0..40).collect::<Vec<_>>());
    state.prove(&[39]);
    assert!(!state.is_proven(7));
    assert!(state.is_proven(8));
    assert!(state.is_proven(39));
}

#[test]
fn fingerprint_ignores_colours_and_sees_every_other_setting() {
    use opentaskbar_core::settings::GlassRimStyle;

    let config = SpatialGlassConfig::default_glass(true, 0.4);
    let same = SpatialGlassConfig {
        tint_rgb: Some((1, 2, 3)),
        rim_rgb: Some((4, 5, 6)),
        ..config
    };
    assert_eq!(fingerprint(&config), fingerprint(&same));
    let changed = [
        SpatialGlassConfig {
            rim_style: GlassRimStyle::SoftHalo,
            ..config
        },
        SpatialGlassConfig {
            is_dark: false,
            ..config
        },
        SpatialGlassConfig {
            blur_sigma: 0.0,
            ..config
        },
    ];
    for other in changed {
        assert_ne!(fingerprint(&config), fingerprint(&other));
    }
}
