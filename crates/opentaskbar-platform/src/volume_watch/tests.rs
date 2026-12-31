use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use super::{Signal, VolumeLevel};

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
    let signal = Signal {
        hwnd: 0,
        level_msg: 0,
        endpoint_msg: 0,
        latest: AtomicU32::new(0),
        pending: AtomicBool::new(true),
    };
    let seeded = VolumeLevel {
        pct: 100,
        muted: false,
    };
    signal.store_level(seeded);
    assert_eq!(signal.take_level(), seeded);
    assert!(!signal.pending.load(Ordering::Acquire));

    let muted = VolumeLevel {
        pct: 42,
        muted: true,
    };
    signal.store_level(muted);
    assert_eq!(signal.take_level(), muted);
}
