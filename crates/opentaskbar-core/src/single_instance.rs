//! Named Win32 mutex preventing duplicate dock instances.

use windows_sys::Win32::Foundation::{
    CloseHandle, CompareObjectHandles, DuplicateHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE,
    INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, MUTEX_ALL_ACCESS, OpenMutexW, OpenProcess, PROCESS_DUP_HANDLE,
    PROCESS_QUERY_INFORMATION, SYNCHRONIZATION_SYNCHRONIZE,
};

pub const MUTEX_NAME: &str = r"Local\OpenTaskbar.SingleInstance";

pub struct SingleInstance(HANDLE);

impl SingleInstance {
    pub fn acquire(name: &str) -> Option<Self> {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: null-terminated mutex name; handle is closed in Drop.
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 1, wide.as_ptr());
            if handle.is_null() {
                return None;
            }
            if GetLastError() == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                return None;
            }
            Some(Self(handle))
        }
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        // SAFETY: owned mutex handle closed once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// `ProcessHandleInformation` of `NtQueryInformationProcess`.
const PROCESS_HANDLE_INFORMATION: u32 = 51;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;
/// Growth attempts and starting size of the handle list. Handles can be opened
/// between two queries, so the reported size is only a hint.
const HANDLE_QUERY_ATTEMPTS: usize = 6;
const HANDLE_QUERY_BYTES: usize = 64 * 1024;

#[repr(C)]
struct HandleListHeader {
    count: usize,
    reserved: usize,
}

#[repr(C)]
struct HandleEntry {
    value: HANDLE,
    handle_count: usize,
    pointer_count: usize,
    granted_access: u32,
    object_type: u32,
    attributes: u32,
    reserved: u32,
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationProcess(
        process: HANDLE,
        class: u32,
        buffer: *mut core::ffi::c_void,
        length: u32,
        written: *mut u32,
    ) -> i32;
}

struct Owned(HANDLE);

impl Owned {
    fn new(handle: HANDLE) -> Option<Self> {
        (!handle.is_null() && handle != INVALID_HANDLE_VALUE).then_some(Self(handle))
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: owned handle closed once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Other processes that keep the mutex `name` alive, limited to executables whose
/// file name satisfies `candidate`. The mutex object itself is compared, so an
/// `OpenTaskbar` process in another mode or session is never reported.
/// Processes this user may not inspect are left out.
pub fn holders(name: &str, candidate: impl Fn(&str) -> bool) -> Vec<u32> {
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: null-terminated mutex name; the returned handle is adopted once.
    let mutex = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, wide.as_ptr()) };
    let Some(mutex) = Owned::new(mutex) else {
        return Vec::new();
    };
    // SAFETY: takes no pointers; the returned snapshot is adopted once.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    let Some(snapshot) = Owned::new(snapshot) else {
        return Vec::new();
    };
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = Vec::new();
    // SAFETY: live snapshot and an entry with its size set.
    let mut more = unsafe { Process32FirstW(snapshot.0, &raw mut entry) } != 0;
    while more {
        let pid = entry.th32ProcessID;
        let len = entry
            .szExeFile
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(entry.szExeFile.len());
        if pid != std::process::id()
            && candidate(&String::from_utf16_lossy(&entry.szExeFile[..len]))
            && holds(pid, &mutex)
        {
            found.push(pid);
        }
        // SAFETY: as for `Process32FirstW`.
        more = unsafe { Process32NextW(snapshot.0, &raw mut entry) } != 0;
    }
    found
}

fn holds(pid: u32, mutex: &Owned) -> bool {
    // SAFETY: takes no pointers; the returned handle is adopted once.
    let process = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_DUP_HANDLE, 0, pid) };
    let Some(process) = Owned::new(process) else {
        return false;
    };
    full_access_handles(&process).into_iter().any(|value| {
        let mut copy = std::ptr::null_mut();
        // SAFETY: both process handles are live and `copy` is a valid out pointer.
        // A handle closed in the meantime only makes the call fail.
        let copied = unsafe {
            DuplicateHandle(
                process.0,
                value,
                GetCurrentProcess(),
                &raw mut copy,
                SYNCHRONIZATION_SYNCHRONIZE,
                0,
                0,
            )
        } != 0;
        let Some(copy) = copied.then(|| Owned::new(copy)).flatten() else {
            return false;
        };
        // SAFETY: compares two live handles of this process.
        unsafe { CompareObjectHandles(copy.0, mutex.0) != 0 }
    })
}

/// Handles of `process` opened with the access `CreateMutexW` grants. The filter
/// keeps files and pipes out, whose duplicates can block when they are closed.
fn full_access_handles(process: &Owned) -> Vec<HANDLE> {
    let mut bytes = HANDLE_QUERY_BYTES;
    for _ in 0..HANDLE_QUERY_ATTEMPTS {
        // `usize` elements give the list its pointer alignment.
        let mut buffer = vec![0_usize; bytes.div_ceil(size_of::<usize>())];
        let capacity = size_of_val(buffer.as_slice());
        let mut written = 0;
        // SAFETY: `buffer` is writable for `capacity` bytes.
        let status = unsafe {
            NtQueryInformationProcess(
                process.0,
                PROCESS_HANDLE_INFORMATION,
                buffer.as_mut_ptr().cast(),
                capacity as u32,
                &raw mut written,
            )
        };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            bytes = (written as usize).max(capacity) * 2;
            continue;
        }
        if status < 0 {
            return Vec::new();
        }
        let header = buffer.as_ptr().cast::<HandleListHeader>();
        // SAFETY: the successful query wrote the header and `count` entries after
        // it; the count is also bounded by what fits into the buffer.
        let entries = unsafe {
            let fits = (capacity - size_of::<HandleListHeader>()) / size_of::<HandleEntry>();
            std::slice::from_raw_parts(
                header.add(1).cast::<HandleEntry>(),
                (*header).count.min(fits),
            )
        };
        return entries
            .iter()
            .filter(|entry| entry.granted_access == MUTEX_ALL_ACCESS)
            .map(|entry| entry.value)
            .collect();
    }
    Vec::new()
}
