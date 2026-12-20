//! One coalesced USER timer for the dock's periodic UI wake sources.
//!
//! Each dock window owns several independent periodic activities (widget
//! refresh, close watching, the seconds clock). Giving each its own Win32 timer
//! means a separate message and thread wake for every period. This scheduler
//! keeps one deadline list per window, arms a single timer at the earliest
//! deadline, and lets sources whose deadline is close run in the same wake.
//!
//! The animation timers (`TIMER_WIDGET_ANIM`) and the VSync producer stay on
//! their own clocks: they are frame-paced and must not be delayed by a batch.

use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{KillTimer, SetCoalescableTimer, SetTimer};

/// Periodic UI work driven by the coalesced timer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WakeSource {
    Widgets,
    WindowClose,
    ClockSecond,
}

impl WakeSource {
    const fn bit(self) -> u8 {
        match self {
            Self::Widgets => 1 << 0,
            Self::WindowClose => 1 << 1,
            Self::ClockSecond => 1 << 2,
        }
    }

    /// How early this source may run to share a wake with an earlier one.
    /// The clock must stay exact: it paints the wall-clock second.
    const fn slack(self) -> Duration {
        match self {
            Self::Widgets => Duration::from_millis(250),
            Self::WindowClose => Duration::from_millis(50),
            Self::ClockSecond => Duration::ZERO,
        }
    }

    /// How late the OS may run this deadline to batch it with other timers.
    const fn tolerance(self) -> Tolerance {
        match self {
            Self::Widgets => Tolerance::Background,
            Self::WindowClose | Self::ClockSecond => Tolerance::Exact,
        }
    }
}

/// The sources a wake may run, as a small bit set (no allocation on the UI thread).
#[derive(Clone, Copy, Default)]
pub(crate) struct WakeBatch(u8);

impl WakeBatch {
    pub(crate) fn contains(self, source: WakeSource) -> bool {
        self.0 & source.bit() != 0
    }

    fn insert(&mut self, source: WakeSource) {
        self.0 |= source.bit();
    }
}

/// How late the OS may run a deadline to batch it with other timers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tolerance {
    Exact,
    Background,
}

impl Tolerance {
    const BACKGROUND_MS: u32 = 50;

    const fn ms(self) -> u32 {
        match self {
            Self::Exact => 0,
            Self::Background => Self::BACKGROUND_MS,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Wake {
    deadline: Instant,
    source: WakeSource,
}

/// What the OS timer should be armed with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArmPlan {
    pub(crate) delay_ms: u32,
    pub(crate) tolerance_ms: u32,
}

/// Deadline list for one window: at most one entry per source, ascending by
/// deadline. Tiny (3 entries today), so a sorted `Vec` beats a heap.
#[derive(Default)]
pub(crate) struct WakeScheduler {
    entries: Vec<Wake>,
    /// Deadline the OS timer currently holds, to avoid restarting its countdown.
    armed_for: Option<Instant>,
}

impl WakeScheduler {
    /// Registers or moves a source to an absolute deadline.
    pub(crate) fn set_at(&mut self, source: WakeSource, deadline: Instant) {
        match self.entries.iter_mut().find(|wake| wake.source == source) {
            Some(wake) => wake.deadline = deadline,
            None => self.entries.push(Wake { deadline, source }),
        }
        self.entries.sort_unstable_by_key(|wake| wake.deadline);
    }

    pub(crate) fn cancel(&mut self, source: WakeSource) {
        self.entries.retain(|wake| wake.source != source);
    }

    pub(crate) fn cancel_all(&mut self) {
        self.entries.clear();
    }

    pub(crate) fn contains(&self, source: WakeSource) -> bool {
        self.entries.iter().any(|wake| wake.source == source)
    }

    /// The OS timer delivered: its countdown is spent even though it auto-repeats.
    pub(crate) fn fired(&mut self) {
        self.armed_for = None;
    }

    /// Removes and returns the sources due now: the earliest always (it is why
    /// the timer fired), later ones only within their own slack.
    pub(crate) fn take_due(&mut self, now: Instant) -> WakeBatch {
        let mut batch = WakeBatch::default();
        if self.entries.is_empty() {
            return batch;
        }
        let earliest = self.entries.remove(0);
        batch.insert(earliest.source);
        self.entries.retain(|wake| {
            if wake.deadline <= now + wake.source.slack() {
                batch.insert(wake.source);
                false
            } else {
                true
            }
        });
        batch
    }

    /// Pure arm decision so the clamping and tolerance rules are unit-testable.
    pub(crate) fn arm_plan(&self, now: Instant) -> Option<ArmPlan> {
        let next = self.entries.first()?;
        let delay_ms = next
            .deadline
            .saturating_duration_since(now)
            .as_millis()
            .clamp(1, u128::from(u32::MAX)) as u32;
        Some(ArmPlan {
            delay_ms,
            tolerance_ms: next.source.tolerance().ms(),
        })
    }

    /// Arms the window's timer at the earliest deadline, or kills it when empty.
    pub(crate) fn arm(&mut self, hwnd: HWND, timer_id: usize) {
        let Some(plan) = self.arm_plan(Instant::now()) else {
            if self.armed_for.take().is_some() {
                // SAFETY: stopping this window's own scheduler timer.
                unsafe { KillTimer(hwnd, timer_id) };
            }
            return;
        };
        let deadline = self.entries[0].deadline;
        if self.armed_for == Some(deadline) {
            return;
        }
        // SAFETY: arming this window's own timer; the id is owned by the dock.
        let armed = unsafe {
            if plan.tolerance_ms == 0 {
                SetTimer(hwnd, timer_id, plan.delay_ms, None)
            } else {
                SetCoalescableTimer(hwnd, timer_id, plan.delay_ms, None, plan.tolerance_ms)
            }
        } != 0;
        self.armed_for = armed.then_some(deadline);
    }

    /// Stops the timer without dropping the deadlines (suspension, teardown).
    pub(crate) fn disarm(&mut self, hwnd: HWND, timer_id: usize) {
        self.armed_for = None;
        // SAFETY: stopping this window's own scheduler timer; a missing timer is a no-op.
        unsafe {
            KillTimer(hwnd, timer_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64) -> Instant {
        Instant::now() + Duration::from_millis(ms)
    }

    #[test]
    fn due_batch_takes_the_earliest_and_close_sources_only() {
        let now = Instant::now();
        let mut wakes = WakeScheduler::default();
        wakes.set_at(WakeSource::WindowClose, now + Duration::from_millis(10));
        wakes.set_at(WakeSource::Widgets, now + Duration::from_millis(200));
        wakes.set_at(WakeSource::ClockSecond, now + Duration::from_millis(900));

        let batch = wakes.take_due(now);
        // Close is the reason the timer fired; widgets is inside its 250 ms slack.
        assert!(batch.contains(WakeSource::WindowClose));
        assert!(batch.contains(WakeSource::Widgets));
        assert!(!batch.contains(WakeSource::ClockSecond));
        assert!(wakes.contains(WakeSource::ClockSecond));
        assert!(!wakes.contains(WakeSource::Widgets));
    }

    #[test]
    fn the_seconds_clock_never_runs_early() {
        let now = Instant::now();
        let mut wakes = WakeScheduler::default();
        wakes.set_at(WakeSource::Widgets, now);
        wakes.set_at(WakeSource::ClockSecond, now + Duration::from_millis(100));

        let batch = wakes.take_due(now);
        assert!(batch.contains(WakeSource::Widgets));
        assert!(!batch.contains(WakeSource::ClockSecond));
    }

    #[test]
    fn set_at_replaces_and_cancel_removes() {
        let now = Instant::now();
        let mut wakes = WakeScheduler::default();
        wakes.set_at(WakeSource::Widgets, now + Duration::from_millis(500));
        wakes.set_at(WakeSource::Widgets, now + Duration::from_millis(50));
        assert_eq!(wakes.entries.len(), 1);
        assert_eq!(wakes.arm_plan(now).map(|plan| plan.delay_ms), Some(50));

        wakes.cancel(WakeSource::Widgets);
        assert!(!wakes.contains(WakeSource::Widgets));
        assert_eq!(wakes.arm_plan(now), None);
    }

    #[test]
    fn arm_plan_clamps_past_deadlines_and_picks_tolerance() {
        let now = Instant::now();
        let mut wakes = WakeScheduler::default();
        wakes.set_at(
            WakeSource::Widgets,
            now.checked_sub(Duration::from_millis(5)).unwrap_or(now),
        );
        let plan = wakes.arm_plan(now).unwrap();
        assert_eq!(plan.delay_ms, 1);
        assert_eq!(plan.tolerance_ms, Tolerance::BACKGROUND_MS);

        wakes.cancel(WakeSource::Widgets);
        wakes.set_at(WakeSource::ClockSecond, now + Duration::from_millis(30));
        let plan = wakes.arm_plan(now).unwrap();
        assert_eq!(plan.delay_ms, 30);
        assert_eq!(plan.tolerance_ms, 0);
    }

    #[test]
    fn firing_clears_the_armed_deadline() {
        let mut wakes = WakeScheduler::default();
        wakes.set_at(WakeSource::Widgets, at(100));
        wakes.armed_for = wakes.entries.first().map(|wake| wake.deadline);
        wakes.fired();
        assert_eq!(wakes.armed_for, None);
    }
}
