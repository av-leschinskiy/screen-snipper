//! Annotations (stroke, rectangle, text) and the brush they are drawn with.
pub mod path;

use pangocairo::pango;
use pangocairo::prelude::*;

use crate::color::Color;
use crate::geometry::{Point, Rect};

/// What new marks are drawn with.
pub struct Brush {
    pub color: Color,
    pub width: f64,
}

impl Brush {
    /// A stroke starting at the point.
    pub fn stroke(&self, start: Point) -> Stroke {
        Stroke {
            points: vec![start],
            color: self.color,
            width: self.width,
            smooth: false,
        }
    }

    pub fn outline(&self, rect: Rect) -> RectAnnotation {
        RectAnnotation {
            rect,
            color: self.color,
            line_width: self.width,
        }
    }
}

/// Brush stroke — points with a color and width; a finished stroke is drawn as a
/// smooth curve through them.
#[derive(Clone, Debug)]
pub struct Stroke {
    pub points: Vec<Point>,
    pub color: Color,
    pub width: f64,
    pub smooth: bool,
}

impl Stroke {
    /// Follows the pointer; straight: a line from the press point instead of freehand (Shift).
    pub fn extend_to(&mut self, to: Point, straight: bool) {
        if straight {
            self.points.truncate(1);
        }
        self.points.push(to);
    }

    /// Finishes the stroke: drops jitter within tolerance and turns on smoothing.
    /// While drawing the stroke stays a raw polyline, so it never lags the cursor.
    pub fn finish(&mut self, tolerance: f64) {
        self.points = path::simplify(&self.points, tolerance);
        self.smooth = true;
    }

    /// The line as drawn: the smooth curve once finished, the raw polyline before.
    fn drawn_points(&self) -> Vec<Point> {
        if self.smooth && self.points.len() > 2 {
            path::flatten(&self.points)
        } else {
            self.points.clone()
        }
    }

    pub fn draw(&self, cr: &cairo::Context) {
        if self.points.is_empty() {
            return;
        }

        self.color.set_source(cr);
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
    /// The rectangle along the middle of its line.
    pub rect: Rect,
    pub color: Color,
    pub line_width: f64,
}

impl RectAnnotation {
    pub fn draw(&self, cr: &cairo::Context) {
        self.color.set_source(cr);
        cr.set_line_width(self.line_width);
        cr.set_line_join(cairo::LineJoin::Miter);
        cr.rectangle(self.rect.x, self.rect.y, self.rect.w, self.rect.h);
        let _ = cr.stroke();
    }
}

/// A line of text: starts at x, its first line is centered on y — where the user clicked.
#[derive(Clone, Debug)]
pub struct TextAnnotation {
    pub x: f64,
    pub y: f64,
    pub text: String,
    pub color: Color,
    pub size: f64,
}

/// Halo around the letters: dark around light colors, white around the rest —
/// the text stays readable on any part of the screenshot.
fn halo_color(color: Color) -> Color {
    if color.luminance() > 0.6 {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

impl TextAnnotation {
    /// Font size for a line width: the width picker sets the text size too,
    /// so the text matches the marks drawn with it.
    pub fn size_for_width(line_width: f64) -> f64 {
        12.0 + line_width * 3.0
    }

    /// Laid out text and its top edge: the first line is centered on y. The layout does
    /// not take its context from the canvas: it would round the letter widths to the
    /// pixels of the current zoom, and the text on screen would end elsewhere than in
    /// the file.
    fn layout(&self) -> (pango::Layout, f64) {
        let layout = pango::Layout::new(&pangocairo::FontMap::default().create_context());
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

    pub fn draw(&self, cr: &cairo::Context) {
        let (layout, top) = self.layout();
        cr.move_to(self.x, top);
        pangocairo::functions::layout_path(cr, &layout);
        halo_color(self.color).set_source(cr);
        cr.set_line_width(self.halo_width());
        cr.set_line_join(cairo::LineJoin::Round);
        let _ = cr.stroke_preserve();
        self.color.set_source(cr);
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
            AnnotationItem::Rect(r) => r.rect.expanded(r.line_width / 2.0),
            AnnotationItem::Text(t) => {
                let (layout, top) = t.layout();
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

    /// A press at the point, within pad, grabs the annotation to move it. A box is
    /// grabbed by its line, so a new mark can start inside it, and text anywhere in its
    /// box. A brush stroke is never grabbed: a press on it starts the next stroke, so
    /// drawing over a fresh line doesn't drag it away.
    pub fn hits(&self, x: f64, y: f64, pad: f64) -> bool {
        // Unlike `Rect::contains`, the far edges count: a line is grabbed from both sides
        let within = |b: Rect| (b.x..=b.right()).contains(&x) && (b.y..=b.bottom()).contains(&y);
        match self {
            AnnotationItem::Stroke(_) => false,
            AnnotationItem::Rect(r) => {
                let reach = r.line_width / 2.0 + pad;
                let inner = r.rect.expanded(-reach);
                within(r.rect.expanded(reach)) && !(inner.w > 0.0 && inner.h > 0.0 && within(inner))
            }
            AnnotationItem::Text(_) => within(self.bounds().expanded(pad)),
        }
    }

    /// The same annotation shifted by (dx, dy). A stroke stays: it is never grabbed.
    pub fn translated(&self, dx: f64, dy: f64) -> Self {
        let mut moved = self.clone();
        match &mut moved {
            AnnotationItem::Stroke(_) => {}
            AnnotationItem::Rect(r) => (r.rect.x, r.rect.y) = (r.rect.x + dx, r.rect.y + dy),
            AnnotationItem::Text(t) => (t.x, t.y) = (t.x + dx, t.y + dy),
        }
        moved
    }

    pub fn draw(&self, cr: &cairo::Context) {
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

    fn brush(color: Color, width: f64) -> Brush {
        Brush { color, width }
    }

    #[test]
    fn test_single_point_stroke_draws_a_dot() {
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 10, 10).unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        let red = Color::new(1.0, 0.0, 0.0, 1.0);
        brush(red, 4.0).stroke((5.0, 5.0)).draw(&cr);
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
            color: Color::new(1.0, 0.0, 0.0, 1.0),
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
    fn test_text_is_as_wide_when_zoomed_out_as_in_the_file() {
        let right_edge = |scale: f64| {
            let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 700, 40).unwrap();
            let cr = cairo::Context::new(&surface).unwrap();
            cr.scale(scale, scale);
            TextAnnotation {
                x: 20.0,
                y: 20.0,
                text: "Click here to open the settings of the account".to_string(),
                color: Color::BLACK,
                size: 18.0,
            }
            .draw(&cr);
            drop(cr);
            let stride = surface.stride() as usize;
            let data = surface.data().unwrap();
            let last = (0..700)
                .rfind(|x| (0..40).any(|y| data[y * stride + x * 4 + 3] > 0))
                .unwrap();
            last as f64 / scale
        };
        for scale in [0.5, 0.75, 0.9] {
            assert!((right_edge(scale) - right_edge(1.0)).abs() < 3.0);
        }
    }

    #[test]
    fn test_halo_contrasts_with_the_text() {
        let yellow = Color::new(1.0, 0.85, 0.0, 1.0);
        let blue = Color::new(0.3, 0.5, 1.0, 1.0);
        assert_eq!(halo_color(yellow), Color::BLACK);
        assert_eq!(halo_color(blue), Color::WHITE);
    }

    #[test]
    fn test_bounds_include_line_width() {
        let red = Color::new(1.0, 0.0, 0.0, 1.0);
        let rect = AnnotationItem::Rect(brush(red, 4.0).outline(Rect {
            x: 10.0,
            y: 20.0,
            w: 30.0,
            h: 40.0,
        }));
        assert_eq!(
            rect.bounds(),
            Rect {
                x: 8.0,
                y: 18.0,
                w: 34.0,
                h: 44.0
            }
        );
        let mut stroke = brush(red, 2.0).stroke((5.0, 9.0));
        stroke.extend_to((1.0, 3.0), false);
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
            color: Color::new(1.0, 0.0, 0.0, 1.0),
            size: 18.0,
        });
        let Rect { x, y, w, h } = text.bounds();
        assert!(x < 50.0 && x > 45.0);
        assert!(y < 20.0 && y + h > 20.0);
        assert!(w > 18.0);
    }

    #[test]
    fn test_text_is_translated() {
        let red = Color::new(1.0, 0.0, 0.0, 1.0);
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
        let red = Color::new(1.0, 0.0, 0.0, 1.0);
        let rect = AnnotationItem::Rect(brush(red, 4.0).outline(Rect {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 50.0,
        }));
        assert!(rect.hits(-4.0, 20.0, 3.0));
        assert!(rect.hits(50.0, 53.0, 3.0));
        assert!(!rect.hits(50.0, 25.0, 3.0));
        assert!(!rect.hits(-10.0, 20.0, 3.0));
    }

    #[test]
    fn test_stroke_is_never_hit() {
        let mut stroke = brush(Color::new(1.0, 0.0, 0.0, 1.0), 4.0).stroke((0.0, 0.0));
        stroke.extend_to((100.0, 100.0), false);
        assert!(!AnnotationItem::Stroke(stroke).hits(50.0, 50.0, 3.0));
    }
}
