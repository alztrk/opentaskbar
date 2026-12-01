//! Generation, anchor and close-session gates.
#![allow(clippy::let_underscore_must_use, clippy::let_underscore_untyped)] // best-effort filesystem/registration cleanup

use std::sync::Mutex;
use std::sync::atomic::Ordering;

use super::discovery::is_valid_hwnd;
use super::model::{
    ANCHOR_ATTEMPT, ANCHOR_VALID, ANCHORED, ANCHORED_HWND, ENABLED_OVERRIDE, FlyoutKind, GENERATION,
};
use crate::flyout_writer;

#[must_use]
pub(crate) fn token_is_current(token: u64, current: u64) -> bool {
    token == current
}
pub(crate) fn generation_for(kind: FlyoutKind) -> u64 {
    GENERATION[kind.index()].load(Ordering::Acquire)
}
/// Advances one flyout's generation and returns the freshly captured token.
pub(crate) fn bump_generation(kind: FlyoutKind) -> u64 {
    GENERATION[kind.index()].fetch_add(1, Ordering::AcqRel) + 1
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
    if cancelled(FlyoutKind::Start, token, writer_token) || !is_valid_hwnd(hwnd) {
        return false;
    }
    ANCHORED_HWND.store(hwnd, Ordering::Release);
    ANCHOR_VALID.store(true, Ordering::Release);
    ANCHORED.store(true, Ordering::Release);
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
/// Runs a non-reentrant close side effect while the session is still owned.
pub(crate) fn with_close_session(session: (u64, usize), action: impl FnOnce()) -> bool {
    let Ok(current) = CLOSE_SESSION.lock() else {
        return false;
    };
    if *current != session || !token_is_current(session.0, generation_for(FlyoutKind::Start)) {
        return false;
    }
    action();
    true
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
    let token = bump_generation(FlyoutKind::Start);
    clear_anchor_state();
    token
}
/// Clears the anchored flag and cancels any pending close. WS-C calls this from
/// the CLOAKED hook for a genuine dismissal.
pub fn mark_closed() {
    let _ = invalidate_anchor();
    clear_close_session();
}
/// The **only** place that claims a verified open. Called from the UNCLOAKED
/// hook (after the new anchor has been scheduled), never from an open trigger
/// or its verification worker — that double bump used to cancel the fresh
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
