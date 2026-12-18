//! Screen-reader elements for the custom-painted Background Apps flyout.
//!
//! Every icon in the grid, the grid's action buttons and the header action get
//! a real `BUTTON` child window carrying their name, so assistive technology
//! sees a named, invokable control at the right place. The children paint
//! nothing and are transparent to hit-testing: the flyout keeps all drawing,
//! pointer and keyboard handling.
use super::model::{TrayTargetKey, tray_target_id, tray_target_key};
use crate::flyout::*;
use opentaskbar_platform::win32_helpers::set_window_long_ptr;
use std::borrow::Cow;
use std::collections::HashMap;
use windows_sys::Win32::Graphics::Gdi::ValidateRect;
use windows_sys::Win32::UI::Accessibility::NotifyWinEvent;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    BM_CLICK, EVENT_OBJECT_FOCUS, GWLP_ID, GetDlgItem, HTTRANSPARENT, OBJID_CLIENT, SetWindowTextW,
    WM_APP, WM_NCHITTEST, WS_CHILD, WS_VISIBLE,
};

/// Posted to the flyout when assistive technology invokes an element; `wparam`
/// is the element's token. Tokens are never reused, unlike hit-target ids.
pub(crate) const WM_APP_ACCESSIBLE_INVOKE: u32 = WM_APP + 0x0B;

#[derive(Debug)]
struct Item {
    token: usize,
    key: TrayTargetKey<String>,
    id: u32,
    name: String,
    rect: (i32, i32, i32, i32),
    hwnd: usize,
    /// Part of the target list of the current sync; false items are destroyed.
    wanted: bool,
}

/// Localized action names of Background Apps rows, kept for one language at a
/// time. Target ids are positional, so the pin state is part of the key.
#[derive(Debug, Default)]
struct RowActionNames {
    language: &'static str,
    names: HashMap<(u32, bool, &'static str), String>,
}

impl RowActionNames {
    fn get(&mut self, language: &'static str, id: u32, pinned: bool, key: &'static str) -> &str {
        if self.language != language {
            self.language = language;
            self.names.clear();
        }
        self.names
            .entry((id, pinned, language))
            .or_insert_with(|| loc::t(key))
            .as_str()
    }
}

#[derive(Debug, Default)]
pub(crate) struct AccessibleItems {
    items: Vec<Item>,
    row_action_names: RowActionNames,
    last_token: usize,
}

/// Accessible name of the target `id` in the shared flyout contract, or `None`
/// when it gets no element: grid icons, the header action and button-bar
/// actions. Background Apps list rows and their trailing actions are named by
/// [`tray_row_accessible_name`] in the tray host instead.
pub(crate) fn accessible_name(spec: &FlyoutSpec, id: u32) -> Option<&str> {
    spec.blocks.iter().find_map(|block| match block {
        FlyoutBlock::TrayIconGrid(cells) => cells
            .iter()
            .find(|cell| cell.id == id)
            .map(|cell| cell.name.as_str()),
        FlyoutBlock::HeaderAction {
            id: action, label, ..
        } if *action == id => Some(label.as_str()),
        FlyoutBlock::ButtonBar(buttons) => buttons
            .iter()
            .find(|button| button.id == id)
            .map(|button| button.label.as_str()),
        _ => None,
    })
}

/// Tray-host-specific name for a Background Apps list row or one of its
/// trailing actions. Kept apart from the shared [`accessible_name`] contract,
/// which deliberately leaves list rows alone. Action names describe the action
/// only: no catalog string combines them with the app title, so the title stays
/// a separate element instead of being concatenated into a sentence.
fn tray_row_accessible_name<'a>(
    spec: &'a FlyoutSpec,
    id: u32,
    action_names: &'a mut RowActionNames,
    language: &'static str,
) -> Option<Cow<'a, str>> {
    let mut action = None;
    for block in &spec.blocks {
        let FlyoutBlock::AppRow {
            id: row,
            title,
            pin_id,
            pinned,
            stop_id,
            close_id,
            ..
        } = block
        else {
            continue;
        };
        if *row == id {
            return Some(Cow::Borrowed(title.as_str()));
        }
        if *pin_id == id {
            action = Some((
                *pinned,
                if *pinned {
                    "UnpinTrayIcon"
                } else {
                    "PinTrayIcon"
                },
            ));
            break;
        }
        if *stop_id == Some(id) {
            action = Some((false, "Terminate"));
            break;
        }
        if *close_id == Some(id) {
            action = Some((false, "CloseWindow"));
            break;
        }
    }
    let (pinned, name_key) = action?;
    Some(Cow::Borrowed(
        action_names.get(language, id, pinned, name_key),
    ))
}

impl Item {
    fn create(
        hwnd: HWND,
        token: usize,
        key: TrayTargetKey<String>,
        id: u32,
        name: &str,
        rect: (i32, i32, i32, i32),
    ) -> Option<Self> {
        let text = wide(name);
        let class = wide("BUTTON");
        // SAFETY: standard child-window creation under this thread's flyout
        // window; both strings are NUL-terminated and outlive the call.
        let child = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                text.as_ptr(),
                WS_CHILD | WS_VISIBLE,
                rect.0,
                rect.1,
                rect.2,
                rect.3,
                hwnd,
                id as usize as _,
                GetModuleHandleW(std::ptr::null()),
                std::ptr::null(),
            )
        };
        if child.is_null() {
            return None;
        }
        // SAFETY: `child` is a live child of this thread's flyout window.
        if unsafe { SetWindowSubclass(child, Some(element_proc), 1, token) } == 0 {
            // SAFETY: the child belongs to this thread and is no longer referenced.
            unsafe {
                DestroyWindow(child);
            }
            return None;
        }
        Some(Self {
            token,
            key,
            id,
            name: name.to_owned(),
            rect,
            hwnd: child as usize,
            wanted: true,
        })
    }

    /// Applies changed values only: an unchanged element makes no Win32 call.
    fn update(&mut self, id: u32, name: &str, rect: (i32, i32, i32, i32)) {
        if self.id != id {
            self.id = id;
            set_window_long_ptr(self.hwnd as HWND, GWLP_ID, id as isize);
        }
        if self.name != name {
            self.name.clear();
            self.name.push_str(name);
            let text = wide(name);
            // SAFETY: `self.hwnd` is a live child of this thread's flyout window
            // and `text` is NUL-terminated for the duration of the call.
            unsafe {
                SetWindowTextW(self.hwnd as HWND, text.as_ptr());
            }
        }
        if self.rect != rect {
            self.rect = rect;
            // SAFETY: `self.hwnd` is a live child of this thread's flyout window.
            unsafe {
                SetWindowPos(
                    self.hwnd as HWND,
                    std::ptr::null_mut(),
                    rect.0,
                    rect.1,
                    rect.2,
                    rect.3,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }
}

impl AccessibleItems {
    /// Hit-target id an invocation carrying `token` activates in `spec`, or
    /// `None` when its icon or button is no longer there.
    pub(crate) fn invocation_target(&self, token: usize, spec: &FlyoutSpec) -> Option<u32> {
        let item = self.items.iter().find(|item| item.token == token)?;
        tray_target_id(spec, item.key.as_key())
    }

    /// Brings the child windows in line with the painted targets in one pass:
    /// each name is resolved once and an unchanged element makes no Win32 call.
    pub(crate) fn sync(
        &mut self,
        hwnd: HWND,
        spec: &FlyoutSpec,
        targets: &[HitTarget],
        scroll: i32,
    ) {
        let Self {
            items,
            row_action_names,
            last_token,
        } = self;
        let language = loc::language();
        for item in items.iter_mut() {
            item.wanted = false;
        }
        for target in targets {
            let Some(key) = tray_target_key(spec, target.id) else {
                continue;
            };
            let name = if let Some(name) = accessible_name(spec, target.id) {
                Cow::Borrowed(name)
            } else if let Some(name) =
                tray_row_accessible_name(spec, target.id, row_action_names, language)
            {
                name
            } else {
                continue;
            };
            let scroll = if target.in_header() { 0 } else { scroll };
            let rc = target.rect;
            let rect = (
                rc.left,
                rc.top - scroll,
                rc.right - rc.left,
                rc.bottom - rc.top,
            );
            if let Some(item) = items.iter_mut().find(|item| item.key.as_key() == key) {
                item.wanted = true;
                item.update(target.id, &name, rect);
            } else {
                *last_token += 1;
                if let Some(item) = Item::create(
                    hwnd,
                    *last_token,
                    key.to_owned_key(),
                    target.id,
                    &name,
                    rect,
                ) {
                    items.push(item);
                }
            }
        }
        items.retain(|item| {
            if item.wanted {
                return true;
            }
            // SAFETY: the child belongs to this thread and is no longer referenced.
            unsafe {
                DestroyWindow(item.hwnd as HWND);
            }
            false
        });
    }
}

/// Tells assistive technology that keyboard focus moved to target `id`. The
/// flyout keeps the real keyboard focus.
pub(crate) fn announce_focus(hwnd: HWND, id: u32) {
    if hwnd.is_null() {
        return;
    }
    // SAFETY: looks up a child of this thread's flyout window by control id and
    // raises a notification for it; neither call retains pointers.
    unsafe {
        let child = GetDlgItem(hwnd, id as i32);
        if !child.is_null() {
            NotifyWinEvent(EVENT_OBJECT_FOCUS, child, OBJID_CLIENT, 0);
        }
    }
}

unsafe extern "system" fn element_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _subclass_id: usize,
    token: usize,
) -> LRESULT {
    // SAFETY: called by the system for a live child window of the flyout.
    unsafe {
        match msg {
            WM_PAINT => {
                ValidateRect(hwnd, std::ptr::null());
                0
            }
            WM_ERASEBKGND => 1,
            WM_NCHITTEST => HTTRANSPARENT as LRESULT,
            BM_CLICK => {
                let parent = windows_sys::Win32::UI::WindowsAndMessaging::GetParent(hwnd);
                PostMessageW(parent, WM_APP_ACCESSIBLE_INVOKE, token, 0);
                0
            }
            _ => DefSubclassProc(hwnd, msg, wparam, lparam),
        }
    }
}
