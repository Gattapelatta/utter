//! Windows: which process started which.
//!
//! Like `wire.rs`, this file is also compiled into the `utter-agent` binary (`#[path]`).

use super::wire::Proc;
use std::collections::HashMap;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::Foundation::{FILETIME, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

/// An open process that can only be asked about itself.
pub fn open(pid: i32) -> Option<OwnedHandle> {
    // SAFETY: plain values; a failure is a null handle.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid as u32) };
    // SAFETY: not null, so an open handle nobody else owns.
    (!process.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(process) })
}

/// When the process started (Windows' own count); 0 when it cannot be told.
fn started(pid: i32) -> u64 {
    let Some(process) = open(pid) else { return 0 };
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: a live handle and four times that can be written.
    let ok = unsafe { GetProcessTimes(process.as_raw_handle(), &mut created, &mut exited, &mut kernel, &mut user) };
    if ok == 0 {
        return 0;
    }
    (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime)
}

/// Every process and its parent at this moment.
fn parents() -> HashMap<i32, i32> {
    let mut parents = HashMap::new();
    // SAFETY: plain values; a failure is INVALID_HANDLE_VALUE.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return parents;
    }
    // SAFETY: the call succeeded, so this is an open handle nobody else owns.
    let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
    let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: a live snapshot and an entry that can be written and knows its own size.
    let mut more = unsafe { Process32FirstW(snapshot.as_raw_handle(), &mut entry) } != 0;
    while more {
        parents.insert(entry.th32ProcessID as i32, entry.th32ParentProcessID as i32);
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot.as_raw_handle(), &mut entry) } != 0;
    }
    parents
}

/// Looks processes up in one snapshot; asks for a start time only when a process is looked up.
pub fn finder() -> impl Fn(i32) -> Option<Proc> {
    let parents = parents();
    move |pid| parents.get(&pid).map(|&parent| Proc { pid, parent, started: started(pid) })
}
