//! Placing an image in a window: fitting, zoom steps, scrolling around a point,
//! the initial window size.
use crate::geometry::Point;

/// Placement of content on a canvas: `scale` canvas pixels per content pixel, with
/// the content point `origin` drawn at the canvas point `offset`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub scale: f64,
    pub offset: Point,
    pub origin: Point,
}

impl View {
    /// The same placement for content whose corner is `origin`: a crop, a bounding box.
    pub fn with_origin(self, origin: Point) -> Self {
        Self { origin, ..self }
    }

    /// Canvas point → content point.
    pub fn to_content(self, (x, y): Point) -> Point {
        (
            (x - self.offset.0) / self.scale + self.origin.0,
            (y - self.offset.1) / self.scale + self.origin.1,
        )
    }
}

/// Background around the image in the editor and on the board (dark grey).
pub const CANVAS_BG: (f64, f64, f64) = (0.12, 0.12, 0.12);

/// "Fit" scale (never above 1:1) and offset that centers the content in the area.
pub fn fit_transform(content_w: f64, content_h: f64, view_w: f64, view_h: f64) -> View {
    let scale = (view_w / content_w).min(view_h / content_h).min(1.0);
    View {
        scale,
        offset: (
            (view_w - content_w * scale) / 2.0,
            (view_h - content_h * scale) / 2.0,
        ),
        origin: (0.0, 0.0),
    }
}

/// Share of the screen a new window may take at most. GNOME maximizes a new window
/// that covers about 80% of the work area (`org.gnome.mutter auto-maximize`), so the
/// editor stays well below that and opens at the same size on every monitor.
pub const MAX_INITIAL_SCREEN_SHARE: f64 = 0.6;

/// Initial window size for content of `content` size inside `chrome`, the width and
/// height the window adds around it (bars, border): the content at actual size,
/// capped by `MAX_INITIAL_SCREEN_SHARE` of `screen`.
pub fn initial_window_size(
    content: (i32, i32),
    chrome: (i32, i32),
    screen: Option<(i32, i32)>,
) -> (i32, i32) {
    let (w, h) = (content.0 + chrome.0, content.1 + chrome.1);
    match screen {
        Some((screen_w, screen_h)) => {
            let cap = |side: i32| (f64::from(side) * MAX_INITIAL_SCREEN_SHARE) as i32;
            (w.min(cap(screen_w)), h.min(cap(screen_h)))
        }
        None => (w, h),
    }
}

/// Zoom steps of the editor: round percentages, as in image viewers.
pub const ZOOM_STEPS: &[f64] = &[0.25, 0.33, 0.5, 0.67, 1.0, 1.5, 2.0, 3.0, 4.0];

/// The zoom step after `current` in the given direction; the last step stays.
pub fn next_zoom(current: f64, zoom_in: bool) -> f64 {
    // A step this close to the current zoom is the current one, not the next
    const SAME: f64 = 0.01;
    if zoom_in {
        ZOOM_STEPS
            .iter()
            .copied()
            .find(|&z| z > current + SAME)
            .unwrap_or(ZOOM_STEPS[ZOOM_STEPS.len() - 1])
    } else {
        ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|&z| z < current - SAME)
            .unwrap_or(ZOOM_STEPS[0])
    }
}

/// Zoom at which an area (image pixels) fills the page, within the zoom steps.
pub fn zoom_for_area(area_w: f64, area_h: f64, page_w: f64, page_h: f64) -> f64 {
    (page_w / area_w)
        .min(page_h / area_h)
        .clamp(ZOOM_STEPS[0], ZOOM_STEPS[ZOOM_STEPS.len() - 1])
}

/// Length of the zoomed content along one axis in whole pixels, which the canvas asks for.
pub fn zoomed_length(content: f64, zoom: f64) -> f64 {
    (content * zoom).ceil()
}

/// Canvas length along one axis at a zoom: the zoomed content, at least the visible page.
fn zoom_canvas(content: f64, zoom: f64, page: f64) -> f64 {
    page.max(zoomed_length(content, zoom))
}

/// Scale and offset at a set zoom on a page of the given size: the content is
/// centered on its canvas (`zoom_canvas`), which scrolls once larger than the page.
pub fn zoom_transform(content_w: f64, content_h: f64, zoom: f64, page_w: f64, page_h: f64) -> View {
    let offset =
        |content: f64, page: f64| (zoom_canvas(content, zoom, page) - content * zoom) / 2.0;
    View {
        scale: zoom,
        offset: (offset(content_w, page_w), offset(content_h, page_h)),
        origin: (0.0, 0.0),
    }
}

/// Scroll along one axis that keeps a content point where it is on screen after
/// a zoom change: (canvas size, scroll value). `position` — the point in content
/// coordinates, `on_page` — where it is within the visible page.
pub fn scroll_for_anchor(
    position: f64,
    zoom: f64,
    content: f64,
    page: f64,
    on_page: f64,
) -> (f64, f64) {
    let canvas = zoom_canvas(content, zoom, page);
    let offset = (canvas - content * zoom) / 2.0;
    let value = (offset + position * zoom - on_page).clamp(0.0, canvas - page);
    (canvas, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Content with its corner at the canvas point (x, y).
    fn placed(scale: f64, x: f64, y: f64) -> View {
        View {
            scale,
            offset: (x, y),
            origin: (0.0, 0.0),
        }
    }

    #[test]
    fn test_to_content_undoes_offset_scale_and_origin() {
        let view = placed(2.0, 10.0, 20.0).with_origin((5.0, 5.0));
        assert_eq!(view.to_content((10.0, 20.0)), (5.0, 5.0));
        assert_eq!(view.to_content((30.0, 40.0)), (15.0, 15.0));
    }

    #[test]
    fn test_fit_transform_shrinks_and_centers() {
        assert_eq!(
            fit_transform(200.0, 100.0, 100.0, 100.0),
            placed(0.5, 0.0, 25.0)
        );
    }

    #[test]
    fn test_initial_window_size_caps_by_screen_share() {
        assert_eq!(
            initial_window_size((2560, 1440), (6, 90), Some((2560, 1440))),
            (1536, 864)
        );
    }

    #[test]
    fn test_initial_window_size_keeps_small_content() {
        assert_eq!(
            initial_window_size((400, 300), (6, 90), Some((2560, 1440))),
            (406, 390)
        );
        assert_eq!(
            initial_window_size((4000, 3000), (6, 90), None),
            (4006, 3090)
        );
    }

    #[test]
    fn test_fit_transform_never_upscales() {
        assert_eq!(
            fit_transform(50.0, 50.0, 100.0, 100.0),
            placed(1.0, 25.0, 25.0)
        );
    }

    #[test]
    fn test_next_zoom_walks_the_steps() {
        assert_eq!(next_zoom(1.0, true), 1.5);
        assert_eq!(next_zoom(1.0, false), 0.67);
        // From the fit scale — to the nearest step in that direction
        assert_eq!(next_zoom(0.42, true), 0.5);
        assert_eq!(next_zoom(0.42, false), 0.33);
        assert_eq!(next_zoom(0.334, false), 0.25);
        // The ends stay
        assert_eq!(next_zoom(4.0, true), 4.0);
        assert_eq!(next_zoom(0.25, false), 0.25);
    }

    #[test]
    fn test_zoom_transform_centers_content_on_its_canvas() {
        // Smaller than the page — centered on it
        assert_eq!(
            zoom_transform(100.0, 50.0, 2.0, 400.0, 300.0),
            placed(2.0, 100.0, 100.0)
        );
        // Larger — the canvas is the zoomed content rounded up to whole pixels
        assert_eq!(
            zoom_transform(100.5, 50.0, 4.0, 400.0, 300.0),
            placed(4.0, 0.0, 50.0)
        );
        assert_eq!(
            zoom_transform(100.1, 50.0, 4.0, 300.0, 300.0).offset.0,
            0.30000000000001137
        );
    }

    #[test]
    fn test_scroll_for_anchor_keeps_the_point_in_place() {
        // Content 1000 at 2x on a 500 page: the point 300 shown at 100 of the page
        let (canvas, value) = scroll_for_anchor(300.0, 2.0, 1000.0, 500.0, 100.0);
        assert_eq!(canvas, 2000.0);
        assert_eq!(600.0 - value, 100.0);
        // Near the start the scroll can't go below zero
        assert_eq!(scroll_for_anchor(10.0, 2.0, 1000.0, 500.0, 250.0).1, 0.0);
        // Smaller than the page — nothing to scroll, the canvas fills the page
        assert_eq!(
            scroll_for_anchor(10.0, 0.5, 600.0, 500.0, 0.0),
            (500.0, 0.0)
        );
    }

    #[test]
    fn test_zoom_for_area_fits_the_area_within_the_steps() {
        // The narrower side of the page decides
        assert_eq!(zoom_for_area(200.0, 100.0, 800.0, 600.0), 4.0);
        assert_eq!(zoom_for_area(400.0, 300.0, 800.0, 450.0), 1.5);
        // A tiny area stops at the largest step, a huge one at the smallest
        assert_eq!(zoom_for_area(5.0, 5.0, 800.0, 600.0), 4.0);
        assert_eq!(zoom_for_area(8000.0, 6000.0, 800.0, 600.0), 0.25);
    }
}
