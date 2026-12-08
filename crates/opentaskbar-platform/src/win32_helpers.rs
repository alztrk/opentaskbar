//! Small Win32 helpers shared by the platform modules.
// Legacy lint debt in this module; new code must satisfy the workspace lints.
#![allow(clippy::ref_as_ptr)]
// Legacy Win32/DirectComposition/GPUI FFI glue; new unsafe blocks must carry SAFETY comments.
#![allow(clippy::borrow_as_ptr, clippy::undocumented_unsafe_blocks)]

/// `CreateProcess` flag that suppresses the console window for child processes.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Returns `true` on Windows 11 or newer (version >= 10.0.22000), cached per process.
///
/// Uses the documented `VerifyVersionInfoW` check instead of the undocumented
/// `ntdll!RtlGetVersion`. The embedded application manifest declares the
/// Windows 10/11 supported-OS GUID, so version lying does not apply.
pub fn is_windows_11() -> bool {
    static IS_WIN11: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *IS_WIN11.get_or_init(is_at_least_windows_10_build_22000)
}

fn is_at_least_windows_10_build_22000() -> bool {
    use windows_sys::Win32::System::SystemInformation::{
        OSVERSIONINFOEXW, VER_BUILDNUMBER, VER_MAJORVERSION, VER_MINORVERSION, VerSetConditionMask,
        VerifyVersionInfoW,
    };
    /// `VER_GREATER_EQUAL` condition code for `VerSetConditionMask` (the
    /// condition constants are plain `u8` values in the SDK).
    const VER_GREATER_EQUAL: u8 = 3;
    let mut info: OSVERSIONINFOEXW = unsafe { std::mem::zeroed() };
    info.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOEXW>() as u32;
    info.dwMajorVersion = 10;
    info.dwMinorVersion = 0;
    info.dwBuildNumber = 22000;
    // SAFETY: pure bit packing of the condition mask; no pointers involved.
    let mut mask: u64 = unsafe { VerSetConditionMask(0, VER_MAJORVERSION, VER_GREATER_EQUAL) };
    // SAFETY: same pure bit packing as above.
    mask = unsafe { VerSetConditionMask(mask, VER_MINORVERSION, VER_GREATER_EQUAL) };
    // SAFETY: same pure bit packing as above.
    mask = unsafe { VerSetConditionMask(mask, VER_BUILDNUMBER, VER_GREATER_EQUAL) };
    // SAFETY: `info` is a fully initialised OSVERSIONINFOEXW that outlives the call.
    unsafe {
        VerifyVersionInfoW(
            &raw mut info,
            VER_MAJORVERSION | VER_MINORVERSION | VER_BUILDNUMBER,
            mask,
        ) != 0
    }
}

/// Null-terminated UTF-16 buffer for Win32/WinHTTP APIs.
pub use opentaskbar_core::wide;

/// Half-open hit test (`[left, right) x [top, bottom)`) for Win32 `RECT`s.
#[inline]
pub fn pt_in_rect(r: &windows_sys::Win32::Foundation::RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Sets a `u32` DWM window attribute on `hwnd`, returning whether `DwmSetWindowAttribute` succeeded.
#[allow(clippy::not_unsafe_ptr_arg_deref)] // `HWND` is an opaque Win32 handle, not a Rust pointer.
pub fn set_dwm_u32(hwnd: windows_sys::Win32::Foundation::HWND, attr: i32, value: u32) -> bool {
    unsafe {
        windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(
            hwnd,
            attr as u32,
            (&value as *const u32).cast(),
            size_of::<u32>() as u32,
        ) == 0
    }
}

/// Reads an `HKCU` `REG_DWORD` registry value, returning `None` when missing or not 4 bytes.
pub fn read_hkcu_dword(subkey: &str, value_name: &str) -> Option<u32> {
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW, RegQueryValueExW,
    };
    let path = wide(subkey);
    let name = wide(value_name);
    let mut key = std::ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return None;
        }
        let mut value: u32 = 0;
        let mut len = size_of::<u32>() as u32;
        let status = RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            (&mut value as *mut u32).cast(),
            &mut len,
        );
        RegCloseKey(key);
        (status == 0 && len == size_of::<u32>() as u32).then_some(value)
    }
}

/// 32-bit-safe `SetWindowLongPtrW`.
///
/// `windows-sys` aliases `SetWindowLongPtrW` to `SetWindowLongW` on x86, whose
/// third argument is `i32` instead of `isize`. Routing every call through this
/// helper keeps the same source compiling for both release architectures.
#[allow(clippy::not_unsafe_ptr_arg_deref)] // `HWND` is an opaque Win32 handle, not a Rust pointer.
pub fn set_window_long_ptr(
    hwnd: windows_sys::Win32::Foundation::HWND,
    index: windows_sys::Win32::UI::WindowsAndMessaging::WINDOW_LONG_PTR_INDEX,
    value: isize,
) -> isize {
    #[cfg(target_pointer_width = "64")]
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(hwnd, index, value)
    }
    #[cfg(target_pointer_width = "32")]
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongW(hwnd, index, value as i32)
            as isize
    }
}

#[cfg(test)]
#[path = "../tests/unit/win32_helpers_tests.rs"]
mod tests;
