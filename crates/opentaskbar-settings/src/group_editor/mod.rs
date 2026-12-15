//! App-group editor: the pure, GPUI-free view-model.
//!
//! The dialog view (a separate GPUI process, built in a later phase) owns the
//! rendering; everything decidable without a window lives in `model` so it can
//! be unit-tested headlessly.
#![allow(dead_code)] // The GPUI view that consumes this model lands in a later phase.
pub(crate) mod model;
