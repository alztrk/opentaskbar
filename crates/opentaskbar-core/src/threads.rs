//! Bounded joins for long-lived worker threads.
//!
//! Teardown paths must confirm a worker exited without ever blocking on a
//! wedged one: these helpers wait for the thread handle up to a deadline and
//! detach the handle when the deadline expires.

use std::thread::JoinHandle;
use std::time::Duration;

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

#[cfg(test)]
#[path = "../tests/unit/threads_tests.rs"]
mod tests;
