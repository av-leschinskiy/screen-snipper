//! Rectangle: an outline from the press point to the release point.
use gdk4 as gdk;

use super::RectAnnotation;
use crate::geometry::{Point, Rect};

/// Rectangle tool state.
pub struct RectTool {
    start: Option<Point>,
    current: Option<Point>,
}

const MIN_RECT_SIZE: f64 = 2.0;

impl RectTool {
    pub fn new() -> Self {
        Self {
            start: None,
            current: None,
        }
    }

    pub fn press(&mut self, x: f64, y: f64) {
        self.start = Some((x, y));
        self.current = Some((x, y));
    }

    pub fn motion(&mut self, x: f64, y: f64) {
        if self.start.is_some() {
            self.current = Some((x, y));
        }
    }

    /// Forget the unfinished rectangle.
    pub fn cancel(&mut self) {
        self.start = None;
        self.current = None;
    }

    /// Ends the gesture: the dragged area.
    pub fn release_bounds(&mut self) -> Option<Rect> {
        let area = Rect::from_corners(self.start.take()?, self.current.take()?);
        // Ignore degenerate rectangles (a click without a drag, a flat line)
        (area.w >= MIN_RECT_SIZE && area.h >= MIN_RECT_SIZE).then_some(area)
    }

    pub fn release(&mut self, color: gdk::RGBA, line_width: f64) -> Option<RectAnnotation> {
        let area = self.release_bounds()?;
        Some(outlined(area, color, line_width))
    }

    /// Preview of the current rectangle while dragging.
    pub fn current_rect(&self, color: gdk::RGBA, line_width: f64) -> Option<RectAnnotation> {
        let area = Rect::from_corners(self.start?, self.current?);
        Some(outlined(area, color, line_width))
    }
}

fn outlined(area: Rect, color: gdk::RGBA, line_width: f64) -> RectAnnotation {
    RectAnnotation {
        x: area.x,
        y: area.y,
        width: area.w,
        height: area.h,
        color,
        line_width,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rect_lifecycle() {
        let mut tool = RectTool::new();
        let color = gdk::RGBA::new(1.0, 0.0, 0.0, 1.0);
        tool.press(10.0, 20.0);
        tool.motion(50.0, 60.0);
        let rect = tool.release(color, 2.0).unwrap();
        assert_eq!(rect.x, 10.0);
        assert_eq!(rect.y, 20.0);
        assert_eq!(rect.width, 40.0);
        assert_eq!(rect.height, 40.0);
    }

    #[test]
    fn test_rect_reverse_direction() {
        let mut tool = RectTool::new();
        let color = gdk::RGBA::new(1.0, 0.0, 0.0, 1.0);
        tool.press(50.0, 60.0);
        tool.motion(10.0, 20.0);
        let rect = tool.release(color, 2.0).unwrap();
        assert_eq!(rect.x, 10.0);
        assert_eq!(rect.y, 20.0);
        assert_eq!(rect.width, 40.0);
        assert_eq!(rect.height, 40.0);
    }

    #[test]
    fn test_rect_cancel_drops_rect() {
        let mut tool = RectTool::new();
        tool.press(10.0, 20.0);
        let color = gdk::RGBA::new(1.0, 0.0, 0.0, 1.0);
        tool.motion(50.0, 60.0);
        assert!(tool.current_rect(color, 2.0).is_some());
        tool.cancel();
        assert!(tool.current_rect(color, 2.0).is_none());
        assert!(tool.release(color, 2.0).is_none());
    }

    #[test]
    fn test_rect_flat_returns_none() {
        let mut tool = RectTool::new();
        tool.press(10.0, 20.0);
        tool.motion(100.0, 20.5);
        assert!(tool
            .release(gdk::RGBA::new(1.0, 0.0, 0.0, 1.0), 2.0)
            .is_none());
    }

    #[test]
    fn test_rect_click_without_drag_returns_none() {
        let mut tool = RectTool::new();
        let color = gdk::RGBA::new(1.0, 0.0, 0.0, 1.0);
        tool.press(10.0, 20.0);
        let rect = tool.release(color, 2.0);
        assert!(rect.is_none());
    }
}
