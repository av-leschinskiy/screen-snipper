//! Board model: pasted pieces, snapping moves, z-order.

/// Gap when snapping to a neighbour.
pub const GAP: f64 = 16.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.h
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
}

/// Candidate starts of a segment of length len relative to a neighbour [o, o + olen]:
/// flush with a gap on either side, aligned starts, ends and centers.
fn axis_candidates(len: f64, o: f64, olen: f64) -> [f64; 5] {
    [
        o + olen + GAP,
        o - GAP - len,
        o,
        o + olen - len,
        o + (olen - len) / 2.0,
    ]
}

/// Nearest candidate within radius, otherwise the original position.
fn snap_axis(pos: f64, len: f64, others: impl Iterator<Item = (f64, f64)>, radius: f64) -> f64 {
    let mut best = pos;
    let mut best_dist = radius;
    for (o, olen) in others {
        for candidate in axis_candidates(len, o, olen) {
            let dist = (candidate - pos).abs();
            if dist <= best_dist {
                best = candidate;
                best_dist = dist;
            }
        }
    }
    best
}

/// Snaps a rectangle to its neighbours, each axis independently.
pub fn snap(moving: Rect, others: &[Rect], radius: f64) -> (f64, f64) {
    let x = snap_axis(
        moving.x,
        moving.w,
        others.iter().map(|o| (o.x, o.w)),
        radius,
    );
    let y = snap_axis(
        moving.y,
        moving.h,
        others.iter().map(|o| (o.y, o.h)),
        radius,
    );
    (x, y)
}

/// Pasted image on the board; position is in collage pixels.
pub struct Fragment {
    pub surface: cairo::ImageSurface,
    pub x: f64,
    pub y: f64,
}

impl Fragment {
    pub fn rect(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            w: self.surface.width() as f64,
            h: self.surface.height() as f64,
        }
    }
}

/// Fragments in z-order (last is on top) and the selected fragment.
#[derive(Default)]
pub struct Collage {
    fragments: Vec<Fragment>,
    selected: Option<usize>,
}

impl Collage {
    pub fn fragments(&self) -> &[Fragment] {
        &self.fragments
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn is_empty(&self) -> bool {
        self.fragments.is_empty()
    }

    /// Places the fragment to the right of the current content with a gap, top-aligned, and selects it.
    pub fn add(&mut self, surface: cairo::ImageSurface) {
        let (x, y) = match self.bounds() {
            Some(b) => (b.right() + GAP, b.y),
            None => (0.0, 0.0),
        };
        self.fragments.push(Fragment { surface, x, y });
        self.selected = Some(self.fragments.len() - 1);
    }

    /// Topmost fragment under the point.
    pub fn hit_test(&self, x: f64, y: f64) -> Option<usize> {
        self.fragments.iter().rposition(|f| f.rect().contains(x, y))
    }

    /// Selects a fragment and raises it to the top of the z-order.
    pub fn select(&mut self, index: Option<usize>) {
        self.selected = index.filter(|&i| i < self.fragments.len()).map(|i| {
            let f = self.fragments.remove(i);
            self.fragments.push(f);
            self.fragments.len() - 1
        });
    }

    /// Moves the selected fragment to (x, y), snapping to the others; the position is rounded to a pixel.
    pub fn move_selected(&mut self, x: f64, y: f64, radius: f64) {
        let Some(i) = self.selected else { return };
        let mut moving = self.fragments[i].rect();
        moving.x = x;
        moving.y = y;
        let others: Vec<Rect> = self
            .fragments
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, f)| f.rect())
            .collect();
        let (sx, sy) = snap(moving, &others, radius);
        self.fragments[i].x = sx.round();
        self.fragments[i].y = sy.round();
    }

    pub fn remove_selected(&mut self) {
        if let Some(i) = self.selected.take() {
            self.fragments.remove(i);
        }
    }

    /// Bounding box of all fragments.
    pub fn bounds(&self) -> Option<Rect> {
        self.fragments
            .iter()
            .map(Fragment::rect)
            .reduce(|a, b| a.union(&b))
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surf(w: i32, h: i32) -> cairo::ImageSurface {
        cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).unwrap()
    }

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    /// Collage of 100×50 at (0,0) and 80×40 at (116,0).
    fn two_fragments() -> Collage {
        let mut c = Collage::default();
        c.add(surf(100, 50));
        c.add(surf(80, 40));
        c
    }

    #[test]
    fn test_add_appends_to_row_and_selects() {
        let c = two_fragments();
        assert_eq!(c.fragments()[0].rect(), rect(0.0, 0.0, 100.0, 50.0));
        assert_eq!(c.fragments()[1].rect(), rect(116.0, 0.0, 80.0, 40.0));
        assert_eq!(c.selected(), Some(1));
    }

    #[test]
    fn test_snap_sticks_after_neighbour_with_gap() {
        let others = [rect(0.0, 0.0, 100.0, 50.0)];
        assert_eq!(
            snap(rect(120.0, 3.0, 50.0, 50.0), &others, 8.0),
            (116.0, 0.0)
        );
    }

    #[test]
    fn test_snap_aligns_centers() {
        let others = [rect(0.0, 0.0, 100.0, 100.0)];
        assert_eq!(
            snap(rect(32.0, 200.0, 40.0, 40.0), &others, 8.0),
            (30.0, 200.0)
        );
    }

    #[test]
    fn test_snap_ignores_far_neighbours() {
        let others = [rect(0.0, 0.0, 100.0, 50.0)];
        assert_eq!(
            snap(rect(300.0, 300.0, 40.0, 40.0), &others, 8.0),
            (300.0, 300.0)
        );
    }

    #[test]
    fn test_move_selected_snaps_and_rounds() {
        let mut c = two_fragments();
        c.move_selected(110.0, -1.0, 8.0);
        assert_eq!((c.fragments()[1].x, c.fragments()[1].y), (116.0, 0.0));
        c.move_selected(200.4, 300.6, 8.0);
        assert_eq!((c.fragments()[1].x, c.fragments()[1].y), (200.0, 301.0));
    }

    #[test]
    fn test_hit_test_prefers_topmost() {
        let mut c = two_fragments();
        c.move_selected(0.0, 0.0, 0.0);
        assert_eq!(c.hit_test(10.0, 10.0), Some(1));
        assert_eq!(c.hit_test(90.0, 45.0), Some(0));
        assert_eq!(c.hit_test(500.0, 500.0), None);
    }

    #[test]
    fn test_select_raises_to_top() {
        let mut c = two_fragments();
        c.select(Some(0));
        assert_eq!(c.selected(), Some(1));
        assert_eq!(c.fragments()[1].rect().w, 100.0);
        c.select(None);
        assert_eq!(c.selected(), None);
    }

    #[test]
    fn test_remove_selected_and_select_bounds() {
        let mut c = two_fragments();
        c.remove_selected();
        assert_eq!(c.fragments().len(), 1);
        assert_eq!(c.selected(), None);
        c.select(Some(5));
        assert_eq!(c.selected(), None);
    }

    #[test]
    fn test_snap_before_neighbour_and_at_radius() {
        let others = [rect(100.0, 100.0, 100.0, 50.0)];
        assert_eq!(
            snap(rect(42.0, 65.0, 50.0, 20.0), &others, 8.0),
            (34.0, 64.0)
        );
    }

    #[test]
    fn test_bounds_support_negative_coordinates_and_add_at_top_edge() {
        let mut c = two_fragments();
        c.move_selected(-40.0, -30.0, 0.0);
        assert_eq!(c.bounds(), Some(rect(-40.0, -30.0, 140.0, 80.0)));
        c.add(surf(10, 10));
        assert_eq!(c.fragments()[2].rect(), rect(116.0, -30.0, 10.0, 10.0));
    }

    #[test]
    fn test_bounds_and_clear() {
        let mut c = two_fragments();
        assert_eq!(c.bounds(), Some(rect(0.0, 0.0, 196.0, 50.0)));
        c.clear();
        assert!(c.is_empty());
        assert_eq!(c.bounds(), None);
    }
}
