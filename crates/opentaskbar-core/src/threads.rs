//! Bounded joins for long-lived worker threads.
//!
//! Teardown paths must confirm a worker exited without ever blocking on a
//! wedged one: these helpers wait for the thread handle up to a deadline and
//! detach the handle when the deadline expires. [`StopSignal`] is the matching
//! wake source for parking workers.

use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Waits up to `timeout` for `handle` to finish and joins it when it did.
///
/// Returns `true` when the thread was joined. A thread still running at the
/// deadline is detached (the handle is dropped), so the caller never blocks
/// longer than `timeout` on a worker stuck in an OS call.
#[must_use]
pub fn join_with_deadline(handle: JoinHandle<()>, timeout: Duration) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;

        use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;

        let timeout_ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: the raw thread handle is owned by `handle` and remains valid
        // until `handle` is dropped after this wait.
        let exited =
            unsafe { WaitForSingleObject(handle.as_raw_handle(), timeout_ms) } == WAIT_OBJECT_0;
        if exited {
            let _joined = handle.join();
        }
        exited
    }
    #[cfg(not(windows))]
    {
        let _ = timeout;
        if handle.is_finished() {
            let _joined = handle.join();
            true
        } else {
            false
        }
    }
}

/// A stop flag paired with a condvar, for workers that park on a long sleep
/// between periodic checks: a stop request wakes them immediately instead of
/// waiting out the full interval.
#[derive(Clone, Default)]
pub struct StopSignal(Arc<(Mutex<bool>, Condvar)>);

impl StopSignal {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests a stop and wakes every waiter. Sticky: later waits return
    /// immediately.
    pub fn request(&self) {
        let (flag, cvar) = &*self.0;
        let mut stopped = flag
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *stopped = true;
        drop(stopped);
        cvar.notify_all();
    }

    #[must_use]
    pub fn is_requested(&self) -> bool {
        let (flag, _) = &*self.0;
        *flag
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Waits up to `timeout` for a stop request. Returns `true` when one was
    /// observed (immediately if already requested).
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        let (flag, cvar) = &*self.0;
        let stopped = flag
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (stopped, _) = cvar
            .wait_timeout_while(stopped, timeout, |stopped| !*stopped)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *stopped
    }
}

/// Hands `job` to `tx`, retrying while the bounded queue is full until
/// `deadline`. Returns whether the job was queued; on timeout it is dropped.
pub fn send_until_deadline<J>(tx: &SyncSender<J>, mut job: J, deadline: Instant) -> bool {
    loop {
        match tx.try_send(job) {
            Ok(()) => return true,
            Err(TrySendError::Full(returned)) => {
                if Instant::now() >= deadline {
                    return false;
                }
                job = returned;
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(TrySendError::Disconnected(_)) => return false,
        }
    }
}

/// A lazily started singleton worker: its request sender plus the join handle
/// that teardown uses to stop it.
///
/// `J` is the worker's command type; a shutdown command must make the worker
/// loop exit. [`Self::shutdown`] hands that command over and joins the thread
/// within the timeout, detaching a wedged worker instead of blocking.
pub struct WorkerSlot<J> {
    tx: SyncSender<J>,
    join: Mutex<Option<JoinHandle<()>>>,
}

impl<J> WorkerSlot<J> {
    #[must_use]
    pub fn new(tx: SyncSender<J>, join: JoinHandle<()>) -> Self {
        Self {
            tx,
            join: Mutex::new(Some(join)),
        }
    }

    #[must_use]
    pub fn sender(&self) -> &SyncSender<J> {
        &self.tx
    }

    /// Queues `shutdown` (waiting for queue space up to `timeout`) and joins
    /// the worker with whatever time remains. Idempotent: a slot already
    /// stopped returns `true` without blocking.
    pub fn shutdown(&self, shutdown: J, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let _queued = send_until_deadline(&self.tx, shutdown, deadline);
        let handle = self.join.lock().ok().and_then(|mut slot| slot.take());
        handle.is_none_or(|handle| {
            join_with_deadline(handle, deadline.saturating_duration_since(Instant::now()))
        })
    }
}

#[cfg(test)]
#[path = "../tests/unit/threads_tests.rs"]
mod tests;
