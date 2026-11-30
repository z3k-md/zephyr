//! Where the bar goes: the arithmetic, apart from the windows and screens it is done to.
//! Everything is in physical pixels, except what says it is in CSS pixels.

/// The bar's width, in CSS pixels.
const WIDTH: f64 = 680.0;
/// The widest a view may ask the bar to be, in CSS pixels.
const WIDEST: f64 = 1200.0;
/// The shortest and tallest the bar's page may make it, in CSS pixels.
const SHORTEST: f64 = 48.0;
const TALLEST: f64 = 720.0;

/// A rectangle: x, y, width, height.
pub type Area = (i32, i32, i32, i32);

/// A screen, as far as placing the bar goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    /// The whole screen.
    pub bounds: Area,
    /// The part of it a window may cover: without the taskbar, the menu bar or the Dock.
    pub work: Area,
    /// Physical pixels to a CSS pixel.
    pub scale: f64,
}

impl Screen {
    fn contains(&self, point: (f64, f64)) -> bool {
        let (left, top, width, height) = self.bounds;
        point.0 >= left as f64
            && point.0 < left as f64 + width as f64
            && point.1 >= top as f64
            && point.1 < top as f64 + height as f64
    }
}

/// A screen's scale, or 1 when it reports one that can't be.
fn sane(scale: f64) -> f64 {
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

/// Where the bar opens, and how big.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opening {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Where the bar opens: where the user last dragged it (`saved`), pulled fully onto that
/// screen, or centered near the top of the screen with the cursor when there is no such
/// spot or its screen is gone. The cursor is only asked for then. `height` is the bar's
/// own, when it can be read.
pub fn open_at(
    screens: &[Screen],
    saved: Option<(i32, i32)>,
    cursor: impl FnOnce() -> Result<(f64, f64), String>,
    height: Option<u32>,
) -> Result<Opening, String> {
    let on_saved_screen = saved.and_then(|spot| {
        // The screen under the bar's top-left corner, nudged inside it.
        let corner = (spot.0 as f64 + 24.0, spot.1 as f64 + 12.0);
        screens
            .iter()
            .find(|screen| screen.contains(corner))
            .map(|screen| (screen, spot))
    });
    let (screen, spot) = match on_saved_screen {
        Some((screen, spot)) => (screen, Some(spot)),
        None => {
            let cursor = cursor()?;
            let screen = screens
                .iter()
                .find(|screen| screen.contains(cursor))
                .or_else(|| screens.first())
                .ok_or("No monitor is available")?;
            (screen, None)
        }
    };

    let area = screen.work;
    let width = (WIDTH * sane(screen.scale))
        .round()
        .clamp(1.0, area.2 as f64) as u32;
    let height = height.unwrap_or(120).max(48);
    let (x, y) = match spot {
        Some(spot) => clamp_into(spot, area, width as i32, height as i32),
        None => (
            area.0 + ((area.2 - width as i32) / 2).max(0),
            area.1 + area.3 / 6,
        ),
    };
    Ok(Opening {
        x,
        y,
        width,
        height,
    })
}

/// Moves a `width` x `height` box at `spot` the least needed to sit inside `area`. A box
/// taller than the area keeps its top edge on screen.
fn clamp_into(spot: (i32, i32), area: Area, width: i32, height: i32) -> (i32, i32) {
    let (left, top, area_width, area_height) = area;
    let x = spot.0.clamp(left, (left + area_width - width).max(left));
    let y = spot.1.clamp(top, (top + area_height - height).max(top));
    (x, y)
}

/// A new size for the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resize {
    pub width: u32,
    pub height: u32,
    /// How far to move the bar across first, when its width changes, so it stays centered
    /// where it is.
    pub shift: Option<i32>,
}

/// The size of a bar whose page asks for `height`, and maybe `width`, in CSS pixels, on a
/// screen at `scale`. `None` when the bar is that size already.
pub fn resize(current: (u32, u32), scale: f64, height: f64, width: Option<f64>) -> Option<Resize> {
    let scale = sane(scale);
    let css_width = width.unwrap_or(WIDTH).clamp(WIDTH, WIDEST);
    let width = (css_width * scale).round() as u32;
    // The limits are in CSS pixels; clamping after scaling cut a Retina bar off at half height.
    let height = (height.clamp(SHORTEST, TALLEST) * scale).round() as u32;
    // The page reports its height as it lays out, mostly unchanged; a resize then is wasted.
    if current == (width, height) {
        return None;
    }
    let shift = (current.0 != width).then(|| (current.0 as i32 - width as i32) / 2);
    Some(Resize {
        width,
        height,
        shift,
    })
}

/// Where a dragged bar lands when it is dropped near a guide: its center on the screen's
/// center or thirds across, and on the half or thirds down, plus the spot it opens at by
/// default (top edge a sixth of the way down). `None` elsewhere, where it moves freely.
/// `area` is the screen's work area.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn snap(spot: (i32, i32), area: Area, width: i32, height: i32) -> Option<(i32, i32)> {
    let (left, top, area_width, area_height) = area;
    // About 24 px on a 1080p-class screen, scaled with the screen.
    let reach = (area_height / 45).max(12);
    let nearest = |value: i32, targets: &[i32]| {
        targets
            .iter()
            .copied()
            .filter(|target| (value - target).abs() <= reach)
            .min_by_key(|target| (value - target).abs())
            .unwrap_or(value)
    };
    let center_x = spot.0 + width / 2;
    let across = [
        left + area_width / 3,
        left + area_width / 2,
        left + area_width * 2 / 3,
    ];
    let x = nearest(center_x, &across) - width / 2;
    let center_y = spot.1 + height / 2;
    let down = [
        top + area_height / 3,
        top + area_height / 2,
        top + area_height * 2 / 3,
    ];
    let snapped_center = nearest(center_y, &down);
    let y = if snapped_center != center_y {
        snapped_center - height / 2
    } else {
        // The default spot is by the top edge, not the center.
        nearest(spot.1, &[top + area_height / 6])
    };
    ((x, y) != spot).then_some((x, y))
}

/// What the grid's page is sent while the bar is dragged: where the bar would land, or null
/// when it wouldn't snap. Relative to the grid's window, which covers `area`; the page
/// scales the pixels.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn preview(snap: Option<(i32, i32)>, area: Area, width: i32, height: i32) -> serde_json::Value {
    match snap {
        Some((x, y)) => serde_json::json!({
            "x": x - area.0,
            "y": y - area.1,
            "width": width,
            "height": height,
        }),
        None => serde_json::Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1920x1080 screen at the origin, with a 40 px taskbar.
    const MAIN: Screen = Screen {
        bounds: (0, 0, 1920, 1080),
        work: (0, 0, 1920, 1040),
        scale: 1.0,
    };
    /// A 2560x1440 screen to its left, at 150%.
    const LEFT: Screen = Screen {
        bounds: (-2560, 0, 2560, 1440),
        work: (-2560, 0, 2560, 1400),
        scale: 1.5,
    };
    /// A Retina laptop screen to its right, under a menu bar.
    const RETINA: Screen = Screen {
        bounds: (1920, 0, 3024, 1964),
        work: (1920, 74, 3024, 1890),
        scale: 2.0,
    };

    fn at(x: f64, y: f64) -> impl FnOnce() -> Result<(f64, f64), String> {
        move || Ok((x, y))
    }

    fn nowhere() -> Result<(f64, f64), String> {
        Err("no cursor".into())
    }

    fn opening(x: i32, y: i32, width: u32, height: u32) -> Result<Opening, String> {
        Ok(Opening {
            x,
            y,
            width,
            height,
        })
    }

    #[test]
    fn with_no_saved_spot_the_bar_opens_centered_near_the_top_of_the_cursor_s_screen() {
        let screens = [MAIN, LEFT, RETINA];
        let table = [
            (
                "on the main screen",
                at(500.0, 500.0),
                opening(620, 173, 680, 120),
            ),
            (
                "on the left screen, at its scale",
                at(-100.0, 700.0),
                opening(-1790, 233, 1020, 120),
            ),
            (
                "on the right screen, under its menu bar",
                at(1920.0, 0.0),
                opening(2752, 389, 1360, 120),
            ),
            (
                "off every screen: the first one",
                at(9000.0, 9000.0),
                opening(620, 173, 680, 120),
            ),
            (
                "on the main screen's bottom-left pixel",
                at(0.0, 1079.0),
                opening(620, 173, 680, 120),
            ),
        ];
        for (name, cursor, expected) in table {
            assert_eq!(
                open_at(&screens, None, cursor, Some(120)),
                expected,
                "{name}"
            );
        }
    }

    #[test]
    fn a_saved_spot_wins_over_the_cursor_and_is_pulled_fully_onto_its_screen() {
        let screens = [MAIN, LEFT];
        // The cursor is on the main screen throughout, and the bar is 400 px tall.
        let table = [
            (
                "inside its screen: left alone",
                (300, 200),
                opening(300, 200, 680, 400),
            ),
            (
                "hanging off the bottom right",
                (1700, 900),
                opening(1240, 640, 680, 400),
            ),
            (
                "a little off the top left: still that screen's",
                (-10, -5),
                opening(0, 0, 680, 400),
            ),
            (
                "on the other screen, wider at its scale",
                (-2500, 100),
                opening(-2500, 100, 1020, 400),
            ),
            (
                "off the other screen's far side",
                (-2580, 1300),
                opening(-2560, 1000, 1020, 400),
            ),
        ];
        for (name, saved, expected) in table {
            assert_eq!(
                open_at(&screens, Some(saved), at(500.0, 500.0), Some(400)),
                expected,
                "{name}"
            );
        }

        // A bar taller than its screen keeps its top edge on it.
        assert_eq!(
            open_at(&screens, Some((-2500, 100)), nowhere, Some(1600)),
            opening(-2500, 0, 1020, 1600)
        );
    }

    #[test]
    fn a_saved_spot_on_a_screen_that_is_gone_gives_way_to_the_cursor() {
        // Saved on the left screen, which has since been unplugged.
        assert_eq!(
            open_at(&[MAIN], Some((-2000, 300)), at(10.0, 10.0), Some(120)),
            opening(620, 173, 680, 120)
        );
    }

    #[test]
    fn the_cursor_is_only_asked_for_when_no_saved_spot_is_on_a_screen() {
        assert_eq!(
            open_at(&[MAIN], Some((300, 200)), nowhere, Some(120)),
            opening(300, 200, 680, 120)
        );
        assert_eq!(
            open_at(&[MAIN], None, nowhere, Some(120)),
            Err("no cursor".into())
        );
        assert_eq!(
            open_at(&[MAIN], Some((-2000, 300)), nowhere, Some(120)),
            Err("no cursor".into())
        );
        assert_eq!(
            open_at(&[], None, at(10.0, 10.0), Some(120)),
            Err("No monitor is available".into())
        );
    }

    #[test]
    fn the_bar_opens_at_its_css_width_times_the_screen_s_scale() {
        let screen = |scale, work_width| Screen {
            bounds: (0, 0, work_width, 1080),
            work: (0, 0, work_width, 1040),
            scale,
        };
        // Scale, the work area's width, then the bar's width and left edge.
        let table = [
            (1.0, 1920, 680, 620),
            (1.25, 1920, 850, 535),
            (1.5, 2560, 1020, 770),
            (2.0, 3024, 1360, 832),
            // Rounded to a whole pixel.
            (1.1, 1920, 748, 586),
            // A scale that can't be counts as 1.
            (0.0, 1920, 680, 620),
            (-2.0, 1920, 680, 620),
            (f64::NAN, 1920, 680, 620),
            (f64::INFINITY, 1920, 680, 620),
            // A screen narrower than the bar: as wide as the screen, from its left edge.
            (2.0, 1000, 1000, 0),
        ];
        for (scale, work_width, width, x) in table {
            assert_eq!(
                open_at(&[screen(scale, work_width)], None, at(1.0, 1.0), Some(120)),
                opening(x, 173, width, 120),
                "scale {scale} on a {work_width} px screen"
            );
        }
    }

    #[test]
    fn the_bar_opens_at_its_own_height_and_never_shorter_than_its_search_field() {
        for (height, expected) in [
            (Some(300), 300),
            (Some(48), 48),
            (Some(10), 48),
            (None, 120),
        ] {
            assert_eq!(
                open_at(&[MAIN], None, at(1.0, 1.0), height),
                opening(620, 173, 680, expected),
                "height {height:?}"
            );
        }
    }

    #[test]
    fn the_page_s_height_and_width_are_scaled_to_the_screen_and_kept_within_limits() {
        let resized = |width, height, shift| {
            Some(Resize {
                width,
                height,
                shift,
            })
        };
        // The bar's size now, the screen's scale, the height and width the page asks for.
        let table = [
            ("already that size", (680, 120), 1.0, 120.0, None, None),
            (
                "taller",
                (680, 120),
                1.0,
                300.0,
                None,
                resized(680, 300, None),
            ),
            (
                "a fraction of a pixel",
                (680, 120),
                1.0,
                300.4,
                None,
                resized(680, 300, None),
            ),
            (
                "shorter than allowed",
                (680, 120),
                1.0,
                10.0,
                None,
                resized(680, 48, None),
            ),
            (
                "taller than allowed",
                (680, 120),
                1.0,
                5000.0,
                None,
                resized(680, 720, None),
            ),
            (
                "at 125%",
                (850, 150),
                1.25,
                300.0,
                None,
                resized(850, 375, None),
            ),
            // The limits are in CSS pixels: 700 is allowed, and is 1400 on the screen.
            (
                "on Retina",
                (1360, 240),
                2.0,
                700.0,
                None,
                resized(1360, 1400, None),
            ),
            (
                "on Retina, taller than allowed",
                (1360, 240),
                2.0,
                900.0,
                None,
                resized(1360, 1440, None),
            ),
            (
                "on Retina, already that size",
                (1360, 600),
                2.0,
                300.0,
                None,
                None,
            ),
            (
                "a scale that can't be",
                (680, 120),
                0.0,
                300.0,
                None,
                resized(680, 300, None),
            ),
            (
                "no scale at all",
                (680, 120),
                f64::NAN,
                300.0,
                None,
                resized(680, 300, None),
            ),
        ];
        for (name, current, scale, height, width, expected) in table {
            assert_eq!(resize(current, scale, height, width), expected, "{name}");
        }
    }

    #[test]
    fn a_bar_that_changes_width_stays_centered_where_it_is() {
        let resized = |width, height, shift| {
            Some(Resize {
                width,
                height,
                shift: Some(shift),
            })
        };
        // The bar's size now, the screen's scale, the width the page asks for.
        let table = [
            (
                "wider: moved left by half the difference",
                (680, 400),
                1.0,
                Some(900.0),
                resized(900, 400, -110),
            ),
            (
                "back to its own width: moved right again",
                (900, 400),
                1.0,
                None,
                resized(680, 400, 110),
            ),
            (
                "narrower than the bar may be",
                (900, 400),
                1.0,
                Some(300.0),
                resized(680, 400, 110),
            ),
            (
                "wider than the bar may be",
                (680, 400),
                1.0,
                Some(5000.0),
                resized(1200, 400, -260),
            ),
            (
                "on Retina",
                (1360, 800),
                2.0,
                Some(900.0),
                resized(1800, 800, -220),
            ),
            (
                "an odd difference rounds toward where it is",
                (681, 400),
                1.0,
                None,
                resized(680, 400, 0),
            ),
            (
                "moved to a screen at another scale",
                (680, 400),
                1.5,
                None,
                resized(1020, 600, -170),
            ),
        ];
        for (name, current, scale, width, expected) in table {
            assert_eq!(resize(current, scale, 400.0, width), expected, "{name}");
        }
        // The same width: nothing to move, whatever the height does.
        assert_eq!(
            resize((900, 400), 1.0, 500.0, Some(900.0)).and_then(|resize| resize.shift),
            None
        );
    }

    #[test]
    fn a_dragged_bar_snaps_near_center_and_thirds_and_moves_freely_elsewhere() {
        // An 850x600 bar.
        let (w, h) = (850, 600);
        let table = [
            (
                "within reach of dead center across",
                (550, 100),
                MAIN.work,
                Some((535, 100)),
            ),
            (
                "its center two thirds down",
                (800, 380),
                MAIN.work,
                Some((800, 393)),
            ),
            (
                "the default spot, top edge a sixth down",
                (800, 180),
                MAIN.work,
                Some((800, 173)),
            ),
            ("both at once", (540, 170), MAIN.work, Some((535, 173))),
            ("far from every line", (700, 120), MAIN.work, None),
            ("exactly on a line", (535, 173), MAIN.work, None),
            (
                "a second screen snaps to its own center",
                (-1730, 100),
                LEFT.work,
                Some((-1705, 100)),
            ),
        ];
        for (name, spot, area, expected) in table {
            assert_eq!(snap(spot, area, w, h), expected, "{name}");
        }
    }

    #[test]
    fn the_grid_is_shown_where_the_bar_would_land_inside_its_own_window() {
        let (w, h) = (850, 600);
        assert_eq!(
            preview(snap((550, 100), MAIN.work, w, h), MAIN.work, w, h),
            serde_json::json!({ "x": 535, "y": 100, "width": 850, "height": 600 })
        );
        // The grid's window starts where its screen's work area does.
        assert_eq!(
            preview(snap((-1730, 100), LEFT.work, w, h), LEFT.work, w, h),
            serde_json::json!({ "x": 855, "y": 100, "width": 850, "height": 600 })
        );
        assert_eq!(
            preview(snap((2000, 500), RETINA.work, w, h), RETINA.work, w, h),
            serde_json::Value::Null
        );
    }
}
