//! Annotations (stroke, rectangle, text) and the tools that create them.
pub mod brush;
pub mod path;
pub mod rect;

use gdk4 as gdk;
use pangocairo::pango;
use pangocairo::prelude::*;

use crate::geometry::{Point, Rect};

/// A single annotation (finished stroke, shape, etc.)
pub trait Annotation {
    fn draw(&self, cr: &cairo::Context);
}

/// Brush stroke — points with a color and width; a finished stroke is drawn as a
/// smooth curve through them.
#[derive(Clone, Debug)]
pub struct Stroke {
    pub points: Vec<Point>,
    pub color: gdk::RGBA,
    pub width: f64,
    pub smooth: bool,
}

impl Stroke {
    pub fn new(color: gdk::RGBA, width: f64) -> Self {
        Self {
            points: Vec::new(),
            color,
            width,
            smooth: false,
        }
    }

    /// Finishes the stroke: drops jitter within tolerance and turns on smoothing.
    /// While drawing the stroke stays a raw polyline, so it never lags the cursor.
    pub fn finish(&mut self, tolerance: f64) {
        self.points = path::simplify(&self.points, tolerance);
        self.smooth = true;
    }

    pub fn add_point(&mut self, x: f64, y: f64) {
        self.points.push((x, y));
    }

    /// The line as drawn: the smooth curve once finished, the raw polyline before.
    fn drawn_points(&self) -> Vec<Point> {
        if self.smooth && self.points.len() > 2 {
            path::flatten(&self.points)
        } else {
            self.points.clone()
        }
    }
}

impl Annotation for Stroke {
    fn draw(&self, cr: &cairo::Context) {
        if self.points.is_empty() {
            return;
        }

        cr.set_source_rgba(
            self.color.red() as f64,
            self.color.green() as f64,
            self.color.blue() as f64,
            self.color.alpha() as f64,
        );
        cr.set_line_width(self.width);
        cr.set_line_cap(cairo::LineCap::Round);
        cr.set_line_join(cairo::LineJoin::Round);

        // A single point is a zero-length segment: round caps draw it as a dot
        let (x0, y0) = self.points[0];
        cr.move_to(x0, y0);
        if self.smooth && self.points.len() > 2 {
            for [c1, c2, end] in path::smooth_segments(&self.points) {
                cr.curve_to(c1.0, c1.1, c2.0, c2.1, end.0, end.1);
            }
        } else {
            for &(x, y) in &self.points {
                cr.line_to(x, y);
            }
        }
        let _ = cr.stroke();
    }
}

/// Rectangular outline without fill.
#[derive(Clone, Debug)]
pub struct RectAnnotation {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub color: gdk::RGBA,
    pub line_width: f64,
}

impl RectAnnotation {
    /// The rectangle along the middle of its line.
    pub fn outline(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            w: self.width,
            h: self.height,
        }
    }
}

impl Annotation for RectAnnotation {
    fn draw(&self, cr: &cairo::Context) {
        cr.set_source_rgba(
            self.color.red() as f64,
            self.color.green() as f64,
            self.color.blue() as f64,
            self.color.alpha() as f64,
        );
        cr.set_line_width(self.line_width);
        cr.set_line_join(cairo::LineJoin::Miter);
        cr.rectangle(self.x, self.y, self.width, self.height);
        let _ = cr.stroke();
    }
}

/// A line of text: starts at x, its first line is centered on y — where the user clicked.
#[derive(Clone, Debug)]
pub struct TextAnnotation {
    pub x: f64,
    pub y: f64,
    pub text: String,
    pub color: gdk::RGBA,
    pub size: f64,
}

impl TextAnnotation {
    /// Font size for a line width: the width picker sets the text size too,
    /// so the text matches the marks drawn with it.
    pub fn size_for_width(line_width: f64) -> f64 {
        12.0 + line_width * 3.0
    }
}

/// Halo around the letters: dark around light colors, white around the rest —
/// the text stays readable on any part of the screenshot.
fn halo_color(color: &gdk::RGBA) -> (f64, f64, f64) {
    let luminance = 0.2126 * color.red() + 0.7152 * color.green() + 0.0722 * color.blue();
    if luminance > 0.6 {
        (0.0, 0.0, 0.0)
    } else {
        (1.0, 1.0, 1.0)
    }
}

impl TextAnnotation {
    /// Laid out text and its top edge: the first line is centered on y.
    fn layout(&self, layout: pango::Layout) -> (pango::Layout, f64) {
        let mut font = pango::FontDescription::from_string("Sans Bold");
        font.set_absolute_size(self.size * pango::SCALE as f64);
        layout.set_font_description(Some(&font));
        layout.set_text(&self.text);
        let line_height = layout
            .line_readonly(0)
            .map_or(0, |line| line.pixel_extents().1.height());
        (layout, self.y - line_height as f64 / 2.0)
    }

    // Width of the halo around the letters
    fn halo_width(&self) -> f64 {
        self.size / 4.0
    }
}

impl Annotation for TextAnnotation {
    fn draw(&self, cr: &cairo::Context) {
        let (layout, top) = self.layout(pangocairo::functions::create_layout(cr));
        cr.move_to(self.x, top);
        pangocairo::functions::layout_path(cr, &layout);
        let (r, g, b) = halo_color(&self.color);
        cr.set_source_rgba(r, g, b, self.color.alpha() as f64);
        cr.set_line_width(self.halo_width());
        cr.set_line_join(cairo::LineJoin::Round);
        let _ = cr.stroke_preserve();
        cr.set_source_rgba(
            self.color.red() as f64,
            self.color.green() as f64,
            self.color.blue() as f64,
            self.color.alpha() as f64,
        );
        let _ = cr.fill();
    }
}

/// Polymorphic annotation — unites all kinds.
#[derive(Clone, Debug)]
pub enum AnnotationItem {
    Stroke(Stroke),
    Rect(RectAnnotation),
    Text(TextAnnotation),
}

impl AnnotationItem {
    /// Area the annotation covers, line width included.
    pub fn bounds(&self) -> Rect {
        match self {
            AnnotationItem::Stroke(s) => {
                let (mut x0, mut y0) = (f64::INFINITY, f64::INFINITY);
                let (mut x1, mut y1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
                for (x, y) in s.drawn_points() {
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                }
                let half = s.width / 2.0;
                Rect {
                    x: x0 - half,
                    y: y0 - half,
                    w: x1 - x0 + s.width,
                    h: y1 - y0 + s.width,
                }
            }
            AnnotationItem::Rect(r) => r.outline().expanded(r.line_width / 2.0),
            AnnotationItem::Text(t) => {
                let context = pangocairo::FontMap::default().create_context();
                let (layout, top) = t.layout(pango::Layout::new(&context));
                let (_, logical) = layout.pixel_extents();
                let half = t.halo_width() / 2.0;
                Rect {
                    x: t.x - half,
                    y: top - half,
                    w: logical.width() as f64 + 2.0 * half,
                    h: logical.height() as f64 + 2.0 * half,
                }
            }
        }
    }

    /// The point lies on the annotation itself, within pad of its line: a box or a
    /// stroke is grabbed by its line, so a new mark can start inside it. Text — anywhere
    /// in its box.
    pub fn hits(&self, x: f64, y: f64, pad: f64) -> bool {
        // Unlike `Rect::contains`, the far edges count: a line is grabbed from both sides
        let within = |b: Rect| (b.x..=b.right()).contains(&x) && (b.y..=b.bottom()).contains(&y);
        match self {
            AnnotationItem::Stroke(s) => {
                path::distance_to_polyline((x, y), &s.drawn_points()) <= s.width / 2.0 + pad
            }
            AnnotationItem::Rect(r) => {
                let reach = r.line_width / 2.0 + pad;
                let inner = r.outline().expanded(-reach);
                within(r.outline().expanded(reach))
                    && !(inner.w > 0.0 && inner.h > 0.0 && within(inner))
            }
            AnnotationItem::Text(_) => within(self.bounds().expanded(pad)),
        }
    }

    /// The annotation can be dragged to a new place. A brush stroke can't: a press on
    /// it starts the next stroke, so drawing over a fresh line doesn't drag it away.
    pub fn movable(&self) -> bool {
        !matches!(self, AnnotationItem::Stroke(_))
    }

    /// The same annotation shifted by (dx, dy).
    pub fn translated(&self, dx: f64, dy: f64) -> Self {
        let mut moved = self.clone();
        match &mut moved {
            AnnotationItem::Stroke(s) => {
                for point in &mut s.points {
                    *point = (point.0 + dx, point.1 + dy);
                }
            }
            AnnotationItem::Rect(r) => (r.x, r.y) = (r.x + dx, r.y + dy),
            AnnotationItem::Text(t) => (t.x, t.y) = (t.x + dx, t.y + dy),
        }
        moved
    }
}

impl Annotation for AnnotationItem {
    fn draw(&self, cr: &cairo::Context) {
        match self {
            AnnotationItem::Stroke(s) => s.draw(cr),
            AnnotationItem::Rect(r) => r.draw(cr),
            AnnotationItem::Text(t) => t.draw(cr),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_single_point_stroke_draws_a_dot() {
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 10, 10).unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        let mut stroke = Stroke::new(gdk::RGBA::new(1.0, 0.0, 0.0, 1.0), 4.0);
        stroke.add_point(5.0, 5.0);
        stroke.draw(&cr);
        drop(cr);
        let stride = surface.stride() as usize;
        let data = surface.data().unwrap();
        let alpha = |x: usize, y: usize| data[y * stride + x * 4 + 3];
        assert_eq!(alpha(5, 5), 255);
        assert_eq!(alpha(0, 0), 0);
    }

    #[test]
    fn test_text_is_drawn_to_the_right_of_the_click() {
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 100, 40).unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        TextAnnotation {
            x: 50.0,
            y: 20.0,
            text: "Before".to_string(),
            color: gdk::RGBA::new(1.0, 0.0, 0.0, 1.0),
            size: 18.0,
        }
        .draw(&cr);
        drop(cr);
        let stride = surface.stride() as usize;
        let data = surface.data().unwrap();
        let painted = |x0: usize, x1: usize| {
            (0..40).any(|y| (x0..x1).any(|x| data[y * stride + x * 4 + 3] > 0))
        };
        assert!(painted(50, 100));
        // The halo may reach a little to the left of the click, the letters don't
        assert!(!painted(0, 45));
    }

    #[test]
    fn test_halo_contrasts_with_the_text() {
        let yellow = gdk::RGBA::new(1.0, 0.85, 0.0, 1.0);
        let blue = gdk::RGBA::new(0.3, 0.5, 1.0, 1.0);
        assert_eq!(halo_color(&yellow), (0.0, 0.0, 0.0));
        assert_eq!(halo_color(&blue), (1.0, 1.0, 1.0));
    }

    #[test]
    fn test_bounds_include_line_width() {
        let red = gdk::RGBA::new(1.0, 0.0, 0.0, 1.0);
        let rect = AnnotationItem::Rect(RectAnnotation {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 40.0,
            color: red,
            line_width: 4.0,
        });
        assert_eq!(
            rect.bounds(),
            Rect {
                x: 8.0,
                y: 18.0,
                w: 34.0,
                h: 44.0
            }
        );
        let mut stroke = Stroke::new(red, 2.0);
        stroke.add_point(5.0, 9.0);
        stroke.add_point(1.0, 3.0);
        assert_eq!(
            AnnotationItem::Stroke(stroke).bounds(),
            Rect {
                x: 0.0,
                y: 2.0,
                w: 6.0,
                h: 8.0
            }
        );
    }

    #[test]
    fn test_text_bounds_cover_the_text_right_of_the_click() {
        let text = AnnotationItem::Text(TextAnnotation {
            x: 50.0,
            y: 20.0,
            text: "Before".to_string(),
            color: gdk::RGBA::new(1.0, 0.0, 0.0, 1.0),
            size: 18.0,
        });
        let Rect { x, y, w, h } = text.bounds();
        assert!(x < 50.0 && x > 45.0);
        assert!(y < 20.0 && y + h > 20.0);
        assert!(w > 18.0);
    }

    #[test]
    fn test_only_brush_strokes_are_not_movable() {
        let red = gdk::RGBA::new(1.0, 0.0, 0.0, 1.0);
        let mut stroke = Stroke::new(red, 2.0);
        stroke.add_point(1.0, 1.0);
        assert!(!AnnotationItem::Stroke(stroke).movable());
        let rect = AnnotationItem::Rect(RectAnnotation {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            color: red,
            line_width: 2.0,
        });
        assert!(rect.movable());
        let text = AnnotationItem::Text(TextAnnotation {
            x: 0.0,
            y: 0.0,
            text: "a".to_string(),
            color: red,
            size: 18.0,
        });
        assert!(text.movable());
    }

    #[test]
    fn test_translated_moves_every_kind() {
        let red = gdk::RGBA::new(1.0, 0.0, 0.0, 1.0);
        let mut stroke = Stroke::new(red, 2.0);
        stroke.add_point(1.0, 1.0);
        let moved = AnnotationItem::Stroke(stroke).translated(3.0, -1.0);
        assert!(matches!(moved, AnnotationItem::Stroke(s) if s.points == [(4.0, 0.0)]));
        let text = AnnotationItem::Text(TextAnnotation {
            x: 1.0,
            y: 2.0,
            text: "a".to_string(),
            color: red,
            size: 18.0,
        });
        assert!(
            matches!(text.translated(1.0, 1.0), AnnotationItem::Text(t) if (t.x, t.y) == (2.0, 3.0))
        );
    }

    #[test]
    fn test_rect_is_hit_by_its_outline_not_inside() {
        let rect = AnnotationItem::Rect(RectAnnotation {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 50.0,
            color: gdk::RGBA::new(1.0, 0.0, 0.0, 1.0),
            line_width: 4.0,
        });
        assert!(rect.hits(-4.0, 20.0, 3.0));
        assert!(rect.hits(50.0, 53.0, 3.0));
        assert!(!rect.hits(50.0, 25.0, 3.0));
        assert!(!rect.hits(-10.0, 20.0, 3.0));
    }

    #[test]
    fn test_stroke_is_hit_along_its_line() {
        let mut stroke = Stroke::new(gdk::RGBA::new(1.0, 0.0, 0.0, 1.0), 4.0);
        stroke.add_point(0.0, 0.0);
        stroke.add_point(100.0, 100.0);
        let stroke = AnnotationItem::Stroke(stroke);
        assert!(stroke.hits(50.0, 53.0, 3.0));
        // The far corner of its bounding box is not the line
        assert!(!stroke.hits(95.0, 5.0, 3.0));
    }
}
