//! Native, keyboard-accessible application window picker grid (issue #174).
//!
//! Rust implementation of `Views/Popups/AppWindowPicker.cs`. A borderless topmost Win32 popup
//! is centred in the invoking monitor's *work area*, shows one live DWM thumbnail
//! per matching window (3x3 paging at 1080p), and closes on deactivation.
//!
//! Policy decisions (ordering, geometry, paging, navigation) are pure functions in
//! [`crate::window_picker`]; this module owns the window, DWM registrations and the
//! modal message loop. `super::preview` supplies the shared DWM identity type and
//! the Aero-Peek teardown used by the rest of the dock.

use crate::design::d2d::{TextAlign, d2d_color as d2d_rgba, d2d_rect, paint_dib_d2d};
use crate::platform::win32_helpers::{pt_in_rect, set_dwm_u32, set_window_long_ptr};
use crate::ui::register_popup_class;
use opentaskbar_core::wide;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use windows::Win32::Graphics::DirectWrite::{DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_EXCLUDED_FROM_PEEK, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DWMWA_WINDOW_CORNER_PREFERENCE, DwmUnregisterThumbnail,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, HMONITOR, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW,
    MonitorFromWindow,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME,
    VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_SPACE, VK_UP,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, GWLP_USERDATA, GetMessageW, GetWindowLongPtrW, HWND_TOPMOST, IDC_ARROW,
    IDC_HAND, IsWindow, LoadCursorW, MSG, PostMessageW, PostQuitMessage, SW_HIDE, SW_SHOW,
    SWP_NOACTIVATE, SetCursor, SetForegroundWindow, SetWindowPos, ShowWindow, TranslateMessage,
    WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_KEYDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

/// Modal picker close signal. Broadcast by the settings process and posted to
/// each live picker HWND by [`request_close_all`] (fullscreen / session switch).
pub const PICKER_CLOSE_MSG: u32 = WM_APP + 9;
const PICKER_REFRESH_MSG: u32 = WM_APP + 10;
const PICKER_DPI_MSG: u32 = WM_APP + 11;
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;

#[link(name = "wtsapi32")]
unsafe extern "system" {
    #[link_name = "WTSRegisterSessionNotification"]
    fn register_session_notification(hwnd: HWND, flags: u32) -> bool;
    #[link_name = "WTSUnRegisterSessionNotification"]
    fn unregister_session_notification(hwnd: HWND) -> bool;
}

use opentaskbar_shell::tracker::{self, RunningWindow};

use super::preview::{self, PreviewItem};
use crate::design::{self, gdi_rgb};
use crate::platform::win32::{self, MonitorInfo};
use crate::window_picker::{
    PickerAction, PickerGeometry, PickerKey, center_in_area, geometry_for_area, label, page_count,
};

const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const DWMWCP_ROUND: u32 = 2;
/// Live-window refresh cadence for the background worker (750 ms).
const REFRESH_POLL_MS: u64 = 750;

/// Header band inside the frame (reference title row + its 14px bottom margin).
const HEADER_DIPS: f32 = 58.0;
/// Caption strip at the bottom of every card.
const CAPTION_DIPS: f32 = 28.0;
/// Paging row height (`43` in `BuildPage`).
const PAGING_DIPS: f32 = 43.0;
const PAGER_BUTTON_DIPS: f32 = 34.0;
const INNER_PAD_DIPS: f32 = 6.0;
const CORNER_DIPS: f32 = 10.0;

#[derive(Clone)]
struct Card {
    item: PreviewItem,
    rect: RECT,
    preview: RECT,
    thumb: isize,
}

struct PickerState {
    hwnd: HWND,
    dpi: f32,
    is_dark: bool,
    ordered: Vec<RunningWindow>,
    /// Monitor whose windows are ranked first (same identity reference uses).
    target_handle: usize,
    /// Executable identities of the app(s) that opened the picker. New windows
    /// are only added on refresh when they belong to one of them.
    allowed: HashSet<String>,
    /// Periodic snapshot replies from the worker (never blocks the modal loop).
    refresh_rx: mpsc::Receiver<(Vec<RunningWindow>, bool)>,
    refresh_cancel: Arc<AtomicBool>,
    /// Dropping this sender wakes the sleeping refresh worker immediately so it
    /// can be joined before the modal picker is torn down.
    refresh_wake: Option<mpsc::Sender<()>>,
    refresh_join: Option<thread::JoinHandle<()>>,
    geometry: PickerGeometry,
    /// Client rect `(0, 0, w, h)` used for card layout and pager hit-testing.
    work_area: RECT,
    /// Physical monitor work area, kept for DPI-change recentering.
    monitor_area: RECT,
    page: usize,
    pages: usize,
    /// Index inside the current page (`_visible` index, not the HWND).
    selected: usize,
    cards: Vec<Card>,
    hovered: Option<usize>,
    tracking_mouse: bool,
    paging: bool,
    prev_rect: RECT,
    next_rect: RECT,
    closed: bool,
    activating: bool,
}

/// Global `previews_enabled` gate. The dock updates it at startup and on every
/// settings reload; `show` refuses to open when previews are disabled, whatever
/// call site requested it.
static ENABLED: AtomicBool = AtomicBool::new(true);
/// Live picker HWNDs. All posts are cross-thread safe `PostMessageW` calls.
static ACTIVE: Mutex<Vec<usize>> = Mutex::new(Vec::new());

pub fn set_picker_enabled(enabled: bool) {
    ENABLED.store(enabled, Ordering::SeqCst);
    if !enabled {
        request_close_all();
    }
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::SeqCst)
}

fn track(hwnd: usize) {
    let mut guard = ACTIVE.lock().unwrap_or_else(|error| error.into_inner());
    if !guard.contains(&hwnd) {
        guard.push(hwnd);
    }
}

fn untrack(hwnd: usize) {
    let mut guard = ACTIVE.lock().unwrap_or_else(|error| error.into_inner());
    guard.retain(|value| *value != hwnd);
}

/// Posts the modal close signal to every picker in this process. Safe to call
/// from the settings watcher, a WinEvent hook or the dock UI thread.
pub fn request_close_all() {
    let hwnds = ACTIVE.lock().unwrap_or_else(|error| error.into_inner());
    for &hwnd in hwnds.iter() {
        unsafe {
            let _ = PostMessageW(hwnd as HWND, PICKER_CLOSE_MSG, 0, 0);
        }
    }
}

fn state_ptr(hwnd: HWND) -> *const RefCell<PickerState> {
    unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<PickerState> }
}

/// Same monitor identity as `DisplayService.GetWindowMonitor`: the `HMONITOR`
/// handle, which is what [`crate::window_picker::order_windows`] compares against.
fn monitor_handle_for_window(hwnd: usize) -> usize {
    if hwnd == 0 {
        return 0;
    }
    // SAFETY: Windows tolerates stale HWNDs here and returns NULL / nearest monitor.
    unsafe { MonitorFromWindow(hwnd as HWND, MONITOR_DEFAULTTONEAREST) as usize }
}

/// Work area of monitor `index` (physical, signed coordinates). Falls back to the
/// display containing the anchor centre when the index is stale or out of range.
fn work_area_for(index: usize, anchor: (i32, i32, i32, i32)) -> (MonitorInfo, RECT) {
    let monitors = win32::enumerate_monitors();
    let center_x = (anchor.0 + anchor.2) / 2;
    let center_y = (anchor.1 + anchor.3) / 2;
    let monitor = monitors
        .get(index)
        .cloned()
        .unwrap_or_else(|| win32::monitor_for_point_px(center_x, center_y));
    let area = monitor_work_rect(monitor.handle).unwrap_or(RECT {
        left: monitor.left,
        top: monitor.top,
        right: monitor.right,
        bottom: monitor.bottom,
    });
    (monitor, area)
}

/// Current physical work area (`rcWork`) of `HMONITOR` `handle`, if it is still valid.
fn monitor_work_rect(handle: usize) -> Option<RECT> {
    let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe {
        GetMonitorInfoW(
            handle as HMONITOR,
            (&mut info as *mut MONITORINFOEXW).cast(),
        )
    };
    (ok != 0).then_some(info.monitorInfo.rcWork)
}

/// Grid geometry plus physical frame size for `count` windows in the physical work
/// area `area` at scale `dpi`. `geometry_for_area` works in DIPs, so the physical
/// work area is converted first (otherwise a 150% display gets a grid sized for a
/// screen 1.5x larger and the frame overflows); the physical frame is then clamped
/// inside the work area so it can never spill past a screen edge or the taskbar.
fn frame_for_area(area: &RECT, dpi: f32, count: usize) -> (PickerGeometry, i32, i32) {
    let dpi = if dpi.is_finite() && dpi > 0.0 {
        dpi
    } else {
        1.0
    };
    let work_w = (area.right - area.left).max(1);
    let work_h = (area.bottom - area.top).max(1);
    let geometry = geometry_for_area(
        ((work_w as f32 / dpi).floor() as i32).max(1),
        ((work_h as f32 / dpi).floor() as i32).max(1),
        count,
    );
    let paging = count > geometry.page_size;
    let (w_dips, h_dips) = geometry.frame_size(geometry.page_size.min(count), paging);
    let width = ((w_dips as f32 * dpi).round() as i32).clamp(1, work_w);
    let height = ((h_dips as f32 * dpi).round() as i32).clamp(1, work_h);
    (geometry, width, height)
}

fn release_thumbs(state: &mut PickerState) {
    for card in &mut state.cards {
        if card.thumb != 0 {
            unsafe {
                let _ = DwmUnregisterThumbnail(card.thumb);
            }
            card.thumb = 0;
        }
    }
}

/// Rebuilds the current page: releases every previous DWM registration, lays out
/// the row-major grid in physical pixels and registers fresh thumbnails. Called
/// on page changes and DPI changes (matching `BuildPage` + `QueueThumbnails`).
fn build_page(state: &mut PickerState) {
    release_thumbs(state);
    state.cards.clear();

    let dip = state.dpi;
    let pad = (crate::window_picker::PICKER_FRAME_PADDING_DIPS * dip).round() as i32;
    let gap = (crate::window_picker::PICKER_GAP_DIPS * dip).round() as i32;
    let header = (HEADER_DIPS * dip).round() as i32;
    let paging_h = (PAGING_DIPS * dip).round() as i32;
    let caption = (CAPTION_DIPS * dip).round() as i32;
    let inner = (INNER_PAD_DIPS * dip).round() as i32;
    let card_w = (state.geometry.card_width * dip).round() as i32;
    let card_h = (state.geometry.card_height * dip).round() as i32;
    let page_size = state.geometry.page_size.max(1);
    let start = state
        .page
        .saturating_mul(page_size)
        .min(state.ordered.len());
    let end = start.saturating_add(page_size).min(state.ordered.len());

    for (slot, window) in state.ordered[start..end].iter().enumerate() {
        let row = slot / state.geometry.columns.max(1);
        let col = slot % state.geometry.columns.max(1);
        let left = pad + col as i32 * (card_w + gap) + gap / 2;
        let top = header + row as i32 * (card_h + gap) + gap / 2;
        let rect = RECT {
            left,
            top,
            right: left + card_w,
            bottom: top + card_h,
        };
        let preview = RECT {
            left: rect.left + inner,
            top: rect.top + inner,
            right: rect.right - inner,
            bottom: rect.bottom - caption,
        };
        let item = PreviewItem {
            hwnd: window.hwnd,
            pid: window.pid,
            title: window.title.clone(),
        };
        let card = Card {
            thumb: preview::register_dwm_thumbnail(state.hwnd, &item, preview),
            item,
            rect,
            preview,
        };
        state.cards.push(card);
    }

    let frame_w = state.work_area.right - state.work_area.left;
    let frame_h = state.work_area.bottom - state.work_area.top;
    let btn_w = (PAGER_BUTTON_DIPS * dip).round() as i32;
    let pager_top = frame_h - pad - paging_h;
    state.prev_rect = RECT {
        left: pad,
        top: pager_top,
        right: pad + btn_w,
        bottom: pager_top + paging_h,
    };
    state.next_rect = RECT {
        left: frame_w - pad - btn_w,
        top: pager_top,
        right: frame_w - pad,
        bottom: pager_top + paging_h,
    };
    if state.selected >= state.cards.len() {
        state.selected = state.cards.len().saturating_sub(1);
    }
}

fn page_label(page: usize, pages: usize) -> String {
    let template = label("WindowPickerPage", "Page {0} of {1}");
    template
        .replace("{0}", &(page + 1).to_string())
        .replace("{1}", &pages.to_string())
}

fn paint(state: &PickerState) {
    let dip = state.dpi;
    let pal = design::active_palette(state.is_dark);
    let text_primary = d2d_rgba(pal.text_primary, 1.0);

    paint_dib_d2d(state.hwnd, None, |d2d, cw, _ch| {
        d2d.clear(d2d_rgba(pal.surface, 1.0));

        // Specular top highlight, matching the dock flyouts.
        let inset = (10.0 * dip).max(1.0);
        d2d.draw_line(
            inset,
            0.5,
            (cw as f32 - inset).max(inset),
            0.5,
            d2d_rgba(pal.specular_top, if state.is_dark { 0.45 } else { 0.8 }),
            1.0,
        );

        // Header title.
        let header = (HEADER_DIPS * dip).round();
        let title = label("WindowPickerTitle", "Windows");
        d2d.draw_text(
            &title,
            d2d_rect(
                (crate::window_picker::PICKER_FRAME_PADDING_DIPS * dip).round(),
                0.0,
                cw as f32 - 12.0 * dip,
                header,
            ),
            15.0 * dip,
            DWRITE_FONT_WEIGHT_MEDIUM,
            TextAlign::Left,
            text_primary,
            false,
        );

        let corner = CORNER_DIPS * dip;
        let caption_px = (CAPTION_DIPS * dip).round() as i32;
        for (idx, card) in state.cards.iter().enumerate() {
            let is_selected = idx == state.selected;
            let is_hovered = state.hovered == Some(idx);
            let fill = d2d_rgba(
                if is_selected || is_hovered {
                    pal.hover
                } else {
                    pal.elevated
                },
                1.0,
            );
            let stroke = if is_selected {
                d2d_rgba(pal.selected_stroke, 1.0)
            } else {
                d2d_rgba(pal.border_rgb, if state.is_dark { 0.65 } else { 0.9 })
            };
            d2d.fill_rrect_bordered(
                card.rect.left as f32,
                card.rect.top as f32,
                card.rect.right as f32,
                card.rect.bottom as f32,
                corner,
                fill,
                stroke,
                1.0,
            );

            // Preview well (the DWM thumbnail composites directly above it).
            d2d.fill_rect(
                card.preview.left as f32,
                card.preview.top as f32,
                card.preview.right as f32,
                card.preview.bottom as f32,
                d2d_rgba(pal.surface, 1.0),
            );
            if card.thumb == 0 {
                // reference fallback: app icon + "Preview unavailable".
                let icon_size = 36.0 * dip;
                let cx = (card.preview.left + card.preview.right) as f32 / 2.0;
                let cy = card.preview.top as f32 + icon_size * 0.85;
                let (il, it, ir, ib) = (
                    cx - icon_size / 2.0,
                    cy - icon_size / 2.0,
                    cx + icon_size / 2.0,
                    cy + icon_size / 2.0,
                );
                d2d.fill_rrect_bordered(
                    il,
                    it,
                    ir,
                    ib,
                    6.0 * dip,
                    d2d_rgba(pal.elevated, 1.0),
                    d2d_rgba(pal.border_rgb, 0.9),
                    1.0,
                );
                d2d.fill_rect(
                    il + 2.0 * dip,
                    it + 2.0 * dip,
                    ir - 2.0 * dip,
                    it + 8.0 * dip,
                    d2d_rgba(pal.selected_stroke, 0.8),
                );
                d2d.draw_text(
                    &label("PreviewUnavailable", "Preview unavailable"),
                    d2d_rect(
                        card.preview.left as f32,
                        cy + icon_size * 0.6,
                        card.preview.right as f32,
                        card.preview.bottom as f32,
                    ),
                    11.0 * dip,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    TextAlign::Center,
                    d2d_rgba(pal.text_primary, 0.75),
                    false,
                );
            }

            // Caption below the preview (`Dock.Bottom` text block).
            let name = if card.item.title.trim().is_empty() {
                title.as_str()
            } else {
                card.item.title.as_str()
            };
            d2d.draw_text(
                name,
                d2d_rect(
                    card.rect.left as f32 + INNER_PAD_DIPS * dip,
                    (card.rect.bottom - caption_px) as f32,
                    card.rect.right as f32 - INNER_PAD_DIPS * dip,
                    card.rect.bottom as f32,
                ),
                11.0 * dip,
                DWRITE_FONT_WEIGHT_NORMAL,
                TextAlign::Left,
                text_primary,
                false,
            );
        }

        if state.paging {
            for (rect, text) in [
                (state.prev_rect, label("WindowPickerPrevious", "<")),
                (state.next_rect, label("WindowPickerNext", ">")),
            ] {
                d2d.draw_text(
                    &text,
                    d2d_rect(
                        rect.left as f32,
                        rect.top as f32,
                        rect.right as f32,
                        rect.bottom as f32,
                    ),
                    11.0 * dip,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    TextAlign::Center,
                    text_primary,
                    false,
                );
            }
            d2d.draw_text(
                &page_label(state.page, state.pages),
                d2d_rect(
                    state.prev_rect.right as f32,
                    state.prev_rect.top as f32,
                    state.next_rect.left as f32,
                    state.prev_rect.bottom as f32,
                ),
                11.0 * dip,
                DWRITE_FONT_WEIGHT_NORMAL,
                TextAlign::Center,
                text_primary,
                false,
            );
        }
    });
}

fn close(state: &mut PickerState) {
    if state.closed {
        return;
    }
    state.closed = true;
    release_thumbs(state);
    // Keep the HWND alive until the modal loop has stopped the refresh worker.
    unsafe { ShowWindow(state.hwnd, SW_HIDE) };
}

fn select_window(state: &mut PickerState) {
    let Some((hwnd, pid)) = state
        .cards
        .get(state.selected)
        .map(|card| (card.item.hwnd, card.item.pid))
    else {
        return;
    };
    let identity = [(hwnd, pid)];
    // Close first: activating the target deactivates the picker, which must not
    // trigger a second close / activation cycle.
    state.activating = true;
    close(state);
    let _ = tracker::activate_or_toggle_verified(&identity);
}

fn apply_action(state: &mut PickerState, action: PickerAction) {
    match action {
        PickerAction::Move(index) => {
            state.selected = index.min(state.cards.len().saturating_sub(1));
        }
        PickerAction::SetPage(page) => {
            state.page = page.min(state.pages.saturating_sub(1));
            state.selected = 0;
            build_page(state);
        }
        PickerAction::Confirm => select_window(state),
        PickerAction::Close => close(state),
        PickerAction::Ignore => {}
    }
}

fn refresh_geometry(state: &mut PickerState) {
    // The work area can change while the picker is open (DPI or taskbar change).
    if let Some(area) = monitor_work_rect(state.target_handle) {
        state.monitor_area = area;
    }
    state.dpi = win32::dpi_scale(state.hwnd as usize);
    let (geometry, w, h) = frame_for_area(&state.monitor_area, state.dpi, state.ordered.len());
    state.geometry = geometry;
    state.pages = page_count(state.ordered.len(), state.geometry.page_size);
    state.paging = state.ordered.len() > state.geometry.page_size;
    state.page = state.page.min(state.pages.saturating_sub(1));

    let (x, y) = center_in_area(
        (
            state.monitor_area.left,
            state.monitor_area.top,
            state.monitor_area.right,
            state.monitor_area.bottom,
        ),
        w,
        h,
    );
    // The layout rect is the window's client area; DWM thumbnails must align
    // with the painted cards exactly.
    state.work_area = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    unsafe {
        SetWindowPos(state.hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
    }
    build_page(state);
    unsafe { InvalidateRect(state.hwnd, std::ptr::null(), 1) };
}

/// Pure filter used by the periodic refresh. The dock already scoped the
/// initial snapshot; only windows of the same executable identity may join it.
fn belongs_to_app(window: &RunningWindow, allowed: &HashSet<String>) -> bool {
    !window.exe_path.trim().is_empty() && allowed.contains(&window.exe_path.to_ascii_lowercase())
}

fn same_window_list(left: &[RunningWindow], right: &[RunningWindow]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(a, b)| a.hwnd == b.hwnd && a.pid == b.pid && a.title == b.title)
}

/// Applies a fresh snapshot while the modal picker is open. The previous
/// selection is preserved by HWND/PID identity where possible.
fn refresh_windows(state: &mut PickerState, fresh: Vec<RunningWindow>) {
    let fresh: Vec<RunningWindow> = fresh
        .into_iter()
        .filter(|window| belongs_to_app(window, &state.allowed))
        .collect();
    let ordered = crate::window_picker::order_windows(
        fresh,
        &crate::window_picker::PickerApp::default(),
        state.target_handle,
        monitor_handle_for_window,
    );
    if same_window_list(&state.ordered, &ordered) {
        return;
    }
    let selected = state
        .cards
        .get(state.selected)
        .map(|card| (card.item.hwnd, card.item.pid));
    state.ordered = ordered;
    refresh_geometry(state);
    if let Some(identity) = selected {
        state.selected = state
            .cards
            .iter()
            .position(|card| (card.item.hwnd, card.item.pid) == identity)
            .unwrap_or(0);
    }
    unsafe { InvalidateRect(state.hwnd, std::ptr::null(), 1) };
}

unsafe extern "system" fn picker_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = state_ptr(hwnd);
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // ShowWindow and SetWindowPos can synchronously call this procedure again.
    let Ok(mut state) = (unsafe { &*ptr }).try_borrow_mut() else {
        match msg {
            WM_CLOSE | PICKER_CLOSE_MSG | WM_WTSSESSION_CHANGE => {
                unsafe { PostMessageW(hwnd, PICKER_CLOSE_MSG, 0, 0) };
                return 0;
            }
            WM_DPICHANGED => {
                // Refresh reads the current DPI, so it needs no suggested-rect pointer.
                unsafe { PostMessageW(hwnd, PICKER_DPI_MSG, 0, 0) };
                return 0;
            }
            _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    };
    let state = &mut *state;
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint(state);
            0
        }
        WM_KEYDOWN => {
            let key = match wparam as u16 {
                VK_LEFT => Some(PickerKey::Left),
                VK_RIGHT => Some(PickerKey::Right),
                VK_UP => Some(PickerKey::Up),
                VK_DOWN => Some(PickerKey::Down),
                VK_PRIOR => Some(PickerKey::PageUp),
                VK_NEXT => Some(PickerKey::PageDown),
                VK_HOME => Some(PickerKey::Home),
                VK_END => Some(PickerKey::End),
                VK_ESCAPE => Some(PickerKey::Escape),
                VK_RETURN | VK_SPACE => Some(PickerKey::Confirm),
                _ => None,
            };
            if let Some(key) = key {
                let action = crate::window_picker::navigate(
                    key,
                    state.selected,
                    state.cards.len(),
                    state.geometry.columns,
                    state.page,
                    state.pages,
                );
                apply_action(state, action);
                if !state.closed {
                    unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
                }
            }
            0
        }
        WM_ACTIVATE => {
            if (wparam as u32 & 0xffff) == WA_INACTIVE && !state.activating && !state.closed {
                unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
            }
            0
        }
        WM_CLOSE => {
            close(state);
            0
        }
        PICKER_CLOSE_MSG => {
            close(state);
            0
        }
        WM_WTSSESSION_CHANGE => {
            // A secure-desktop switch must not leave a modal picker on screen.
            close(state);
            0
        }
        WM_DESTROY => {
            release_thumbs(state);
            state.refresh_cancel.store(true, Ordering::SeqCst);
            untrack(hwnd as usize);
            unsafe {
                let _ = unregister_session_notification(hwnd);
            }
            state.closed = true;
            state.hwnd = std::ptr::null_mut();
            0
        }
        PICKER_REFRESH_MSG => 0,
        WM_DPICHANGED | PICKER_DPI_MSG => {
            refresh_geometry(state);
            0
        }
        WM_MOUSELEAVE_MSG => {
            state.hovered = None;
            state.tracking_mouse = false;
            unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam as u32 & 0xffff) as i16 as i32;
            let y = ((lparam as u32 >> 16) & 0xffff) as i16 as i32;
            if !state.tracking_mouse {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    TrackMouseEvent(&mut track);
                }
                state.tracking_mouse = true;
            }
            let next = state.cards.iter().position(|c| pt_in_rect(&c.rect, x, y));
            if next != state.hovered {
                state.hovered = next;
                unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
            }
            0
        }
        WM_LBUTTONUP => {
            let x = (lparam as u32 & 0xffff) as i16 as i32;
            let y = ((lparam as u32 >> 16) & 0xffff) as i16 as i32;
            if state.paging {
                if pt_in_rect(&state.prev_rect, x, y) {
                    let action = crate::window_picker::navigate(
                        PickerKey::PageUp,
                        state.selected,
                        state.cards.len(),
                        state.geometry.columns,
                        state.page,
                        state.pages,
                    );
                    apply_action(state, action);
                    return 0;
                }
                if pt_in_rect(&state.next_rect, x, y) {
                    let action = crate::window_picker::navigate(
                        PickerKey::PageDown,
                        state.selected,
                        state.cards.len(),
                        state.geometry.columns,
                        state.page,
                        state.pages,
                    );
                    apply_action(state, action);
                    return 0;
                }
            }
            if let Some(idx) = state.cards.iter().position(|c| pt_in_rect(&c.rect, x, y)) {
                state.selected = idx;
                select_window(state);
            }
            0
        }
        WM_SETCURSOR => {
            // `lParam` carries the hit-test code, not coordinates; hover state
            // is maintained by WM_MOUSEMOVE / WM_MOUSELEAVE.
            let cursor = if state.hovered.is_some() {
                IDC_HAND
            } else {
                IDC_ARROW
            };
            unsafe {
                SetCursor(LoadCursorW(std::ptr::null_mut(), cursor));
            }
            1
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

impl Drop for PickerState {
    fn drop(&mut self) {
        let window_alive = !self.hwnd.is_null() && unsafe { IsWindow(self.hwnd) } != 0;
        if window_alive {
            untrack(self.hwnd as usize);
            set_window_long_ptr(self.hwnd, GWLP_USERDATA, 0);
        }
        self.refresh_cancel.store(true, Ordering::SeqCst);
        let _ = self.refresh_wake.take();
        if let Some(join) = self.refresh_join.take() {
            let _ = join.join();
        }
        release_thumbs(self);
        if window_alive {
            unsafe {
                let _ = unregister_session_notification(self.hwnd);
                DestroyWindow(self.hwnd);
            }
        }
    }
}

/// Shows the picker on the calling (UI) thread and pumps a nested modal loop
/// until a card is selected, Escape is pressed or the popup loses activation.
pub fn show(monitor: usize, windows: Vec<RunningWindow>, anchor: (i32, i32, i32, i32)) -> bool {
    if windows.is_empty() || !enabled() {
        return false;
    }

    let allowed: HashSet<String> = windows
        .iter()
        .map(|window| window.exe_path.to_ascii_lowercase())
        .collect();
    let (target, area) = work_area_for(monitor, anchor);
    let dpi = if target.dpi_scale > 0.0 {
        target.dpi_scale
    } else {
        1.0
    };
    let (geometry, width, height) = frame_for_area(&area, dpi, windows.len());
    let pages = page_count(windows.len(), geometry.page_size);
    let paging = windows.len() > geometry.page_size;
    let (x, y) = center_in_area(
        (area.left, area.top, area.right, area.bottom),
        width,
        height,
    );

    let hinstance = unsafe { GetModuleHandleW(std::ptr::null()) };
    register_popup_class("OpenTaskBarWindowPicker", picker_wnd_proc, hinstance, 0);
    let class_name = wide("OpenTaskBarWindowPicker");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class_name.as_ptr(),
            wide("").as_ptr(),
            WS_POPUP,
            x,
            y,
            width,
            height,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        return false;
    }
    // Session lock/unlock is delivered while the nested modal loop owns the
    // dispatcher, so the picker subscribes directly instead of waiting for the
    // dock's message pump to resume.
    unsafe {
        let _ = register_session_notification(hwnd, 0);
    }

    let is_dark = win32::read_system_is_dark();
    set_dwm_u32(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND);
    set_dwm_u32(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(is_dark));
    set_dwm_u32(
        hwnd,
        DWMWA_BORDER_COLOR,
        gdi_rgb(design::active_palette(is_dark).border_rgb),
    );
    set_dwm_u32(hwnd, DWMWA_EXCLUDED_FROM_PEEK, 1);

    // `monitor` is an index; reference orders by the HMONITOR of the invoking display,
    // so compare window monitors against the resolved monitor's handle.
    let ordered = crate::window_picker::order_windows(
        windows,
        &crate::window_picker::PickerApp::default(),
        target.handle,
        monitor_handle_for_window,
    );
    if ordered.is_empty() {
        unsafe {
            let _ = unregister_session_notification(hwnd);
            DestroyWindow(hwnd);
        }
        return false;
    }

    // A background worker keeps the live window list fresh without blocking
    // this nested modal loop. It also reports a fullscreen takeover (#179).
    let (refresh_tx, refresh_rx) = mpsc::channel();
    let (wake_tx, wake_rx) = mpsc::channel::<()>();
    let refresh_cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&refresh_cancel);
    let worker_target = target.clone();
    let refresh_hwnd = hwnd as usize;
    let refresh_join = thread::Builder::new()
        .name("opentaskbar-picker-refresh".into())
        .spawn(move || {
            while !worker_cancel.load(Ordering::SeqCst) {
                // Wakeable sleep: a closed picker must not wait the full 750 ms.
                match wake_rx.recv_timeout(Duration::from_millis(REFRESH_POLL_MS)) {
                    Err(mpsc::RecvTimeoutError::Timeout) => {} // periodic tick
                    Err(mpsc::RecvTimeoutError::Disconnected) | Ok(()) => break,
                }
                if worker_cancel.load(Ordering::SeqCst) {
                    break;
                }
                let windows = tracker::enumerate_windows();
                let fullscreen = win32::is_any_fullscreen_on_monitor(&worker_target);
                if refresh_tx.send((windows, fullscreen)).is_err() {
                    break;
                }
                // The modal loop is blocked in GetMessageW for this HWND.
                let active = ACTIVE.lock().unwrap_or_else(|error| error.into_inner());
                if active.contains(&refresh_hwnd) {
                    unsafe { PostMessageW(refresh_hwnd as HWND, PICKER_REFRESH_MSG, 0, 0) };
                }
            }
        })
        .ok();

    let state = Rc::new(RefCell::new(PickerState {
        hwnd,
        dpi: win32::dpi_scale(hwnd as usize),
        is_dark,
        ordered,
        target_handle: target.handle,
        allowed,
        refresh_rx,
        refresh_cancel,
        refresh_wake: Some(wake_tx),
        refresh_join,
        geometry,
        // Layout coordinates are relative to the client area.
        work_area: RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        },
        monitor_area: area,
        page: 0,
        pages,
        selected: 0,
        cards: Vec::new(),
        hovered: None,
        tracking_mouse: false,
        paging,
        prev_rect: RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        next_rect: RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        closed: false,
        activating: false,
    }));
    set_window_long_ptr(hwnd, GWLP_USERDATA, Rc::as_ptr(&state) as isize);
    track(hwnd as usize);
    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, width, height, SWP_NOACTIVATE);
        ShowWindow(hwnd, SW_SHOW);
        // `ShowActivated = true`: the popup must own the keyboard focus.
        AllowSetForegroundWindow(ASFW_ANY);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);
    }
    {
        // Register DWM thumbnails only after the destination window is visible,
        // matching `ContentRendered` -> `QueueThumbnails`.
        build_page(&mut state.borrow_mut());
        unsafe { InvalidateRect(hwnd, std::ptr::null(), 1) };
    }

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    loop {
        {
            let mut state = state.borrow_mut();
            if state.closed {
                break;
            }
            // Drain refresh replies before blocking for the next message.
            while let Ok((fresh, fullscreen)) = state.refresh_rx.try_recv() {
                if fullscreen {
                    close(&mut state);
                    break;
                }
                refresh_windows(&mut state, fresh);
            }
            if state.closed {
                break;
            }
        }
        let status = unsafe { GetMessageW(&mut msg, hwnd, 0, 0) };
        if status == 0 {
            // The picker consumed the thread's WM_QUIT. Forward its exit code
            // to the dock's outer message loop.
            unsafe { PostQuitMessage(msg.wParam as i32) };
            break;
        }
        if status < 0 {
            break;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    drop(state);
    preview::deactivate_live_preview();
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    static PICKER_GATE_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn page_label_formats_reference_placeholders() {
        // `label` falls back to the English template when a locale omits the key.
        let text = page_label(2, 4);
        assert!(text.contains('3') && text.contains('4'), "{text}");
    }

    #[test]
    fn picker_constants_follow_reference_layout() {
        assert_eq!(HEADER_DIPS, 58.0);
        assert_eq!(PAGING_DIPS, 43.0);
        assert_eq!(CORNER_DIPS, 10.0);
    }

    #[test]
    fn frame_uses_dip_work_area_and_stays_inside_it() {
        // 1920x1032 physical work area at 150%: the grid must be computed for the
        // 1280x688 DIP area, exactly as at 100% on a 1280x688 work area.
        let area = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1032,
        };
        let (geometry, w, h) = frame_for_area(&area, 1.5, 9);
        assert_eq!(geometry, geometry_for_area(1280, 688, 9));
        assert!(w <= 1920 && h <= 1032, "{w}x{h}");

        // A tiny work area clamps the physical frame instead of overflowing it.
        let tiny = RECT {
            left: 0,
            top: 0,
            right: 300,
            bottom: 200,
        };
        let (_, w, h) = frame_for_area(&tiny, 2.0, 4);
        assert!((1..=300).contains(&w) && (1..=200).contains(&h), "{w}x{h}");
    }

    fn sample_window(hwnd: usize, exe: &str) -> RunningWindow {
        RunningWindow {
            hwnd,
            pid: hwnd as u32 + 10,
            title: format!("Window {hwnd}"),
            exe_path: exe.to_owned(),
            aumid: String::new(),
            is_foreground: false,
        }
    }

    #[test]
    fn preview_gate_blocks_the_modal_picker() {
        let _guard = PICKER_GATE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        set_picker_enabled(false);
        assert!(!enabled());
        assert!(!show(
            0,
            vec![sample_window(1, "app.exe")],
            (0, 0, 100, 100)
        ));
        set_picker_enabled(true);
        assert!(enabled());
    }

    #[test]
    fn refresh_only_accepts_the_invoking_apps_windows() {
        let allowed: HashSet<String> = ["app.exe".to_owned()].into_iter().collect();
        assert!(belongs_to_app(&sample_window(1, "APP.EXE"), &allowed));
        assert!(!belongs_to_app(&sample_window(2, "other.exe"), &allowed));
        assert!(!belongs_to_app(&sample_window(3, ""), &allowed));
        assert!(same_window_list(
            &[sample_window(1, "app.exe")],
            &[sample_window(1, "app.exe")]
        ));
        assert!(!same_window_list(
            &[sample_window(1, "app.exe")],
            &[sample_window(2, "app.exe")]
        ));
    }

    #[test]
    fn modal_picker_close_signal_is_a_harmless_no_op_without_a_picker() {
        let _guard = PICKER_GATE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        assert_ne!(PICKER_CLOSE_MSG, 0);
        // Posting to an empty registry must be a harmless no-op.
        request_close_all();
        set_picker_enabled(false);
        assert!(!enabled());
        set_picker_enabled(true);
        assert!(enabled());
    }
}
