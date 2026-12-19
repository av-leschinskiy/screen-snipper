//! Brush: a stroke of points from press to release.
use gdk4 as gdk;

use super::Stroke;

/// Brush tool state.
pub struct BrushTool {
    color: gdk::RGBA,
    width: f64,
    current_stroke: Option<Stroke>,
}

impl BrushTool {
    pub fn new(color: gdk::RGBA, width: f64) -> Self {
        Self {
            color,
            width,
            current_stroke: None,
        }
    }

    pub fn color(&self) -> gdk::RGBA {
        self.color
    }

    pub fn set_color(&mut self, color: gdk::RGBA) {
        self.color = color;
    }

    pub fn width(&self) -> f64 {
        self.width
    }

    pub fn set_width(&mut self, width: f64) {
        self.width = width;
    }

    pub fn press(&mut self, x: f64, y: f64) {
        let mut stroke = Stroke::new(self.color, self.width);
        stroke.add_point(x, y);
        self.current_stroke = Some(stroke);
    }

    /// straight: a line from the press point to (x, y) instead of freehand (Shift).
    pub fn motion(&mut self, x: f64, y: f64, straight: bool) {
        if let Some(ref mut stroke) = self.current_stroke {
            if straight {
                stroke.points.truncate(1);
            }
            stroke.add_point(x, y);
        }
    }

    /// tolerance: how far (image pixels) a dropped jitter point may lie from the line.
    pub fn release(&mut self, tolerance: f64) -> Option<Stroke> {
        let mut stroke = self.current_stroke.take()?;
        stroke.finish(tolerance);
        Some(stroke)
    }

    pub fn current_stroke(&self) -> Option<&Stroke> {
        self.current_stroke.as_ref()
    }

    /// Forget the unfinished stroke.
    pub fn cancel(&mut self) {
        self.current_stroke = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_brush_stroke_lifecycle() {
        let mut brush = BrushTool::new(gdk::RGBA::new(1.0, 0.0, 0.0, 1.0), 2.0);
        brush.press(10.0, 20.0);
        assert!(brush.current_stroke().is_some());
        brush.motion(30.0, 40.0, false);
        brush.motion(50.0, 60.0, false);
        assert_eq!(brush.current_stroke().unwrap().points.len(), 3);
        // Release simplifies: the middle point lies on the line and goes
        let stroke = brush.release(1.0).unwrap();
        assert_eq!(stroke.points, [(10.0, 20.0), (50.0, 60.0)]);
        assert!(stroke.smooth);
        assert!(brush.current_stroke().is_none());
    }

    #[test]
    fn test_brush_cancel_drops_stroke() {
        let mut brush = BrushTool::new(gdk::RGBA::new(1.0, 0.0, 0.0, 1.0), 2.0);
        brush.press(0.0, 0.0);
        brush.motion(10.0, 10.0, false);
        brush.cancel();
        assert!(brush.current_stroke().is_none());
        assert!(brush.release(1.0).is_none());
    }

    #[test]
    fn test_brush_straight_keeps_press_point_and_current() {
        let mut brush = BrushTool::new(gdk::RGBA::new(1.0, 0.0, 0.0, 1.0), 2.0);
        brush.press(0.0, 0.0);
        brush.motion(5.0, 9.0, false);
        brush.motion(10.0, 3.0, true);
        brush.motion(20.0, 4.0, true);
        assert_eq!(
            brush.current_stroke().unwrap().points,
            [(0.0, 0.0), (20.0, 4.0)]
        );
    }

    #[test]
    fn test_brush_click_leaves_a_dot() {
        let mut brush = BrushTool::new(gdk::RGBA::new(1.0, 0.0, 0.0, 1.0), 2.0);
        brush.press(10.0, 20.0);
        let stroke = brush.release(1.0).unwrap();
        assert_eq!(stroke.points, [(10.0, 20.0)]);
    }

    #[test]
    fn test_brush_uses_configured_color_and_width() {
        let mut brush = BrushTool::new(gdk::RGBA::new(1.0, 0.0, 0.0, 1.0), 2.0);
        brush.press(0.0, 0.0);
        brush.motion(10.0, 10.0, false);
        let stroke = brush.release(1.0).unwrap();
        assert_eq!(stroke.color, gdk::RGBA::new(1.0, 0.0, 0.0, 1.0));
        assert_eq!(stroke.width, 2.0);

        brush.set_color(gdk::RGBA::new(0.0, 1.0, 0.0, 1.0));
        brush.set_width(5.0);
        brush.press(0.0, 0.0);
        brush.motion(10.0, 10.0, false);
        let stroke = brush.release(1.0).unwrap();
        assert_eq!(stroke.color, gdk::RGBA::new(0.0, 1.0, 0.0, 1.0));
        assert_eq!(stroke.width, 5.0);
    }
}
