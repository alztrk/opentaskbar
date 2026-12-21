use super::{StopSignal, WorkerSlot, join_with_deadline, send_until_deadline};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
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

#[test]
fn stop_signal_times_out_without_a_request() {
    let stop = StopSignal::new();
    let started = Instant::now();
    assert!(!stop.wait_timeout(Duration::from_millis(30)));
    assert!(started.elapsed() >= Duration::from_millis(30));
    assert!(!stop.is_requested());
}

#[test]
fn stop_signal_wakes_a_parked_waiter_and_stays_requested() {
    let stop = StopSignal::new();
    let waiter = stop.clone();
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        let started = Instant::now();
        let stopped = waiter.wait_timeout(Duration::from_secs(30));
        let _ = tx.send((stopped, started.elapsed()));
    });
    std::thread::sleep(Duration::from_millis(20));
    stop.request();
    let (stopped, elapsed) = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("a stop request must wake the waiter");
    handle.join().expect("waiter thread");
    assert!(stopped);
    assert!(
        elapsed < Duration::from_secs(5),
        "the waiter must wake on the request, not the timeout: {elapsed:?}"
    );
    // Sticky: an immediate wait still observes the request.
    assert!(stop.wait_timeout(Duration::from_secs(30)));
}

#[derive(Debug, PartialEq, Eq)]
enum TestJob {
    Work,
    Shutdown,
}

#[test]
fn send_until_deadline_reports_full_and_disconnected_channels() {
    let (tx, rx) = mpsc::sync_channel::<TestJob>(1);
    tx.try_send(TestJob::Work).expect("empty channel");
    let started = Instant::now();
    assert!(!send_until_deadline(
        &tx,
        TestJob::Shutdown,
        Instant::now() + Duration::from_millis(20)
    ));
    assert!(started.elapsed() >= Duration::from_millis(20));
    drop(rx);
    assert!(!send_until_deadline(
        &tx,
        TestJob::Shutdown,
        Instant::now() + Duration::from_millis(20)
    ));
}

#[test]
fn send_until_deadline_waits_for_the_receiver_to_drain() {
    let (tx, rx) = mpsc::sync_channel::<TestJob>(1);
    tx.try_send(TestJob::Work).expect("empty channel");
    let (done_tx, done_rx) = mpsc::channel();
    let drain = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(rx.recv(), Ok(TestJob::Work));
        // Keep the receiver open until the sender has observed the free slot;
        // dropping it earlier would race the send into `Disconnected`.
        done_rx.recv().expect("hold the receiver open");
    });
    assert!(send_until_deadline(
        &tx,
        TestJob::Shutdown,
        Instant::now() + Duration::from_secs(2)
    ));
    done_tx.send(()).expect("release the receiver");
    drain.join().expect("drain thread");
}

#[test]
fn worker_slot_stops_the_worker_and_is_idempotent() {
    let (tx, rx) = mpsc::sync_channel::<TestJob>(1);
    let handle = std::thread::spawn(move || {
        while let Ok(job) = rx.recv() {
            if job == TestJob::Shutdown {
                break;
            }
        }
    });
    let slot = WorkerSlot::new(tx, handle);
    assert!(slot.shutdown(TestJob::Shutdown, Duration::from_secs(2)));
    assert!(slot.shutdown(TestJob::Shutdown, Duration::from_secs(2)));
}

#[test]
fn worker_slot_detaches_a_wedged_worker_at_the_deadline() {
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = Arc::clone(&stop);
    let (tx, _rx) = mpsc::sync_channel::<TestJob>(1);
    let handle = std::thread::spawn(move || {
        while !worker_stop.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    let slot = WorkerSlot::new(tx, handle);
    let started = Instant::now();
    assert!(!slot.shutdown(TestJob::Shutdown, Duration::from_millis(50)));
    assert!(started.elapsed() < Duration::from_secs(2));
    stop.store(true, Ordering::Release);
}
