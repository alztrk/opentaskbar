//! Bounded, self-shrinking pool for fire-and-forget telemetry workers.
//!
//! Each provider refresh used to spawn a fresh OS thread. A startup burst or
//! several slow providers then created dozens of threads at once, each
//! reserving a stack, and every one was thrown away afterwards. Jobs are now
//! queued to a shared pool that grows on demand up to [`MAX_WORKERS`], keeps
//! workers around for [`IDLE_TIMEOUT`] so bursts reuse them, and lets them
//! exit when the dock is quiet. Submitting never blocks the caller.
//!
//! Jobs must not wait for other jobs submitted to the same pool, or a full
//! pool could deadlock; the telemetry refreshes are independent fetches.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

/// Upper bound on concurrent workers.
const MAX_WORKERS: usize = 12;
/// Queued jobs kept before submissions are refused; callers already treat a
/// spawn error as a failed refresh and retry on their next interval.
const MAX_QUEUED: usize = 64;
/// How long an idle worker waits for another job before exiting.
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);

type Job = Box<dyn FnOnce() + Send + 'static>;

#[derive(Default)]
struct State {
    queue: VecDeque<Job>,
    /// Workers waiting on `ready`.
    idle: usize,
    /// Workers alive, running or waiting.
    live: usize,
}

struct WorkerPool {
    state: Mutex<State>,
    ready: Condvar,
}

impl WorkerPool {
    fn new() -> Self {
        Self {
            state: Mutex::new(State::default()),
            ready: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues `work`, starting a worker when none is idle and the bound allows.
    fn submit(self: &Arc<Self>, work: Job) -> std::io::Result<()> {
        let mut state = self.lock();
        if state.queue.len() >= MAX_QUEUED {
            return Err(std::io::Error::other("telemetry worker queue is full"));
        }
        if state.idle > 0 || state.live >= MAX_WORKERS {
            // An idle worker takes it now; otherwise a busy one takes it when done.
            state.queue.push_back(work);
            let wake = state.idle > 0;
            drop(state);
            if wake {
                self.ready.notify_one();
            }
            return Ok(());
        }
        state.live += 1;
        drop(state);
        if let Err(error) = std::thread::Builder::new()
            .name("opentaskbar-worker".to_owned())
            .spawn({
                let pool = Arc::clone(self);
                move || pool.run()
            })
        {
            self.lock().live -= 1;
            return Err(error);
        }
        let mut state = self.lock();
        state.queue.push_back(work);
        drop(state);
        self.ready.notify_one();
        Ok(())
    }

    /// Serves queued jobs until the pool has been idle for [`IDLE_TIMEOUT`].
    fn run(self: Arc<Self>) {
        loop {
            let job = {
                let mut state = self.lock();
                loop {
                    if let Some(job) = state.queue.pop_front() {
                        break job;
                    }
                    state.idle += 1;
                    let (guard, timeout) = self
                        .ready
                        .wait_timeout(state, IDLE_TIMEOUT)
                        .unwrap_or_else(PoisonError::into_inner);
                    state = guard;
                    state.idle -= 1;
                    if timeout.timed_out() && state.queue.is_empty() {
                        state.live -= 1;
                        drop(state);
                        return;
                    }
                }
            };
            // A panicking provider must not take its worker down with it.
            if catch_unwind(AssertUnwindSafe(job)).is_err() {
                // The panic was already reported by the default hook; the
                // worker stays available for the next job.
            }
        }
    }
}

fn global() -> &'static Arc<WorkerPool> {
    static POOL: OnceLock<Arc<WorkerPool>> = OnceLock::new();
    POOL.get_or_init(|| Arc::new(WorkerPool::new()))
}

/// Queues `work` on the shared telemetry pool.
pub fn submit(work: Job) -> std::io::Result<()> {
    global().submit(work)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Instant;

    fn run(pool: &Arc<WorkerPool>, work: impl FnOnce() + Send + 'static) {
        pool.submit(Box::new(work)).expect("pool accepts the job");
    }

    #[test]
    fn an_idle_worker_serves_the_next_job_on_the_same_thread() {
        let pool = Arc::new(WorkerPool::new());
        let (tx, rx) = mpsc::channel();
        let first = tx.clone();
        run(&pool, move || {
            first.send(std::thread::current().id()).unwrap();
        });
        let first_id = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        run(&pool, move || {
            tx.send(std::thread::current().id()).unwrap();
        });
        let second_id = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(first_id, second_id, "the idle worker was reused");
    }

    #[test]
    fn jobs_run_in_parallel_up_to_the_worker_bound() {
        let pool = Arc::new(WorkerPool::new());
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let (started_tx, started_rx) = mpsc::channel();
        for _ in 0..MAX_WORKERS {
            let gate = Arc::clone(&gate);
            let started_tx = started_tx.clone();
            run(&pool, move || {
                started_tx.send(()).unwrap();
                let (lock, ready) = &*gate;
                let mut open = lock.lock().unwrap();
                while !*open {
                    open = ready.wait(open).unwrap();
                }
                drop(open);
            });
        }
        for _ in 0..MAX_WORKERS {
            started_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("every worker started");
        }
        // One more job waits for a free worker instead of growing the pool.
        let extra_done = Arc::new(AtomicUsize::new(0));
        let done = Arc::clone(&extra_done);
        run(&pool, move || {
            done.fetch_add(1, Ordering::SeqCst);
        });
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(extra_done.load(Ordering::SeqCst), 0, "pool is bounded");

        let (lock, ready) = &*gate;
        *lock.lock().unwrap() = true;
        ready.notify_all();
        let deadline = Instant::now() + Duration::from_secs(5);
        while extra_done.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(extra_done.load(Ordering::SeqCst), 1, "queued job ran");
    }

    #[test]
    fn a_panicking_job_leaves_the_worker_running() {
        let pool = Arc::new(WorkerPool::new());
        run(&pool, || {
            panic!("expected panic from the pool resilience test")
        });
        let (tx, rx) = mpsc::channel();
        run(&pool, move || tx.send(()).unwrap());
        rx.recv_timeout(Duration::from_secs(5))
            .expect("the next job still runs");
    }
}
