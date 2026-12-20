//! Low-cost native UI counters.
//!
//! Always compiled so call sites stay readable, but the recording path exists
//! only for tests or the opt-in runtime diagnostic build
//! (`OPENTASKBAR_NUI_COUNTERS=1` at build time). The production build calls an
//! empty inline function that the optimizer removes; there is no thread-local,
//! allocation or logging on the hot path.

/// One measured native UI event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Counter {
    VisualTreeRebuild,
    RemoveAllVisuals,
    AddVisual,
    RemoveVisual,
    VisualNodeCreated,
    ClipCreated,
    SurfaceCreated,
    SurfaceReused,
    SurfaceRepainted,
    LayoutCalculated,
    LayoutRevision,
    StructureRevision,
    PropertyUpdated,
    PropertyDeduplicated,
    DcompCommit,
    FrameRequested,
    FrameTick,
    ThemeSurfaceRebuild,
}

/// Aggregated counters for one UI thread.
#[cfg(any(test, nui_counters))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counters {
    pub(crate) visual_tree_rebuilds: u64,
    pub(crate) remove_all_visuals: u64,
    pub(crate) add_visuals: u64,
    pub(crate) remove_visuals: u64,
    pub(crate) visual_nodes_created: u64,
    pub(crate) clips_created: u64,
    pub(crate) surfaces_created: u64,
    pub(crate) surfaces_reused: u64,
    pub(crate) surfaces_repainted: u64,
    pub(crate) layout_calculations: u64,
    pub(crate) layout_revision_changes: u64,
    pub(crate) structure_revision_changes: u64,
    pub(crate) property_updates: u64,
    pub(crate) property_deduplicated: u64,
    pub(crate) dcomp_commits: u64,
    pub(crate) frames_requested: u64,
    pub(crate) frame_ticks: u64,
    pub(crate) theme_surface_rebuilds: u64,
}

#[cfg(any(test, nui_counters))]
mod recording {
    use super::{Counter, Counters};
    use std::cell::Cell;

    thread_local! {
        static COUNTERS: Cell<Counters> = const { Cell::new(Counters {
            visual_tree_rebuilds: 0,
            remove_all_visuals: 0,
            add_visuals: 0,
            remove_visuals: 0,
            visual_nodes_created: 0,
            clips_created: 0,
            surfaces_created: 0,
            surfaces_reused: 0,
            surfaces_repainted: 0,
            layout_calculations: 0,
            layout_revision_changes: 0,
            structure_revision_changes: 0,
            property_updates: 0,
            property_deduplicated: 0,
            dcomp_commits: 0,
            frames_requested: 0,
            frame_ticks: 0,
            theme_surface_rebuilds: 0,
        }) };
    }

    pub(super) fn record(counter: Counter) {
        COUNTERS.with(|cell| {
            let mut value = cell.get();
            match counter {
                Counter::VisualTreeRebuild => value.visual_tree_rebuilds += 1,
                Counter::RemoveAllVisuals => value.remove_all_visuals += 1,
                Counter::AddVisual => value.add_visuals += 1,
                Counter::RemoveVisual => value.remove_visuals += 1,
                Counter::VisualNodeCreated => value.visual_nodes_created += 1,
                Counter::ClipCreated => value.clips_created += 1,
                Counter::SurfaceCreated => value.surfaces_created += 1,
                Counter::SurfaceReused => value.surfaces_reused += 1,
                Counter::SurfaceRepainted => value.surfaces_repainted += 1,
                Counter::LayoutCalculated => value.layout_calculations += 1,
                Counter::LayoutRevision => value.layout_revision_changes += 1,
                Counter::StructureRevision => value.structure_revision_changes += 1,
                Counter::PropertyUpdated => value.property_updates += 1,
                Counter::PropertyDeduplicated => value.property_deduplicated += 1,
                Counter::DcompCommit => value.dcomp_commits += 1,
                Counter::FrameRequested => value.frames_requested += 1,
                Counter::FrameTick => value.frame_ticks += 1,
                Counter::ThemeSurfaceRebuild => value.theme_surface_rebuilds += 1,
            }
            cell.set(value);
        });
    }

    pub(super) fn snapshot() -> Counters {
        COUNTERS.with(Cell::get)
    }

    #[cfg(test)]
    pub(super) fn reset() {
        COUNTERS.with(|cell| cell.set(Counters::default()));
    }
}

#[cfg(any(test, nui_counters))]
pub(crate) fn record(counter: Counter) {
    recording::record(counter);
}

#[cfg(not(any(test, nui_counters)))]
#[inline(always)]
pub(crate) fn record(_counter: Counter) {}

#[cfg(any(test, nui_counters))]
pub(crate) fn snapshot() -> Counters {
    recording::snapshot()
}

#[cfg(test)]
pub(crate) fn reset() {
    recording::reset();
}

/// Writes one counter line through the existing bounded logger. Compiled only
/// into the opt-in runtime diagnostic build.
#[cfg(nui_counters)]
pub(crate) fn log_snapshot(stage: &str) {
    let counters = snapshot();
    opentaskbar_core::log::info(format!("NUI counters {stage}: {counters:?}"));
}

#[cfg(any(test, nui_counters))]
mod tests {
    use super::*;

    #[test]
    fn counters_record_and_reset() {
        reset();
        record(Counter::AddVisual);
        record(Counter::AddVisual);
        record(Counter::PropertyDeduplicated);
        let recorded = snapshot();
        assert_eq!(recorded.add_visuals, 2);
        assert_eq!(recorded.property_deduplicated, 1);
        assert_eq!(recorded.dcomp_commits, 0);
        reset();
        assert_eq!(snapshot(), Counters::default());
    }
}
