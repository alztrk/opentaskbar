//! GPUI Settings UI surfaces, shared controls, search catalog, and re-exports of
//! non-GPUI Win32 dialog/flyout helpers from `opentaskbar-app`.

pub(crate) use opentaskbar_app::ui::{flyout, hotkey_capture, prompt, settings_process};

pub mod components;
pub mod settings;
pub mod settings_search;
pub mod text_input;
