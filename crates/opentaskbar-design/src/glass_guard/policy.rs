//! Decisions of the glass guard. No I/O and no system calls.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// How long the compositor has to survive a new look. A tree that breaks the
/// compositor does so on its first frames, about a second after each restart.
pub(super) const TRIAL: Duration = Duration::from_secs(20);
/// A healthy compositor never restarts on its own, so a second unexplained
/// restart within a day is a pattern and not a coincidence.
const RESTART_MEMORY_SECS: u64 = 24 * 60 * 60;
/// Two processes report one restart at almost the same time.
const SAME_RESTART_SECS: u64 = 60;
/// A session switch, wake-up or lost device explains a restart this long.
const TRANSITION: Duration = Duration::from_secs(15);
/// A poll this late means that the machine slept.
const SLEEP_GAP: Duration = Duration::from_secs(10);
/// The start time is computed from the wall clock, which may be corrected.
const BOOT_TOLERANCE_SECS: u64 = 120;
const MAX_PROVEN: usize = 32;

/// One user sign-in of one system start.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Session {
    pub(super) boot: u64,
    pub(super) id: u32,
}

impl Session {
    pub(super) fn is_same(self, other: Self) -> bool {
        self.id == other.id && self.boot.abs_diff(other.boot) <= BOOT_TOLERANCE_SECS
    }
}

/// Written before a look is tried and removed once the look is proven.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Marker {
    pub(super) session: Session,
    /// Compositor process when the trial began; `0` when it was not found.
    pub(super) compositor: u32,
    /// Every look of this trial already survived an earlier one.
    pub(super) proven: bool,
}

/// Whether a marker whose process is gone must stop glass. `None` is a marker
/// that cannot be read: nothing vouches for its look.
pub(super) fn leftover_stops_glass(
    marker: Option<Marker>,
    session: Session,
    compositor: u32,
) -> bool {
    let Some(marker) = marker else {
        return true;
    };
    if marker.session.is_same(session) {
        // The process was closed or crashed alone unless the compositor went too.
        is_restart(marker.compositor, compositor)
    } else {
        // The whole session ended during the trial: a power cut under a proven
        // look, but possibly a frozen screen under a new one.
        !marker.proven
    }
}

fn is_restart(before: u32, now: u32) -> bool {
    before != 0 && now != 0 && before != now
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Hold {
    /// Until the next user sign-in.
    Session(Session),
    UntilRetry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Restart {
    compositor: u32,
    at: u64,
}

/// Shared by every process of the user.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct State {
    hold: Option<Hold>,
    restarts: Vec<Restart>,
    /// Fingerprints of the looks that survived a trial.
    proven: Vec<u64>,
}

impl State {
    /// Used for a state file that cannot be read.
    pub(super) fn stopped() -> Self {
        Self {
            hold: Some(Hold::UntilRetry),
            ..Self::default()
        }
    }

    pub(super) fn is_held(&self, session: Session) -> bool {
        match self.hold {
            None => false,
            Some(Hold::UntilRetry) => true,
            Some(Hold::Session(held)) => held.is_same(session),
        }
    }

    pub(super) fn stop(&mut self) {
        self.hold = Some(Hold::UntilRetry);
        self.proven.clear();
    }

    /// Records an unexplained or explained restart under live glass. A new look
    /// or a repeated restart stops glass until the user retries; a single
    /// restart of a proven look only until the next sign-in.
    pub(super) fn note_restart(&mut self, restart: Restarted, now: u64, session: Session) {
        self.restarts
            .retain(|seen| now.abs_diff(seen.at) <= RESTART_MEMORY_SECS);
        let reported = |seen: &Restart| {
            seen.compositor == restart.dead && now.abs_diff(seen.at) <= SAME_RESTART_SECS
        };
        let repeated = self.restarts.iter().any(|seen| !reported(seen));
        if !self.restarts.iter().any(reported) {
            self.restarts.push(Restart {
                compositor: restart.dead,
                at: now,
            });
        }
        if repeated || (restart.in_trial && !restart.system_event) {
            self.stop();
        } else if !self.is_held(session) {
            self.hold = Some(Hold::Session(session));
            self.proven.clear();
        }
    }

    pub(super) fn restart_count(&self, now: u64) -> usize {
        self.restarts
            .iter()
            .filter(|seen| now.abs_diff(seen.at) <= RESTART_MEMORY_SECS)
            .count()
    }

    pub(super) fn is_proven(&self, look: u64) -> bool {
        self.proven.contains(&look)
    }

    pub(super) fn prove(&mut self, looks: &[u64]) {
        for look in looks {
            if !self.is_proven(*look) {
                self.proven.push(*look);
            }
        }
        let excess = self.proven.len().saturating_sub(MAX_PROVEN);
        self.proven.drain(..excess);
    }

    pub(super) fn retry(&mut self) {
        self.hold = None;
        self.restarts.clear();
    }
}

/// What one poll sees of the system.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sample {
    pub(super) at: Instant,
    /// `0` while no compositor process can be found.
    pub(super) compositor: u32,
    /// Whether the session is remote, and which session owns the console.
    pub(super) display: (bool, u32),
    /// Generation of the shared graphics device, `None` while it is lost.
    pub(super) device: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Restarted {
    pub(super) dead: u32,
    pub(super) in_trial: bool,
    /// The machine just woke up or lost its graphics device.
    pub(super) system_event: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    Healthy,
    /// A session switch replaced the compositor: test the look once more.
    TryAgain,
    /// Take the glass away from the new compositor.
    Detach(Restarted),
}

/// Tells a compositor crash from the restarts the system causes on purpose.
#[derive(Debug)]
pub(super) struct Watch {
    last: Sample,
    switched: Option<Instant>,
    system_event: Option<Instant>,
}

impl Watch {
    pub(super) fn new(first: Sample) -> Self {
        Self {
            last: first,
            switched: None,
            system_event: None,
        }
    }

    pub(super) fn step(&mut self, sample: Sample, in_trial: bool) -> Verdict {
        let before = std::mem::replace(&mut self.last, sample);
        if sample.compositor == 0 {
            self.last.compositor = before.compositor;
        }
        if sample.display != before.display {
            self.switched = Some(sample.at);
        }
        if sample.at.duration_since(before.at) >= SLEEP_GAP
            || (sample.device != before.device && before.device != Some(0))
        {
            self.system_event = Some(sample.at);
        }
        if !is_restart(before.compositor, sample.compositor) {
            return Verdict::Healthy;
        }
        let recent = |event: Option<Instant>| {
            event.is_some_and(|event| sample.at.duration_since(event) <= TRANSITION)
        };
        // One switch excuses one restart, so a crash loop that begins with a
        // session switch is still caught by its second restart.
        if recent(self.switched.take()) {
            return Verdict::TryAgain;
        }
        Verdict::Detach(Restarted {
            dead: before.compositor,
            in_trial,
            system_event: recent(self.system_event),
        })
    }
}
