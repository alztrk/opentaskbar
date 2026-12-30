use super::*;
use std::sync::atomic::Ordering;

fn signal_with_failing_post() -> Signal {
    Signal {
        hwnd: 0,
        level_msg: 0x8001,
        endpoint_msg: 0x8002,
        latest: AtomicU32::new(0),
        pending: AtomicBool::new(false),
        endpoint_pending: AtomicBool::new(false),
        endpoint_posted: AtomicBool::new(false),
    }
}

#[test]
fn failed_level_post_allows_a_later_notification_to_retry() {
    let signal = signal_with_failing_post();
    let level = VolumeLevel {
        pct: 42,
        muted: false,
    };
    let mut posts = 0;
    signal.publish_level(level, &mut |_| {
        posts += 1;
        false
    });
    assert!(!signal.pending.load(Ordering::Acquire));
    assert_eq!(
        VolumeLevel::unpack(signal.latest.load(Ordering::Acquire)),
        level
    );
    signal.publish_level(level, &mut |_| {
        posts += 1;
        true
    });
    assert_eq!(posts, 2, "a failed post must not suppress the next attempt");
    assert!(signal.pending.load(Ordering::Acquire));
    signal.pending.store(false, Ordering::Release);
    assert_eq!(
        VolumeLevel::unpack(signal.latest.load(Ordering::Acquire)),
        level
    );
}

#[test]
fn failed_endpoint_post_stays_pending_until_retry_and_take() {
    let signal = signal_with_failing_post();
    let mut posts = 0;
    signal.request_endpoint(&mut |_| {
        posts += 1;
        false
    });
    assert_eq!(posts, 1);
    assert!(!signal.endpoint_posted.load(Ordering::Acquire));
    assert!(signal.endpoint_pending.load(Ordering::Acquire));
    // A later level callback retries the still-pending rebind request.
    signal.retry_endpoint(&mut |msg| {
        assert_eq!(msg, 0x8002);
        posts += 1;
        true
    });
    assert_eq!(posts, 2);
    assert!(signal.endpoint_posted.load(Ordering::Acquire));
    assert!(signal.take_endpoint());
    assert!(!signal.endpoint_pending.load(Ordering::Acquire));
    assert!(!signal.endpoint_posted.load(Ordering::Acquire));
    assert!(!signal.take_endpoint());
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
fn volume_read_requires_both_scalar_and_mute_to_succeed() {
    // A failed getter must not be converted into a plausible zero/unmuted reading.
    let level = VolumeLevel::from_scalar(0.42, true);
    assert_eq!(
        volume_level_from_reads(Ok::<f32, &str>(0.42), Ok::<bool, &str>(true)),
        Some(level)
    );
    assert!(
        volume_level_from_reads(
            Err::<f32, &str>("scalar unavailable"),
            Ok::<bool, &str>(false)
        )
        .is_none()
    );
    assert!(
        volume_level_from_reads(Ok::<f32, &str>(0.42), Err::<bool, &str>("mute unavailable"))
            .is_none()
    );
    assert_eq!(
        volume_level_from_reads(Ok::<f32, &str>(0.42), Ok::<bool, &str>(true)),
        Some(level)
    );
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
