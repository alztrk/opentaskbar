//! Windows-native backend for PlainUI.
//!
//! This crate owns every Win32/DirectX touchpoint the framework needs:
//! top-level windows and the message pump, DirectWrite text measurement and
//! drawing, and (next) Direct2D/DirectComposition surfaces, input, IME and
//! UI Automation. It is deliberately the *only* PlainUI-adjacent crate that
//! names Win32 types; the framework core consumes the small services here.
//!
//! The implementations reuse the patterns already proven in OpenTaskbar's
//! dock runtime (shared DirectWrite factory, cached text formats, D2D
//! targets) so surfaces can migrate without visual changes.

#[cfg(windows)]
pub mod text;
#[cfg(windows)]
pub mod window;

#[cfg(windows)]
pub use text::{FontSpec, TextService};
#[cfg(windows)]
pub use window::NativeWindow;
