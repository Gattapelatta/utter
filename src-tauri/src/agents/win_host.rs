//! Windows: the windows «Открыть» chooses from, and bringing one forward.

use super::host::WindowInfo;
use super::win_proc;
use std::collections::HashMap;
use std::os::windows::io::AsRawHandle;
use std::time::{Duration, Instant};
use windows_sys::core::BOOL;
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FlashWindowEx, GetForegroundWindow, GetWindow, GetWindowLongW, GetWindowTextLengthW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, SetForegroundWindow, ShowWindowAsync, FLASHWINFO, FLASHW_ALL,
    FLASHW_TIMERNOFG, GWL_EXSTYLE, GW_OWNER, SW_RESTORE, WS_EX_TOOLWINDOW,
};

/// How the window came: in front, or — when Windows did not let it — flashing on the taskbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brought {
    Front,
    Flashed,
}

/// The program's file name (`Code.exe`).
fn exe_name(pid: i32) -> Option<String> {
    let process = win_proc::open(pid)?;
    let mut name = [0u16; 1024];
    let mut len = name.len() as u32;
    // SAFETY: a live handle and a buffer that can be written; its length is passed along.
    let ok = unsafe {
        QueryFullProcessImageNameW(process.as_raw_handle(), PROCESS_NAME_WIN32, name.as_mut_ptr(), &mut len)
    };
    if ok == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&name[..len as usize]);
    path.rsplit('\\').next().filter(|n| !n.is_empty()).map(str::to_string)
}

unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the Vec that `windows` passes to EnumWindows and borrows to nobody else
    // while EnumWindows runs.
    unsafe { (*(list as *mut Vec<HWND>)).push(hwnd) };
    1
}

/// A window as the taskbar shows it: visible, nobody's child or helper, with a title.
fn is_regular(hwnd: HWND) -> bool {
    // SAFETY: any value may be asked about; a window that is gone gives zeros.
    unsafe {
        IsWindowVisible(hwnd) != 0
            && GetWindow(hwnd, GW_OWNER).is_null()
            && GetWindowTextLengthW(hwnd) > 0
            && GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW == 0
    }
}

/// The regular windows of other programs, top to bottom.
pub fn windows() -> Vec<WindowInfo> {
    let mut all: Vec<HWND> = Vec::new();
    // SAFETY: `collect` gets this very Vec, alive and untouched by others until the call returns.
    unsafe { EnumWindows(Some(collect), &mut all as *mut Vec<HWND> as LPARAM) };
    let own = std::process::id();
    let mut names: HashMap<u32, Option<String>> = HashMap::new();
    all.into_iter()
        .filter(|&hwnd| is_regular(hwnd))
        .filter_map(|hwnd| {
            let mut pid = 0u32;
            // SAFETY: as in `is_regular`; `pid` can be written.
            unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
            if pid == 0 || pid == own {
                return None;
            }
            let exe = names.entry(pid).or_insert_with(|| exe_name(pid as i32)).clone()?;
            Some(WindowInfo { hwnd: hwnd as isize, pid: pid as i32, exe })
        })
        .collect()
}

/// How long Windows may take to switch before the window counts as not brought.
const SWITCH: Duration = Duration::from_millis(300);

/// Restores the window and brings it forward; if Windows does not allow that, it flashes on the
/// taskbar until the user comes to it. Waits up to [`SWITCH`]: not for the main thread.
pub fn bring_forward(hwnd: isize) -> Brought {
    let window = hwnd as HWND;
    // SAFETY: a window that is gone makes these calls do nothing. Async: the other program may hang.
    unsafe {
        if IsIconic(window) != 0 {
            ShowWindowAsync(window, SW_RESTORE);
        }
        SetForegroundWindow(window);
    }
    let start = Instant::now();
    loop {
        // SAFETY: no arguments.
        if unsafe { GetForegroundWindow() } == window {
            return Brought::Front;
        }
        if start.elapsed() >= SWITCH {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let flash = FLASHWINFO {
        cbSize: std::mem::size_of::<FLASHWINFO>() as u32,
        hwnd: window,
        dwFlags: FLASHW_ALL | FLASHW_TIMERNOFG,
        uCount: 5,
        dwTimeout: 0,
    };
    // SAFETY: a complete FLASHWINFO that knows its own size.
    unsafe { FlashWindowEx(&flash) };
    Brought::Flashed
}
