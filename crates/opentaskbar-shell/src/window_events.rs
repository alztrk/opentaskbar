//! Coarse change generation for the top-level window set and z-order.
//!
//! Caches that enumerate or probe the window stack (the fullscreen walk and
//! the capture-overlay scan) read this counter and refresh when it moves. The
//! out-of-context shell hook bumps it for top-level show, hide and z-order
//! changes, and for desktop switches. General create and destroy events do not
//! bump this counter; the periodic scan interval is a fallback for missed
//! transitions and for changes the hook does not observe.

use std::sync::atomic::{AtomicU64, Ordering};

static GENERATION: AtomicU64 = AtomicU64::new(1);

/// Monotonic generation of shell window-set and z-order changes.
#[must_use]
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// Records that the top-level window set or z-order may have changed.
pub fn note_change() {
    GENERATION.fetch_add(1, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::{generation, note_change};

    #[test]
    fn note_change_only_moves_the_generation_forward() {
        let before = generation();
        note_change();
        assert!(generation() > before);
    }
}
