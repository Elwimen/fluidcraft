//! Least-cost orthogonal routing of lines ("least action").
//!
//! A line without hand-placed waypoints is routed by a search on the sheet grid. Each step
//! costs its length; a bend, running through a component, running along another network's
//! line and crossing one cost extra. The cheapest path is short, has few bends and keeps
//! clear of symbols. A line leaves each port straight out along the port's direction.
//! Lines of the same network (joined at a port or junction) may share a run for free, so a
//! fan-out from a junction reads as one trunk with branches.
//!
//! Lines with waypoints keep their hand route and count as occupied for the others. The
//! search is bounded (window and number of steps); when it gives up, the simple route
//! (`routing::route`) is used.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

use fluidcraft_model::{Component, ComponentKind, Document, LineId, Point, PortRef};

use crate::routing::{orthogonal, port_dir, route as simple_route};
use crate::symbols::bounds;

/// Grid step, sheet units.
const CELL: f32 = 10.0;
/// Costs, in sheet units of length.
const STEP: u32 = 10;
const BEND: u32 = 40;
const THROUGH: u32 = 400;
const ALONG: u32 = 80;
const CROSS: u32 = 15;
/// Clearance kept around a symbol, sheet units.
const CLEARANCE: f32 = 4.0;
/// Free space around the two ends that the search may use, in cells.
const MARGIN: i32 = 14;
/// Bounds that keep one search cheap.
const MAX_WINDOW_CELLS: i64 = 160_000;
const MAX_POPS: usize = 400_000;

/// Directions: +x, +y, -x, -y.
const DIRS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

fn dir_index(d: Point) -> Option<usize> {
    match (d.x.signum() as i32, d.y.signum() as i32) {
        (1, 0) => Some(0),
        (0, 1) => Some(1),
        (-1, 0) => Some(2),
        (0, -1) => Some(3),
        _ => None,
    }
}

fn opposite(d: usize) -> usize {
    (d + 2) % 4
}

fn cell_of(p: Point) -> (i32, i32) {
    ((p.x / CELL).round() as i32, (p.y / CELL).round() as i32)
}

fn point_of(c: (i32, i32)) -> Point {
    Point::new(c.0 as f32 * CELL, c.1 as f32 * CELL)
}

/// The sheet rectangle a component's symbol covers (rotation applied), with clearance.
fn footprint(c: &Component) -> (Point, Point) {
    let (min, max) = bounds(&c.kind);
    let corners = [
        Point::new(min.x, min.y),
        Point::new(max.x, min.y),
        Point::new(min.x, max.y),
        Point::new(max.x, max.y),
    ]
    .map(|p| c.pos.add(p.rotated(c.rotation)));
    let lo = corners
        .iter()
        .fold(Point::new(f32::INFINITY, f32::INFINITY), |a, p| {
            Point::new(a.x.min(p.x), a.y.min(p.y))
        });
    let hi = corners
        .iter()
        .fold(Point::new(f32::NEG_INFINITY, f32::NEG_INFINITY), |a, p| {
            Point::new(a.x.max(p.x), a.y.max(p.y))
        });
    (
        Point::new(lo.x - CLEARANCE, lo.y - CLEARANCE),
        Point::new(hi.x + CLEARANCE, hi.y + CLEARANCE),
    )
}

/// Grid cells already taken by routed lines: per cell, the networks and the axes they run.
#[derive(Default)]
struct Occupancy {
    cells: HashMap<(i32, i32), Vec<(usize, bool)>>,
}

impl Occupancy {
    /// Mark the cells along an orthogonal route for network `net`.
    fn mark(&mut self, pts: &[Point], net: usize) {
        for w in pts.windows(2) {
            let [a, b] = [w[0], w[1]];
            let (ca, cb) = (cell_of(a), cell_of(b));
            let horizontal = ca.1 == cb.1;
            let n = (cb.0 - ca.0).abs().max((cb.1 - ca.1).abs());
            if n > 100_000 {
                continue;
            }
            let (sx, sy) = ((cb.0 - ca.0).signum(), (cb.1 - ca.1).signum());
            for i in 0..=n {
                let cell = (ca.0 + sx * i, ca.1 + sy * i);
                let list = self.cells.entry(cell).or_default();
                if !list.contains(&(net, horizontal)) {
                    list.push((net, horizontal));
                }
            }
        }
    }

    /// Extra cost of moving into `cell` along an axis, for network `net`.
    fn cost(&self, cell: (i32, i32), horizontal: bool, net: usize) -> u32 {
        let Some(list) = self.cells.get(&cell) else {
            return 0;
        };
        let mut c = 0;
        for (other, h) in list {
            if *other == net {
                continue;
            }
            c += if *h == horizontal { ALONG } else { CROSS };
        }
        c
    }
}

/// One search: from port `a` (facing `da`) to port `b` (facing `db`).
fn search(
    a: Point,
    da: Point,
    b: Point,
    db: Point,
    obstacles: &[(Point, Point)],
    occupied: &Occupancy,
    net: usize,
) -> Option<Vec<Point>> {
    let start_dir = dir_index(da);
    let end_dir = dir_index(db);
    // The search runs between the two stubs, one cell out of each port.
    let sa = start_dir.map_or(a, |_| a.add(Point::new(da.x * CELL, da.y * CELL)));
    let sb = end_dir.map_or(b, |_| b.add(Point::new(db.x * CELL, db.y * CELL)));
    let (s, t) = (cell_of(sa), cell_of(sb));
    let x0 = s.0.min(t.0) - MARGIN;
    let y0 = s.1.min(t.1) - MARGIN;
    let x1 = s.0.max(t.0) + MARGIN;
    let y1 = s.1.max(t.1) + MARGIN;
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    if i64::from(w) * i64::from(h) > MAX_WINDOW_CELLS {
        return None;
    }
    let wu = usize::try_from(w).ok()?;
    // Only the symbols that reach into the window, as cell ranges.
    let near: Vec<(i32, i32, i32, i32)> = obstacles
        .iter()
        .map(|(lo, hi)| {
            (
                (lo.x / CELL).ceil() as i32,
                (lo.y / CELL).ceil() as i32,
                (hi.x / CELL).floor() as i32,
                (hi.y / CELL).floor() as i32,
            )
        })
        .filter(|(ax, ay, bx, by)| *bx >= x0 && *ax <= x1 && *by >= y0 && *ay <= y1)
        .collect();
    // The cells right at the two stubs are where the line must be anyway: no penalty there.
    let at_end = |c: (i32, i32)| {
        (c.0 - s.0).abs() + (c.1 - s.1).abs() <= 1 || (c.0 - t.0).abs() + (c.1 - t.1).abs() <= 1
    };
    let inside = |c: (i32, i32)| {
        !at_end(c)
            && near
                .iter()
                .any(|(ax, ay, bx, by)| c.0 >= *ax && c.0 <= *bx && c.1 >= *ay && c.1 <= *by)
    };
    // Visited states only: (best cost, parent state).
    let mut seen: HashMap<u32, (u32, u32)> = HashMap::new();
    let mut heap: BinaryHeap<Reverse<(u32, u32, u32)>> = BinaryHeap::new();
    // Distance plus the bends that cannot be avoided (a lower bound, so the result stays
    // the cheapest route).
    let heuristic = |c: (i32, i32), d: usize| {
        let (dx, dy) = (t.0 - c.0, t.1 - c.1);
        let distance = u32::try_from(dx.abs() + dy.abs())
            .unwrap_or(u32::MAX / 4)
            .saturating_mul(STEP);
        let (mx, my) = DIRS[d];
        let ahead = dx * mx + dy * my;
        let bends = if dx != 0 && dy != 0 {
            1
        } else if (dx == 0 && dy == 0) || (ahead > 0 && (dx * my - dy * mx) == 0) {
            0
        } else {
            2
        };
        // Weighted a little (×1.25): far fewer states for routes within a few percent of
        // the cheapest.
        let h = distance.saturating_add(bends * BEND);
        h.saturating_add(h / 4)
    };
    let state = |c: (i32, i32), d: usize| -> Option<u32> {
        index(c.0, c.1, x0, y0, w, h).and_then(|i| u32::try_from(i * 4 + d).ok())
    };
    let starts: Vec<usize> = match start_dir {
        Some(d) => vec![d],
        None => (0..4).collect(),
    };
    for d in starts {
        if let Some(st) = state(s, d) {
            let first = if inside(s) { THROUGH } else { 0 };
            seen.insert(st, (first, u32::MAX));
            heap.push(Reverse((first + heuristic(s, d), first, st)));
        }
    }
    // Arriving at the end stub: the last move goes into the port, against its direction.
    let into_port = end_dir.map(opposite);
    let finish_cost = |d: usize| -> Option<u32> {
        match (into_port, end_dir) {
            (Some(want), Some(face)) => {
                if d == face {
                    None
                } else if d == want {
                    Some(0)
                } else {
                    Some(BEND)
                }
            }
            _ => Some(0),
        }
    };
    let mut goal: Option<(u32, u32)> = None;
    let mut pops = 0usize;
    while let Some(Reverse((f, g, st))) = heap.pop() {
        pops += 1;
        if pops > MAX_POPS {
            break;
        }
        if let Some((bound, _)) = goal
            && f >= bound
        {
            break;
        }
        if seen.get(&st).is_some_and(|(b, _)| g > *b) {
            continue;
        }
        let idx = (st / 4) as usize;
        let d = (st % 4) as usize;
        let c = (x0 + (idx % wu) as i32, y0 + (idx / wu) as i32);
        if c == t
            && let Some(extra) = finish_cost(d)
        {
            let total = g + extra;
            if goal.is_none_or(|(b, _)| total < b) {
                goal = Some((total, st));
            }
        }
        for (nd, (dx, dy)) in DIRS.iter().enumerate() {
            if nd == opposite(d) {
                continue;
            }
            let n = (c.0 + dx, c.1 + dy);
            let Some(ns) = state(n, nd) else { continue };
            let horizontal = *dy == 0;
            let mut cost = STEP + occupied.cost(n, horizontal, net);
            if nd != d {
                cost += BEND;
            }
            if inside(n) {
                cost += THROUGH;
            }
            let ng = g.saturating_add(cost);
            if seen.get(&ns).is_none_or(|(b, _)| ng < *b) {
                seen.insert(ns, (ng, st));
                heap.push(Reverse((ng.saturating_add(heuristic(n, nd)), ng, ns)));
            }
        }
    }
    if cfg!(test) && std::env::var_os("FLUIDCRAFT_ROUTE_DEBUG").is_some() {
        eprintln!("pops {pops} seen {} window {w}x{h}", seen.len());
    }
    let (_, mut st) = goal?;
    let mut cells_rev = Vec::new();
    for _ in 0..=seen.len() {
        let idx = (st / 4) as usize;
        cells_rev.push((x0 + (idx % wu) as i32, y0 + (idx / wu) as i32));
        match seen.get(&st) {
            Some((_, p)) if *p != u32::MAX => st = *p,
            _ => break,
        }
    }
    let mut pts = vec![a];
    pts.extend(cells_rev.iter().rev().map(|c| point_of(*c)));
    pts.push(b);
    Some(orthogonal(&pts))
}

fn index(x: i32, y: i32, x0: i32, y0: i32, w: i32, h: i32) -> Option<usize> {
    let (ix, iy) = (x - x0, y - y0);
    if ix < 0 || iy < 0 || ix >= w || iy >= h {
        return None;
    }
    usize::try_from(iy * w + ix).ok()
}

/// Networks of lines: lines that share a port (a junction's, too) belong together.
fn networks(doc: &Document) -> HashMap<LineId, usize> {
    let mut parent: Vec<usize> = (0..doc.lines.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        for _ in 0..parent.len() {
            let p = parent.get(i).copied().unwrap_or(i);
            if p == i {
                break;
            }
            i = p;
        }
        i
    }
    let mut at: HashMap<PortRef, usize> = HashMap::new();
    for (i, l) in doc.lines.iter().enumerate() {
        for p in [l.a, l.b] {
            if let Some(&j) = at.get(&p) {
                let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                if let Some(slot) = parent.get_mut(ri) {
                    *slot = rj;
                }
            } else {
                at.insert(p, i);
            }
        }
    }
    doc.lines
        .iter()
        .enumerate()
        .map(|(i, l)| (l.id, root(&mut parent, i)))
        .collect()
}

/// A fingerprint of everything routes depend on: where components and their ports are, how
/// big their symbols are, and which lines run where. Parameters that change none of this
/// (pressures, delays …) leave it alone, so editing them does not re-route.
pub fn geometry_key(doc: &Document) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let point = |h: &mut std::collections::hash_map::DefaultHasher, p: Point| {
        p.x.to_bits().hash(h);
        p.y.to_bits().hash(h);
    };
    for c in &doc.components {
        c.id.hash(&mut h);
        point(&mut h, c.pos);
        c.rotation.hash(&mut h);
        let (lo, hi) = bounds(&c.kind);
        point(&mut h, lo);
        point(&mut h, hi);
        for p in c.kind.ports() {
            point(&mut h, p.offset);
        }
    }
    for l in &doc.lines {
        l.id.hash(&mut h);
        l.a.hash(&mut h);
        l.b.hash(&mut h);
        for w in &l.waypoints {
            point(&mut h, *w);
        }
    }
    h.finish()
}

/// Where a line's two ends are and which way their ports face: its route only has to be
/// found again when this changes.
pub fn line_key(doc: &Document, l: &fluidcraft_model::Line) -> Option<u64> {
    use std::hash::{Hash, Hasher};
    let ca = doc.component(l.a.component)?;
    let cb = doc.component(l.b.component)?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for p in [
        ca.port_position(l.a.port)?,
        port_dir(ca, l.a.port),
        cb.port_position(l.b.port)?,
        port_dir(cb, l.b.port),
    ] {
        p.x.to_bits().hash(&mut h);
        p.y.to_bits().hash(&mut h);
    }
    Some(h.finish())
}

/// Route the lines in `todo`. Lines with waypoints and the routes in `fixed` (what the
/// other lines look like now) count as occupied; the new ones go shortest first, each
/// counting as occupied for the next.
pub fn route_lines(
    doc: &Document,
    fixed: &HashMap<LineId, Vec<Point>>,
    todo: &[LineId],
) -> HashMap<LineId, Vec<Point>> {
    let obstacles: Vec<(Point, Point)> = doc
        .components
        .iter()
        .filter(|c| c.kind != ComponentKind::Junction)
        .map(footprint)
        .collect();
    let nets = networks(doc);
    let mut occupied = Occupancy::default();
    let ends = |l: &fluidcraft_model::Line| {
        let ca = doc.component(l.a.component)?;
        let cb = doc.component(l.b.component)?;
        Some((
            ca.port_position(l.a.port)?,
            port_dir(ca, l.a.port),
            cb.port_position(l.b.port)?,
            port_dir(cb, l.b.port),
        ))
    };
    let mut auto = Vec::new();
    for l in &doc.lines {
        let Some((a, da, b, db)) = ends(l) else {
            continue;
        };
        let net = nets.get(&l.id).copied().unwrap_or(0);
        if todo.contains(&l.id) {
            let length = (a.x - b.x).abs() + (a.y - b.y).abs();
            auto.push((length, l.id, net, a, da, b, db));
        } else if !l.waypoints.is_empty() {
            occupied.mark(&simple_route(a, da, b, db, &l.waypoints), net);
        } else if let Some(pts) = fixed.get(&l.id) {
            occupied.mark(pts, net);
        }
    }
    auto.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut out = HashMap::new();
    for (_, id, net, a, da, b, db) in auto {
        let pts = search(a, da, b, db, &obstacles, &occupied, net)
            .unwrap_or_else(|| simple_route(a, da, b, db, &[]));
        occupied.mark(&pts, net);
        out.insert(id, pts);
    }
    out
}

/// Route every line without waypoints from scratch.
#[cfg(test)]
pub fn route_all(doc: &Document) -> HashMap<LineId, Vec<Point>> {
    let todo: Vec<LineId> = doc
        .lines
        .iter()
        .filter(|l| l.waypoints.is_empty())
        .map(|l| l.id)
        .collect();
    route_lines(doc, &HashMap::new(), &todo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluidcraft_model::{Command, Editor, PortRef as P, ValveSpec, Ways};

    fn add(ed: &mut Editor, kind: ComponentKind, x: f32, y: f32) -> fluidcraft_model::ComponentId {
        match ed.execute(Command::AddComponent {
            kind,
            pos: Point::new(x, y),
            rotation: 0,
        }) {
            Ok(fluidcraft_model::command::Outcome::Component(id)) => id,
            other => panic!("{other:?}"),
        }
    }

    fn connect(
        ed: &mut Editor,
        a: fluidcraft_model::ComponentId,
        pa: usize,
        b: fluidcraft_model::ComponentId,
        pb: usize,
    ) {
        ed.execute(Command::Connect {
            a: P {
                component: a,
                port: pa,
            },
            b: P {
                component: b,
                port: pb,
            },
        })
        .unwrap();
    }

    fn bends(pts: &[Point]) -> usize {
        pts.len().saturating_sub(2)
    }

    fn orthogonal_ok(pts: &[Point]) {
        for w in pts.windows(2) {
            assert!(w[0].x == w[1].x || w[0].y == w[1].y, "{pts:?}");
        }
    }

    /// The route crosses the inside of this component's symbol.
    fn crosses(pts: &[Point], c: &Component) -> bool {
        let (lo, hi) = footprint(c);
        let (lo, hi) = (
            Point::new(lo.x + CLEARANCE + 1.0, lo.y + CLEARANCE + 1.0),
            Point::new(hi.x - CLEARANCE - 1.0, hi.y - CLEARANCE - 1.0),
        );
        pts.windows(2).any(|w| {
            let n = 40;
            (0..=n).any(|i| {
                let t = i as f32 / n as f32;
                let p = Point::new(
                    w[0].x + (w[1].x - w[0].x) * t,
                    w[0].y + (w[1].y - w[0].y) * t,
                );
                p.x > lo.x && p.x < hi.x && p.y > lo.y && p.y < hi.y
            })
        })
    }

    #[test]
    fn a_straight_shot_stays_straight() {
        let mut ed = Editor::default();
        ed.doc.components.clear();
        ed.doc.lines.clear();
        let supply = add(&mut ed, ComponentKind::supply(6.0), 0.0, 200.0);
        let gauge = add(&mut ed, ComponentKind::PressureGauge, 0.0, 0.0);
        connect(&mut ed, supply, 0, gauge, 0);
        let routes = route_all(&ed.doc);
        let pts = routes.values().next().expect("routed");
        orthogonal_ok(pts);
        assert_eq!(bends(pts), 0, "{pts:?}");
    }

    #[test]
    fn a_line_goes_around_a_symbol_in_its_way() {
        let mut ed = Editor::default();
        ed.doc.components.clear();
        ed.doc.lines.clear();
        let supply = add(&mut ed, ComponentKind::supply(6.0), 0.0, 300.0);
        let gauge = add(&mut ed, ComponentKind::PressureGauge, 0.0, 0.0);
        // A valve right on the straight path.
        let valve = add(
            &mut ed,
            ComponentKind::Valve(ValveSpec::push_button(Ways::W32)),
            -10.0,
            150.0,
        );
        connect(&mut ed, supply, 0, gauge, 0);
        let routes = route_all(&ed.doc);
        let pts = routes.values().next().expect("routed");
        orthogonal_ok(pts);
        let v = ed.doc.component(valve).expect("valve").clone();
        assert!(!crosses(pts, &v), "goes around the valve: {pts:?}");
        assert!(bends(pts) <= 4, "few bends: {pts:?}");
    }

    #[test]
    fn every_example_routes_orthogonally_and_mostly_clear_of_symbols() {
        for (name, doc) in fluidcraft_model::examples::all() {
            let routes = route_all(&doc);
            let mut through = 0;
            for l in &doc.lines {
                let Some(pts) = routes.get(&l.id) else {
                    continue;
                };
                orthogonal_ok(pts);
                assert!(pts.len() >= 2, "{name}");
                through += doc
                    .components
                    .iter()
                    .filter(|c| {
                        c.kind != ComponentKind::Junction
                            && c.id != l.a.component
                            && c.id != l.b.component
                    })
                    .filter(|c| crosses(pts, c))
                    .count();
            }
            assert!(through == 0, "{name}: {through} lines run through a symbol");
        }
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    /// `FLUIDCRAFT_ROUTE_FILE=path cargo test -p fluidcraft-ui-egui --release route_file -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a circuit file"]
    fn route_file() {
        let Ok(path) = std::env::var("FLUIDCRAFT_ROUTE_FILE") else {
            return;
        };
        let text = std::fs::read_to_string(path).expect("read");
        let mut doc = Document::from_json(&text).expect("parse");
        for tidy in [false, true] {
            if tidy {
                doc.lines.iter_mut().for_each(|l| l.waypoints.clear());
            }
            let t = std::time::Instant::now();
            let routes = route_all(&doc);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            let bends: usize = routes.values().map(|p| p.len().saturating_sub(2)).sum();
            let length: f32 = routes
                .values()
                .flat_map(|p| p.windows(2).map(|w| w[0].distance(w[1])))
                .sum();
            println!(
                "tidy={tidy}: {} auto lines in {ms:.1} ms, {bends} bends, length {length:.0}",
                routes.len()
            );
        }
    }

    /// `FLUIDCRAFT_ROUTE_FILE=in FLUIDCRAFT_ROUTE_SVG=out.svg cargo test … route_svg -- --ignored`:
    /// the old router, the new one, and the new one after tidying, side by side.
    #[test]
    #[ignore = "needs a circuit file"]
    fn route_svg() {
        let (Ok(path), Ok(out)) = (
            std::env::var("FLUIDCRAFT_ROUTE_FILE"),
            std::env::var("FLUIDCRAFT_ROUTE_SVG"),
        ) else {
            return;
        };
        let text = std::fs::read_to_string(path).expect("read");
        let doc = Document::from_json(&text).expect("parse");
        let boxes: Vec<(Point, Point)> = doc
            .components
            .iter()
            .filter(|c| c.kind != ComponentKind::Junction)
            .map(footprint)
            .collect();
        let (mut lo, mut hi) = (
            Point::new(f32::MAX, f32::MAX),
            Point::new(f32::MIN, f32::MIN),
        );
        let mut panels: Vec<Vec<Vec<Point>>> = Vec::new();
        for mode in 0..3 {
            let mut d = doc.clone();
            if mode == 2 {
                d.lines.iter_mut().for_each(|l| l.waypoints.clear());
            }
            let routes = route_all(&d);
            let mut lines = Vec::new();
            for l in &d.lines {
                let (Some(ca), Some(cb)) = (d.component(l.a.component), d.component(l.b.component))
                else {
                    continue;
                };
                let (Some(a), Some(b)) = (ca.port_position(l.a.port), cb.port_position(l.b.port))
                else {
                    continue;
                };
                let pts = match (mode, routes.get(&l.id)) {
                    (1 | 2, Some(p)) => p.clone(),
                    _ => simple_route(
                        a,
                        port_dir(ca, l.a.port),
                        b,
                        port_dir(cb, l.b.port),
                        &l.waypoints,
                    ),
                };
                for p in &pts {
                    lo = Point::new(lo.x.min(p.x), lo.y.min(p.y));
                    hi = Point::new(hi.x.max(p.x), hi.y.max(p.y));
                }
                lines.push(pts);
            }
            panels.push(lines);
        }
        for (a, b) in &boxes {
            lo = Point::new(lo.x.min(a.x), lo.y.min(a.y));
            hi = Point::new(hi.x.max(b.x), hi.y.max(b.y));
        }
        let (w, h) = (hi.x - lo.x + 80.0, hi.y - lo.y + 80.0);
        let mut svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{h}" viewBox="0 0 {} {h}"><rect width="100%" height="100%" fill="white"/>"#,
            w * 3.0,
            w * 3.0
        );
        let titles = [
            "before (old router)",
            "new router, hand routes kept",
            "new router after Tidy lines",
        ];
        for (i, lines) in panels.iter().enumerate() {
            let ox = i as f32 * w - lo.x + 40.0;
            let oy = -lo.y + 40.0;
            svg += &format!(
                r#"<text x="{}" y="30" font-size="28" font-family="sans-serif">{}</text>"#,
                i as f32 * w + 40.0,
                titles[i]
            );
            for (a, b) in &boxes {
                svg += &format!(
                    r##"<rect x="{}" y="{}" width="{}" height="{}" fill="#eef" stroke="#99a"/>"##,
                    a.x + ox,
                    a.y + oy,
                    b.x - a.x,
                    b.y - a.y
                );
            }
            for pts in lines {
                let d: Vec<String> = pts
                    .iter()
                    .map(|p| format!("{},{}", p.x + ox, p.y + oy))
                    .collect();
                svg += &format!(
                    r##"<polyline points="{}" fill="none" stroke="#c40" stroke-width="2"/>"##,
                    d.join(" ")
                );
            }
        }
        svg += "</svg>";
        std::fs::write(out, svg).expect("write");
    }
}
