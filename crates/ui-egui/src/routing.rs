//! Orthogonal line routing and hit testing.

use fluidcraft_model::{Component, Point};

const STUB: f32 = 10.0;

/// Direction a port faces, from its offset (dominant axis), after rotation. Zero for a
/// port at the component origin (junctions), which can be left in any direction.
pub fn port_dir(c: &Component, port: usize) -> Point {
    let Some(def) = c.kind.ports().get(port).copied() else {
        return Point::default();
    };
    let o = def.offset;
    let d = if o.x == 0.0 && o.y == 0.0 {
        Point::default()
    } else if o.y.abs() >= o.x.abs() {
        Point::new(0.0, o.y.signum())
    } else {
        Point::new(o.x.signum(), 0.0)
    };
    d.rotated(c.rotation)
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
        return v;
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
