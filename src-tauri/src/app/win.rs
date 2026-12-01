//! Windows: the pointer, the displays and the island's window.
//!
//! Utter itself shows, hides, moves the island and lets clicks through it. tao 0.37 must not be
//! asked: any change of its window flags (also "ignore cursor events") hides a window it did not
//! show itself, and shows one it did with `SW_SHOW`, which may take the focus — its no-focus mark
//! goes right after the window is made (`window_state.rs`, `apply_diff`).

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
    fn the_desktop_of_this_session_is_not_locked() {
        // GitHub's desktop is open and the tests run in it.
        let f = probe(true);
        assert!(f.enabled && !f.locked && !f.asleep, "{f:?}");
        assert_ne!(f.display, 0);
        assert!(!probe(false).enabled);
    }
}
