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
