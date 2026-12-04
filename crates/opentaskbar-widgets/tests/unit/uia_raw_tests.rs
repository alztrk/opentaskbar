// Legacy Win32/DirectComposition/GPUI FFI glue; new unsafe blocks must carry SAFETY comments.
#![allow(clippy::undocumented_unsafe_blocks)]
use std::mem::offset_of;

use super::*;

/// Static guard for the ABI offsets. The ignored COM test below exercises the
/// real objects; this one catches accidental placeholder drift on every build.
#[test]
fn vtable_slots_match_sdk_method_order() {
    assert_eq!(
        offset_of!(AutomationVtbl, get_root_element),
        5 * size_of::<usize>()
    );
    assert_eq!(
        offset_of!(AutomationVtbl, element_from_handle),
        6 * size_of::<usize>()
    );
    assert_eq!(
        offset_of!(AutomationVtbl, create_property_condition),
        23 * size_of::<usize>()
    );
    assert_eq!(offset_of!(ElementVtbl, find_all), 6 * size_of::<usize>());
    assert_eq!(
        offset_of!(ElementVtbl, get_current_pattern),
        16 * size_of::<usize>()
    );
    assert_eq!(
        offset_of!(ElementVtbl, current_name),
        23 * size_of::<usize>()
    );
    assert_eq!(offset_of!(RangeValueVtbl, value), 4 * size_of::<usize>());
    assert_eq!(offset_of!(RangeValueVtbl, maximum), 6 * size_of::<usize>());
    assert_eq!(offset_of!(RangeValueVtbl, minimum), 7 * size_of::<usize>());
}

/// Real-object smoke test. Ignored by default because it needs an interactive
/// desktop and a working UIA service; run explicitly with
/// `cargo test -p opentaskbar-app uia_raw::tests::com_smoke -- --ignored`.
#[test]
#[ignore = "requires an interactive desktop UIA session"]
fn com_smoke_test_root_and_property_condition() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows_sys::Win32::UI::WindowsAndMessaging::GetDesktopWindow;

    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    {
        let automation = Automation::new().expect("CUIAutomation must be creatable");
        let condition = automation
            .property_condition_i32(UIA_CONTROL_TYPE_PROPERTY_ID, UIA_DOCUMENT_CONTROL_TYPE_ID)
            .expect("CreatePropertyCondition must return a condition");
        let root = Element::from_com(automation.root_element().expect("root element"));
        // CurrentName returns a BSTR; a bogus slot would either fail or crash here.
        let _ = root.current_name();
        if let Some(com) = automation.element_from_handle(unsafe { GetDesktopWindow() } as ComPtr) {
            let _ = Element::from_com(com).current_name();
        }
        drop(condition);
    }
    if initialized {
        unsafe { CoUninitialize() };
    }
}
