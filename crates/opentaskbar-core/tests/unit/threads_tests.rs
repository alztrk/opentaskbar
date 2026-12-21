use super::join_with_deadline;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[test]
fn a_finished_thread_is_joined() {
    let handle = std::thread::spawn(|| {});
    assert!(join_with_deadline(handle, Duration::from_secs(2)));
}

#[test]
fn a_running_thread_is_detached_at_the_deadline() {
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = Arc::clone(&stop);
    let handle = std::thread::spawn(move || {
        while !worker_stop.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    let started = Instant::now();
    assert!(!join_with_deadline(handle, Duration::from_millis(50)));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the bounded join must return at its deadline"
    );
    stop.store(true, Ordering::Release);
}
