//! Named Win32 mutex preventing duplicate dock instances.

use windows_sys::Win32::Foundation::{
    CloseHandle, CompareObjectHandles, DuplicateHandle, ERROR_ALREADY_EXISTS, ERROR_NO_MORE_FILES,
    GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, MUTEX_ALL_ACCESS, OpenMutexW, OpenProcess, PROCESS_DUP_HANDLE,
    PROCESS_QUERY_INFORMATION, SYNCHRONIZATION_SYNCHRONIZE,
};

pub const MUTEX_NAME: &str = r"Local\OpenTaskbar.SingleInstance";
pub const UNINSTALL_CLEANUP_MUTEX_NAME: &str = r"Local\OpenTaskbar.UninstallCleanup";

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
const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;
const STATUS_INFO_LENGTH_MISMATCH: i32 = 0xC000_0004_u32 as i32;
const HANDLE_QUERY_ATTEMPTS: usize = 6;
const HANDLE_QUERY_BYTES: usize = 64 * 1024;
const HANDLE_QUERY_MAX_BYTES: usize = 16 * 1024 * 1024;
const COMMAND_LINE_MAX_BYTES: usize = 128 * 1024;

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
}

#[repr(C)]
struct UnicodeString {
    length: u16,
    maximum_length: u16,
    buffer: *const u16,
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

/// Reads another process's command line. Failure is explicit so a caller that
/// needs to exclude helper modes can fail closed.
pub fn process_command_line(pid: u32) -> Option<String> {
    // SAFETY: the returned process handle is adopted once and closed by `Owned`.
    let process = Owned::new(unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, 0, pid) })?;
    let mut needed = 0;
    // SAFETY: this size query passes no output buffer; `needed` is a valid out pointer.
    let status = unsafe {
        NtQueryInformationProcess(
            process.0,
            PROCESS_COMMAND_LINE_INFORMATION,
            std::ptr::null_mut(),
            0,
            &raw mut needed,
        )
    };
    if status != STATUS_INFO_LENGTH_MISMATCH
        || (needed as usize) < size_of::<UnicodeString>()
        || (needed as usize) > COMMAND_LINE_MAX_BYTES
    {
        return None;
    }

    let bytes = needed as usize;
    let mut buffer = vec![0_usize; bytes.div_ceil(size_of::<usize>())];
    let capacity = size_of_val(buffer.as_slice());
    let mut written = 0;
    // SAFETY: `buffer` is writable for `capacity` bytes and aligned for the header.
    let status = unsafe {
        NtQueryInformationProcess(
            process.0,
            PROCESS_COMMAND_LINE_INFORMATION,
            buffer.as_mut_ptr().cast(),
            bytes as u32,
            &raw mut written,
        )
    };
    if status < 0 || (written as usize) < size_of::<UnicodeString>() || written as usize > capacity
    {
        return None;
    }

    let header = buffer.as_ptr().cast::<UnicodeString>();
    // SAFETY: a successful query wrote at least the complete header.
    let command_line = unsafe { &*header };
    let length = command_line.length as usize;
    if length == 0
        || !length.is_multiple_of(size_of::<u16>())
        || length > command_line.maximum_length as usize
    {
        return None;
    }
    let base = buffer.as_ptr() as usize;
    let end = base.checked_add(written as usize)?;
    let start = command_line.buffer as usize;
    let text_end = start.checked_add(length)?;
    if start < base.checked_add(size_of::<UnicodeString>())?
        || !start.is_multiple_of(align_of::<u16>())
        || text_end > end
    {
        return None;
    }
    // SAFETY: the returned UTF-16 range was checked to lie inside `buffer`.
    let units =
        unsafe { std::slice::from_raw_parts(command_line.buffer, length / size_of::<u16>()) };
    String::from_utf16(units).ok()
}

struct Owned(HANDLE);

impl Owned {
    fn new(handle: HANDLE) -> Option<Self> {
        (!handle.is_null() && handle != INVALID_HANDLE_VALUE).then(|| Self(handle))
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

/// Other processes that keep the mutex `name` alive, limited to executables
/// whose file name satisfies `candidate`. `None` means the process list or a
/// matching process could not be inspected completely, so callers must not
/// treat the returned set as exhaustive.
pub fn holders(name: &str, candidate: impl Fn(&str) -> bool) -> Option<Vec<u32>> {
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: null-terminated mutex name; the returned handle is adopted once.
    let mutex = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, wide.as_ptr()) };
    let mutex = Owned::new(mutex)?;
    // SAFETY: takes no pointers; the returned snapshot is adopted once.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    let snapshot = Owned::new(snapshot)?;
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = Vec::new();
    // SAFETY: live snapshot and an entry with its size set.
    if unsafe { Process32FirstW(snapshot.0, &raw mut entry) } == 0 {
        // SAFETY: GetLastError reads the current thread's error state.
        let error = unsafe { GetLastError() };
        return (error == ERROR_NO_MORE_FILES).then_some(found);
    }
    loop {
        let pid = entry.th32ProcessID;
        let len = entry
            .szExeFile
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(entry.szExeFile.len());
        if pid != std::process::id()
            && candidate(&String::from_utf16_lossy(&entry.szExeFile[..len]))
            && holds(pid, &mutex)?
        {
            found.push(pid);
        }
        // SAFETY: as for `Process32FirstW`.
        if unsafe { Process32NextW(snapshot.0, &raw mut entry) } == 0 {
            // SAFETY: GetLastError reads the current thread's error state.
            let error = unsafe { GetLastError() };
            return (error == ERROR_NO_MORE_FILES).then_some(found);
        }
    }
}

fn holds(pid: u32, mutex: &Owned) -> Option<bool> {
    // SAFETY: takes no pointers; the returned handle is adopted once.
    let process = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_DUP_HANDLE, 0, pid) };
    let process = Owned::new(process)?;
    let handles = full_access_handles(&process)?;
    for value in handles {
        let mut copy = std::ptr::null_mut();
        // SAFETY: both process handles are live and `copy` is a valid out pointer.
        // A handle closed in the meantime only makes the call fail.
        if unsafe {
            DuplicateHandle(
                process.0,
                value,
                GetCurrentProcess(),
                &raw mut copy,
                SYNCHRONIZATION_SYNCHRONIZE,
                0,
                0,
            )
        } == 0
        {
            return None;
        }
        let copy = Owned::new(copy)?;
        // SAFETY: compares two live handles of this process.
        if unsafe { CompareObjectHandles(copy.0, mutex.0) } != 0 {
            return Some(true);
        }
    }
    Some(false)
}

/// Handles of `process` opened with the access `CreateMutexW` grants.
fn full_access_handles(process: &Owned) -> Option<Vec<HANDLE>> {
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
            bytes = (written as usize).max(capacity).checked_mul(2)?;
            if bytes > HANDLE_QUERY_MAX_BYTES {
                return None;
            }
            continue;
        }
        if status < 0 || capacity < size_of::<HandleListHeader>() {
            return None;
        }
        let header = buffer.as_ptr().cast::<HandleListHeader>();
        // SAFETY: the successful query wrote the header and `count` entries after
        // it; `written` and the allocated buffer both bound the returned count.
        let count = unsafe { (*header).count };
        let entries_bytes = count.checked_mul(size_of::<HandleEntry>())?;
        let required = size_of::<HandleListHeader>().checked_add(entries_bytes)?;
        if required > capacity || required > written as usize {
            return None;
        }
        // SAFETY: `required` fits in the successful query's written buffer.
        let entries =
            unsafe { std::slice::from_raw_parts(header.add(1).cast::<HandleEntry>(), count) };
        return Some(
            entries
                .iter()
                .filter(|entry| entry.granted_access == MUTEX_ALL_ACCESS)
                .map(|entry| entry.value)
                .collect(),
        );
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{HANDLE, HandleEntry};

    #[test]
    fn process_handle_entry_matches_the_windows_abi_on_each_pointer_width() {
        let expected_size = if size_of::<usize>() == 8 { 40 } else { 24 };
        let expected_access_offset = size_of::<HANDLE>() + 2 * size_of::<usize>();

        assert_eq!(size_of::<HandleEntry>(), expected_size);
        assert_eq!(
            std::mem::offset_of!(HandleEntry, granted_access),
            expected_access_offset
        );
    }
}
