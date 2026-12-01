//! Windows: who a process runs as, and a pipe only that user can open.
//!
//! Like `wire.rs`, this file is also compiled into the `utter-agent` binary (`#[path]`).

use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use windows_sys::Win32::Foundation::{LocalFree, HANDLE};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{GetTokenInformation, TokenUser, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER};
use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// Memory Windows gave us, returned to it when dropped.
struct Local(*mut c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: the pointer came from a Win32 call that documents LocalFree as its owner's duty,
        // and is freed only here.
        unsafe { LocalFree(self.0) };
    }
}

/// A NUL-terminated UTF-16 string as Windows returns them.
///
/// # Safety
/// `text` must point at a NUL-terminated UTF-16 string.
unsafe fn wide_to_string(text: *const u16) -> String {
    // SAFETY: the caller promises a terminating NUL, so every unit up to it can be read.
    let units = unsafe {
        let len = (0..).take_while(|&i| *text.add(i) != 0).count();
        std::slice::from_raw_parts(text, len)
    };
    String::from_utf16_lossy(units)
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn token_sid(process: HANDLE) -> io::Result<String> {
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: `process` is a live process handle and `token` can be written.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call above succeeded, so this is an open handle nobody else owns.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    // TOKEN_USER and the SID it points at (at most 68 bytes) lie in one buffer, aligned for its pointer.
    let mut buffer = [0u64; 32];
    let mut len = 0u32;
    // SAFETY: the buffer is writable and its size in bytes is passed along.
    let ok = unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            buffer.as_mut_ptr().cast(),
            std::mem::size_of_val(&buffer) as u32,
            &mut len,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut text: *mut u16 = std::ptr::null_mut();
    // SAFETY: the buffer holds a TOKEN_USER whose SID pointer points into the same live buffer.
    let ok = unsafe { ConvertSidToStringSidW((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut text) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let _owner = Local(text.cast());
    // SAFETY: the call above succeeded: a NUL-terminated string, alive until `_owner` is dropped.
    Ok(unsafe { wide_to_string(text) })
}

/// The user this process runs as.
pub fn current_sid() -> io::Result<String> {
    // SAFETY: returns a constant that stands for this process; it needs no closing.
    token_sid(unsafe { GetCurrentProcess() })
}

/// The user another process runs as.
pub fn process_sid(pid: u32) -> io::Result<String> {
    // SAFETY: plain values; a failure is a null handle.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: not null, so an open handle nobody else owns.
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    token_sid(process.as_raw_handle())
}

/// The path with Windows' short names (`IVANPE~1`). Where a disk keeps none, the long ones stay.
pub fn short_path(path: &Path) -> Option<String> {
    let long: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut short = [0u16; 1024];
    // SAFETY: a NUL-terminated path and a buffer that can be written; its length is passed along.
    let len = unsafe { GetShortPathNameW(long.as_ptr(), short.as_mut_ptr(), short.len() as u32) } as usize;
    // 0: an error; not less than the buffer: it did not fit.
    (len > 0 && len < short.len()).then(|| String::from_utf16(&short[..len]).ok()).flatten()
}

/// Full access for one user, nothing for anyone else, nothing inherited.
pub fn pipe_sddl(sid: &str) -> String {
    format!("D:P(A;;GA;;;{sid})")
}

fn descriptor(sddl: &str) -> io::Result<Local> {
    let mut out: *mut c_void = std::ptr::null_mut();
    // SAFETY: a NUL-terminated string and a pointer that can be written; the size is not asked for.
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(sddl).as_ptr(),
            SDDL_REVISION_1,
            &mut out,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Local(out))
}

/// Calls `make` with security attributes that let in only `sid`. They live for the call only:
/// Windows copies them into what it creates.
pub fn with_only<T>(sid: &str, make: impl FnOnce(*mut c_void) -> io::Result<T>) -> io::Result<T> {
    let descriptor = descriptor(&pipe_sddl(sid))?;
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor.0,
        bInheritHandle: 0,
    };
    make((&mut attributes as *mut SECURITY_ATTRIBUTES).cast())
}

/// The access list of an open object, as text.
#[cfg(test)]
pub fn dacl_of(object: &impl std::os::windows::io::AsHandle) -> io::Result<String> {
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
    let mut sd: *mut c_void = std::ptr::null_mut();
    let null = std::ptr::null_mut;
    let handle = object.as_handle();
    // SAFETY: a borrowed, so open, handle; only the descriptor is asked for, and it can be written.
    let error = unsafe {
        GetSecurityInfo(handle.as_raw_handle(), SE_KERNEL_OBJECT, DACL_SECURITY_INFORMATION, null(), null(), std::ptr::null_mut(), std::ptr::null_mut(), &mut sd)
    };
    if error != 0 {
        return Err(io::Error::from_raw_os_error(error as i32));
    }
    sddl_of(&Local(sd))
}

/// The same text as Windows itself writes it (it has short names for some users).
#[cfg(test)]
pub fn normal_sddl(sddl: &str) -> io::Result<String> {
    sddl_of(&descriptor(sddl)?)
}

#[cfg(test)]
fn sddl_of(sd: &Local) -> io::Result<String> {
    use windows_sys::Win32::Security::Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW;
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;
    let mut text: *mut u16 = std::ptr::null_mut();
    // SAFETY: a valid descriptor and a pointer that can be written; the length is not asked for.
    let ok = unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            sd.0,
            SDDL_REVISION_1,
            DACL_SECURITY_INFORMATION,
            &mut text,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let _owner = Local(text.cast());
    // SAFETY: the call above succeeded: a NUL-terminated string, alive until `_owner` is dropped.
    Ok(unsafe { wide_to_string(text) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_the_current_user() {
        assert_eq!(process_sid(std::process::id()).unwrap(), current_sid().unwrap());
    }

    #[test]
    fn a_process_that_is_not_there_is_an_error() {
        assert!(process_sid(u32::MAX).is_err());
    }

    #[test]
    fn short_path_has_no_spaces() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("Ivan Petrov");
        std::fs::create_dir(&home).unwrap();
        let short = short_path(&home).unwrap();
        assert!(!short.contains(' '), "{short}");
        assert_eq!(std::fs::canonicalize(&short).unwrap(), std::fs::canonicalize(&home).unwrap());
        assert_eq!(short_path(&root.path().join("not there")), None);
    }

    #[test]
    fn the_pipe_lets_in_one_user() {
        assert_eq!(pipe_sddl("S-1-5-21-1"), "D:P(A;;GA;;;S-1-5-21-1)");
    }
}
