//! Whether the machine has any network connection at all.
//!
//! Background data sources keep their own schedules; this only lets the shared HTTP client
//! fail at once instead of resolving and connecting while no interface is up. Anything short
//! of a definite "no connectivity" counts as online, including a missing API.
use std::sync::OnceLock;

use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

use super::win32_helpers::wide;

/// `NetworkConnectivityLevelHintNone`.
const LEVEL_NONE: i32 = 1;

#[repr(C)]
#[derive(Default)]
struct ConnectivityHint {
    level: i32,
    cost: i32,
    approaching_data_limit: u8,
    over_data_limit: u8,
    roaming: u8,
}

type GetHintFn = unsafe extern "system" fn(*mut ConnectivityHint) -> u32;

fn get_hint() -> Option<GetHintFn> {
    static FUNCTION: OnceLock<Option<GetHintFn>> = OnceLock::new();
    *FUNCTION.get_or_init(|| {
        let name = wide("iphlpapi.dll");
        // SAFETY: NUL-terminated name of a system DLL, searched in System32 only. The module
        // stays loaded for the process lifetime because the function pointer is cached.
        let module = unsafe {
            LoadLibraryExW(
                name.as_ptr(),
                std::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            return None;
        }
        // SAFETY: `module` is loaded and the symbol name is NUL-terminated. The export is
        // absent on older builds, which leaves the check disabled.
        let address =
            unsafe { GetProcAddress(module, c"GetNetworkConnectivityHint".as_ptr().cast()) }?;
        // SAFETY: the signature matches the documented export.
        Some(unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, GetHintFn>(address)
        })
    })
}

/// `true` only while the system reports no network connectivity of any kind.
#[must_use]
pub fn is_offline() -> bool {
    let Some(query) = get_hint() else {
        return false;
    };
    let mut hint = ConnectivityHint::default();
    // SAFETY: `hint` is a writable struct with the documented layout.
    let status = unsafe { query(&raw mut hint) };
    status == 0 && hint.level == LEVEL_NONE
}

fn is_loopback(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

/// Whether a request to `host` should fail without touching the network. Loopback hosts
/// keep working offline.
pub(crate) fn blocks(host: &str, offline: impl FnOnce() -> bool) -> bool {
    !is_loopback(host) && offline()
}

#[cfg(test)]
mod tests {
    use super::blocks;

    #[test]
    fn only_remote_hosts_are_blocked_while_offline() {
        for host in ["api.example.com", "203.0.113.7", "2001:db8::1"] {
            assert!(blocks(host, || true), "{host}");
            assert!(!blocks(host, || false), "{host}");
        }
        for host in ["localhost", "LOCALHOST", "127.0.0.1", "::1", "[::1]"] {
            assert!(!blocks(host, || panic!("loopback never asks")), "{host}");
        }
    }

    #[test]
    fn an_hour_of_attempts_opens_no_connection_while_offline() {
        // One attempt every 30 s from each of eight network widgets.
        let opened = (0..8 * 120)
            .filter(|_| !blocks("api.example.com", || true))
            .count();
        assert_eq!(opened, 0);
    }
}
