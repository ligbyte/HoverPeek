#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl PixelRect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }

    pub fn width(self) -> i32 {
        self.right - self.left
    }

    pub fn height(self) -> i32 {
        self.bottom - self.top
    }

    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

/// Gap between the cursor and the preview window, in logical pixels.
pub const CURSOR_GAP: i32 = 20;

/// Place the preview so it stays inside the work area and does not cover the cursor.
pub fn compute(
    cursor_x: i32,
    cursor_y: i32,
    mut width: i32,
    mut height: i32,
    work: PixelRect,
    center: bool,
    dpi_scale: f64,
) -> PixelRect {
    width = width.min(work.width());
    height = height.min(work.height());

    let (mut left, mut top) = if center {
        (
            work.left + (work.width() - width) / 2,
            work.top + (work.height() - height) / 2,
        )
    } else {
        let gap = (CURSOR_GAP as f64 * dpi_scale).round() as i32;
        let right_space = work.right - (cursor_x + gap);
        let left_space = (cursor_x - gap) - work.left;
        let left = if right_space >= width {
            cursor_x + gap
        } else if left_space >= width {
            cursor_x - gap - width
        } else if right_space >= left_space {
            work.right - width
        } else {
            work.left
        };
        let mut top = cursor_y - gap;
        if top + height > work.bottom {
            top = work.bottom - height;
        }
        (left, top)
    };

    left = left.clamp(work.left, work.right - width);
    top = top.clamp(work.top, work.bottom - height);
    PixelRect::new(left, top, left + width, top + height)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work() -> PixelRect {
        PixelRect::new(0, 0, 1920, 1040)
    }

    #[test]
    fn center_mode_centers_window() {
        let result = compute(100, 100, 800, 600, work(), true, 1.0);
        assert_eq!(result, PixelRect::new(560, 220, 1360, 820));
    }

    #[test]
    fn cursor_mode_with_room_places_window_to_the_right() {
        let result = compute(100, 100, 300, 200, work(), false, 1.0);
        assert_eq!(result.left, 120);
    }

    #[test]
    fn cursor_near_right_edge_places_window_on_the_left() {
        let cursor_x = 1900;
        let result = compute(cursor_x, 500, 300, 200, work(), false, 1.0);
        assert!(result.right <= cursor_x - CURSOR_GAP);
    }

    #[test]
    fn cursor_near_bottom_aligns_to_work_area_bottom() {
        let result = compute(500, 1030, 300, 200, work(), false, 1.0);
        assert_eq!(result.bottom, work().bottom);
    }

    #[test]
    fn window_larger_than_work_area_is_clamped() {
        let result = compute(500, 500, 3000, 2000, work(), false, 1.0);
        assert_eq!(result, work());
    }

    #[test]
    fn cursor_mode_does_not_cover_the_cursor() {
        for (x, y) in [(500, 500), (1500, 500)] {
            let result = compute(x, y, 300, 200, work(), false, 1.0);
            assert!(!result.contains(x, y));
        }
    }

    #[test]
    fn high_dpi_scales_the_cursor_gap() {
        let result = compute(100, 100, 300, 200, work(), false, 1.5);
        assert_eq!(result.left, 130);
    }
}
