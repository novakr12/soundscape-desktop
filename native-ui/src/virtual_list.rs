pub const VIRTUALIZE_THRESHOLD: usize = 80;
pub const OVERSCAN_ROWS: usize = 12;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ListScroll {
    pub offset_y: f32,
    pub viewport_h: f32,
}

impl ListScroll {
    pub fn reset(&mut self) {
        self.offset_y = 0.0;
    }

    pub fn update(&mut self, offset_y: f32, viewport_h: f32) {
        if offset_y.is_finite() {
            self.offset_y = offset_y.max(0.0);
        }
        if viewport_h.is_finite() && viewport_h > 0.0 {
            self.viewport_h = viewport_h;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VisibleWindow {
    pub start: usize,
    pub end: usize,
    pub top_spacer: f32,
    pub bottom_spacer: f32,
}

pub fn visible_window(
    total: usize,
    row_stride: f32,
    header_height: f32,
    scroll: ListScroll,
    fallback_viewport_h: f32,
    overscan: usize,
) -> VisibleWindow {
    if total == 0 || row_stride <= 0.0 {
        return VisibleWindow {
            start: 0,
            end: 0,
            top_spacer: 0.0,
            bottom_spacer: 0.0,
        };
    }
    let vh = if scroll.viewport_h > 0.0 {
        scroll.viewport_h
    } else {
        fallback_viewport_h.max(300.0)
    };
    let rel_top = (scroll.offset_y - header_height).max(0.0);
    let rel_bottom = (scroll.offset_y + vh - header_height).max(0.0);
    let first = (rel_top / row_stride).floor() as usize;
    let last = (rel_bottom / row_stride).ceil() as usize;
    let start = first.saturating_sub(overscan).min(total);
    let end = last.saturating_add(overscan).min(total).max(start);
    VisibleWindow {
        start,
        end,
        top_spacer: start as f32 * row_stride,
        bottom_spacer: (total - end) as f32 * row_stride,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_list_returns_zero_window() {
        let win = visible_window(0, 70.0, 0.0, ListScroll::default(), 720.0, OVERSCAN_ROWS);
        assert_eq!(win.start, 0);
        assert_eq!(win.end, 0);
        assert_eq!(win.top_spacer, 0.0);
        assert_eq!(win.bottom_spacer, 0.0);
    }

    #[test]
    fn computes_window_across_top_middle_and_bottom_with_exact_total_height() {
        let total = 10_000;
        let stride = 70.0;

        let top = visible_window(
            total,
            stride,
            170.0,
            ListScroll {
                offset_y: 0.0,
                viewport_h: 700.0,
            },
            720.0,
            12,
        );
        assert_eq!(top.start, 0);
        assert_eq!(top.top_spacer, 0.0);
        assert!(top.end > 0 && top.end < 40);

        let mid = visible_window(
            total,
            stride,
            170.0,
            ListScroll {
                offset_y: 350_170.0,
                viewport_h: 700.0,
            },
            720.0,
            12,
        );
        assert_eq!(mid.start, 5000 - 12);
        assert_eq!(mid.end, 5010 + 12);
        let mid_total = mid.top_spacer + (mid.end - mid.start) as f32 * stride + mid.bottom_spacer;
        assert!((mid_total - total as f32 * stride).abs() < 0.01);

        let bottom = visible_window(
            total,
            stride,
            0.0,
            ListScroll {
                offset_y: total as f32 * stride,
                viewport_h: 700.0,
            },
            720.0,
            12,
        );
        assert_eq!(bottom.end, total);
        assert_eq!(bottom.bottom_spacer, 0.0);
        let bottom_total =
            bottom.top_spacer + (bottom.end - bottom.start) as f32 * stride + bottom.bottom_spacer;
        assert!((bottom_total - total as f32 * stride).abs() < 0.01);
    }
}
