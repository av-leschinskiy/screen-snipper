//! Stroke geometry: dropping jitter points, turning a polyline into a smooth curve
//! and back, distance to a line.

pub type Point = (f64, f64);

// Points per Bézier segment when a smooth curve is turned back into a polyline
const FLATTEN_STEPS: usize = 8;

/// Ramer–Douglas–Peucker: keeps the points that deviate from the simplified line
/// by more than tolerance. Endpoints always stay.
pub fn simplify(points: &[Point], tolerance: f64) -> Vec<Point> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let tolerance2 = tolerance * tolerance;
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    // Explicit stack instead of recursion: a long stroke has thousands of points
    let mut ranges = vec![(0, points.len() - 1)];
    while let Some((first, last)) = ranges.pop() {
        let (index, distance2) = (first + 1..last)
            .map(|i| {
                (
                    i,
                    distance2_to_segment(points[i], points[first], points[last]),
                )
            })
            .fold((first, 0.0), |best, d| if d.1 > best.1 { d } else { best });
        if distance2 > tolerance2 {
            keep[index] = true;
            ranges.push((first, index));
            ranges.push((index, last));
        }
    }
    points
        .iter()
        .zip(keep)
        .filter_map(|(p, k)| k.then_some(*p))
        .collect()
}

/// Squared distance from p to the segment ab.
fn distance2_to_segment(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len2).clamp(0.0, 1.0)
    };
    let (ex, ey) = (p.0 - (a.0 + t * dx), p.1 - (a.1 + t * dy));
    ex * ex + ey * ey
}

/// The smooth curve through the points (`smooth_segments`) as a polyline: hit tests
/// and bounds follow what is drawn, bulges between the points included.
pub fn flatten(points: &[Point]) -> Vec<Point> {
    let Some(&first) = points.first() else {
        return Vec::new();
    };
    let mut out = vec![first];
    let mut start = first;
    for [c1, c2, end] in smooth_segments(points) {
        for step in 1..=FLATTEN_STEPS {
            let t = step as f64 / FLATTEN_STEPS as f64;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            out.push((
                a * start.0 + b * c1.0 + c * c2.0 + d * end.0,
                a * start.1 + b * c1.1 + c * c2.1 + d * end.1,
            ));
        }
        start = end;
    }
    out
}

/// Distance from p to the polyline; for a single point — the distance to it.
pub fn distance_to_polyline(p: Point, points: &[Point]) -> f64 {
    match points {
        [] => f64::INFINITY,
        [single] => distance(p, *single),
        _ => points
            .windows(2)
            .map(|w| distance2_to_segment(p, w[0], w[1]))
            .fold(f64::INFINITY, f64::min)
            .sqrt(),
    }
}

/// Catmull-Rom spline through the points as cubic Bézier segments
/// (control 1, control 2, end), starting at the first point.
///
/// Two changes against the textbook spline: a tangent is no longer than a third of
/// its segment — after simplification a short segment next to a long one would
/// otherwise swing into a hook; and a closed stroke (first point equals last)
/// takes its neighbours around the loop, so the joint has no corner.
pub fn smooth_segments(points: &[Point]) -> impl Iterator<Item = [Point; 3]> + '_ {
    let n = points.len() as isize;
    let closed = n > 3 && points[0] == points[points.len() - 1];
    let at = move |i: isize| {
        let i = if closed {
            // The last point repeats the first: wrap over the n - 1 distinct ones
            i.rem_euclid(n - 1)
        } else {
            i.clamp(0, n - 1)
        };
        points[i as usize]
    };
    (0..n - 1).map(move |i| {
        let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let limit = distance(p1, p2) / 3.0;
        [
            offset(p1, (p2.0 - p0.0, p2.1 - p0.1), limit),
            offset(p2, (p1.0 - p3.0, p1.1 - p3.1), limit),
            p2,
        ]
    })
}

fn distance(a: Point, b: Point) -> f64 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

/// p moved along the Catmull-Rom tangent d (a sixth of it), at most limit away.
fn offset(p: Point, d: Point, limit: f64) -> Point {
    let len = d.0.hypot(d.1);
    if len == 0.0 {
        return p;
    }
    let k = (len / 6.0).min(limit) / len;
    (p.0 + d.0 * k, p.1 + d.1 * k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_simplify_drops_jitter_and_keeps_corners() {
        // Two straight runs with sub-pixel jitter and a right-angle corner
        let points = [
            (0.0, 0.0),
            (5.0, 0.3),
            (10.0, -0.2),
            (15.0, 0.0),
            (15.2, 5.0),
            (14.9, 10.0),
            (15.0, 15.0),
        ];
        assert_eq!(
            simplify(&points, 1.0),
            [(0.0, 0.0), (15.0, 0.0), (15.0, 15.0)]
        );
    }

    #[test]
    fn test_simplify_keeps_short_strokes() {
        assert_eq!(simplify(&[(1.0, 1.0)], 1.0), [(1.0, 1.0)]);
        assert_eq!(
            simplify(&[(1.0, 1.0), (1.0, 1.0)], 1.0),
            [(1.0, 1.0), (1.0, 1.0)]
        );
    }

    #[test]
    fn test_smooth_segments_pass_through_points() {
        let points = [(0.0, 0.0), (10.0, 10.0), (20.0, 0.0)];
        let segments: Vec<_> = smooth_segments(&points).collect();
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0][2], (10.0, 10.0));
        assert_eq!(segments[1][2], (20.0, 0.0));
        // The curve through the peak is horizontal there: no corner
        assert_eq!(segments[0][1].1, segments[1][0].1);
    }

    #[test]
    fn test_smooth_segments_stay_close_to_short_segments() {
        // A 2 px segment after a 1000 px one: the textbook spline swings ~74 px out
        let points = [(0.0, 0.0), (1000.0, 0.0), (1000.0, 2.0)];
        let [c1, c2, end] = smooth_segments(&points).nth(1).unwrap();
        for c in [c1, c2] {
            assert!(distance(c, (1000.0, 0.0)).min(distance(c, end)) <= 2.0 / 3.0 + 1e-9);
        }
    }

    #[test]
    fn test_smooth_segments_closed_stroke_has_no_corner_at_joint() {
        let square = [
            (0.0, 0.0),
            (100.0, 0.0),
            (100.0, 100.0),
            (0.0, 100.0),
            (0.0, 0.0),
        ];
        let segments: Vec<_> = smooth_segments(&square).collect();
        let (start, end) = (square[0], square[4]);
        // Tangents leaving the start and arriving at the end point the same way
        let out = (segments[0][0].0 - start.0, segments[0][0].1 - start.1);
        let back = (end.0 - segments[3][1].0, end.1 - segments[3][1].1);
        assert!((out.0 * back.1 - out.1 * back.0).abs() < 1e-9);
        assert!(out.0 * back.0 + out.1 * back.1 > 0.0);
    }

    #[test]
    fn test_flatten_follows_the_bulge_of_the_curve() {
        // An arch: the smooth middle segment dips below y = 0, past its points
        let arch = [(0.0, -100.0), (0.0, 0.0), (100.0, 0.0), (100.0, -100.0)];
        let curve = flatten(&arch);
        assert_eq!(curve.first(), Some(&(0.0, -100.0)));
        assert_eq!(curve.last(), Some(&(100.0, -100.0)));
        let lowest = curve.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
        assert!(lowest > 10.0);
    }

    #[test]
    fn test_distance_to_polyline() {
        let line = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)];
        assert_eq!(distance_to_polyline((5.0, 3.0), &line), 3.0);
        assert_eq!(distance_to_polyline((13.0, 5.0), &line), 3.0);
        assert_eq!(distance_to_polyline((3.0, 4.0), &[(0.0, 0.0)]), 5.0);
        assert_eq!(distance_to_polyline((0.0, 0.0), &[]), f64::INFINITY);
    }
}
