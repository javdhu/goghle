//! Pure geometry for the virtualized thumbnail grid.
//!
//! Both `view` (to lay out only the visible rows) and `update` (to request and
//! release the matching images) rely on the exact same maths, so the logic lives
//! here as small, testable, side-effect-free functions.

use iced::Size;

/// Default edge length of a square thumbnail tile, in logical pixels.
pub const THUMB: f32 = 172.0;
/// Soft floor so tiles remain usable; no hard upper bound (see app zoom controls).
pub const MIN_THUMB: f32 = 32.0;
/// Upper end of the size *slider* only — actual size may grow past this.
pub const SLIDER_MAX_THUMB: f32 = 640.0;
/// @deprecated alias kept for call sites that still name a "max"; not a hard cap.
pub const MAX_THUMB: f32 = SLIDER_MAX_THUMB;
/// Gap between tiles (and between rows) — enough air for an editorial contact sheet.
pub const GAP: f32 = 8.0;
/// Width of the expanded source sidebar.
pub const SIDEBAR_WIDTH: f32 = 240.0;
/// Height of the floating toolbar row (photos scroll beneath its scrim).
pub const TOOLBAR_HEIGHT: f32 = 60.0;
/// Approximate height of the floating selection shelf.
pub const TRAY_HEIGHT: f32 = 112.0;
/// Top inset of grid content: photos start below the floating toolbar. Shared
/// by the view and the shared-element transition geometry.
pub const CONTENT_TOP_PADDING: f32 = TOOLBAR_HEIGHT + 16.0;
/// Padding around the scrollable grid content.
pub const CONTENT_PADDING: f32 = 20.0;
/// Max thumbnails shown in the filmstrip tray before overflow count.
pub const TRAY_VISIBLE: usize = 12;
/// Approximate width reserved for the scrollbar gutter.
pub const SCROLLBAR: f32 = 14.0;
/// Extra rows kept resident above and below the viewport to hide pop-in.
pub const OVERSCAN_ROWS: usize = 2;

/// Resolved layout of the grid for a given window size and photo count.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridMetrics {
    pub columns: usize,
    pub rows: usize,
    pub cell: f32,
    pub gap: f32,
    pub row_height: f32,
    pub content_height: f32,
    pub content_width: f32,
    pub viewport_height: f32,
}

impl GridMetrics {
    /// Computes the grid layout from the current window size, whether the
    /// sidebar is showing, and the number of photos to display.
    pub fn compute(window: Size, sidebar_visible: bool, count: usize) -> Self {
        Self::compute_with_thumb(window, sidebar_visible, count, THUMB)
    }

    pub fn compute_with_thumb(
        window: Size,
        sidebar_visible: bool,
        count: usize,
        thumb: f32,
    ) -> Self {
        Self::compute_layout(
            window,
            if sidebar_visible { SIDEBAR_WIDTH } else { 0.0 },
            count,
            thumb,
        )
    }

    /// Layout for the given sidebar extent. The toolbar, shelf, and scan pill
    /// all float over the grid now, so only the sidebar affects geometry.
    pub fn compute_layout(window: Size, sidebar_width: f32, count: usize, thumb: f32) -> Self {
        // Unbounded upward; only enforce a tiny floor for layout stability.
        let thumb = thumb.max(MIN_THUMB);
        let sidebar = sidebar_width.max(0.0);
        let grid_width = (window.width - sidebar - 2.0 * CONTENT_PADDING - SCROLLBAR).max(thumb);
        let columns = (((grid_width + GAP) / (thumb + GAP)).floor() as usize).max(1);
        let rows = count.div_ceil(columns);
        let row_height = thumb + GAP;
        let content_height = rows as f32 * row_height;
        let viewport_height = (window.height - 2.0 * CONTENT_PADDING).max(thumb);

        Self {
            columns,
            rows,
            cell: thumb,
            gap: GAP,
            row_height,
            content_height,
            content_width: grid_width,
            viewport_height,
        }
    }

    /// Inclusive `[first, last]` row range that must be laid out for the given
    /// vertical scroll offset, padded by [`OVERSCAN_ROWS`]. Returns `None` when
    /// there is nothing to show.
    pub fn visible_rows(&self, scroll: f32) -> Option<(usize, usize)> {
        if self.rows == 0 {
            return None;
        }

        let scroll = scroll.max(0.0);
        let first_on_screen = (scroll / self.row_height).floor() as usize;
        let rows_on_screen = (self.viewport_height / self.row_height).ceil() as usize + 1;

        let first = first_on_screen.saturating_sub(OVERSCAN_ROWS);
        let last = first_on_screen
            .saturating_add(rows_on_screen)
            .saturating_add(OVERSCAN_ROWS)
            .min(self.rows - 1);

        Some((first, last))
    }

    /// Indices (into the display list) that should be resident for the given
    /// scroll offset, ordered top-to-bottom, left-to-right.
    pub fn visible_indices(&self, scroll: f32, count: usize) -> Vec<usize> {
        let Some((first, last)) = self.visible_rows(scroll) else {
            return Vec::new();
        };

        let mut indices = Vec::new();
        for row in first..=last {
            for column in 0..self.columns {
                let index = row * self.columns + column;
                if index < count {
                    indices.push(index);
                }
            }
        }
        indices
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_scale_with_available_width() {
        let wide = GridMetrics::compute(Size::new(1600.0, 900.0), true, 1000);
        let narrow = GridMetrics::compute(Size::new(700.0, 900.0), true, 1000);
        assert!(wide.columns > narrow.columns);
        assert!(narrow.columns >= 1);
    }

    #[test]
    fn content_height_covers_every_row() {
        let metrics = GridMetrics::compute(Size::new(1200.0, 800.0), false, 100);
        assert_eq!(metrics.rows, 100_usize.div_ceil(metrics.columns));
        assert!((metrics.content_height - metrics.rows as f32 * metrics.row_height).abs() < 0.01);
    }

    #[test]
    fn visible_window_is_bounded_and_scrolls() {
        let metrics = GridMetrics::compute(Size::new(1200.0, 800.0), false, 10_000);
        let top = metrics.visible_indices(0.0, 10_000);
        assert!(!top.is_empty());
        assert!(top[0] == 0);

        let deep_scroll = metrics.row_height * 400.0;
        let deep = metrics.visible_indices(deep_scroll, 10_000);
        assert!(!deep.is_empty());
        // Only a small, bounded slice is ever resident.
        assert!(deep.len() < 400);
        assert!(deep[0] > top[top.len() - 1]);
    }

    #[test]
    fn empty_library_has_no_visible_rows() {
        let metrics = GridMetrics::compute(Size::new(1200.0, 800.0), false, 0);
        assert_eq!(metrics.rows, 0);
        assert!(metrics.visible_rows(0.0).is_none());
        assert!(metrics.visible_indices(0.0, 0).is_empty());
    }

    #[test]
    fn viewport_spans_the_window_under_floating_chrome() {
        let metrics = GridMetrics::compute_with_thumb(Size::new(1200.0, 800.0), false, 100, THUMB);
        assert!((metrics.viewport_height - (800.0 - 2.0 * CONTENT_PADDING)).abs() < 0.01);
        const { assert!(TOOLBAR_HEIGHT < 100.0) };
    }
}
