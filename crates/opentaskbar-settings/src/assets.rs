//! GPUI asset source, font registration, and window-drag glue for `OpenTaskBarSettings.exe`.

use std::borrow::Cow;

use gpui::{App, AssetSource, SharedString};
use opentaskbar_app::design::fonts;
use opentaskbar_app::platform::win32;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Embedded asset source backed by `opentaskbar_app::design::fonts::EMBEDDED_ASSETS`.
/// Pass to `gpui::Application::with_assets(EmbeddedAssets)`.
#[derive(Clone, Copy, Debug, Default)]
pub struct EmbeddedAssets;

impl AssetSource for EmbeddedAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(fonts::embedded_asset_bytes(path).map(Cow::Borrowed))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(fonts::list_embedded_assets(path)
            .into_iter()
            .map(SharedString::from)
            .collect())
    }
}

/// Registers the bundled Inter weights with GPUI before opening windows.
pub fn load_bundled_fonts(cx: &mut App) -> gpui::Result<()> {
    let bundled = fonts::bundled_fonts()
        .into_iter()
        .map(Cow::Borrowed)
        .collect();
    cx.text_system().add_fonts(bundled)
}

/// Starts a native Win32 caption drag on a borderless GPUI window.
pub fn start_native_window_drag(window: &gpui::Window) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    win32::start_native_window_drag_hwnd(handle.hwnd.get() as usize);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpui_asset_source_lists_and_loads_every_embedded_asset() {
        let assets = EmbeddedAssets;
        for path in fonts::all_paths() {
            assert!(assets.load(path).unwrap().is_some(), "missing {path}");
        }
        assert_eq!(assets.list("themes").unwrap().len(), 26);
        assert_eq!(assets.list("flags").unwrap().len(), 16 + 249);
        assert!(assets.load("flags/xx-XX.png").unwrap().is_none());
    }
}
