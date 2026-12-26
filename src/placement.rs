//! Where the quick panel goes, in physical pixels.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(self) -> i32 {
        self.right - self.left
    }
    pub fn height(self) -> i32 {
        self.bottom - self.top
    }
}

/// Places a panel of `size` beside the taskbar, close to `anchor` (the tray icon),
/// fully inside `work`. `monitor` and `work` together reveal the taskbar edge.
/// Returns the final rectangle, shrunk if the work area is too small.
pub fn place_panel(anchor: Rect, monitor: Rect, work: Rect, size: (i32, i32), margin: i32) -> Rect {
    let w = size.0.min(work.width() - 2 * margin).max(1);
    let h = size.1.min(work.height() - 2 * margin).max(1);
    let clamp = |v: i32, lo: i32, hi: i32| v.clamp(lo, hi.max(lo));
    let centered_x = (anchor.left + anchor.right) / 2 - w / 2;
    let centered_y = (anchor.top + anchor.bottom) / 2 - h / 2;

    let (x, y) = if work.top > monitor.top {
        (centered_x, work.top + margin)
    } else if work.left > monitor.left {
        (work.left + margin, centered_y)
    } else if work.right < monitor.right {
        (work.right - margin - w, centered_y)
    } else {
        // Bottom taskbar, or an auto-hidden one that reserves no space.
        (centered_x, work.bottom - margin - h)
    };
    let left = clamp(x, work.left + margin, work.right - margin - w);
    let top = clamp(y, work.top + margin, work.bottom - margin - h);
    Rect {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn r(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    fn inside(p: Rect, work: Rect) -> bool {
        p.left >= work.left && p.right <= work.right && p.top >= work.top && p.bottom <= work.bottom
    }

    #[test]
    fn bottom_taskbar_keeps_panel_in_the_corner() {
        let work = r(0, 0, 1920, 1032);
        let p = place_panel(
            r(1700, 1040, 1724, 1072),
            r(0, 0, 1920, 1080),
            work,
            (380, 500),
            12,
        );
        assert_eq!(p, r(1522, 520, 1902, 1020));
        assert!(inside(p, work));
    }

    #[test]
    fn other_taskbar_edges() {
        let m = r(0, 0, 1920, 1080);
        assert_eq!(
            place_panel(
                r(1700, 0, 1724, 40),
                m,
                r(0, 48, 1920, 1080),
                (380, 500),
                12
            )
            .top,
            60
        );
        assert_eq!(
            place_panel(r(0, 900, 40, 940), m, r(48, 0, 1920, 1080), (380, 500), 12).left,
            60
        );
        assert_eq!(
            place_panel(
                r(1880, 900, 1920, 940),
                m,
                r(0, 0, 1872, 1080),
                (380, 500),
                12
            )
            .right,
            1860
        );
    }

    #[test]
    fn monitor_with_negative_origin_and_150_percent_scale() {
        let work = r(-2560, 0, 0, 1368);
        let p = place_panel(
            r(-60, 1380, -24, 1416),
            r(-2560, 0, 0, 1440),
            work,
            (570, 750),
            18,
        );
        assert!(inside(p, work));
        assert_eq!((p.right, p.bottom), (-18, 1350));
    }

    #[test]
    fn oversized_panel_shrinks_to_the_work_area() {
        let work = r(0, 0, 800, 552);
        let p = place_panel(
            r(700, 560, 720, 590),
            r(0, 0, 800, 600),
            work,
            (900, 2000),
            12,
        );
        assert_eq!(p, r(12, 12, 788, 540));
    }
}
