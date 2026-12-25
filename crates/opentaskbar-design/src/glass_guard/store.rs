//! Files of the glass guard, shared by the dock and the Settings process.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use super::policy::{Marker, State};

/// A rewrite that fits one disk sector cannot be torn by a power cut.
const SECTOR: usize = 512;
const LOCK_ATTEMPTS: u32 = 50;
const LOCK_RETRY: Duration = Duration::from_millis(10);

pub(super) struct Store {
    dir: PathBuf,
}

/// Marker of a running trial. The owner keeps it locked, so other processes can
/// tell it from the marker of a dead process.
pub(super) struct TrialFile {
    path: PathBuf,
    file: File,
}

/// Marker without an owner; `None` when its content cannot be read.
pub(super) struct Leftover {
    pub(super) marker: Option<Marker>,
    file: TrialFile,
}

impl Store {
    pub(super) fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn state_path(&self) -> PathBuf {
        self.dir.join("state.json")
    }

    /// Unreadable content stops glass; the user can still retry.
    pub(super) fn load(&self) -> io::Result<State> {
        match fs::read(self.state_path()) {
            Ok(bytes) => {
                Ok(serde_json::from_slice(&bytes).unwrap_or_else(|_error| State::stopped()))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(State::default()),
            Err(error) => Err(error),
        }
    }

    /// Edits the shared state while no other process does.
    pub(super) fn update(&self, edit: impl FnOnce(&mut State)) -> io::Result<State> {
        fs::create_dir_all(&self.dir)?;
        let _lock = self.lock()?;
        let before = self.load()?;
        let mut state = before.clone();
        edit(&mut state);
        if state != before {
            let tmp = self.dir.join(format!("state-{}.tmp", std::process::id()));
            let mut file = File::create(&tmp)?;
            file.write_all(&serde_json::to_vec(&state)?)?;
            file.sync_all()?;
            drop(file);
            opentaskbar_core::settings::replace_file_with_retry(&tmp, &self.state_path())?;
        }
        Ok(state)
    }

    fn lock(&self) -> io::Result<File> {
        let file = open_shared(&self.dir.join("state.lock"), true)?;
        for _ in 0..LOCK_ATTEMPTS {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(fs::TryLockError::WouldBlock) => std::thread::sleep(LOCK_RETRY),
                Err(fs::TryLockError::Error(error)) => return Err(error),
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }

    /// Flushes `marker` to disk before the caller attaches anything.
    pub(super) fn begin_trial(&self, marker: Marker) -> io::Result<TrialFile> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        fs::create_dir_all(&self.dir)?;
        let path = self.dir.join(format!(
            "trial-{}-{}.json",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let file = open_shared(&path, true)?;
        file.try_lock()?;
        let mut trial = TrialFile { path, file };
        trial.write(marker)?;
        Ok(trial)
    }

    /// Markers whose process is gone.
    pub(super) fn leftovers(&self) -> Vec<Leftover> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter(|entry| {
                let name = entry.file_name();
                name.to_string_lossy().starts_with("trial-")
            })
            .filter_map(|entry| {
                let path = entry.path();
                let mut file = open_shared(&path, false).ok()?;
                file.try_lock().ok()?;
                let mut text = String::new();
                let marker = file
                    .read_to_string(&mut text)
                    .ok()
                    .and_then(|_| serde_json::from_str(&text).ok());
                Some(Leftover {
                    marker,
                    file: TrialFile { path, file },
                })
            })
            .collect()
    }
}

impl TrialFile {
    pub(super) fn write(&mut self, marker: Marker) -> io::Result<()> {
        let mut bytes = serde_json::to_vec(&marker)?;
        bytes.resize(bytes.len().max(SECTOR), b' ');
        self.file.rewind()?;
        self.file.write_all(&bytes)?;
        self.file.set_len(bytes.len() as u64)?;
        self.file.sync_all()
    }

    /// Removes the marker. The lock is held until the file is gone, so no other
    /// process can mistake it for a leftover.
    pub(super) fn discard(self) {
        if let Err(error) = fs::remove_file(&self.path) {
            opentaskbar_core::log::warn(format!("Glass guard: marker not removed: {error}"));
        }
    }
}

impl Leftover {
    pub(super) fn discard(self) {
        self.file.discard();
    }
}

fn open_shared(path: &Path, create: bool) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .truncate(false)
        .open(path)
}
