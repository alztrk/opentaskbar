use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use super::{Signal, VolumeLevel};

fn test_signal(pending: bool) -> Signal {
    Signal {
        hwnd: 0,
        level_msg: 0,
        endpoint_msg: 0,
        latest: AtomicU64::new(0),
        pending: AtomicBool::new(pending),
    }
}

#[test]
fn scalar_maps_to_rounded_clamped_percent() {
    assert_eq!(VolumeLevel::from_scalar(0.364, false).pct, 36);
    assert_eq!(VolumeLevel::from_scalar(0.366, false).pct, 37);
    assert_eq!(VolumeLevel::from_scalar(1.5, false).pct, 100);
    assert_eq!(VolumeLevel::from_scalar(-0.2, false).pct, 0);
    assert_eq!(VolumeLevel::from_scalar(f32::NAN, true).pct, 0);
}

#[test]
fn pack_round_trips_level_and_mute() {
    for level in [
        VolumeLevel {
            pct: 0,
            muted: false,
        },
        VolumeLevel {
            pct: 0,
            muted: true,
        },
        VolumeLevel {
            pct: 40,
            muted: false,
        },
        VolumeLevel {
            pct: 100,
            muted: true,
        },
    ] {
        assert_eq!(VolumeLevel::unpack(level.pack()), level);
    }
}

#[test]
fn seeded_signal_reports_initial_level_before_any_notify() {
    let signal = test_signal(true);
    let before_first = signal.snapshot_token();
    let seeded = VolumeLevel {
        pct: 100,
        muted: false,
    };
    assert_eq!(signal.seed_if_unmodified(before_first, seeded), seeded);
    assert_eq!(signal.take_level(), seeded);
    assert!(!signal.pending.load(Ordering::Acquire));

    let before_second = signal.snapshot_token();
    let muted = VolumeLevel {
        pct: 42,
        muted: true,
    };
    assert_eq!(signal.seed_if_unmodified(before_second, muted), muted);
    assert_eq!(signal.take_level(), muted);
}

#[test]
fn rebind_seed_does_not_overwrite_interleaved_callback_publication() {
    let signal = test_signal(false);
    let before_register = signal.snapshot_token();

    // Simulate `rebind` reading 50% right after registration, then a callback
    // publishing a newer 80% muted reading before `seed_if_unmodified` runs.
    let stale_read = VolumeLevel {
        pct: 50,
        muted: false,
    };
    let newer_notify = VolumeLevel {
        pct: 80,
        muted: true,
    };
    signal.publish_notify(newer_notify);

    let surviving = signal.seed_if_unmodified(before_register, stale_read);
    assert_eq!(surviving, newer_notify);
    assert_eq!(signal.take_level(), newer_notify);
}

#[test]
fn rebind_seed_preserves_surviving_value_across_aba_notifications() {
    let signal = test_signal(false);
    let initial = VolumeLevel {
        pct: 50,
        muted: false,
    };
    let init_token = signal.snapshot_token();
    assert_eq!(signal.seed_if_unmodified(init_token, initial), initial);

    let before_register = signal.snapshot_token();
    // Two interleaved callbacks move away from 50% and back to 50%: the
    // generation counter must still reject the stale rebind seed (30%).
    signal.publish_notify(VolumeLevel {
        pct: 85,
        muted: false,
    });
    signal.publish_notify(initial);

    let stale_read = VolumeLevel {
        pct: 30,
        muted: true,
    };
    let surviving = signal.seed_if_unmodified(before_register, stale_read);
    assert_eq!(surviving, initial);
    assert_eq!(signal.take_level(), initial);
}
