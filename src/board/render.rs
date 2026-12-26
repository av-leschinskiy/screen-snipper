//! Renders the collage into the final image.

use super::model::Collage;
use crate::geometry::Rect;

// White margins around the collage
const MARGIN: f64 = 16.0;

/// The white paper under the collage, exactly what the final image shows: the bounding
/// box of the fragments plus margins.
pub fn paper(collage: &Collage) -> Option<Rect> {
    collage.bounds().map(|bounds| bounds.expanded(MARGIN))
}

/// Paints the paper and the fragments on it in z-order, in collage coordinates: the
/// board and the final image are the same picture.
pub fn paint(cr: &cairo::Context, collage: &Collage) -> Result<(), cairo::Error> {
    let paper = paper(collage).unwrap_or_default();
    cr.set_source_rgb(1.0, 1.0, 1.0);
    cr.rectangle(paper.x, paper.y, paper.w, paper.h);
    cr.fill()?;
    for f in collage.fragments() {
        cr.set_source_surface(&f.surface, f.x, f.y)?;
        cr.paint()?;
    }
    Ok(())
}

/// Final image: the fragments on their paper.
pub fn render(collage: &Collage) -> Result<cairo::ImageSurface, cairo::Error> {
    let paper = paper(collage).unwrap_or_default();
    let (w, h) = (paper.w.ceil() as i32, paper.h.ceil() as i32);
    let out = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h)?;
    let cr = cairo::Context::new(&out)?;
    cr.translate(-paper.x, -paper.y);
    paint(&cr, collage)?;
    drop(cr);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: i32, h: i32, rgb: (f64, f64, f64)) -> cairo::ImageSurface {
        let s = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).unwrap();
        let cr = cairo::Context::new(&s).unwrap();
        cr.set_source_rgb(rgb.0, rgb.1, rgb.2);
        cr.paint().unwrap();
        drop(cr);
        s
    }

    /// Pixel in ARGB32 little-endian byte order: [B, G, R, A].
    fn pixel(s: &mut cairo::ImageSurface, x: i32, y: i32) -> [u8; 4] {
        s.flush();
        let stride = s.stride() as usize;
        let data = s.data().unwrap();
        let i = y as usize * stride + x as usize * 4;
        [data[i], data[i + 1], data[i + 2], data[i + 3]]
    }

    const WHITE: [u8; 4] = [255, 255, 255, 255];
    const RED: [u8; 4] = [0, 0, 255, 255];
    const BLUE: [u8; 4] = [255, 0, 0, 255];

    /// Red 100×50 at (0,0), blue 80×40 at (116,0).
    fn red_blue() -> Collage {
        let mut c = Collage::default();
        c.add(solid(100, 50, (1.0, 0.0, 0.0)));
        c.add(solid(80, 40, (0.0, 0.0, 1.0)));
        c
    }

    #[test]
    fn test_render_size_is_bounds_plus_margins() {
        let out = render(&red_blue()).unwrap();
        assert_eq!((out.width(), out.height()), (228, 82));
    }

    #[test]
    fn test_render_copies_pixels_and_fills_gap_white() {
        let mut out = render(&red_blue()).unwrap();
        assert_eq!(pixel(&mut out, 21, 21), RED);
        assert_eq!(pixel(&mut out, 137, 21), BLUE);
        // Gap between fragments (x 100..116) and the margin
        assert_eq!(pixel(&mut out, 124, 21), WHITE);
        assert_eq!(pixel(&mut out, 2, 2), WHITE);
    }

    #[test]
    fn test_render_translates_negative_bounds_and_reordered_overlap() {
        let mut c = red_blue();
        c.move_selected(-20.0, -10.0, 0.0);
        let mut out = render(&c).unwrap();
        assert_eq!((out.width(), out.height()), (152, 92));
        assert_eq!(pixel(&mut out, 16, 16), BLUE);
        c.select(Some(0));
        let mut out = render(&c).unwrap();
        assert_eq!(pixel(&mut out, 36, 26), RED);
    }

    #[test]
    fn test_render_respects_z_order() {
        let mut c = red_blue();
        c.move_selected(0.0, 0.0, 0.0);
        let mut out = render(&c).unwrap();
        assert_eq!((out.width(), out.height()), (132, 82));
        assert_eq!(pixel(&mut out, 21, 21), BLUE);
    }
}
