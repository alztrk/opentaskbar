//! Screenshot widget: compact capture flyout with direct instant screenshot
//! (no Snipping Tool), native screen recording, and Windows area snipping.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use opentaskbar_core::i18n as loc;

use crate::design;
use crate::platform::privacy_dots::launch_windows_snipping;
use crate::ui::flyout::{FlyoutBlock, FlyoutSpec};
use crate::widgets::WidgetDescriptor;

/// Widget ID for the screenshot chip.
pub const SCREENSHOT_WIDGET_ID: &str = "screenshot";

/// Flyout action ID: capture the current monitor directly to clipboard + Pictures.
pub const SCREENSHOT_ACTION_INSTANT: u32 = 1;
/// Flyout action ID: start Windows native screen recording (`Win+Shift+R`).
pub const SCREENSHOT_ACTION_RECORD: u32 = 2;
/// Flyout action ID: launch Windows Snipping Tool area selection (`Win+Shift+S`).
pub const SCREENSHOT_ACTION_SNIP: u32 = 3;

/// Widget descriptor for the screenshot widget.
///
/// Placed in the `Productivity` category with a compact capture flyout.
pub const SCREENSHOT_WIDGET_DESC: WidgetDescriptor = {
    use crate::widgets::registry::{HardwareNeed, ShrinkPriority, WidgetDescriptor};

    WidgetDescriptor {
        id: SCREENSHOT_WIDGET_ID,
        name: "Screenshot",
        name_key: "WidgetScreenshot",
        category: "Productivity",
        width_dips: 84.0,
        catalog: true,
        dock_descriptor: true,
        virtual_widget: false,
        live_preview: true,
        has_flyout: true,
        has_settings: false,
        shrink_priority: ShrinkPriority::Normal,
        hardware: HardwareNeed::None,
    }
};

/// Builds the Screenshot widget flyout with Instant Capture, Screen Record, and Area Snip actions.
pub fn build_screenshot_flyout(is_dark: bool) -> FlyoutSpec {
    let pal = design::active_palette(is_dark);
    let record_color = if is_dark {
        (0xf8, 0x71, 0x71)
    } else {
        (0xdc, 0x26, 0x26)
    };
    FlyoutSpec {
        atmosphere: None,
        title: loc::t("WidgetScreenshot"),
        subtitle: None,
        width_dips: 292.0,
        blocks: vec![
            FlyoutBlock::GlyphActionRow {
                id: SCREENSHOT_ACTION_INSTANT,
                glyph: 0xE722, // Camera
                glyph_color: pal.accent,
                title: loc::t("ScreenshotInstantTitle"),
                subtitle: Some(loc::t("ScreenshotInstantSubtitle")),
                badge: Some(loc::t("ScreenshotInstantBadge")),
            },
            FlyoutBlock::GlyphActionRow {
                id: SCREENSHOT_ACTION_RECORD,
                glyph: 0xE714, // Video
                glyph_color: record_color,
                title: loc::t("ScreenshotRecordTitle"),
                subtitle: Some(loc::t("ScreenshotRecordSubtitle")),
                badge: Some("Win+Shift+R".to_owned()),
            },
            FlyoutBlock::GlyphActionRow {
                id: SCREENSHOT_ACTION_SNIP,
                glyph: 0xE7A8, // Crop / Snip
                glyph_color: pal.text_secondary,
                title: loc::t("ScreenshotSnipTitle"),
                subtitle: Some(loc::t("ScreenshotSnipSubtitle")),
                badge: Some("Win+Shift+S".to_owned()),
            },
        ],
    }
}

/// Dispatches an action selected from the screenshot flyout.
pub fn handle_screenshot_flyout_action(action_id: u32) -> bool {
    match action_id {
        SCREENSHOT_ACTION_INSTANT => {
            spawn_instant_screenshot_capture();
            true
        }
        SCREENSHOT_ACTION_RECORD => {
            spawn_screen_recording();
            true
        }
        SCREENSHOT_ACTION_SNIP => {
            let launched = launch_windows_snipping();
            if !launched {
                opentaskbar_core::log::error("Could not launch the Windows screen snipping overlay.");
            }
            launched
        }
        _ => false,
    }
}

/// Legacy direct-click entrypoint preserved for callers/tests.
pub fn on_click_screenshot() -> crate::widgets::DirectClickOutcome {
    let launched = launch_windows_snipping();
    if !launched {
        opentaskbar_core::log::error("Could not launch the Windows screen snipping overlay.");
    }
    screenshot_outcome(launched)
}

fn screenshot_outcome(invoked: bool) -> crate::widgets::DirectClickOutcome {
    if invoked {
        crate::widgets::DirectClickOutcome::Handled
    } else {
        crate::widgets::DirectClickOutcome::Failed
    }
}

/// Captures the active monitor directly after a brief delay so the flyout is fully dismissed.
pub fn spawn_instant_screenshot_capture() {
    std::thread::Builder::new()
        .name("otb-instant-screenshot".into())
        .spawn(|| {
            std::thread::sleep(Duration::from_millis(120));
            if let Err(err) = capture_instant_screenshot() {
                opentaskbar_core::log::error(&format!("Instant screenshot failed: {err}"));
            }
        })
        .ok();
}

/// Triggers Windows native screen recording (`Win+Shift+R`) after flyout dismissal.
pub fn spawn_screen_recording() {
    std::thread::Builder::new()
        .name("otb-screen-record".into())
        .spawn(|| {
            std::thread::sleep(Duration::from_millis(90));
            if !launch_windows_screen_record() {
                opentaskbar_core::log::error("Could not start Windows screen recording.");
            }
        })
        .ok();
}

/// Sends `Win+Shift+R` via Win32 `SendInput` to open Windows' native screen recorder.
pub fn launch_windows_screen_record() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_LSHIFT,
        VK_LWIN, VK_R,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

    let key = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };

    let inputs = [
        key(VK_LWIN, false),
        key(VK_LSHIFT, false),
        key(VK_R, false),
        key(VK_R, true),
        key(VK_LSHIFT, true),
        key(VK_LWIN, true),
    ];

    // SAFETY: `inputs` is a valid contiguous array of `INPUT` structs and `ASFW_ANY` is safe.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        ) == inputs.len() as u32
    }
}

/// Captures the monitor under the cursor directly via Win32 GDI without launching Snipping Tool,
/// copies the bitmap (`CF_DIB`) to the Windows clipboard, and saves a PNG under `Pictures\Screenshots`.
pub fn capture_instant_screenshot() -> Result<Option<PathBuf>, String> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
        CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits,
        GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint, ReleaseDC,
        SRCCOPY, SelectObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN,
    };

    // Determine target monitor rect (monitor containing cursor, fallback to primary screen).
    let (x, y, width, height) = unsafe {
        let mut pt = POINT { x: 0, y: 0 };
        let mut rect = None;
        if GetCursorPos(&mut pt) != 0 {
            let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTOPRIMARY);
            if !hmon.is_null() {
                let mut info: MONITORINFO = std::mem::zeroed();
                info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
                if GetMonitorInfoW(hmon, &mut info) != 0 {
                    let w = info.rcMonitor.right - info.rcMonitor.left;
                    let h = info.rcMonitor.bottom - info.rcMonitor.top;
                    if w > 0 && h > 0 {
                        rect = Some((info.rcMonitor.left, info.rcMonitor.top, w, h));
                    }
                }
            }
        }
        rect.unwrap_or_else(|| {
            (
                0,
                0,
                GetSystemMetrics(SM_CXSCREEN),
                GetSystemMetrics(SM_CYSCREEN),
            )
        })
    };

    if width <= 0 || height <= 0 {
        return Err("invalid capture dimensions".to_owned());
    }

    let pixel_bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "capture buffer size overflow".to_owned())?;

    let mut bottom_up_bgra = vec![0u8; pixel_bytes];

    // SAFETY: Every GDI handle is checked for null and released/deleted before returning.
    unsafe {
        let screen_dc = GetDC(std::ptr::null_mut());
        if screen_dc.is_null() {
            return Err("GetDC(NULL) failed".to_owned());
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            return Err("CreateCompatibleDC failed".to_owned());
        }
        let bitmap = CreateCompatibleBitmap(screen_dc, width, height);
        if bitmap.is_null() {
            DeleteDC(mem_dc);
            ReleaseDC(std::ptr::null_mut(), screen_dc);
            return Err("CreateCompatibleBitmap failed".to_owned());
        }

        let prev = SelectObject(mem_dc, bitmap);
        let blt_ok = BitBlt(
            mem_dc,
            0,
            0,
            width,
            height,
            screen_dc,
            x,
            y,
            SRCCOPY | CAPTUREBLT,
        ) != 0;

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: height, // positive = bottom-up DIB for universal CF_DIB compatibility
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: pixel_bytes as u32,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed(); 1],
        };

        let dib_ok = blt_ok
            && GetDIBits(
                mem_dc,
                bitmap,
                0,
                height as u32,
                bottom_up_bgra.as_mut_ptr().cast(),
                &mut bmi,
                DIB_RGB_COLORS,
            ) != 0;

        SelectObject(mem_dc, prev);
        DeleteObject(bitmap);
        DeleteDC(mem_dc);
        ReleaseDC(std::ptr::null_mut(), screen_dc);

        if !dib_ok {
            return Err("BitBlt/GetDIBits capture failed".to_owned());
        }
    }

    copy_dib_to_clipboard(width, height, &bottom_up_bgra)?;
    let saved = save_screenshot_png(width as u32, height as u32, &bottom_up_bgra).ok();
    opentaskbar_core::log::info(&format!(
        "Instant screenshot copied to clipboard ({width}x{height}){}",
        saved
            .as_ref()
            .map(|p| format!(" and saved to {}", p.display()))
            .unwrap_or_default()
    ));
    Ok(saved)
}

fn copy_dib_to_clipboard(width: i32, height: i32, bottom_up_bgra: &[u8]) -> Result<(), String> {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::Graphics::Gdi::{BI_RGB, BITMAPINFOHEADER};
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows_sys::Win32::System::Memory::{
        GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock,
    };

    const CF_DIB: u32 = 8;

    let header = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width,
        biHeight: height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        biSizeImage: bottom_up_bgra.len() as u32,
        biXPelsPerMeter: 0,
        biYPelsPerMeter: 0,
        biClrUsed: 0,
        biClrImportant: 0,
    };
    let header_size = std::mem::size_of::<BITMAPINFOHEADER>();
    let total_size = header_size + bottom_up_bgra.len();

    // SAFETY: Allocates movable HGLOBAL, copies header + pixel payload, transfers ownership to clipboard on success.
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE, total_size);
        if hmem.is_null() {
            return Err("GlobalAlloc failed".to_owned());
        }
        let ptr = GlobalLock(hmem).cast::<u8>();
        if ptr.is_null() {
            GlobalFree(hmem);
            return Err("GlobalLock failed".to_owned());
        }
        std::ptr::copy_nonoverlapping(
            std::ptr::addr_of!(header).cast::<u8>(),
            ptr,
            header_size,
        );
        std::ptr::copy_nonoverlapping(
            bottom_up_bgra.as_ptr(),
            ptr.add(header_size),
            bottom_up_bgra.len(),
        );
        GlobalUnlock(hmem);

        if OpenClipboard(std::ptr::null_mut()) == 0 {
            GlobalFree(hmem);
            return Err("OpenClipboard failed".to_owned());
        }
        let _ = EmptyClipboard();
        let set_ok = !SetClipboardData(CF_DIB, hmem).is_null();
        CloseClipboard();
        if !set_ok {
            GlobalFree(hmem);
            return Err("SetClipboardData(CF_DIB) failed".to_owned());
        }
    }
    Ok(())
}

fn save_screenshot_png(width: u32, height: u32, bottom_up_bgra: &[u8]) -> Result<PathBuf, String> {
    let rgba = bottom_up_bgra_to_top_down_rgba(width as usize, height as usize, bottom_up_bgra);
    let img = image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "invalid RGBA buffer".to_owned())?;
    let dir = screenshots_directory().ok_or_else(|| "no user profile directory".to_owned())?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("create screenshots dir: {e}"))?;
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let path = dir.join(format_screenshot_filename(secs));
    img.save(&path)
        .map_err(|e| format!("save screenshot png: {e}"))?;
    Ok(path)
}

fn screenshots_directory() -> Option<PathBuf> {
    let profile = std::env::var_os("USERPROFILE")?;
    Some(PathBuf::from(profile).join("Pictures").join("Screenshots"))
}

fn format_screenshot_filename(unix_secs: u64) -> String {
    format!("OpenTaskBar_{unix_secs}.png")
}

/// Converts a bottom-up 32-bit BGRA DIB buffer into a top-down opaque RGBA buffer for PNG encoding.
fn bottom_up_bgra_to_top_down_rgba(width: usize, height: usize, bottom_up_bgra: &[u8]) -> Vec<u8> {
    let row_bytes = width * 4;
    let mut out = vec![0u8; row_bytes * height];
    for y in 0..height {
        let src_row = (height - 1 - y) * row_bytes;
        let dst_row = y * row_bytes;
        for x in 0..width {
            let s = src_row + x * 4;
            let d = dst_row + x * 4;
            out[d] = bottom_up_bgra[s + 2]; // R
            out[d + 1] = bottom_up_bgra[s + 1]; // G
            out[d + 2] = bottom_up_bgra[s]; // B
            out[d + 3] = 255; // Opaque alpha
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screenshot_widget_descriptor_has_correct_category_and_flyout() {
        assert_eq!(SCREENSHOT_WIDGET_DESC.category, "Productivity");
        assert_eq!(SCREENSHOT_WIDGET_DESC.id, "screenshot");
        assert!(SCREENSHOT_WIDGET_DESC.has_flyout);
    }

    #[test]
    fn failed_screenshot_invocation_is_not_reported_as_handled() {
        assert!(matches!(
            screenshot_outcome(false),
            crate::widgets::DirectClickOutcome::Failed
        ));
        assert!(matches!(
            screenshot_outcome(true),
            crate::widgets::DirectClickOutcome::Handled
        ));
    }

    #[test]
    fn screenshot_flyout_contains_instant_record_and_snip_actions() {
        let spec = build_screenshot_flyout(true);
        assert_eq!(spec.blocks.len(), 3);
        let ids: Vec<u32> = spec
            .blocks
            .iter()
            .filter_map(|b| match b {
                FlyoutBlock::GlyphActionRow { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(
            ids,
            vec![
                SCREENSHOT_ACTION_INSTANT,
                SCREENSHOT_ACTION_RECORD,
                SCREENSHOT_ACTION_SNIP,
            ]
        );
    }

    #[test]
    fn bottom_up_bgra_converts_to_top_down_opaque_rgba() {
        // 1x2 image: bottom row (B=10, G=20, R=30, A=0), top row (B=40, G=50, R=60, A=0)
        let bgra = [10, 20, 30, 0, 40, 50, 60, 0];
        let rgba = bottom_up_bgra_to_top_down_rgba(1, 2, &bgra);
        assert_eq!(rgba, vec![60, 50, 40, 255, 30, 20, 10, 255]);
    }

    #[test]
    fn screenshot_filename_has_png_extension() {
        assert_eq!(
            format_screenshot_filename(1_700_000_000),
            "OpenTaskBar_1700000000.png"
        );
    }
}
