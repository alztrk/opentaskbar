//! Takes live glass off the screen when the desktop compositor dies under it.
//!
//! The system keeps the composition tree of a window as long as the window lives
//! and hands it to every new compositor process. A tree that crashes the
//! compositor therefore crashes each restart too, and only the owner of the
//! tree can end the loop. The guard watches the compositor process while glass
//! is live, detaches every tree of this process after an unexplained restart
//! and keeps the surfaces plain. The user's settings are never changed.
//!
//! Before a look is shown for the first time, a marker is flushed to disk. It is
//! removed once the compositor survived the look for [`policy::TRIAL`]. The next
//! start reads what is left behind by a session that did not get that far.
//!
//! The guard does nothing until [`init`] runs, so tests and helper processes
//! never touch the user's files.

mod policy;
mod store;
#[cfg(test)]
mod tests;

use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use opentaskbar_core::log;
use opentaskbar_core::settings::DockSettings;
use windows::System::{DispatcherQueue, DispatcherQueueHandler, DispatcherQueuePriority};
use windows::UI::Composition::Compositor;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::Win32::Foundation::E_ABORT;

use self::policy::{Marker, Restarted, Sample, Session, Verdict, Watch};
use self::store::{Store, TrialFile};
use crate::spatial_glass::SpatialGlassConfig;

/// A new compositor crashes about a second after its start.
const TRIAL_POLL: Duration = Duration::from_millis(250);
const IDLE_POLL: Duration = Duration::from_secs(1);
const VERSION: &str = env!("CARGO_PKG_VERSION");

static GUARD: OnceLock<Guard> = OnceLock::new();

/// Starts the guard of this process and judges the markers of dead ones.
///
/// `safe_mode` keeps every surface of this process plain. `on_stop` runs on the
/// watcher thread after glass was taken away; the owner has to repaint then.
pub fn init(settings: &DockSettings, safe_mode: bool, on_stop: fn()) {
    let store = Store::new(opentaskbar_core::paths::shared_app_data_dir().join("glass-guard"));
    let guard = Guard::open(store, current_session(), compositor_pid(), on_stop);
    if safe_mode {
        guard.pin();
    }
    log::info(format!(
        "Glass guard: version {VERSION}, rim {:?}, dock glass {:?}, dock style {:?}, compositor restarts in 24 h: {}, live glass {}.",
        settings.glass_rim_style,
        settings.dock_glass_material,
        settings.dock_shell_style,
        guard
            .store
            .load()
            .map_or(0, |state| state.restart_count(unix_now())),
        if guard.is_held() {
            "stopped"
        } else {
            "allowed"
        },
    ));
    // A second call keeps the running guard.
    drop(GUARD.set(guard));
}

/// Whether glass surfaces have to be painted plain.
pub fn held() -> bool {
    GUARD.get().is_some_and(Guard::is_held)
}

/// Picks up a stop or a retry from another process and returns [`held`].
pub fn refresh() -> bool {
    GUARD.get().is_some_and(Guard::refresh)
}

/// Allows glass again after the user asked for it. Other processes follow on
/// their next [`refresh`].
pub fn retry() -> bool {
    GUARD.get().is_some_and(Guard::retry)
}

/// Ends the trial of a process that closes normally.
pub fn shutdown() {
    if let Some(guard) = GUARD.get() {
        guard.shutdown(compositor_pid());
    }
}

/// Must allow `config` before it reaches the compositor.
pub(crate) fn admit(config: &SpatialGlassConfig) -> bool {
    let Some(guard) = GUARD.get() else {
        return true;
    };
    if config.enabled && !guard.is_held() {
        let ready = guard
            .try_look(fingerprint(config), sample())
            .and_then(|()| guard.start_watcher());
        if let Err(error) = ready {
            // Without a marker or a watcher nothing could end a crash loop.
            log::error(format!("Glass guard: not ready, glass stays off: {error}"));
            guard.pin();
            (guard.on_stop)();
        }
    }
    !guard.is_held()
}

/// Watches a tree for as long as the returned ticket lives. Called before the
/// tree gets its root; an error means that it must not be shown.
pub(crate) fn track(
    target: &DesktopWindowTarget,
    compositor: &Compositor,
) -> windows::core::Result<Option<Ticket>> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let Some(guard) = GUARD.get() else {
        return Ok(None);
    };
    let tree = LiveTree {
        target: target.clone(),
        compositor: compositor.clone(),
        queue: DispatcherQueue::GetForCurrentThread()?,
    };
    let ticket = Ticket(NEXT.fetch_add(1, Ordering::Relaxed));
    let mut inner = guard.lock();
    // Checked under the lock: a stop either sees this tree or is seen here.
    if guard.is_held() {
        return Err(E_ABORT.into());
    }
    inner.live.push((ticket.0, tree));
    if inner.watch.is_none() {
        inner.watch = Some(Watch::new(sample()));
    }
    drop(inner);
    guard.start_watcher()?;
    Ok(Some(ticket))
}

pub(crate) struct Ticket(u64);

impl Drop for Ticket {
    fn drop(&mut self) {
        if let Some(guard) = GUARD.get() {
            guard.lock().live.retain(|(id, _)| *id != self.0);
        }
    }
}

struct LiveTree {
    target: DesktopWindowTarget,
    compositor: Compositor,
    queue: DispatcherQueue,
}

impl LiveTree {
    /// Empties the target on its own thread, which also works inside a modal
    /// loop. The host itself is dropped by its owner afterwards.
    fn detach(self) {
        let Self {
            target,
            compositor,
            queue,
        } = self;
        let handler = DispatcherQueueHandler::new(move || {
            target.SetRoot(None)?;
            compositor.RequestCommitAsync().map(drop)
        });
        if let Err(error) = queue.TryEnqueueWithPriority(DispatcherQueuePriority::High, &handler) {
            log::warn(format!("Glass guard: detach not queued: {error}"));
        }
    }
}

struct Trial {
    file: TrialFile,
    marker: Marker,
    looks: Vec<u64>,
    until: Instant,
}

#[derive(Default)]
struct Inner {
    watch: Option<Watch>,
    /// The watcher thread runs. It ends itself when `watch` is empty.
    watching: bool,
    trial: Option<Trial>,
    /// Looks that survived a trial of this process.
    survived: Vec<u64>,
    live: Vec<(u64, LiveTree)>,
    closed: bool,
}

struct Guard {
    store: Store,
    session: Session,
    on_stop: fn(),
    held: AtomicBool,
    /// Plain for this process whatever the shared state says.
    pinned: AtomicBool,
    inner: Mutex<Inner>,
    wake: Condvar,
}

impl Guard {
    fn open(store: Store, session: Session, compositor: u32, on_stop: fn()) -> Self {
        let mut leftovers = Vec::new();
        let judged = store.update(|state| {
            leftovers = store.leftovers();
            if leftovers
                .iter()
                .any(|left| policy::leftover_stops_glass(left.marker, session, compositor))
            {
                log::warn("Glass guard: the last glass look never proved safe; glass is stopped.");
                state.stop();
            }
        });
        let held = match judged {
            Ok(state) => {
                for leftover in leftovers {
                    leftover.discard();
                }
                state.is_held(session)
            }
            Err(error) => {
                log::warn(format!("Glass guard: state not updated: {error}"));
                true
            }
        };
        Self {
            store,
            session,
            on_stop,
            held: AtomicBool::new(held),
            pinned: AtomicBool::new(false),
            inner: Mutex::default(),
            wake: Condvar::new(),
        }
    }

    fn is_held(&self) -> bool {
        self.held.load(Ordering::Acquire)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn pin(&self) {
        self.pinned.store(true, Ordering::Release);
        self.held.store(true, Ordering::Release);
    }

    fn refresh(&self) -> bool {
        if !self.pinned.load(Ordering::Acquire)
            && let Ok(state) = self.store.load()
        {
            let held = state.is_held(self.session);
            let was_held = self.held.swap(held, Ordering::AcqRel);
            if held
                && !was_held
                && let Some(trial) = self.take_down()
            {
                trial.file.discard();
            }
        }
        self.is_held()
    }

    fn retry(&self) -> bool {
        match self.store.update(policy::State::retry) {
            Ok(_) => {
                self.pinned.store(false, Ordering::Release);
                self.held.store(false, Ordering::Release);
                log::info("Glass guard: glass allowed again by the user.");
            }
            Err(error) => log::error(format!("Glass guard: retry not saved: {error}")),
        }
        !self.is_held()
    }

    /// Makes sure that `look` is covered by a marker before it is shown.
    fn try_look(&self, look: u64, sample: Sample) -> io::Result<()> {
        let mut inner = self.lock();
        if inner.closed {
            return Err(io::Error::other("the process is closing"));
        }
        if inner.watch.is_none() {
            inner.watch = Some(Watch::new(sample));
        }
        if inner.survived.contains(&look) {
            return Ok(());
        }
        let until = sample.at + policy::TRIAL;
        if let Some(trial) = &mut inner.trial {
            trial.until = until;
            if trial.looks.contains(&look) {
                return Ok(());
            }
            trial.looks.push(look);
            if trial.marker.proven && !self.is_proven(look) {
                trial.marker.proven = false;
                trial.file.write(trial.marker)?;
            }
            return Ok(());
        }
        let marker = Marker {
            session: self.session,
            compositor: sample.compositor,
            proven: self.is_proven(look),
        };
        inner.trial = Some(Trial {
            file: self.store.begin_trial(marker)?,
            marker,
            looks: vec![look],
            until,
        });
        drop(inner);
        Ok(())
    }

    fn is_proven(&self, look: u64) -> bool {
        self.store.load().is_ok_and(|state| state.is_proven(look))
    }

    fn start_watcher(&'static self) -> io::Result<()> {
        let mut inner = self.lock();
        if !inner.watching {
            std::thread::Builder::new()
                .name("glass-guard".into())
                .spawn(move || self.watch())?;
            inner.watching = true;
        }
        drop(inner);
        // A trial needs the short interval at once.
        self.wake.notify_one();
        Ok(())
    }

    /// Runs only while glass is live or on trial.
    fn watch(&self) {
        loop {
            let interval = self.poll(sample());
            let mut inner = self.lock();
            if let Some(interval) = interval {
                drop(self.wake.wait_timeout(inner, interval));
            } else if inner.watch.is_none() {
                inner.watching = false;
                drop(inner);
                return;
            }
        }
    }

    /// Handles one sample and returns the time until the next one, or `None`
    /// when there is nothing left to watch.
    fn poll(&self, sample: Sample) -> Option<Duration> {
        let mut inner = self.lock();
        let in_trial = inner.trial.is_some();
        let verdict = inner.watch.as_mut()?.step(sample, in_trial);
        match verdict {
            Verdict::Healthy => {}
            Verdict::TryAgain => {
                log::info("Glass guard: the compositor restarted with the session; testing again.");
                if let Err(error) = self.test_again(&mut inner, sample) {
                    log::error(format!("Glass guard: marker not written: {error}"));
                    self.pin();
                    drop(inner);
                    self.take_down();
                    (self.on_stop)();
                    return None;
                }
            }
            Verdict::Detach(restart) => {
                drop(inner);
                self.stop(restart);
                return None;
            }
        }
        if inner.trial.as_ref().is_some_and(|t| sample.at >= t.until)
            && let Some(trial) = inner.trial.take()
        {
            inner.survived.extend(&trial.looks);
            drop(inner);
            if let Err(error) = self.store.update(|state| state.prove(&trial.looks)) {
                log::warn(format!("Glass guard: proven look not saved: {error}"));
            }
            trial.file.discard();
            inner = self.lock();
        }
        let interval = if inner.trial.is_some() {
            Some(TRIAL_POLL)
        } else if inner.live.is_empty() {
            inner.watch = None;
            None
        } else {
            Some(IDLE_POLL)
        };
        drop(inner);
        interval
    }

    fn test_again(&self, inner: &mut Inner, sample: Sample) -> io::Result<()> {
        let until = sample.at + policy::TRIAL;
        if let Some(trial) = &mut inner.trial {
            trial.until = until;
            trial.marker.compositor = sample.compositor;
            return trial.file.write(trial.marker);
        }
        let marker = Marker {
            session: self.session,
            compositor: sample.compositor,
            proven: true,
        };
        inner.trial = Some(Trial {
            file: self.store.begin_trial(marker)?,
            marker,
            looks: Vec::new(),
            until,
        });
        Ok(())
    }

    fn stop(&self, restart: Restarted) {
        // The new compositor is already drawing the tree: detach it first.
        self.held.store(true, Ordering::Release);
        let trial = self.take_down();
        match self
            .store
            .update(|state| state.note_restart(restart, unix_now(), self.session))
        {
            Ok(state) => {
                log::warn(format!(
                    "Glass guard: the compositor restarted under live glass (new look: {}, system event: {}, restarts in 24 h: {}). Glass was detached.",
                    restart.in_trial,
                    restart.system_event,
                    state.restart_count(unix_now()),
                ));
                if let Some(trial) = trial {
                    trial.file.discard();
                }
            }
            Err(error) => {
                // The marker stays behind and stops glass at the next start.
                self.pin();
                log::error(format!("Glass guard: stop not saved: {error}"));
            }
        }
        (self.on_stop)();
    }

    /// Detaches every live tree and ends the trial. Call it with `held` set.
    fn take_down(&self) -> Option<Trial> {
        let mut inner = self.lock();
        let live = std::mem::take(&mut inner.live);
        inner.watch = None;
        let trial = inner.trial.take();
        drop(inner);
        for (_, tree) in live {
            tree.detach();
        }
        trial
    }

    fn shutdown(&self, compositor: u32) {
        let mut inner = self.lock();
        inner.closed = true;
        inner.watch = None;
        let trial = inner.trial.take();
        drop(inner);
        self.wake.notify_one();
        // A compositor that restarted since the last poll keeps the marker, and
        // the next start judges it.
        if let Some(trial) = trial
            && !policy::leftover_stops_glass(Some(trial.marker), self.session, compositor)
        {
            trial.file.discard();
        }
    }
}

/// Everything about a look except its colours, which a theme fade changes on
/// every frame.
fn fingerprint(config: &SpatialGlassConfig) -> u64 {
    let look = SpatialGlassConfig {
        tint_rgb: None,
        rim_rgb: None,
        ..*config
    };
    let mut hasher = DefaultHasher::new();
    format!("{VERSION} {look:?}").hash(&mut hasher);
    hasher.finish()
}

fn sample() -> Sample {
    use windows_sys::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_REMOTESESSION};

    Sample {
        at: Instant::now(),
        compositor: compositor_pid(),
        // SAFETY: both calls only read session information.
        display: unsafe {
            (
                GetSystemMetrics(SM_REMOTESESSION) != 0,
                WTSGetActiveConsoleSessionId(),
            )
        },
        device: crate::spatial_glass::live_device_generation(),
    }
}

/// Process id of this session's compositor, `0` when it is not running.
///
/// A normal user may not open that process, so its notification window is the
/// only way to notice a new one.
fn compositor_pid() -> u32 {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};

    let mut pid = 0;
    // SAFETY: the class name is a static string and `pid` outlives the call. A
    // null or stale window leaves `pid` at zero.
    unsafe {
        let window = FindWindowW(windows_sys::core::w!("Dwm"), std::ptr::null());
        GetWindowThreadProcessId(window, &raw mut pid);
    }
    pid
}

fn current_session() -> Session {
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;

    let mut id = 0;
    // SAFETY: `id` outlives the call; the tick count takes no arguments.
    let uptime = unsafe {
        ProcessIdToSessionId(std::process::id(), &raw mut id);
        GetTickCount64() / 1000
    };
    Session {
        boot: unix_now().saturating_sub(uptime),
        id,
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}
