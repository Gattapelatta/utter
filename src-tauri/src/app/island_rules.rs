//! The rules of the floating island (Windows, spec 2026-12-01 §4): plain numbers in, decisions out.
//! Everything that asks Windows itself is in `win.rs`.

use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

/// The overlay window's size in points (`tauri.conf.json`).
pub const WINDOW: (f64, f64) = (440.0, 230.0);
/// Between the top of the work area and the island, in points.
const GAP: f64 = 8.0;

/// A rectangle in physical pixels of the whole desktop: displays may lie left of the main one or above it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PxRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl PxRect {
    fn covers(&self, other: PxRect) -> bool {
        self.x <= other.x
            && self.y <= other.y
            && self.x + self.w >= other.x + other.w
            && self.y + self.h >= other.y + other.h
    }
}

/// Points as pixels of a display with this scale.
pub fn px(points: f64, scale: f64) -> i32 {
    (points * scale).round() as i32
}

/// Windows' «Text size» in percent (100–225): how much larger the page is than its display's
/// scale makes it. The page measures itself, so the window always fits what it draws.
pub fn text_percent(page: f64, display: f64) -> u32 {
    let percent = (page / display * 100.0).round();
    if percent.is_finite() {
        percent.clamp(100.0, 225.0) as u32
    } else {
        100
    }
}

/// Pixels per point of the page.
pub fn with_text(display: f64, text_percent: u32) -> f64 {
    display * f64::from(text_percent) / 100.0
}

/// Where the overlay window's top left corner goes: centred, just below the top of the display's
/// work area (a taskbar may be there).
pub fn floating_origin(work: PxRect, scale: f64) -> (i32, i32) {
    (work.x + (work.w - px(WINDOW.0, scale)) / 2, work.y + px(GAP, scale))
}

/// A display as [`super::overlay_rest::RestFacts`] names it. A new scale or work area (a moved
/// taskbar) gives another name, so the island is placed again.
pub fn display_key(id: isize, work: PxRect, scale: f64) -> u32 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (id, work, scale.to_bits()).hash(&mut hasher);
    hasher.finish() as u32
}

/// The display the island belongs on: an open island stays where it is until it closes.
pub fn held_display(current: u32, placed: Option<u32>, island_open: bool) -> u32 {
    match placed {
        Some(placed) if island_open => placed,
        _ => current,
    }
}

/// How the pointer opens the island and where the island takes clicks, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerRules {
    /// Where the closed island is hovered: this size, at the top centre of the window.
    pub closed: (f64, f64),
    /// No clicks above this: there a full-screen app of the Mac shows its menu.
    pub top_strip: f64,
    /// How long the pointer must rest on the closed island.
    pub dwell: Duration,
    /// The open island is left this far outside it; `None`: outside the whole window.
    pub open_slack: Option<f64>,
    /// How often the pointer is read at the least while the closed island is on screen.
    pub ears_poll: Duration,
    /// While the island is open: how often to look whether the window must take clicks, between
    /// the looks that decide on hovering. Until it takes them, a click goes to what lies under it.
    /// `None`: pointer moves wake the watcher.
    pub click_poll: Option<Duration>,
    /// Only an island on screen can be hovered.
    pub only_shown: bool,
}

/// The ears beside the notch (≈ 179 pt and two ears of 36, with a little slack).
pub const MAC_POINTER: PointerRules = PointerRules {
    closed: (260.0, 40.0),
    top_strip: 36.0,
    dwell: Duration::ZERO,
    open_slack: None,
    ears_poll: Duration::from_millis(500),
    click_poll: None,
    only_shown: false,
};

/// Windows: the capsule often lies over tabs, so passing over it on the way to one must not open
/// it. Nothing wakes the watcher there (no global mouse hook), so it looks more often.
pub const FLOATING_POINTER: PointerRules = PointerRules {
    closed: (180.0, 36.0),
    top_strip: 0.0,
    // The user 2026-12-01: 0.3 s felt late.
    dwell: Duration::from_millis(150),
    open_slack: Some(8.0),
    ears_poll: Duration::from_millis(50),
    // Windows' timer ticks every 15.6 ms: less than one tick, so it is the next one.
    click_poll: Some(Duration::from_millis(10)),
    only_shown: true,
};

pub fn pointer_rules() -> &'static PointerRules {
    if cfg!(windows) {
        &FLOATING_POINTER
    } else {
        &MAC_POINTER
    }
}

/// How long to sleep when the next full look is `left` away.
pub fn next_look(left: Duration, open: bool, rules: &PointerRules) -> Duration {
    match rules.click_poll {
        Some(poll) if open => left.min(poll),
        _ => left,
    }
}

/// Since when the pointer has been over the island without leaving it.
#[derive(Debug, Default)]
pub struct HoverDwell {
    since: Option<Instant>,
}

impl HoverDwell {
    /// Whether the island counts as hovered: at once while it is `open`, else after `dwell`.
    pub fn update(&mut self, over: bool, open: bool, now: Instant, dwell: Duration) -> bool {
        if !over {
            self.since = None;
            return false;
        }
        let since = *self.since.get_or_insert(now);
        open || now.duration_since(since) >= dwell
    }

    /// How long the pointer must still rest there. `None`: it is not there, or the wait is over.
    pub fn left(&self, now: Instant, dwell: Duration) -> Option<Duration> {
        let left = dwell.checked_sub(now.duration_since(self.since?))?;
        (!left.is_zero()).then_some(left)
    }
}

/// The pointer in the window's own points. Pixels are subtracted first and scaled after that:
/// displays may have different scales.
pub fn point_in_window(cursor: (i32, i32), origin: (i32, i32), scale: f64) -> (f64, f64) {
    (f64::from(cursor.0 - origin.0) / scale, f64::from(cursor.1 - origin.1) / scale)
}

/// The window the user is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Foreground {
    pub rect: PxRect,
    pub class: String,
    /// It has a title bar.
    pub caption: bool,
    /// It is Utter's.
    pub own: bool,
}

/// A film, a game, slides: it covers the whole display and has no title bar (a maximized window
/// has one, even where the taskbar hides itself). The desktop is not an app.
pub fn foreground_fullscreen(f: &Foreground, monitor: PxRect) -> bool {
    let desktop = f.class == "Progman" || f.class == "WorkerW";
    !f.own && !f.caption && !desktop && f.rect.covers(monitor)
}

// Windows' extended window styles (the same numbers as in `windows-sys`, for the tests on the Mac).
pub const TOPMOST: u32 = 0x0000_0008;
pub const TRANSPARENT: u32 = 0x0000_0020;
pub const TOOLWINDOW: u32 = 0x0000_0080;
pub const APPWINDOW: u32 = 0x0004_0000;
pub const LAYERED: u32 = 0x0008_0000;
pub const NOACTIVATE: u32 = 0x0800_0000;

/// The island's styles: on top, never active, not on the taskbar or in Alt+Tab; clicks go through
/// it (`click_through`) or not. Everything else stays as it is.
pub fn wanted_ex_style(current: u32, click_through: bool) -> u32 {
    let through = TRANSPARENT | LAYERED;
    let always = (current & !(APPWINDOW | through)) | NOACTIVATE | TOOLWINDOW | TOPMOST;
    if click_through {
        always | through
    } else {
        always
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn text_size_is_what_the_page_has_beyond_the_display() {
        // «Text size» of Windows: 100–225 %, on top of the display's scale.
        assert_eq!(text_percent(1.0, 1.0), 100);
        assert_eq!(text_percent(1.25, 1.0), 125);
        assert_eq!(text_percent(1.875, 1.5), 125);
        assert_eq!(text_percent(4.5, 2.0), 225);
        // Rounded by the page.
        assert_eq!(text_percent(1.5000000596, 1.5), 100);
        // Between two displays the page may not have the new scale yet; nonsense changes nothing.
        assert_eq!(text_percent(1.0, 1.5), 100);
        assert_eq!(text_percent(9.0, 1.0), 225);
        for (page, display) in [(f64::NAN, 1.0), (1.0, 0.0), (f64::INFINITY, 1.0), (-1.0, 1.0)] {
            assert_eq!(text_percent(page, display), 100, "{page} {display}");
        }
    }

    #[test]
    fn larger_text_makes_the_whole_island_larger_in_the_middle() {
        let work = PxRect { x: 0, y: 0, w: 1024, h: 720 };
        assert_eq!(floating_origin(work, with_text(1.0, 100)), (292, 8));
        assert_eq!(floating_origin(work, with_text(1.0, 125)), (237, 10));
        assert_eq!(px(WINDOW.0, with_text(1.5, 125)), 825);
        // The button's middle is at the same point of the page.
        assert_eq!(point_in_window((237 + 300, 10 + 100), (237, 10), with_text(1.0, 125)), (240.0, 80.0));
    }

    #[test]
    fn an_open_island_looks_for_clicks_more_often_on_windows_only() {
        let ms = Duration::from_millis;
        assert!(next_look(ms(100), true, &FLOATING_POINTER) <= ms(15));
        assert_eq!(next_look(ms(5), true, &FLOATING_POINTER), ms(5));
        assert_eq!(next_look(ms(100), false, &FLOATING_POINTER), ms(100));
        for open in [true, false] {
            assert_eq!(next_look(ms(100), open, &MAC_POINTER), ms(100));
        }
    }

    #[test]
    fn the_island_opens_after_a_rest_of_the_pointer() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let mut d = HoverDwell::default();
        assert!(!d.update(true, false, t, ms(300)));
        assert!(!d.update(true, false, t + ms(299), ms(300)));
        assert!(d.update(true, false, t + ms(300), ms(300)));
        assert!(d.update(true, true, t + ms(310), ms(300)), "an open one does not wait again");
        assert!(!d.update(false, true, t + ms(320), ms(300)), "left: closed at once");
        assert!(!d.update(true, false, t + ms(330), ms(300)), "and counted from the start");
        assert!(!d.update(true, false, t + ms(629), ms(300)));
        assert!(d.update(true, false, t + ms(630), ms(300)));
        assert!(HoverDwell::default().update(true, false, t, ms(0)), "the Mac: at once");
        assert!(HoverDwell::default().update(true, true, t, ms(300)), "over an open card: at once");
    }

    /// The next look is when the wait is over, not at the next regular one (the user 2026-12-01:
    /// the island opened late).
    #[test]
    fn the_wait_ends_on_time() {
        let t = Instant::now();
        let ms = Duration::from_millis;
        let mut d = HoverDwell::default();
        assert_eq!(d.left(t, ms(150)), None, "nobody is there");
        d.update(true, false, t, ms(150));
        assert_eq!(d.left(t, ms(150)), Some(ms(150)));
        assert_eq!(d.left(t + ms(100), ms(150)), Some(ms(50)));
        // Over: no reason to look at once again and again.
        assert_eq!(d.left(t + ms(150), ms(150)), None);
        assert_eq!(d.left(t + ms(900), ms(150)), None);
        d.update(false, false, t + ms(901), ms(150));
        assert_eq!(d.left(t + ms(902), ms(150)), None, "left");
        // The Mac does not wait at all.
        let mut mac = HoverDwell::default();
        mac.update(true, false, t, MAC_POINTER.dwell);
        assert_eq!(mac.left(t, MAC_POINTER.dwell), None);
    }

    #[test]
    fn the_pointer_in_points_of_the_window() {
        for (scale, want) in [(1.0, (90.0, 30.0)), (1.25, (72.0, 24.0)), (1.5, (60.0, 20.0)), (2.0, (45.0, 15.0))] {
            assert_eq!(point_in_window((830, 38), (740, 8), scale), want, "{scale}");
        }
        assert_eq!(point_in_window((-1500, -350), (-1555, -390), 1.25), (44.0, 32.0));
    }

    #[test]
    fn each_system_has_its_rules() {
        let ms = Duration::from_millis;
        assert_eq!((MAC_POINTER.closed, MAC_POINTER.top_strip), ((260.0, 40.0), 36.0));
        assert_eq!((MAC_POINTER.dwell, MAC_POINTER.open_slack, MAC_POINTER.ears_poll), (ms(0), None, ms(500)));
        assert_eq!((FLOATING_POINTER.closed, FLOATING_POINTER.top_strip), ((180.0, 36.0), 0.0));
        assert_eq!((FLOATING_POINTER.dwell, FLOATING_POINTER.open_slack, FLOATING_POINTER.ears_poll), (ms(150), Some(8.0), ms(50)));
        assert_eq!((MAC_POINTER.only_shown, FLOATING_POINTER.only_shown), (false, true));
        assert_eq!(pointer_rules(), if cfg!(windows) { &FLOATING_POINTER } else { &MAC_POINTER });
    }

    const FULL_HD: PxRect = PxRect { x: 0, y: 0, w: 1920, h: 1080 };

    #[test]
    fn the_window_is_the_size_the_config_says() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        let overlay = conf["app"]["windows"].as_array().unwrap().iter().find(|w| w["label"] == "overlay").unwrap();
        assert_eq!((overlay["width"].as_f64(), overlay["height"].as_f64()), (Some(WINDOW.0), Some(WINDOW.1)));
    }

    #[test]
    fn floats_8_points_below_the_top_of_the_work_area() {
        assert_eq!(floating_origin(PxRect { x: 0, y: 0, w: 1920, h: 1040 }, 1.0), (740, 8));
        assert_eq!(floating_origin(PxRect { x: 0, y: 0, w: 1920, h: 1020 }, 1.5), (630, 12));
        // The taskbar is at the top.
        assert_eq!(floating_origin(PxRect { x: 0, y: 48, w: 1920, h: 1032 }, 1.0), (740, 56));
        // A display to the left of the main one and above it.
        assert_eq!(floating_origin(PxRect { x: -2560, y: -400, w: 2560, h: 1400 }, 1.25), (-1555, -390));
    }

    #[test]
    fn an_open_island_closes_before_it_moves() {
        assert_eq!(held_display(2, Some(1), true), 1);
        assert_eq!(held_display(2, Some(1), false), 2);
        assert_eq!(held_display(2, None, true), 2);
    }

    #[test]
    fn a_changed_display_is_another_display() {
        // So a new scale or a moved taskbar places the island again.
        let work = PxRect { x: 0, y: 0, w: 1920, h: 1040 };
        let key = display_key(65537, work, 1.0);
        assert_eq!(display_key(65537, work, 1.0), key);
        assert_ne!(display_key(65539, work, 1.0), key);
        assert_ne!(display_key(65537, work, 1.25), key);
        assert_ne!(display_key(65537, PxRect { y: 48, h: 1032, ..work }, 1.0), key);
        assert_ne!(display_key(65537, PxRect { x: 1, ..work }, 1.0), key);
    }

    fn front(rect: PxRect) -> Foreground {
        Foreground { rect, class: "UnityWndClass".to_string(), caption: false, own: false }
    }

    #[test]
    fn a_window_over_the_whole_display_is_full_screen() {
        assert!(foreground_fullscreen(&front(FULL_HD), FULL_HD));
        assert!(foreground_fullscreen(&front(PxRect { x: -1, y: -1, w: 1922, h: 1082 }, ), FULL_HD));
    }

    #[test]
    fn other_windows_are_not_full_screen() {
        // Maximized with an auto-hidden taskbar: it covers everything too, but has a title bar.
        assert!(!foreground_fullscreen(&Foreground { caption: true, ..front(FULL_HD) }, FULL_HD));
        for desktop in ["Progman", "WorkerW"] {
            assert!(!foreground_fullscreen(&Foreground { class: desktop.to_string(), ..front(FULL_HD) }, FULL_HD));
        }
        assert!(!foreground_fullscreen(&Foreground { own: true, ..front(FULL_HD) }, FULL_HD));
        assert!(!foreground_fullscreen(&front(PxRect { x: 1920, ..FULL_HD }), FULL_HD), "another display");
        assert!(!foreground_fullscreen(&front(PxRect { h: 1032, ..FULL_HD }), FULL_HD), "the work area only");
    }

    #[test]
    fn lost_overlay_styles_are_restored() {
        const FOREIGN: u32 = 0x0010_0000;
        let solid = wanted_ex_style(0, false);
        assert_eq!(solid, NOACTIVATE | TOOLWINDOW | TOPMOST);
        let through = wanted_ex_style(FOREIGN, true);
        assert_eq!(through, FOREIGN | solid | TRANSPARENT | LAYERED);
        assert_eq!(wanted_ex_style(through, true), through, "nothing left to change");
        assert_eq!(wanted_ex_style(through, false), FOREIGN | solid, "and it takes clicks again");
        assert_eq!(wanted_ex_style(APPWINDOW, false), solid, "never on the taskbar");
    }
}
