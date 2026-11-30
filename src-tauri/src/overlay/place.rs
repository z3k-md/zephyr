//! Where an overlay goes: which screen, and the rectangle on it. Nothing here touches a
//! window, so it runs against made-up screens in the tests.

/// A rectangle in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// A screen: its work area, and the scale that turns logical pixels into its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Display {
    pub area: Rect,
    pub scale: f64,
}

/// Which screen an overlay shows on. A window that can't be placed falls back to the
/// pointer's screen, and that to the primary one.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// The one this window is on: a native handle, as captured from the app in front.
    /// Only Windows can tell; `0` is no window.
    Window(isize),
    /// The one the window in front is on now. Only Windows can tell.
    Foreground,
    /// The one the pointer is on.
    Cursor,
}

/// Where on the screen's work area an overlay sits. The number is its gap from the edge, or
/// from both edges in a corner, in logical pixels.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Spot {
    /// Centered along the bottom.
    Bottom(f64),
    /// Centered along the top.
    Top(f64),
    BottomRight(f64),
}

/// What a platform can tell about its screens. `None` is "can't tell".
pub trait Screens {
    fn of_window(&self, window: isize) -> Option<Display>;
    fn of_foreground(&self) -> Option<Display>;
    fn at_cursor(&self) -> Option<Display>;
    fn primary(&self) -> Option<Display>;
}

/// The rectangle for an overlay of `size` logical pixels, or `None` with no screen to put
/// it on.
pub fn place(screens: &impl Screens, on: Screen, size: (f64, f64), at: Spot) -> Option<Rect> {
    let target = match on {
        Screen::Window(0) | Screen::Cursor => None,
        Screen::Window(window) => screens.of_window(window),
        Screen::Foreground => screens.of_foreground(),
    };
    let display = target
        .or_else(|| screens.at_cursor())
        .or_else(|| screens.primary())?;
    Some(frame(display, size, at))
}

fn frame(display: Display, (width, height): (f64, f64), at: Spot) -> Rect {
    // A screen that reports no usable scale is drawn at 1, rather than at no size at all.
    let scale = if display.scale.is_finite() && display.scale > 0.0 {
        display.scale
    } else {
        1.0
    };
    let physical = |logical: f64| (logical * scale) as i32;
    let (width, height) = (physical(width), physical(height));
    let area = display.area;
    let centered = area.x + (area.width - width) / 2;
    let (x, y) = match at {
        Spot::Bottom(gap) => (centered, area.y + area.height - height - physical(gap)),
        Spot::Top(gap) => (centered, area.y + physical(gap)),
        Spot::BottomRight(gap) => (
            area.x + area.width - width - physical(gap),
            area.y + area.height - height - physical(gap),
        ),
    };
    Rect {
        x,
        y,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: usize = 0;
    const MIDDLE: usize = 1;
    const RIGHT: usize = 2;

    /// Three screens side by side: the left one starts left of the origin, the right one is
    /// scaled, and each loses 40 pixels at the bottom to a taskbar.
    fn displays() -> Vec<Display> {
        let display = |x, width, height, scale| Display {
            area: Rect {
                x,
                y: 0,
                width,
                height,
            },
            scale,
        };
        vec![
            display(-1920, 1920, 1040, 1.0),
            display(0, 1920, 1040, 1.0),
            display(1920, 2560, 1400, 1.5),
        ]
    }

    /// A desk of screens, and what the platform would say about each question.
    #[derive(Default)]
    struct Desk {
        displays: Vec<Display>,
        /// Windows the platform can still find, and the screen each is on.
        windows: Vec<(isize, usize)>,
        foreground: Option<isize>,
        cursor: Option<usize>,
        primary: Option<usize>,
    }

    impl Desk {
        fn new() -> Self {
            Self {
                displays: displays(),
                ..Self::default()
            }
        }
    }

    impl Screens for Desk {
        fn of_window(&self, window: isize) -> Option<Display> {
            let (_, at) = self.windows.iter().find(|(known, _)| *known == window)?;
            self.displays.get(*at).copied()
        }

        fn of_foreground(&self) -> Option<Display> {
            self.of_window(self.foreground?)
        }

        fn at_cursor(&self) -> Option<Display> {
            self.displays.get(self.cursor?).copied()
        }

        fn primary(&self) -> Option<Display> {
            self.displays.get(self.primary?).copied()
        }
    }

    const SIZE: (f64, f64) = (400.0, 100.0);

    /// The left edge of a `SIZE` overlay centered on each screen.
    fn centered_on(screen: usize) -> i32 {
        [-1160, 760, 2900][screen]
    }

    fn lands_on(desk: &Desk, on: Screen) -> Option<i32> {
        place(desk, on, SIZE, Spot::Bottom(0.0)).map(|rect| rect.x)
    }

    #[test]
    fn a_window_puts_the_overlay_on_its_own_screen() {
        let desk = Desk {
            windows: vec![(7, RIGHT)],
            cursor: Some(LEFT),
            primary: Some(MIDDLE),
            ..Desk::new()
        };
        assert_eq!(lands_on(&desk, Screen::Window(7)), Some(centered_on(RIGHT)));
    }

    #[test]
    fn the_foreground_window_puts_the_overlay_on_its_screen() {
        let desk = Desk {
            windows: vec![(7, RIGHT), (9, LEFT)],
            foreground: Some(9),
            cursor: Some(RIGHT),
            primary: Some(MIDDLE),
            ..Desk::new()
        };
        assert_eq!(lands_on(&desk, Screen::Foreground), Some(centered_on(LEFT)));
    }

    #[test]
    fn the_cursor_screen_ignores_the_window_in_front() {
        let desk = Desk {
            windows: vec![(9, LEFT)],
            foreground: Some(9),
            cursor: Some(RIGHT),
            primary: Some(MIDDLE),
            ..Desk::new()
        };
        assert_eq!(lands_on(&desk, Screen::Cursor), Some(centered_on(RIGHT)));
    }

    #[test]
    fn a_window_that_cannot_be_placed_falls_back_to_the_cursor_then_the_primary() {
        let gone = Desk {
            windows: vec![(7, RIGHT)],
            cursor: Some(LEFT),
            primary: Some(MIDDLE),
            ..Desk::new()
        };
        // A closed window, no window at all, and nothing in front.
        for on in [Screen::Window(8), Screen::Window(0), Screen::Foreground] {
            assert_eq!(lands_on(&gone, on), Some(centered_on(LEFT)), "{on:?}");
        }

        let no_cursor = Desk {
            cursor: None,
            ..gone
        };
        for on in [Screen::Window(8), Screen::Foreground, Screen::Cursor] {
            assert_eq!(
                lands_on(&no_cursor, on),
                Some(centered_on(MIDDLE)),
                "{on:?}"
            );
        }
    }

    #[test]
    fn no_screen_at_all_places_nothing() {
        let desk = Desk::new();
        for on in [Screen::Window(7), Screen::Foreground, Screen::Cursor] {
            assert_eq!(place(&desk, on, SIZE, Spot::Top(8.0)), None, "{on:?}");
        }
    }

    fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn each_spot_keeps_its_gap_from_the_work_area() {
        let cases = [
            (MIDDLE, Spot::Bottom(64.0), rect(760, 876, 400, 100)),
            (MIDDLE, Spot::Top(24.0), rect(760, 24, 400, 100)),
            (MIDDLE, Spot::BottomRight(24.0), rect(1496, 916, 400, 100)),
            // Left of the origin, the same distances from that screen's own edges.
            (LEFT, Spot::Bottom(64.0), rect(-1160, 876, 400, 100)),
            (LEFT, Spot::BottomRight(24.0), rect(-424, 916, 400, 100)),
            // At 150%, the size and the gap both grow.
            (RIGHT, Spot::Bottom(24.0), rect(2900, 1214, 600, 150)),
            (RIGHT, Spot::Top(24.0), rect(2900, 36, 600, 150)),
            (RIGHT, Spot::BottomRight(24.0), rect(3844, 1214, 600, 150)),
        ];
        for (screen, at, expected) in cases {
            let desk = Desk {
                cursor: Some(screen),
                ..Desk::new()
            };
            assert_eq!(
                place(&desk, Screen::Cursor, SIZE, at),
                Some(expected),
                "{at:?} on screen {screen}"
            );
        }
    }

    #[test]
    fn a_scale_grows_the_overlay_and_a_broken_one_counts_as_one() {
        let cases = [
            (1.0, rect(760, 916, 400, 100)),
            (1.25, rect(710, 885, 500, 125)),
            (2.0, rect(560, 792, 800, 200)),
            (f64::NAN, rect(760, 916, 400, 100)),
            (f64::INFINITY, rect(760, 916, 400, 100)),
            (f64::NEG_INFINITY, rect(760, 916, 400, 100)),
            (0.0, rect(760, 916, 400, 100)),
            (-1.5, rect(760, 916, 400, 100)),
        ];
        for (scale, expected) in cases {
            let mut desk = Desk {
                cursor: Some(MIDDLE),
                ..Desk::new()
            };
            desk.displays[MIDDLE].scale = scale;
            assert_eq!(
                place(&desk, Screen::Cursor, SIZE, Spot::Bottom(24.0)),
                Some(expected),
                "scale {scale}"
            );
        }
    }

    #[test]
    fn a_part_pixel_is_dropped() {
        let mut desk = Desk {
            cursor: Some(MIDDLE),
            ..Desk::new()
        };
        desk.displays[MIDDLE].scale = 1.5;
        // 151.5 by 76.5, 7.5 from the corner.
        assert_eq!(
            place(&desk, Screen::Cursor, (101.0, 51.0), Spot::BottomRight(5.0)),
            Some(rect(1762, 957, 151, 76))
        );
    }
}
