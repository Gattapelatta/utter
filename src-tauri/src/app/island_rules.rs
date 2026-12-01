//! The rules of the floating island (Windows, spec 2026-12-01 §4): plain numbers in, decisions out.
//! Everything that asks Windows itself is in `win.rs`.

#[cfg(test)]
mod tests {
    use super::*;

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
