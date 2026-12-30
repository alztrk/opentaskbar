//! Generation, anchor and close-session gates.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)] // best-effort filesystem/registration cleanup

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use super::discovery::{apply_position, is_valid_hwnd, is_window_live, window_pid};
use super::model::{
    ANCHOR_ATTEMPT, ANCHOR_VALID, ANCHORED, ANCHORED_HWND, ENABLED_OVERRIDE, FlyoutKind, GENERATION,
};
use crate::flyout_writer;
use opentaskbar_core::log;
use windows_sys::Win32::Foundation::{HWND, TRUE};
use windows_sys::Win32::UI::WindowsAndMessaging::IsWindow;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MovedCanvas {
    hwnd: usize,
    pid: u32,
    original: (i32, i32),
}

static MOVED_CANVAS: Mutex<Option<MovedCanvas>> = Mutex::new(None);
static RESTORE_FAILURE_LOGGED: AtomicBool = AtomicBool::new(false);
/// Serializes Start generation changes with the final anchor-state publication.
static START_GENERATION_COMMIT: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MovedCanvasRestore {
    Stale,
    Visible,
    Restored,
    Failed,
}

fn restore_moved_canvas_candidate(
    canvas: MovedCanvas,
    hwnd_matches: bool,
    visible: bool,
    apply: impl FnOnce(usize, i32, i32) -> bool,
) -> MovedCanvasRestore {
    if !hwnd_matches {
        MovedCanvasRestore::Stale
    } else if visible {
        MovedCanvasRestore::Visible
    } else if apply(canvas.hwnd, canvas.original.0, canvas.original.1) {
        MovedCanvasRestore::Restored
    } else {
        MovedCanvasRestore::Failed
    }
}

fn should_clear_moved_canvas(outcome: MovedCanvasRestore) -> bool {
    matches!(
        outcome,
        MovedCanvasRestore::Stale | MovedCanvasRestore::Restored
    )
}

fn clear_moved_canvas_if_current(canvas: MovedCanvas) {
    if let Ok(mut slot) = MOVED_CANVAS.lock()
        && *slot == Some(canvas)
    {
        *slot = None;
    }
}

/// A synchronous pre-position can move the host to another monitor before
/// the worker discovers it. Keep the first source origin across that handoff.
pub(crate) fn moved_canvas_origin(hwnd: usize, pid: u32) -> Option<(i32, i32)> {
    (*MOVED_CANVAS.lock().ok()?)
        .filter(|canvas| canvas.hwnd == hwnd && canvas.pid == pid)
        .map(|canvas| canvas.original)
}

/// Records a moved full-screen Start canvas so it can be restored to its
/// resting work-area origin once Start is actually cloaked/hidden.
pub(crate) fn remember_moved_canvas(hwnd: usize, pid: u32, original: (i32, i32)) {
    if hwnd == 0 || pid == 0 {
        return;
    }
    if let Ok(mut slot) = MOVED_CANVAS.lock() {
        *slot = Some(MovedCanvas {
            hwnd,
            pid,
            original,
        });
    }
}

/// Restores the last moved full-screen Start canvas back to its resting
/// `(work.left, work.top)` origin once it is hidden/cloaked. Leaving it at a
/// shifted `host.left` causes Windows 11's next open to report an inflated
/// `panel.left - host.left` offset and push the menu off-screen.
pub(crate) fn restore_moved_canvas_if_hidden() {
    let candidate = MOVED_CANVAS.lock().ok().and_then(|slot| *slot);
    let Some(canvas) = candidate else {
        return;
    };
    // SAFETY: checking window existence and PID before a position-only restore.
    let hwnd_matches =
        unsafe { IsWindow(canvas.hwnd as HWND) == TRUE } && window_pid(canvas.hwnd) == canvas.pid;
    let visible = hwnd_matches && is_window_live(canvas.hwnd);
    let outcome = restore_moved_canvas_candidate(canvas, hwnd_matches, visible, apply_position);
    if should_clear_moved_canvas(outcome) {
        clear_moved_canvas_if_current(canvas);
        RESTORE_FAILURE_LOGGED.store(false, Ordering::Relaxed);
    } else if outcome == MovedCanvasRestore::Failed
        && RESTORE_FAILURE_LOGGED
            .compare_exchange(false, true, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    {
        log::warn(format!(
            "Start canvas restore failed for hwnd {:#x}; retaining its origin for retry.",
            canvas.hwnd
        ));
    }
}

#[must_use]
pub(crate) fn token_is_current(token: u64, current: u64) -> bool {
    token == current
}
pub(crate) fn generation_for(kind: FlyoutKind) -> u64 {
    GENERATION[kind.index()].load(Ordering::Acquire)
}
/// Advances one flyout's generation and returns the freshly captured token.
pub(crate) fn bump_generation(kind: FlyoutKind) -> u64 {
    if kind == FlyoutKind::Start {
        let _guard = START_GENERATION_COMMIT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        GENERATION[kind.index()].fetch_add(1, Ordering::AcqRel) + 1
    } else {
        GENERATION[kind.index()].fetch_add(1, Ordering::AcqRel) + 1
    }
}
/// A worker stops when a newer request for *its* flyout arrives or when
/// `flyout_writer` restores/clears the journal (its generation is bumped on
/// both paths).
pub(crate) fn cancelled(kind: FlyoutKind, token: u64, writer_token: u64) -> bool {
    !token_is_current(token, generation_for(kind)) || !flyout_writer::is_current(writer_token)
}
/// Publishes an anchor only if no newer request/journal restore superseded the
/// worker in the meantime. The final `cancelled` check happens immediately
/// before the state stores so a stale worker cannot win a race.
pub(crate) fn set_anchored(hwnd: usize, token: u64, writer_token: u64) -> bool {
    publish_start_anchor(hwnd, token, writer_token, is_valid_hwnd)
}

fn publish_start_anchor(
    hwnd: usize,
    token: u64,
    writer_token: u64,
    validate: impl FnOnce(usize) -> bool,
) -> bool {
    if cancelled(FlyoutKind::Start, token, writer_token) || !validate(hwnd) {
        return false;
    }
    let _guard = START_GENERATION_COMMIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cancelled(FlyoutKind::Start, token, writer_token) {
        return false;
    }
    ANCHORED_HWND.store(hwnd, Ordering::Release);
    ANCHOR_VALID.store(true, Ordering::Release);
    ANCHORED.store(true, Ordering::Release);
    true
}

pub(crate) fn clear_start_anchor_if_current(token: u64, writer_token: u64) -> bool {
    let _guard = START_GENERATION_COMMIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if cancelled(FlyoutKind::Start, token, writer_token) {
        return false;
    }
    clear_anchor_state();
    true
}

pub(crate) fn clear_anchor_state() {
    ANCHORED.store(false, Ordering::Release);
    ANCHOR_VALID.store(false, Ordering::Release);
    ANCHORED_HWND.store(0, Ordering::Release);
    ANCHOR_ATTEMPT.store(false, Ordering::Release);
}
/// The HWND + generation of the close currently in progress. Both fields are
/// guarded by one mutex so the token and the handle are always observed as a
/// pair: a new open clears the session, which makes a delayed close harmless.
static CLOSE_SESSION: Mutex<(u64, usize)> = Mutex::new((0, 0));

pub(crate) fn clear_close_session() {
    if let Ok(mut session) = CLOSE_SESSION.lock() {
        *session = (0, 0);
    }
}
/// Begins a close session. The generation bump invalidates a stale anchor
/// worker immediately; the returned pair is the token the caller must present
/// before it is allowed to call `mark_closed()`.
pub(crate) fn begin_close(hwnd: usize) -> (u64, usize) {
    let token = bump_generation(FlyoutKind::Start);
    let session = (token, hwnd);
    if let Ok(mut current) = CLOSE_SESSION.lock() {
        *current = session;
    }
    session
}
/// True while this close still owns the Start transition. A genuine open
/// (`mark_opened`) clears the session *and* advances the generation, so either
/// signal alone is enough to reject a stale close.
pub(crate) fn close_session_is_current(session: (u64, usize)) -> bool {
    let owner = CLOSE_SESSION
        .lock()
        .is_ok_and(|current| *current == session);
    owner && token_is_current(session.0, generation_for(FlyoutKind::Start))
}
pub(crate) fn clear_close_session_if_current(session: (u64, usize)) {
    if let Ok(mut current) = CLOSE_SESSION.lock()
        && *current == session
    {
        *current = (0, 0);
    }
}
/// Completes a close only while the caller still owns the matching HWND and
/// generation. The mutex serializes this transition with `mark_opened()`.
pub(crate) fn mark_closed_for_session(session: (u64, usize)) -> bool {
    let Ok(mut current) = CLOSE_SESSION.lock() else {
        return false;
    };
    if *current != session || !token_is_current(session.0, generation_for(FlyoutKind::Start)) {
        return false;
    }
    *current = (0, 0);
    let _ = invalidate_anchor();
    true
}
/// Runs a close side effect only while the session is still owned.
///
/// The lock is released before `action` runs. The actions inject input with
/// `SendInput`, which waits for the dock's low-level keyboard and mouse hooks;
/// those run on the dock UI thread, whose CLOAKED hook takes this lock in
/// `mark_closed`. Holding it across the injection stalled both threads until
/// the hook timeout, freezing the cursor while Start closed. A newer open
/// clears the session, so it is rejected here; one landing in the instant
/// between this check and the injection would need a second click within
/// microseconds of the first.
pub(crate) fn with_close_session(session: (u64, usize), action: impl FnOnce()) -> bool {
    let owned = close_session_is_current(session);
    if owned {
        action();
    }
    owned
}
/// Ensures every close worker exit releases only the session it owns.
pub(crate) struct CloseSessionGuard(pub(crate) (u64, usize));

impl Drop for CloseSessionGuard {
    fn drop(&mut self) {
        clear_close_session_if_current(self.0);
    }
}
/// Invalidates a previous result without claiming a verified open. Used at the
/// start of an open trigger so the dock never sees a stale anchor while the
/// verification window is in progress. Returns the new generation so callers
/// can pass it to a verification worker.
pub(crate) fn invalidate_anchor() -> u64 {
    let _guard = START_GENERATION_COMMIT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let token = GENERATION[FlyoutKind::Start.index()].fetch_add(1, Ordering::AcqRel) + 1;
    clear_anchor_state();
    token
}
/// Clears the anchored flag and cancels any pending close. The cloaked hook
/// calls this for a genuine dismissal.
pub fn mark_closed() {
    let _ = invalidate_anchor();
    clear_close_session();
    restore_moved_canvas_if_hidden();
}
/// The **only** place that claims a verified open. Called from the UNCLOAKED
/// hook (after the new anchor has been scheduled), never from an open trigger
/// or its verification worker, that double bump used to cancel the fresh
/// worker. It also invalidates any close still in flight.
pub fn mark_opened() {
    let session = CLOSE_SESSION.lock().ok();
    let _ = invalidate_anchor();
    if let Some(mut session) = session {
        *session = (0, 0);
    }
}
/// True whether an anchor attempt is currently scheduled but not concluded.
#[must_use]
pub fn anchor_pending() -> bool {
    ANCHOR_ATTEMPT.load(Ordering::Acquire)
}
/// True only after a completed reposition whose window is still a live Start
/// window (PID + class/title validated, not merely any live HWND).
#[must_use]
pub fn is_anchored() -> bool {
    if !ANCHORED.load(Ordering::Acquire) || !ANCHOR_VALID.load(Ordering::Acquire) {
        return false;
    }
    let hwnd = ANCHORED_HWND.load(Ordering::Acquire);
    hwnd != 0 && is_valid_hwnd(hwnd)
}
/// Overrides the settings flag; `None` restores the default (**enabled**).
/// This is deliberately independent of `flyout_writer`'s journal flag.
pub fn set_enabled(value: Option<bool>) {
    ENABLED_OVERRIDE.store(
        match value {
            Some(true) => 1,
            Some(false) => 0,
            None => -1,
        },
        Ordering::Relaxed,
    );
}
#[must_use]
pub(crate) fn override_is_enabled(code: i8) -> bool {
    code != 0
}
#[must_use]
pub fn is_enabled() -> bool {
    override_is_enabled(ENABLED_OVERRIDE.load(Ordering::Relaxed))
}

#[cfg(test)]
mod moved_canvas_tests {
    use super::{
        MovedCanvas, MovedCanvasRestore, restore_moved_canvas_candidate, should_clear_moved_canvas,
    };

    #[test]
    fn failed_restore_keeps_the_origin_for_a_later_retry() {
        let canvas = MovedCanvas {
            hwnd: 17,
            pid: 23,
            original: (-1920, 0),
        };
        let mut saved = Some(canvas);

        let first = restore_moved_canvas_candidate(canvas, true, false, |hwnd, x, y| {
            assert_eq!((hwnd, x, y), (17, -1920, 0));
            false
        });
        assert_eq!(first, MovedCanvasRestore::Failed);
        if should_clear_moved_canvas(first) {
            saved = None;
        }
        assert_eq!(saved, Some(canvas));

        let retry = restore_moved_canvas_candidate(canvas, true, false, |_, _, _| true);
        assert_eq!(retry, MovedCanvasRestore::Restored);
        if should_clear_moved_canvas(retry) {
            saved = None;
        }
        assert_eq!(saved, None);
    }
}

#[cfg(test)]
mod anchor_generation_tests {
    use super::*;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn generation_change_during_hwnd_validation_blocks_anchor_publication() {
        let _guard = TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_anchor_state();
        let token = generation_for(FlyoutKind::Start);
        let writer_token = flyout_writer::generation();
        let (validated_tx, validated_rx) = std::sync::mpsc::channel();
        let (continue_tx, continue_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            publish_start_anchor(0x1234, token, writer_token, |hwnd| {
                assert_eq!(hwnd, 0x1234);
                validated_tx.send(()).expect("test receiver is alive");
                continue_rx.recv().expect("test sender is alive");
                true
            })
        });

        validated_rx
            .recv()
            .expect("validation reached the commit boundary");
        bump_generation(FlyoutKind::Start);
        continue_tx.send(()).expect("worker is waiting");
        assert!(!worker.join().expect("anchor worker completes"));
        assert!(!ANCHORED.load(Ordering::Acquire));
        clear_anchor_state();
    }

    #[test]
    fn stale_generation_cannot_clear_a_newer_anchor() {
        let _guard = TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        clear_anchor_state();
        let old_token = generation_for(FlyoutKind::Start);
        let writer_token = flyout_writer::generation();
        bump_generation(FlyoutKind::Start);
        ANCHORED_HWND.store(0x5678, Ordering::Release);
        ANCHOR_VALID.store(true, Ordering::Release);
        ANCHORED.store(true, Ordering::Release);

        assert!(!clear_start_anchor_if_current(old_token, writer_token));
        assert!(ANCHORED.load(Ordering::Acquire));
        assert_eq!(ANCHORED_HWND.load(Ordering::Acquire), 0x5678);
        clear_anchor_state();
    }
}
