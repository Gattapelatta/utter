//! Windows: the pointer, the displays and the island's window.
//!
//! Utter itself shows, hides, moves the island and lets clicks through it. tao 0.37 must not be
//! asked: any change of its window flags (also "ignore cursor events") hides a window it did not
//! show itself, and shows one it did with `SW_SHOW`, which may take the focus — its no-focus mark
//! goes right after the window is made (`window_state.rs`, `apply_diff`).

use super::island_rules::{
    display_key, floating_origin, foreground_fullscreen, point_in_window, px, text_percent, wanted_ex_style, with_text,
    Foreground, PxRect, WINDOW,
};
use super::overlay_rest::RestFacts;
use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::core::BOOL;
use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, HDC, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, DESKTOP_READOBJECTS, UOI_NAME,
};
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Shell::{
    SHQueryUserNotificationState, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetCursorPos, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId,
    IsWindowVisible, SetWindowLongW, SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE, HWND_TOPMOST,
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SW_HIDE,
    SW_SHOWNOACTIVATE, WS_CAPTION,
};

/// A display, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub id: isize,
    pub bounds: PxRect,
    /// Without the taskbar.
    pub work: PxRect,
    /// Pixels per point of the island: the display's scale and Windows' «Text size» together.
    pub scale: f64,
}

fn rect(r: RECT) -> PxRect {
    PxRect { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
}

fn warn(what: &str) {
    tracing::warn!("{what}: {}", std::io::Error::last_os_error());
}

/// Windows' build number. (`GetVersionEx` tells programs what they were made for, not what runs.)
pub fn build_number() -> Option<u32> {
    let mut info =
        OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: an info that can be written and knows its own size.
    (unsafe { RtlGetVersion(&mut info) } == 0).then_some(info.dwBuildNumber)
}

// ---------- The pointer and the displays ----------

/// The pointer in physical pixels. `None` on another desktop (locked, a UAC question).
pub fn cursor() -> Option<(i32, i32)> {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: a point that can be written.
    (unsafe { GetCursorPos(&mut p) } != 0).then_some((p.x, p.y))
}

/// Windows' «Text size» in percent, as the island's page measures it (see `text_percent`).
static TEXT: AtomicU32 = AtomicU32::new(100);

/// The page has this many pixels per point. Returns whether «Text size» is another one now.
pub fn set_page_scale(hwnd: isize, page: f64) -> bool {
    // SAFETY: any handle may be asked about; 0 when the window is gone.
    let dpi = unsafe { GetDpiForWindow(hwnd as HWND) };
    let text = text_percent(page, f64::from(dpi) / 96.0);
    let changed = TEXT.swap(text, Ordering::SeqCst) != text;
    if changed {
        tracing::info!(text, page, dpi, "text size");
    }
    changed
}

/// Where the island's window is and what its size comes from, for the diagnostics.
pub fn island_facts(hwnd: isize) -> String {
    // SAFETY: any handle may be asked about; 0 when the window is gone.
    let dpi = unsafe { GetDpiForWindow(hwnd as HWND) };
    let text = TEXT.load(Ordering::SeqCst);
    format!("{:?}, dpi {dpi}, text {text} %, visible {}", window_rect(hwnd as HWND), visible(hwnd))
}

/// Every display there is.
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn add(id: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the whole enumeration.
        unsafe { (*(list as *mut Vec<HMONITOR>)).push(id) };
        1
    }
    let mut found: Vec<HMONITOR> = Vec::new();
    // SAFETY: calls `add` on this thread before it returns, with the vector as its data.
    unsafe { EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), Some(add), &mut found as *mut _ as LPARAM) };
    found.into_iter().filter_map(monitor).collect()
}

/// The display at (or nearest to) this point.
pub fn monitor_at(point: (i32, i32)) -> Option<Monitor> {
    // SAFETY: plain values; "nearest" always finds a display while there is one.
    monitor(unsafe { MonitorFromPoint(POINT { x: point.0, y: point.1 }, MONITOR_DEFAULTTONEAREST) })
}

fn monitor(id: HMONITOR) -> Option<Monitor> {
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: any display may be asked about, and an info that can be written and knows its own size.
    if unsafe { GetMonitorInfoW(id, &mut info) } == 0 {
        return None;
    }
    let (mut dpi, mut dpi_y) = (0u32, 0u32);
    // SAFETY: the same display and two numbers that can be written.
    let ok = unsafe { GetDpiForMonitor(id, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y) } == 0;
    let display = if ok && dpi > 0 { f64::from(dpi) / 96.0 } else { 1.0 };
    let scale = with_text(display, TEXT.load(Ordering::SeqCst));
    Some(Monitor { id: id as isize, bounds: rect(info.rcMonitor), work: rect(info.rcWork), scale })
}

// ---------- The island's window (on the main thread, which owns it) ----------

fn window_rect(hwnd: HWND) -> Option<PxRect> {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: any handle may be asked about; the rectangle can be written.
    (unsafe { GetWindowRect(hwnd, &mut r) } != 0).then(|| rect(r))
}

/// The pointer in the window's own points. Safe off the main thread.
pub fn pointer_in(hwnd: isize) -> Option<(f64, f64)> {
    let window = hwnd as HWND;
    let origin = window_rect(window)?;
    // SAFETY: any handle may be asked about; 0 when the window is gone.
    let dpi = unsafe { GetDpiForWindow(window) };
    (dpi > 0).then_some(())?;
    let scale = with_text(f64::from(dpi) / 96.0, TEXT.load(Ordering::SeqCst));
    Some(point_in_window(cursor()?, (origin.x, origin.y), scale))
}

/// Puts the window above all others without making it active.
fn raise(hwnd: HWND, more: u32) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | more;
    // SAFETY: Utter's own window; only its order (and frame) changes.
    if unsafe { SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags) } == 0 {
        warn("overlay not raised");
    }
}

/// The styles of a window that never takes the focus; clicks go through it until asked otherwise.
pub fn configure(hwnd: isize) {
    keep_on_top(hwnd, true);
}

/// Puts back what is missing of the island's styles: after sleep or a restart of Explorer it may
/// lie under other windows. With nothing missing it does nothing: other programs may be on top too.
pub fn keep_on_top(hwnd: isize, click_through: bool) {
    let window = hwnd as HWND;
    // SAFETY: Utter's own window.
    let current = unsafe { GetWindowLongW(window, GWL_EXSTYLE) } as u32;
    let wanted = wanted_ex_style(current, click_through);
    if wanted == current {
        return;
    }
    // "On top" is not a style to write: `raise` sets it.
    // SAFETY: Utter's own window; `raise` then applies the new styles.
    unsafe { SetWindowLongW(window, GWL_EXSTYLE, wanted as i32) };
    raise(window, SWP_FRAMECHANGED);
}

pub fn show(hwnd: isize) {
    // SAFETY: Utter's own window; it does not become active.
    unsafe { ShowWindow(hwnd as HWND, SW_SHOWNOACTIVATE) };
    raise(hwnd as HWND, 0);
}

pub fn hide(hwnd: isize) {
    // SAFETY: Utter's own window.
    unsafe { ShowWindow(hwnd as HWND, SW_HIDE) };
}

pub fn visible(hwnd: isize) -> bool {
    // SAFETY: any handle may be asked about.
    unsafe { IsWindowVisible(hwnd as HWND) != 0 }
}

/// Moves the window to its place on this display and gives it the size it has there. Returns
/// where it is in the end.
pub fn place(hwnd: isize, monitor: &Monitor) -> Option<PxRect> {
    let window = hwnd as HWND;
    let (x, y) = floating_origin(monitor.work, monitor.scale);
    let want = PxRect { x, y, w: px(WINDOW.0, monitor.scale), h: px(WINDOW.1, monitor.scale) };
    // Twice at most: coming to a display with another scale, the window is resized on the way.
    for _ in 0..2 {
        // SAFETY: Utter's own window; its order and activity stay as they are.
        let ok = unsafe {
            SetWindowPos(window, std::ptr::null_mut(), want.x, want.y, want.w, want.h, SWP_NOZORDER | SWP_NOACTIVATE)
        };
        if ok == 0 {
            warn("overlay not placed");
        }
        if window_rect(window) == Some(want) {
            break;
        }
    }
    window_rect(window)
}

// ---------- Whether the island rests on screen ----------

/// The window the user is in, if any.
fn foreground() -> Option<Foreground> {
    // SAFETY: no arguments; null when no window is active.
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() {
        return None;
    }
    let mut class = [0u16; 256];
    // SAFETY: a buffer that can be written; its length is passed along.
    let len = unsafe { GetClassNameW(window, class.as_mut_ptr(), class.len() as i32) }.max(0) as usize;
    let mut pid = 0u32;
    // SAFETY: any handle may be asked about; `pid` can be written.
    let style = unsafe {
        GetWindowThreadProcessId(window, &mut pid);
        GetWindowLongW(window, GWL_STYLE) as u32
    };
    Some(Foreground {
        rect: window_rect(window)?,
        class: String::from_utf16_lossy(&class[..len]),
        caption: style & WS_CAPTION == WS_CAPTION,
        own: pid == std::process::id(),
    })
}

/// A game in exclusive full screen, or a presentation. (`QUNS_BUSY` also comes without any.)
fn game_or_slides() -> bool {
    let mut state = 0;
    // SAFETY: a number that can be written.
    let ok = unsafe { SHQueryUserNotificationState(&mut state) } == 0;
    ok && (state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE)
}

/// The lock screen and UAC questions are on a desktop of their own, not on `Default`.
fn locked() -> bool {
    // SAFETY: plain values; null when this process may not open the desktop.
    let desktop = unsafe { OpenInputDesktop(0, 0, DESKTOP_READOBJECTS) };
    if desktop.is_null() {
        return true;
    }
    let mut name = [0u16; 64];
    let mut needed = 0u32;
    // SAFETY: an open desktop and a buffer that can be written; its size in bytes is passed
    // along. The desktop is closed once, here.
    let ok = unsafe {
        let ok = GetUserObjectInformationW(
            desktop.cast(),
            UOI_NAME,
            name.as_mut_ptr().cast(),
            std::mem::size_of_val(&name) as u32,
            &mut needed,
        );
        CloseDesktop(desktop);
        ok
    };
    let name = String::from_utf16_lossy(&name);
    ok == 0 || !name.trim_end_matches('\0').eq_ignore_ascii_case("Default")
}

/// The facts for the display under the pointer.
pub fn probe(enabled: bool) -> RestFacts {
    let locked = locked();
    let Some(m) = cursor().and_then(monitor_at) else {
        // Nowhere to be: the pointer is on another desktop.
        return RestFacts { enabled, locked: true, ..Default::default() };
    };
    let covered = foreground().is_some_and(|f| foreground_fullscreen(&f, m.bounds));
    RestFacts {
        enabled,
        fullscreen: covered || game_or_slides(),
        locked,
        asleep: false,
        display: display_key(m.id, m.work, m.scale),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::island_rules::{LAYERED, NOACTIVATE, TOOLWINDOW, TOPMOST, TRANSPARENT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindowLongW, IsWindowVisible, SetWindowPos,
        GWL_EXSTYLE, HWND_NOTOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_POPUP,
    };

    /// A hidden window of its own, destroyed at the end of the test.
    struct Window(isize);

    impl Window {
        fn new() -> Window {
            let class = crate::agents::win_user::wide("STATIC");
            let null = std::ptr::null_mut();
            // SAFETY: a class Windows always has; no parent, menu, instance or data.
            let hwnd = unsafe {
                CreateWindowExW(0, class.as_ptr(), std::ptr::null(), WS_POPUP, 0, 0, 10, 10, null, null, null, std::ptr::null())
            };
            assert!(!hwnd.is_null());
            Window(hwnd as isize)
        }

        fn ex_style(&self) -> u32 {
            // SAFETY: our own live window.
            unsafe { GetWindowLongW(self.0 as _, GWL_EXSTYLE) as u32 }
        }

        fn visible(&self) -> bool {
            // SAFETY: our own live window.
            unsafe { IsWindowVisible(self.0 as _) != 0 }
        }
    }

    impl Drop for Window {
        fn drop(&mut self) {
            // SAFETY: our own window, made on this thread.
            unsafe { DestroyWindow(self.0 as _) };
        }
    }

    fn foreground() -> isize {
        // SAFETY: no arguments.
        unsafe { GetForegroundWindow() as isize }
    }

    #[test]
    fn a_shown_island_is_on_top_and_takes_no_focus() {
        let before = foreground();
        let w = Window::new();
        configure(w.0);
        assert!(!w.visible(), "configured, not shown");
        show(w.0);
        assert!(w.visible());
        let mine = NOACTIVATE | TOOLWINDOW | TOPMOST;
        assert_eq!(w.ex_style() & mine, mine);
        assert_eq!(foreground(), before);
        hide(w.0);
        assert!(!w.visible());
        assert_eq!(foreground(), before);
    }

    #[test]
    fn a_window_that_lost_its_place_on_top_gets_it_back() {
        let before = foreground();
        let w = Window::new();
        configure(w.0);
        show(w.0);
        // SAFETY: our own live window; only its order changes.
        unsafe { SetWindowPos(w.0 as _, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        assert_eq!(w.ex_style() & TOPMOST, 0);
        keep_on_top(w.0, true);
        assert_eq!(w.ex_style() & TOPMOST, TOPMOST);
        assert_eq!(foreground(), before);
    }

    #[test]
    fn clicks_go_through_or_not_and_the_window_stays_shown() {
        let before = foreground();
        let w = Window::new();
        configure(w.0);
        show(w.0);
        let through = TRANSPARENT | LAYERED;
        for on in [false, true, false] {
            keep_on_top(w.0, on);
            assert_eq!(w.ex_style() & through, if on { through } else { 0 });
            assert!(w.visible());
        }
        assert_eq!(foreground(), before);
    }

    #[test]
    fn placed_in_pixels_of_its_display() {
        let m = monitor_at((0, 0)).expect("a display");
        assert!(m.bounds.w > 0 && m.work.h <= m.bounds.h && m.scale >= 1.0, "{m:?}");
        let w = Window::new();
        let rect = place(w.0, &m).expect("placed");
        assert_eq!((rect.x, rect.y), floating_origin(m.work, m.scale));
        assert_eq!((rect.w, rect.h), ((440.0 * m.scale).round() as i32, (230.0 * m.scale).round() as i32));
    }

    #[test]
    fn the_pointer_is_found_relative_to_the_window() {
        let w = Window::new();
        let m = monitor_at((0, 0)).expect("a display");
        let rect = place(w.0, &m).expect("placed");
        let (cursor, point) = (cursor().expect("a pointer"), pointer_in(w.0).expect("a point"));
        // SAFETY: our own live window.
        let scale = f64::from(unsafe { GetDpiForWindow(w.0 as _) }) / 96.0;
        assert_eq!(point, point_in_window(cursor, (rect.x, rect.y), scale));
        assert_eq!(pointer_in(0), None, "no window, no point");
    }

    #[test]
    fn the_islands_facts_for_the_diagnostics() {
        let w = Window::new();
        let facts = island_facts(w.0);
        for part in ["PxRect", ", dpi ", ", text 100 %, visible false"] {
            assert!(facts.contains(part), "{part}: {facts}");
        }
        show(w.0);
        assert!(island_facts(w.0).ends_with("visible true"));
    }

    #[test]
    fn the_desktop_of_this_session_is_not_locked() {
        // GitHub's desktop is open and the tests run in it.
        let f = probe(true);
        assert!(f.enabled && !f.locked && !f.asleep, "{f:?}");
        assert_ne!(f.display, 0);
        assert!(!probe(false).enabled);
    }
}
