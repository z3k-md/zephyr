//! Where the bar goes: the arithmetic, apart from the windows and screens it is done to.

/// The bar's width, in CSS pixels.
pub const WIDTH: f64 = 680.0;

/// Moves a `width` x `height` box at `spot` the least needed to sit inside `area`
/// (x, y, width, height). A box taller than the area keeps its top edge on screen.
pub fn clamp_into(
    spot: (i32, i32),
    area: (i32, i32, i32, i32),
    width: i32,
    height: i32,
) -> (i32, i32) {
    let (left, top, area_width, area_height) = area;
    let x = spot.0.clamp(left, (left + area_width - width).max(left));
    let y = spot.1.clamp(top, (top + area_height - height).max(top));
    (x, y)
}

/// Where a dragged bar pulls to when it comes near: its center on the screen's center or
/// thirds across, and on the half or thirds down, plus the spot it opens at by default (top
/// edge a sixth of the way down). Elsewhere it moves freely. `area` is (x, y, width,
/// height) of the screen's work area; returns the snapped top-left.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))]
pub fn snap_position(
    spot: (i32, i32),
    area: (i32, i32, i32, i32),
    width: i32,
    height: i32,
) -> (i32, i32) {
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
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::{clamp_into, snap_position};

    #[test]
    fn a_dragged_bar_snaps_near_center_and_thirds_and_moves_freely_elsewhere() {
        // A 1920x1040 work area and an 850x600 bar.
        let area = (0, 0, 1920, 1040);
        let (w, h) = (850, 600);
        // Within reach of dead center across: x snaps to 535 (center 960).
        assert_eq!(snap_position((550, 100), area, w, h).0, 535);
        // Center down at 2/3 (693): y snaps to 393.
        assert_eq!(snap_position((800, 380), area, w, h), (800, 393));
        // The default spot, top edge at a sixth (173).
        assert_eq!(snap_position((800, 180), area, w, h).1, 173);
        // Far from every line: left alone.
        assert_eq!(snap_position((700, 120), area, w, h), (700, 120));
        // A second screen to the left snaps to its own center.
        assert_eq!(
            snap_position((-1730, 100), (-2560, 0, 2560, 1400), w, h).0,
            -1280 - w / 2
        );
    }

    #[test]
    fn a_dragged_bar_is_pulled_back_on_screen() {
        let area = (0, 0, 1920, 1040);
        assert_eq!(clamp_into((300, 200), area, 680, 400), (300, 200));
        assert_eq!(clamp_into((1700, 900), area, 680, 400), (1240, 640));
        assert_eq!(clamp_into((-50, -20), area, 680, 400), (0, 0));
        // A second monitor to the left, and a bar taller than the screen.
        assert_eq!(
            clamp_into((-3000, 100), (-2560, 0, 2560, 1400), 680, 1600),
            (-2560, 0)
        );
    }
}
