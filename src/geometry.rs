//! Shared geometry: points and rectangles in whatever coordinates the caller works in.

/// A point as (x, y).
pub type Point = (f64, f64);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    /// The rectangle between two opposite corners, given in any order.
    pub fn from_corners(a: Point, b: Point) -> Self {
        Rect {
            x: a.0.min(b.0),
            y: a.1.min(b.1),
            w: (a.0 - b.0).abs(),
            h: (a.1 - b.1).abs(),
        }
    }

    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    pub fn center(&self) -> Point {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn contains(&self, px: f64, py: f64) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }

    pub fn union(&self, other: &Rect) -> Rect {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Rect {
            x,
            y,
            w: self.right().max(other.right()) - x,
            h: self.bottom().max(other.bottom()) - y,
        }
    }

    /// Grown by pad on every side; a negative pad shrinks it.
    pub fn expanded(&self, pad: f64) -> Rect {
        Rect {
            x: self.x - pad,
            y: self.y - pad,
            w: self.w + 2.0 * pad,
            h: self.h + 2.0 * pad,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn test_from_corners_takes_them_in_any_order() {
        let expected = rect(10.0, 20.0, 40.0, 30.0);
        assert_eq!(Rect::from_corners((10.0, 20.0), (50.0, 50.0)), expected);
        assert_eq!(Rect::from_corners((50.0, 50.0), (10.0, 20.0)), expected);
        assert_eq!(Rect::from_corners((50.0, 20.0), (10.0, 50.0)), expected);
    }

    #[test]
    fn test_expanded_grows_and_shrinks_around_the_center() {
        let r = rect(10.0, 20.0, 40.0, 30.0);
        assert_eq!(r.expanded(5.0), rect(5.0, 15.0, 50.0, 40.0));
        assert_eq!(r.expanded(-5.0), rect(15.0, 25.0, 30.0, 20.0));
        assert_eq!(r.expanded(5.0).center(), r.center());
        assert_eq!(r.center(), (30.0, 35.0));
    }

    #[test]
    fn test_contains_excludes_the_far_edges() {
        let r = rect(0.0, 0.0, 10.0, 10.0);
        assert!(r.contains(0.0, 0.0) && r.contains(9.9, 9.9));
        assert!(!r.contains(10.0, 5.0) && !r.contains(5.0, 10.0));
    }
}
