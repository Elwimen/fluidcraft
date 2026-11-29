//! Orthogonal line routing and hit testing.

use fluidcraft_model::{Component, Point};

const STUB: f32 = 10.0;

/// Direction a port faces after rotation (see `PortDef::facing`).
pub fn port_dir(c: &Component, port: usize) -> Point {
    let Some(def) = c.kind.ports().get(port).copied() else {
        return Point::default();
    };
    def.facing().rotated(c.rotation)
}

fn vertical(d: Point) -> Option<bool> {
    if d.x == 0.0 && d.y == 0.0 {
        None
    } else {
        Some(d.x == 0.0)
    }
}

/// Route from port `a` (facing `da`) to port `b` (facing `db`).
pub fn route(a: Point, da: Point, b: Point, db: Point, waypoints: &[Point]) -> Vec<Point> {
    if !waypoints.is_empty() {
        let mut v = vec![a];
        v.extend_from_slice(waypoints);
        v.push(b);
        return orthogonal(&v);
    }
    let sa = a.add(Point::new(da.x * STUB, da.y * STUB));
    let sb = b.add(Point::new(db.x * STUB, db.y * STUB));
    let va = vertical(da);
    let vb = vertical(db);
    let (va, vb) = match (va, vb) {
        (None, None) => (true, true),
        (Some(x), None) => (x, x),
        (None, Some(y)) => (y, y),
        (Some(x), Some(y)) => (x, y),
    };
    let mid: Vec<Point> = match (va, vb) {
        (true, true) => {
            let my = (sa.y + sb.y) / 2.0;
            vec![Point::new(sa.x, my), Point::new(sb.x, my)]
        }
        (false, false) => {
            let mx = (sa.x + sb.x) / 2.0;
            vec![Point::new(mx, sa.y), Point::new(mx, sb.y)]
        }
        (true, false) => vec![Point::new(sa.x, sb.y)],
        (false, true) => vec![Point::new(sb.x, sa.y)],
    };
    let mut pts = vec![a, sa];
    pts.extend(mid);
    pts.push(sb);
    pts.push(b);
    simplify(pts)
}

/// Insert a corner wherever two consecutive points are not on a horizontal or vertical line.
/// The corner keeps the direction of the incoming segment, so bends stay where they were.
pub fn orthogonal(pts: &[Point]) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(pts.len() * 2);
    for p in pts {
        if let Some(prev) = out.last().copied()
            && prev.x != p.x
            && prev.y != p.y
        {
            let incoming_vertical = out
                .len()
                .checked_sub(2)
                .and_then(|i| out.get(i))
                .is_some_and(|q| q.x == prev.x && q.y != prev.y);
            let corner = if incoming_vertical {
                Point::new(p.x, prev.y)
            } else {
                Point::new(prev.x, p.y)
            };
            out.push(corner);
        }
        out.push(*p);
    }
    simplify(out)
}

/// Move segment `i` of an orthogonal route (between `pts[i]` and `pts[i + 1]`) sideways to
/// pass through `to`. End points stay on their ports: a moved end segment gets a new stub.
/// Returns the route's interior points, ready to store as waypoints.
pub fn drag_segment(pts: &[Point], i: usize, to: Point) -> Vec<Point> {
    let n = pts.len();
    if n < 2 || i + 1 >= n {
        return pts
            .get(1..n.saturating_sub(1))
            .map(<[Point]>::to_vec)
            .unwrap_or_default();
    }
    let mut v = pts.to_vec();
    let mut i = i;
    if i == 0 {
        v.insert(0, pts[0]);
        i += 1;
    }
    if i + 2 == v.len() {
        let last = v[v.len() - 1];
        v.push(last);
    }
    let (Some(a), Some(b)) = (v.get(i).copied(), v.get(i + 1).copied()) else {
        return Vec::new();
    };
    let horizontal = a.y == b.y && a.x != b.x;
    for k in [i, i + 1] {
        if let Some(p) = v.get_mut(k) {
            if horizontal {
                p.y = to.y;
            } else {
                p.x = to.x;
            }
        }
    }
    // No repeated points or zero-length jogs left behind.
    let v = simplify(v);
    let n = v.len();
    v.get(1..n.saturating_sub(1))
        .map(<[Point]>::to_vec)
        .unwrap_or_default()
}

/// A route after its ends moved by `move_a` and `move_b` (ports facing `dir_a`, `dir_b`),
/// keeping its shape: moved together it shifts along; with one end moved the segment at
/// that port slides with it and the next bend follows, so the route stays square. A
/// straight route whose ends no longer line up gets one jog halfway.
pub fn stretch(
    pts: &[Point],
    move_a: Point,
    move_b: Point,
    dir_a: Point,
    dir_b: Point,
) -> Vec<Point> {
    if pts.len() < 2 {
        return pts.to_vec();
    }
    if move_a == move_b {
        return pts.iter().map(|p| p.add(move_a)).collect();
    }
    let zero = Point::default();
    let mut v = pts.to_vec();
    if move_a != zero {
        v = stretch_start(&v, move_a, dir_a);
    }
    if move_b != zero {
        let mut r: Vec<Point> = v.into_iter().rev().collect();
        r = stretch_start(&r, move_b, dir_b);
        r.reverse();
        v = r;
    }
    orthogonal(&v)
}

/// Move the first point of an orthogonal route by `m`, dragging the next bend along.
fn stretch_start(v: &[Point], m: Point, dir: Point) -> Vec<Point> {
    let (Some(&a), Some(&p1)) = (v.first(), v.get(1)) else {
        return v.to_vec();
    };
    let a2 = a.add(m);
    if v.len() == 2 {
        if a2.x == p1.x || a2.y == p1.y {
            return vec![a2, p1];
        }
        let vertical = if a.x == p1.x && a.y != p1.y {
            true
        } else if a.y == p1.y && a.x != p1.x {
            false
        } else {
            dir.x == 0.0
        };
        let half = |x: f32, y: f32| ((x + y) / 2.0 / STUB).round() * STUB;
        return if vertical {
            let my = half(a2.y, p1.y);
            vec![a2, Point::new(a2.x, my), Point::new(p1.x, my), p1]
        } else {
            let mx = half(a2.x, p1.x);
            vec![a2, Point::new(mx, a2.y), Point::new(mx, p1.y), p1]
        };
    }
    let vertical_first = if a.x == p1.x && a.y != p1.y {
        true
    } else if a.y == p1.y && a.x != p1.x {
        false
    } else {
        dir.x == 0.0
    };
    let p1n = if vertical_first {
        Point::new(a2.x, p1.y)
    } else {
        Point::new(p1.x, a2.y)
    };
    let mut out = vec![a2];
    // Moved past the bend: leave the port straight out first instead of doubling back.
    let d = p1n.sub(a2);
    if (dir.x != 0.0 || dir.y != 0.0) && d.x * dir.x + d.y * dir.y < 0.0 {
        out.push(a2.add(Point::new(dir.x * STUB, dir.y * STUB)));
    }
    out.push(p1n);
    out.extend_from_slice(v.get(2..).unwrap_or_default());
    out
}

/// The waypoints that store `route` (its inner points). A straight route keeps one point
/// in the middle, so it stays a hand route rather than going back to the router.
pub fn as_waypoints(route: &[Point]) -> Vec<Point> {
    let n = route.len();
    if n > 2 {
        return route
            .get(1..n - 1)
            .map(<[Point]>::to_vec)
            .unwrap_or_default();
    }
    match route {
        [a, b] => vec![Point::new(
            ((a.x + b.x) / 2.0 / STUB).round() * STUB,
            ((a.y + b.y) / 2.0 / STUB).round() * STUB,
        )],
        _ => Vec::new(),
    }
}

/// Index of the segment of `pts` nearest to `p`.
pub fn nearest_segment(p: Point, pts: &[Point]) -> Option<usize> {
    pts.windows(2)
        .enumerate()
        .map(|(i, w)| match w {
            [a, b] => (i, distance_to_segment(p, *a, *b)),
            _ => (i, f32::INFINITY),
        })
        .min_by(|x, y| x.1.total_cmp(&y.1))
        .map(|(i, _)| i)
}

/// Drop repeated points and middle points of straight runs.
fn simplify(pts: Vec<Point>) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(pts.len());
    for p in pts {
        if out.last().is_some_and(|q| q.distance(p) < 0.01) {
            continue;
        }
        if out.len() >= 2 {
            let n = out.len();
            if let (Some(a), Some(b)) = (out.get(n - 2).copied(), out.get(n - 1).copied()) {
                let cross = (b.x - a.x) * (p.y - b.y) - (b.y - a.y) * (p.x - b.x);
                let dot = (b.x - a.x) * (p.x - b.x) + (b.y - a.y) * (p.y - b.y);
                if cross.abs() < 0.01 && dot >= 0.0 {
                    out.pop();
                }
            }
        }
        out.push(p);
    }
    out
}

pub fn distance_to_polyline(p: Point, pts: &[Point]) -> f32 {
    pts.windows(2)
        .map(|w| match w {
            [a, b] => distance_to_segment(p, *a, *b),
            _ => f32::INFINITY,
        })
        .fold(f32::INFINITY, f32::min)
}

fn distance_to_segment(p: Point, a: Point, b: Point) -> f32 {
    let ab = b.sub(a);
    let len2 = ab.x * ab.x + ab.y * ab.y;
    if len2 <= f32::EPSILON {
        return p.distance(a);
    }
    let t = (((p.x - a.x) * ab.x + (p.y - a.y) * ab.y) / len2).clamp(0.0, 1.0);
    p.distance(Point::new(a.x + ab.x * t, a.y + ab.y * t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aligned_vertical_ports_route_straight() {
        let r = route(
            Point::new(0.0, 100.0),
            Point::new(0.0, -1.0),
            Point::new(0.0, 20.0),
            Point::new(0.0, 1.0),
            &[],
        );
        assert_eq!(r, vec![Point::new(0.0, 100.0), Point::new(0.0, 20.0)]);
    }

    #[test]
    fn dragging_a_segment_keeps_the_route_orthogonal_and_the_ends_fixed() {
        let a = Point::new(0.0, 100.0);
        let b = Point::new(80.0, 0.0);
        let pts = route(a, Point::new(0.0, -1.0), b, Point::new(0.0, 1.0), &[]);
        for i in 0..pts.len() - 1 {
            let w = drag_segment(&pts, i, Point::new(40.0, 50.0));
            let again = route(a, Point::new(0.0, -1.0), b, Point::new(0.0, 1.0), &w);
            assert_eq!(again.first(), Some(&a));
            assert_eq!(again.last(), Some(&b));
            for s in again.windows(2) {
                assert!(s[0].x == s[1].x || s[0].y == s[1].y, "{again:?}");
            }
        }
        // A straight line becomes a detour through the dragged point.
        let straight = vec![Point::new(0.0, 0.0), Point::new(0.0, 100.0)];
        let w = drag_segment(&straight, 0, Point::new(30.0, 50.0));
        let r = orthogonal(&[vec![straight[0]], w, vec![straight[1]]].concat());
        assert!(r.iter().any(|p| p.x == 30.0), "{r:?}");
        assert_eq!(nearest_segment(Point::new(1.0, 50.0), &straight), Some(0));
        assert!(drag_segment(&[], 3, Point::default()).is_empty());
    }

    fn square(pts: &[Point]) {
        for w in pts.windows(2) {
            assert!(w[0].x == w[1].x || w[0].y == w[1].y, "{pts:?}");
        }
    }

    #[test]
    fn stretching_keeps_the_shape_square_and_the_ends_on_the_ports() {
        let up = Point::new(0.0, -1.0);
        let down = Point::new(0.0, 1.0);
        // An L-ish route: up from (0,100), across, up into (80,0).
        let r = vec![
            Point::new(0.0, 100.0),
            Point::new(0.0, 50.0),
            Point::new(80.0, 50.0),
            Point::new(80.0, 0.0),
        ];
        // Move the first end sideways: the first segment slides, the bend follows, the
        // rest is untouched.
        let s = stretch(&r, Point::new(-30.0, 0.0), Point::default(), up, down);
        square(&s);
        assert_eq!(s.first(), Some(&Point::new(-30.0, 100.0)));
        assert_eq!(s.last(), Some(&Point::new(80.0, 0.0)));
        assert!(
            s.contains(&Point::new(-30.0, 50.0)) && s.contains(&Point::new(80.0, 50.0)),
            "{s:?}"
        );
        // Move it up past the bend: it leaves its port straight out first.
        let s = stretch(&r, Point::new(0.0, -80.0), Point::default(), up, down);
        square(&s);
        assert_eq!(s.first(), Some(&Point::new(0.0, 20.0)));
        // Both ends together: the same shape, shifted.
        let d = Point::new(10.0, 20.0);
        let s = stretch(&r, d, d, up, down);
        assert_eq!(s, r.iter().map(|p| p.add(d)).collect::<Vec<_>>());
        // A straight line knocked out of line gets one jog halfway.
        let straight = vec![Point::new(0.0, 100.0), Point::new(0.0, 0.0)];
        let s = stretch(&straight, Point::new(40.0, 0.0), Point::default(), up, down);
        square(&s);
        assert_eq!(s.len(), 4, "{s:?}");
        assert_eq!(s.first(), Some(&Point::new(40.0, 100.0)));
        // Still in line: still straight.
        let s = stretch(&straight, Point::new(0.0, 20.0), Point::default(), up, down);
        assert_eq!(s.len(), 2);
        // Stored, a straight route keeps a point so it stays a hand route.
        assert_eq!(as_waypoints(&straight).len(), 1);
        assert_eq!(as_waypoints(&r), r[1..3].to_vec());
    }

    #[test]
    fn routes_are_orthogonal() {
        let r = route(
            Point::new(0.0, 100.0),
            Point::new(0.0, -1.0),
            Point::new(80.0, 0.0),
            Point::new(-1.0, 0.0),
            &[],
        );
        for w in r.windows(2) {
            assert!(w[0].x == w[1].x || w[0].y == w[1].y, "{r:?}");
        }
        assert!(distance_to_polyline(Point::new(0.0, 50.0), &r) < 0.01);
    }
}
