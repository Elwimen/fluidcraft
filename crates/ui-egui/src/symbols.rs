//! ISO 1219-1 style circuit symbols, drawn as vectors in code (original artwork).
//!
//! Every symbol is drawn in its own local coordinates around the port offsets defined in
//! `fluidcraft_model::component`, then rotated and scaled onto the screen by a [`Pen`].

use egui::{Color32, Painter, Pos2, Shape, Stroke, pos2, vec2};
use fluidcraft_model::{Actuation, ComponentKind, Point, PortRole};
use fluidcraft_sim::PartView;

/// Maps local symbol coordinates to the screen.
pub struct Pen<'a> {
    pub painter: &'a Painter,
    pub origin: Pos2,
    pub rotation: u8,
    pub zoom: f32,
    pub color: Color32,
    /// Draw value captions (supply pressure, gauge reading). Off in library previews.
    pub captions: bool,
}

type P = (f32, f32);

impl Pen<'_> {
    fn s(&self, p: P) -> Pos2 {
        let r = Point::new(p.0, p.1).rotated(self.rotation);
        self.origin + vec2(r.x, r.y) * self.zoom
    }

    fn stroke(&self) -> Stroke {
        Stroke::new((1.3 * self.zoom).clamp(0.8, 3.0), self.color)
    }

    fn thin(&self) -> Stroke {
        Stroke::new((0.9 * self.zoom).clamp(0.6, 2.0), self.color)
    }

    pub fn line(&self, a: P, b: P) {
        self.painter
            .line_segment([self.s(a), self.s(b)], self.stroke());
    }

    fn thin_line(&self, a: P, b: P) {
        self.painter
            .line_segment([self.s(a), self.s(b)], self.thin());
    }

    fn polyline(&self, pts: &[P]) {
        let v: Vec<Pos2> = pts.iter().map(|p| self.s(*p)).collect();
        self.painter.add(Shape::line(v, self.stroke()));
    }

    fn dashed(&self, a: P, b: P) {
        let z = self.zoom;
        self.painter.extend(Shape::dashed_line(
            &[self.s(a), self.s(b)],
            self.thin(),
            3.0 * z,
            2.0 * z,
        ));
    }

    pub fn rect(&self, a: P, b: P) {
        let pts = vec![self.s(a), self.s((b.0, a.1)), self.s(b), self.s((a.0, b.1))];
        self.painter.add(Shape::closed_line(pts, self.stroke()));
    }

    fn filled_rect(&self, a: P, b: P) {
        let pts = vec![self.s(a), self.s((b.0, a.1)), self.s(b), self.s((a.0, b.1))];
        self.painter
            .add(Shape::convex_polygon(pts, self.color, Stroke::NONE));
    }

    pub fn circle(&self, c: P, r: f32) {
        self.painter
            .circle_stroke(self.s(c), r * self.zoom, self.stroke());
    }

    fn dot(&self, c: P, r: f32) {
        self.painter
            .circle_filled(self.s(c), r * self.zoom, self.color);
    }

    fn triangle(&self, a: P, b: P, c: P, filled: bool) {
        let pts = vec![self.s(a), self.s(b), self.s(c)];
        if filled {
            self.painter
                .add(Shape::convex_polygon(pts, self.color, Stroke::NONE));
        } else {
            self.painter.add(Shape::closed_line(pts, self.thin()));
        }
    }

    /// A flow path with an arrowhead at `to`.
    fn flow(&self, from: P, to: P) {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let len = (dx * dx + dy * dy).sqrt().max(1e-3);
        let (ux, uy) = (dx / len, dy / len);
        let head = 5.0;
        let base = (to.0 - ux * head, to.1 - uy * head);
        self.line(from, base);
        let (nx, ny) = (-uy * 2.6, ux * 2.6);
        self.triangle(
            to,
            (base.0 + nx, base.1 + ny),
            (base.0 - nx, base.1 - ny),
            true,
        );
    }

    /// A blocked port inside a valve box: a stem with a cross bar.
    fn block(&self, x: f32, y_edge: f32) {
        let inward = if y_edge > 0.0 { -1.0 } else { 1.0 };
        let y = y_edge + inward * 5.0;
        self.line((x, y_edge), (x, y));
        self.line((x - 4.0, y), (x + 4.0, y));
    }

    fn spring(&self, x0: f32, x1: f32, h: f32) {
        let n = 6;
        let mut pts = vec![(x0, 0.0)];
        for i in 0..n {
            let x = x0 + (x1 - x0) * (i as f32 + 0.5) / n as f32;
            pts.push((x, if i % 2 == 0 { -h } else { h }));
        }
        pts.push((x1, 0.0));
        self.polyline(&pts);
    }

    fn arc(&self, c: P, r: f32, from_deg: f32, to_deg: f32) {
        let n = 12;
        let pts: Vec<P> = (0..=n)
            .map(|i| {
                let a = (from_deg + (to_deg - from_deg) * i as f32 / n as f32).to_radians();
                (c.0 + r * a.cos(), c.1 + r * a.sin())
            })
            .collect();
        self.polyline(&pts);
    }

    /// Text is not rotated so it stays readable.
    pub fn text(&self, at: P, s: &str, size: f32, align: egui::Align2, color: Color32) {
        self.painter.text(
            self.s(at),
            align,
            s,
            egui::FontId::proportional((size * self.zoom).clamp(6.0, 40.0)),
            color,
        );
    }
}

/// Local bounding box of a symbol, for hit testing and fitting.
pub fn bounds(kind: &ComponentKind) -> (Point, Point) {
    let b = |x0, y0, x1, y1| (Point::new(x0, y0), Point::new(x1, y1));
    match kind {
        ComponentKind::AirSupply { .. } => b(-12.0, -20.0, 12.0, 12.0),
        ComponentKind::Valve32 { .. } => b(-50.0, -20.0, 46.0, 20.0),
        ComponentKind::Valve52 { .. } => b(-60.0, -20.0, 60.0, 20.0),
        ComponentKind::SingleActingCylinder { .. } | ComponentKind::DoubleActingCylinder { .. } => {
            b(-42.0, -12.0, 46.0, 20.0)
        }
        ComponentKind::OneWayFlowControl { .. } => b(-12.0, -30.0, 22.0, 30.0),
        ComponentKind::Throttle { .. } | ComponentKind::CheckValve => b(-12.0, -30.0, 12.0, 30.0),
        ComponentKind::ShuttleValve | ComponentKind::TwoPressureValve => {
            b(-30.0, -20.0, 30.0, 12.0)
        }
        ComponentKind::PressureGauge => b(-12.0, -12.0, 12.0, 20.0),
        ComponentKind::Junction => b(-5.0, -5.0, 5.0, 5.0),
    }
}

/// Draw a component. `view` comes from the running simulation (or `None` when editing);
/// `open_ports[i]` is true when port `i` has no line.
pub fn draw(pen: &Pen, kind: &ComponentKind, view: PartView, open_ports: &[bool]) {
    match kind {
        ComponentKind::AirSupply { pressure_bar } => {
            pen.circle((0.0, 0.0), 10.0);
            pen.triangle((0.0, -6.0), (-5.0, 3.0), (5.0, 3.0), false);
            pen.line((0.0, -10.0), (0.0, -20.0));
            if pen.captions {
                pen.text(
                    (14.0, 0.0),
                    &format!("{pressure_bar:.1} bar"),
                    8.0,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
            }
        }
        ComponentKind::Valve32 {
            actuation,
            normally_open,
        } => valve32(pen, *actuation, *normally_open, spool(view)),
        ComponentKind::Valve52 { actuation } => valve52(pen, *actuation, spool(view)),
        ComponentKind::SingleActingCylinder { .. } => cylinder(pen, false, position(view)),
        ComponentKind::DoubleActingCylinder { .. } => cylinder(pen, true, position(view)),
        ComponentKind::OneWayFlowControl { .. } => {
            pen.line((0.0, 30.0), (0.0, -30.0));
            throttle(pen, 0.0, true);
            pen.polyline(&[(0.0, 18.0), (16.0, 18.0), (16.0, -18.0), (0.0, -18.0)]);
            check(pen, 16.0, 0.0);
        }
        ComponentKind::Throttle { .. } => {
            pen.line((0.0, 30.0), (0.0, -30.0));
            throttle(pen, 0.0, true);
        }
        ComponentKind::CheckValve => {
            pen.line((0.0, 30.0), (0.0, 7.0));
            pen.line((0.0, -5.0), (0.0, -30.0));
            check(pen, 0.0, 0.0);
        }
        ComponentKind::ShuttleValve | ComponentKind::TwoPressureValve => {
            logic(pen, matches!(kind, ComponentKind::ShuttleValve), view);
        }
        ComponentKind::PressureGauge => {
            pen.circle((0.0, 0.0), 10.0);
            pen.line((0.0, 10.0), (0.0, 20.0));
            let bar = match view {
                PartView::Gauge { bar } => bar,
                _ => 0.0,
            };
            let a = (-135.0 + 270.0 * (bar / 10.0).clamp(0.0, 1.0) as f32).to_radians();
            pen.line((0.0, 0.0), (7.5 * a.sin(), -7.5 * a.cos()));
            pen.dot((0.0, 0.0), 1.5);
            if matches!(view, PartView::Gauge { .. }) {
                pen.text(
                    (14.0, -2.0),
                    &format!("{bar:.2} bar"),
                    8.0,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
            }
        }
        ComponentKind::Junction => pen.dot((0.0, 0.0), 2.6),
    }
    // Exhaust ports without a line vent straight to atmosphere: ISO exhaust triangle.
    for (i, def) in kind.ports().iter().enumerate() {
        if def.role == PortRole::Exhaust && open_ports.get(i).copied().unwrap_or(true) {
            let (x, y) = (def.offset.x, def.offset.y);
            pen.triangle((x - 4.0, y), (x + 4.0, y), (x, y + 6.0), false);
        }
    }
}

fn spool(view: PartView) -> f32 {
    match view {
        PartView::Valve { spool } => spool.clamp(0.0, 1.0) as f32,
        _ => 0.0,
    }
}

fn position(view: PartView) -> f32 {
    match view {
        PartView::Cylinder { position, .. } => position.clamp(0.0, 1.0) as f32,
        _ => 0.0,
    }
}

/// Left-side actuator ending at `x_edge` (the box edge); `port_x` is the pilot port.
fn actuator_left(pen: &Pen, actuation: Actuation, x_edge: f32, port_x: f32) {
    match actuation {
        Actuation::PushButton => {
            pen.line((x_edge, 0.0), (x_edge - 6.0, 0.0));
            pen.line((x_edge - 6.0, -5.0), (x_edge - 6.0, 5.0));
            pen.arc((x_edge - 6.0, 0.0), 5.0, 90.0, 270.0);
        }
        Actuation::Toggle => {
            pen.line((x_edge, 0.0), (x_edge - 6.0, 0.0));
            pen.line((x_edge - 6.0, 0.0), (x_edge - 12.0, -7.0));
            pen.dot((x_edge - 12.0, -7.0), 1.6);
            // Detent: a notched bar above the stem.
            pen.polyline(&[
                (x_edge - 2.0, -9.0),
                (x_edge - 4.0, -6.5),
                (x_edge - 6.0, -9.0),
                (x_edge - 8.0, -6.5),
                (x_edge - 10.0, -9.0),
            ]);
        }
        Actuation::Pilot | Actuation::DoublePilot => pilot(pen, x_edge, port_x),
    }
}

/// Pilot actuator: a small box with a triangle, and a dashed pilot line to the port.
fn pilot(pen: &Pen, x_edge: f32, port_x: f32) {
    let dir = if port_x < x_edge { -1.0 } else { 1.0 };
    let outer = x_edge + dir * 8.0;
    pen.rect((x_edge.min(outer), -5.0), (x_edge.max(outer), 5.0));
    let tip = x_edge + dir * 1.5;
    let back = x_edge + dir * 6.5;
    pen.triangle((tip, 0.0), (back, -3.0), (back, 3.0), false);
    pen.dashed((outer, 0.0), (port_x, 0.0));
}

fn valve32(pen: &Pen, actuation: Actuation, normally_open: bool, s: f32) {
    let dx = 30.0 * s;
    let (l, r) = (dx - 30.0, dx);
    pen.rect((l, -15.0), (r, 15.0));
    pen.rect((r, -15.0), (r + 30.0, 15.0));
    let through = |x0: f32| pen.flow((x0 + 10.0, 15.0), (x0 + 10.0, -15.0));
    let exhaust = |x0: f32| pen.flow((x0 + 10.0, -15.0), (x0 + 20.0, 15.0));
    if normally_open {
        through(r);
        pen.block(r + 20.0, 15.0);
        exhaust(l);
        pen.block(l + 10.0, 15.0);
    } else {
        exhaust(r);
        pen.block(r + 10.0, 15.0);
        through(l);
        pen.block(l + 20.0, 15.0);
    }
    let port_x = -50.0;
    match actuation {
        Actuation::Pilot | Actuation::DoublePilot => pilot(pen, l, port_x),
        Actuation::PushButton | Actuation::Toggle => actuator_left(pen, actuation, l, port_x),
    }
    if actuation != Actuation::Toggle {
        pen.spring(r + 30.0, r + 44.0 - 8.0 * s, 4.0);
    }
    ports_stubs(pen, &[10.0, 20.0], &[10.0]);
}

fn valve52(pen: &Pen, actuation: Actuation, s: f32) {
    let dx = 40.0 * s;
    let (l, r) = (dx - 40.0, dx);
    pen.rect((l, -15.0), (r, 15.0));
    pen.rect((r, -15.0), (r + 40.0, 15.0));
    // Rest: 1→2, 4→5, 3 blocked.
    pen.flow((r + 20.0, 15.0), (r + 30.0, -15.0));
    pen.flow((r + 10.0, -15.0), (r + 10.0, 15.0));
    pen.block(r + 30.0, 15.0);
    // Actuated: 1→4, 2→3, 5 blocked.
    pen.flow((l + 20.0, 15.0), (l + 10.0, -15.0));
    pen.flow((l + 30.0, -15.0), (l + 30.0, 15.0));
    pen.block(l + 10.0, 15.0);
    actuator_left(pen, actuation, l, -60.0);
    let right = r + 40.0;
    match actuation {
        Actuation::DoublePilot => pilot(pen, right, 60.0),
        Actuation::Toggle => {}
        Actuation::PushButton | Actuation::Pilot => pen.spring(right, right + 14.0 - 8.0 * s, 4.0),
    }
    ports_stubs(pen, &[10.0, 20.0, 30.0], &[10.0, 30.0]);
}

/// Fixed port stubs between the sliding valve body and the port positions.
fn ports_stubs(pen: &Pen, bottom: &[f32], top: &[f32]) {
    for x in bottom {
        pen.thin_line((*x, 15.0), (*x, 20.0));
    }
    for x in top {
        pen.thin_line((*x, -15.0), (*x, -20.0));
    }
}

fn cylinder(pen: &Pen, double: bool, pos: f32) {
    pen.polyline(&[
        (40.0, -2.5),
        (40.0, -10.0),
        (-40.0, -10.0),
        (-40.0, 10.0),
        (40.0, 10.0),
        (40.0, 2.5),
    ]);
    let px = -36.0 + 40.0 * pos;
    pen.filled_rect((px - 2.0, -9.0), (px + 2.0, 9.0));
    pen.rect((px + 2.0, -2.5), (px + 82.0, 2.5));
    pen.thin_line((-30.0, 10.0), (-30.0, 20.0));
    if double {
        pen.thin_line((30.0, 10.0), (30.0, 20.0));
    } else {
        // Return spring in the rod chamber; the rod side breathes through a filter vent.
        let h = 6.5;
        let n = 7;
        let x0 = px + 3.0;
        let x1 = 39.0;
        let mut pts = vec![(x0, -h)];
        for i in 0..n {
            let x = x0 + (x1 - x0) * (i as f32 + 0.5) / n as f32;
            pts.push((x, if i % 2 == 0 { h } else { -h }));
        }
        pts.push((x1, if n % 2 == 0 { h } else { -h }));
        pen.polyline(&pts);
    }
}

/// Throttle: two arcs pinching the line, with an adjustment arrow.
fn throttle(pen: &Pen, x: f32, adjustable: bool) {
    pen.arc((x - 9.0, 0.0), 8.0, -60.0, 60.0);
    pen.arc((x + 9.0, 0.0), 8.0, 120.0, 240.0);
    if adjustable {
        pen.flow((x - 9.0, 9.0), (x + 9.0, -9.0));
    }
}

/// Check valve on a vertical path at (x, y): free flow upwards (port 1 → port 2).
fn check(pen: &Pen, x: f32, y: f32) {
    pen.polyline(&[(x - 6.0, y - 1.0), (x, y + 7.0), (x + 6.0, y - 1.0)]);
    pen.circle((x, y - 1.0), 4.0);
}

fn logic(pen: &Pen, or: bool, view: PartView) {
    pen.rect((-20.0, -10.0), (20.0, 10.0));
    pen.line((-20.0, 0.0), (-30.0, 0.0));
    pen.line((20.0, 0.0), (30.0, 0.0));
    pen.line((0.0, -10.0), (0.0, -20.0));
    let open = match view {
        PartView::Logic { open_input } => open_input,
        _ => 0,
    };
    // The moving part sits against the blocked input.
    let blocked_right = open == 0;
    let x = if blocked_right { 12.0 } else { -12.0 };
    if or {
        pen.polyline(&[(-20.0, -6.0), (-15.0, 0.0), (-20.0, 6.0)]);
        pen.polyline(&[(20.0, -6.0), (15.0, 0.0), (20.0, 6.0)]);
        pen.circle((x, 0.0), 4.5);
    } else {
        pen.rect((x - 5.0, -6.0), (x + 5.0, 6.0));
        pen.line((-20.0, 0.0), (x - 5.0, 0.0));
        pen.line((x + 5.0, 0.0), (20.0, 0.0));
    }
}

/// Draw a library preview of `kind` centred in `rect`.
pub fn preview(painter: &Painter, rect: egui::Rect, kind: &ComponentKind, color: Color32) {
    let (min, max) = bounds(kind);
    let w = (max.x - min.x).max(1.0);
    let h = (max.y - min.y).max(1.0);
    let zoom = ((rect.width() - 8.0) / w)
        .min((rect.height() - 8.0) / h)
        .clamp(0.2, 1.2);
    let centre = pos2((min.x + max.x) / 2.0, (min.y + max.y) / 2.0);
    let origin = rect.center() - centre.to_vec2() * zoom;
    let pen = Pen {
        painter,
        origin,
        rotation: 0,
        zoom,
        color,
        captions: false,
    };
    let open: Vec<bool> = kind.ports().iter().map(|_| true).collect();
    draw(&pen, kind, PartView::None, &open);
}
