//! ISO 1219-1 style circuit symbols, drawn as vectors in code (original artwork).
//!
//! Every symbol is drawn in its own local coordinates around the port offsets defined in
//! `fluidcraft_model::component`, then rotated and scaled onto the screen by a [`Pen`].

use egui::{Color32, Painter, Pos2, Shape, Stroke, pos2, vec2};
use fluidcraft_model::valve::SLOT;
use fluidcraft_model::{
    Actuator, ComponentKind, ContactOperation, Exhaust, Mark, Point, PortRole, ProximitySensor,
    ValveSpec,
};
use fluidcraft_sim::PartView;

mod oil;

/// Maps local symbol coordinates to the screen.
pub struct Pen<'a> {
    pub painter: &'a Painter,
    pub origin: Pos2,
    pub rotation: u8,
    pub zoom: f32,
    pub color: Color32,
    /// Draw value captions (supply pressure, gauge reading). Off in library previews.
    pub captions: bool,
    /// Fills for energized coils and lit lamps.
    pub energized: Color32,
    pub lamp_on: Color32,
    /// Hydraulic drawing conventions: filled energy triangles, tanks at return ports.
    pub hydraulic: bool,
}

type P = (f32, f32);

impl<'a> Pen<'a> {
    /// The same pen with its origin moved to local point `p` (for symbols made of others).
    fn shifted(&self, p: P) -> Pen<'a> {
        Pen {
            painter: self.painter,
            origin: self.s(p),
            rotation: self.rotation,
            zoom: self.zoom,
            color: self.color,
            captions: self.captions,
            energized: self.energized,
            lamp_on: self.lamp_on,
            hydraulic: self.hydraulic,
        }
    }

    pub fn s(&self, p: P) -> Pos2 {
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

    fn dashed_rect(&self, a: P, b: P) {
        self.dashed(a, (b.0, a.1));
        self.dashed((b.0, a.1), b);
        self.dashed(b, (a.0, b.1));
        self.dashed((a.0, b.1), a);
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
        ComponentKind::Valve(v) => {
            let lay = v.layout();
            let left = if v.has_left_pilot() {
                lay.left_pilot_x
            } else {
                lay.left_edge - SLOT * v.left.len() as f32
            };
            let right = if v.has_right_pilot() {
                lay.right_pilot_x
            } else {
                lay.right_edge + SLOT * v.right.len() as f32
            };
            b(left - 2.0, -22.0, right + 2.0, 30.0)
        }
        ComponentKind::SingleActingCylinder { .. } | ComponentKind::DoubleActingCylinder { .. } => {
            b(-42.0, -12.0, 46.0, 20.0)
        }
        ComponentKind::OneWayFlowControl { .. } => b(-12.0, -30.0, 22.0, 30.0),
        ComponentKind::PilotedCheckValve { .. } => b(-30.0, -30.0, 12.0, 30.0),
        ComponentKind::PowerUnit { .. } => b(-34.0, -30.0, 22.0, 26.0),
        ComponentKind::HydraulicPump { .. } => b(-14.0, -20.0, 24.0, 22.0),
        ComponentKind::CounterbalanceValve { .. } => b(-30.0, -30.0, 50.0, 30.0),
        ComponentKind::PilotRelief { .. } => b(-30.0, -24.0, 26.0, 30.0),
        ComponentKind::AirOilTank { .. } => b(-14.0, -30.0, 14.0, 30.0),
        ComponentKind::PressureIntensifier { .. } => b(-52.0, -18.0, 56.0, 14.0),
        ComponentKind::Tank => b(-13.0, -20.0, 13.0, 8.0),
        ComponentKind::Accumulator { .. } => b(-10.0, -16.0, 10.0, 30.0),
        ComponentKind::FlowControlValve { .. } => b(-12.0, -30.0, 24.0, 30.0),
        ComponentKind::Conditioner { .. } => b(-12.0, -30.0, 16.0, 30.0),
        ComponentKind::Manifold { outlets } => {
            let half = (f32::from((*outlets).clamp(2, 8)) - 1.0) * 10.0 + 10.0;
            b(-half, -20.0, half, 20.0)
        }
        ComponentKind::TwoHandBlock { .. } | ComponentKind::PneumaticCounter { .. } => {
            b(-40.0, -20.0, 40.0, 20.0)
        }
        ComponentKind::StepperModule { .. } => b(-50.0, -20.0, 50.0, 20.0),
        ComponentKind::ProportionalValve { .. } => {
            let (min, max) = bounds(&ComponentKind::Valve(proportional_spec()));
            let u = fluidcraft_model::component::PROPORTIONAL_U;
            b(min.x.min(u.x - 2.0), min.y, max.x, max.y)
        }
        ComponentKind::ProportionalRegulator { .. } => b(-32.0, -30.0, 40.0, 30.0),
        ComponentKind::MultiPositionCylinder { .. } => b(-62.0, -12.0, 110.0, 20.0),
        ComponentKind::FluidicMuscle { .. } => b(-42.0, -16.0, 50.0, 16.0),
        ComponentKind::VacuumGenerator { .. } => b(-30.0, -12.0, 36.0, 20.0),
        ComponentKind::SuctionCup { .. } => b(-14.0, -20.0, 14.0, 16.0),
        ComponentKind::VacuumSwitch { .. } => b(-40.0, -20.0, 8.0, 20.0),
        ComponentKind::Orifice { .. } | ComponentKind::ShutOffValve { .. } => {
            b(-10.0, -30.0, 12.0, 30.0)
        }
        ComponentKind::DoubleFlowControl { .. } => b(-12.0, -40.0, 24.0, 40.0),
        ComponentKind::PressureControlValve { .. } => b(-16.0, -30.0, 20.0, 30.0),
        ComponentKind::PressureRegulator { .. } => b(-22.0, -30.0, 28.0, 30.0),
        ComponentKind::PressureReliefValve { .. } => b(-16.0, -24.0, 20.0, 30.0),
        ComponentKind::TimeDelayValve { .. } => b(-62.0, -24.0, 48.0, 30.0),
        ComponentKind::QuickExhaustValve => b(-12.0, -30.0, 36.0, 12.0),
        ComponentKind::Silencer | ComponentKind::Plug => b(-6.0, -10.0, 6.0, 10.0),
        ComponentKind::FlowMeter => b(-12.0, -30.0, 12.0, 30.0),
        ComponentKind::SemiRotaryActuator { .. } | ComponentKind::AirMotor { .. } => {
            b(-24.0, -20.0, 26.0, 30.0)
        }
        ComponentKind::Throttle { .. } | ComponentKind::CheckValve { .. } => {
            b(-12.0, -30.0, 12.0, 30.0)
        }
        ComponentKind::ShuttleValve | ComponentKind::TwoPressureValve => {
            b(-30.0, -20.0, 30.0, 12.0)
        }
        ComponentKind::PressureGauge => b(-12.0, -12.0, 12.0, 20.0),
        ComponentKind::Junction => b(-5.0, -5.0, 5.0, 5.0),
        ComponentKind::Reservoir { .. } => b(-21.0, -20.0, 21.0, 20.0),
        ComponentKind::Tube { .. } => b(-8.0, -30.0, 8.0, 30.0),
        ComponentKind::ElectricSupply | ComponentKind::ElectricGround => {
            b(-14.0, -10.0, 14.0, 10.0)
        }
        ComponentKind::Contact { .. } => b(-22.0, -20.0, 8.0, 20.0),
        ComponentKind::PressureSwitch { .. } => b(-40.0, -20.0, 8.0, 20.0),
        ComponentKind::RelayCoil { .. } | ComponentKind::SolenoidCoil | ComponentKind::Lamp => {
            b(-10.0, -20.0, 10.0, 20.0)
        }
        ComponentKind::CounterCoil { .. } => b(-10.0, -20.0, 40.0, 20.0),
        ComponentKind::AnalogSetpoint { .. } | ComponentKind::AnalogPositionSensor { .. } => {
            b(-14.0, -12.0, 20.0, 12.0)
        }
        ComponentKind::AnalogPressureSensor { .. } => b(-14.0, -12.0, 20.0, 20.0),
        ComponentKind::AnalogFlowSensor { .. } => b(-12.0, -30.0, 20.0, 30.0),
        ComponentKind::Controller { .. } => b(-30.0, -18.0, 30.0, 18.0),
        ComponentKind::AnalogComparator { .. } => b(-40.0, -20.0, 8.0, 20.0),
        // With the band caption to the right of the contacts.
        ComponentKind::TwoPointController { .. } => b(-40.0, -20.0, 36.0, 20.0),
        ComponentKind::ThreePointController { .. } => b(-40.0, -20.0, 56.0, 20.0),
        ComponentKind::AnalogSum { .. } => b(-30.0, -16.0, 30.0, 16.0),
        ComponentKind::AnalogScale { .. }
        | ComponentKind::AnalogRateLimiter { .. }
        | ComponentKind::AnalogLag { .. } => b(-30.0, -14.0, 30.0, 14.0),
        ComponentKind::LogicGroup { .. } => b(-50.0, -20.0, 50.0, 20.0),
        ComponentKind::StepSequencer { steps } => {
            let n = f32::from(fluidcraft_model::component::sequencer_steps(*steps));
            b(-80.0, -20.0, 30.0 * n - 50.0, 20.0)
        }
        ComponentKind::Drain { .. } => b(-8.0, -10.0, 8.0, 10.0),
        ComponentKind::TandemCylinder { .. } => b(-62.0, -12.0, 120.0, 20.0),
        ComponentKind::ValveDrive { valve, .. } => {
            let (c0, c1) = bounds(&drive_cylinder());
            let (v0, v1) = bounds(&ComponentKind::Valve(valve.clone()));
            let o = fluidcraft_model::component::VALVE_DRIVE_VALVE;
            b(
                c0.x.min(v0.x + o.x),
                c0.y.min(v0.y + o.y),
                c1.x.max(v1.x + o.x),
                c1.y.max(v1.y + o.y),
            )
        }
    }
}

/// The drive part of a [`ComponentKind::ValveDrive`], drawn as a rodless cylinder.
fn drive_cylinder() -> ComponentKind {
    if let ComponentKind::DoubleActingCylinder {
        bore_mm,
        rod_mm,
        stroke_mm,
        load_kg,
        marks,
        options,
        through_rod,
        ..
    } = ComponentKind::double_acting(100.0)
    {
        ComponentKind::DoubleActingCylinder {
            bore_mm,
            rod_mm,
            stroke_mm,
            load_kg,
            marks,
            options,
            through_rod,
            rodless: true,
        }
    } else {
        ComponentKind::double_acting(100.0)
    }
}

/// Draw a component. `view` comes from the running simulation (or `None` when editing);
/// `open_ports[i]` is true when port `i` has no line.
pub fn draw(pen: &Pen, kind: &ComponentKind, view: PartView, open_ports: &[bool]) {
    match kind {
        ComponentKind::AirSupply { pressure_bar, .. } => {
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
        ComponentKind::Valve(spec) => valve(pen, spec, spool(view), open_ports),
        ComponentKind::SingleActingCylinder {
            stroke_mm,
            marks,
            options,
            spring_extends: true,
            ..
        } => {
            spring_extend_cylinder(pen, position(view));
            cushions(pen, options.cushion_mm > 0.0);
            cylinder_marks(pen, *stroke_mm, marks);
        }
        ComponentKind::DoubleActingCylinder {
            stroke_mm,
            marks,
            options,
            rodless: true,
            ..
        } => {
            rodless(pen, position(view));
            cushions(pen, options.cushion_mm > 0.0);
            cylinder_marks(pen, *stroke_mm, marks);
        }
        ComponentKind::SingleActingCylinder {
            stroke_mm,
            marks,
            options,
            ..
        } => {
            cylinder(pen, false, false, position(view));
            cushions(pen, options.cushion_mm > 0.0);
            cylinder_marks(pen, *stroke_mm, marks);
        }
        ComponentKind::DoubleActingCylinder {
            stroke_mm,
            marks,
            options,
            through_rod,
            ..
        } => {
            cylinder(pen, true, *through_rod, position(view));
            cushions(pen, options.cushion_mm > 0.0);
            cylinder_marks(pen, *stroke_mm, marks);
        }
        ComponentKind::SemiRotaryActuator { swing_deg, .. } => {
            semi_rotary(pen, *swing_deg, position(view))
        }
        ComponentKind::AirMotor { .. } => air_motor(pen, view),
        ComponentKind::PilotedCheckValve { .. } => {
            pen.line((0.0, 30.0), (0.0, 7.0));
            pen.line((0.0, -5.0), (0.0, -30.0));
            check(pen, 0.0, 0.0);
            pen.dashed((-30.0, 0.0), (-6.0, 0.0));
        }
        ComponentKind::PressureRegulator {
            set_bar,
            service_unit,
            relieving,
        } => regulator(pen, *set_bar, *service_unit, *relieving),
        ComponentKind::PressureReliefValve { set_bar } => relief(pen, *set_bar),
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
        ComponentKind::CheckValve { .. } => {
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
            let full = if pen.hydraulic { 100.0 } else { 10.0 };
            let a = (-135.0 + 270.0 * (bar / full).clamp(0.0, 1.0) as f32).to_radians();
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
        ComponentKind::Reservoir { volume_l } => {
            pen.line((-12.0, -8.0), (12.0, -8.0));
            pen.line((-12.0, 8.0), (12.0, 8.0));
            pen.arc((-12.0, 0.0), 8.0, 90.0, 270.0);
            pen.arc((12.0, 0.0), 8.0, -90.0, 90.0);
            pen.line((0.0, 8.0), (0.0, 20.0));
            pen.line((0.0, -8.0), (0.0, -20.0));
            if pen.captions {
                pen.text(
                    (22.0, 0.0),
                    &format!("{volume_l} l"),
                    7.5,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
            }
        }
        ComponentKind::Tube {
            length_m,
            inner_diameter_mm,
        } => {
            pen.line((0.0, 30.0), (0.0, 18.0));
            pen.line((0.0, -18.0), (0.0, -30.0));
            pen.rect((-2.5, -18.0), (2.5, 18.0));
            pen.thin_line((0.0, -14.0), (0.0, 14.0));
            if pen.captions {
                pen.text(
                    (6.0, 0.0),
                    &format!("{length_m} m  Ø{inner_diameter_mm}"),
                    7.0,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
            }
        }
        ComponentKind::ElectricSupply => {
            pen.line((-12.0, 0.0), (12.0, 0.0));
            pen.line((0.0, 0.0), (0.0, 10.0));
            pen.text(
                (0.0, -2.0),
                "+24 V",
                7.5,
                egui::Align2::CENTER_BOTTOM,
                pen.color,
            );
        }
        ComponentKind::ElectricGround => {
            pen.line((-12.0, 0.0), (12.0, 0.0));
            pen.line((0.0, 0.0), (0.0, -10.0));
            pen.text((0.0, 2.0), "0 V", 7.5, egui::Align2::CENTER_TOP, pen.color);
        }
        ComponentKind::Contact {
            normally_closed,
            operation,
        } => {
            let closed = contact_closed(view, *normally_closed);
            contact(pen, *normally_closed, closed);
            contact_operator(pen, operation);
        }
        ComponentKind::PressureSwitch {
            normally_closed,
            threshold_bar,
        } => {
            let closed = contact_closed(view, *normally_closed);
            contact(pen, *normally_closed, closed);
            pen.dashed((-4.0, 0.0), (-24.0, 0.0));
            pen.rect((-34.0, -6.0), (-24.0, 6.0));
            pen.text(
                (-29.0, 0.0),
                "p",
                7.0,
                egui::Align2::CENTER_CENTER,
                pen.color,
            );
            pen.line((-34.0, 0.0), (-40.0, 0.0));
            if pen.captions {
                pen.text(
                    (-29.0, -8.0),
                    &format!("{threshold_bar} bar"),
                    6.5,
                    egui::Align2::CENTER_BOTTOM,
                    pen.color,
                );
            }
        }
        ComponentKind::CounterCoil { preset } => {
            let (count, done) = match view {
                PartView::Count { count, preset } => (count, count >= preset),
                _ => (0, false),
            };
            // Count coil with a count mark, reset coil beside it.
            coil(pen, done);
            pen.line((-4.0, 3.0), (0.0, -3.0));
            pen.line((0.0, -3.0), (4.0, 3.0));
            pen.rect((21.0, -7.0), (39.0, 7.0));
            pen.line((30.0, -20.0), (30.0, -7.0));
            pen.line((30.0, 7.0), (30.0, 20.0));
            pen.text(
                (30.0, 0.0),
                "R",
                7.0,
                egui::Align2::CENTER_CENTER,
                pen.color,
            );
            if pen.captions {
                pen.text(
                    (15.0, -12.0),
                    &format!("{count}/{preset}"),
                    6.5,
                    egui::Align2::CENTER_BOTTOM,
                    pen.color,
                );
            }
        }
        ComponentKind::RelayCoil {
            on_delay_s,
            off_delay_s,
        } => {
            coil(pen, energized(view));
            if *on_delay_s > 0.0 || *off_delay_s > 0.0 {
                // Timer relay: a second, half-filled box on the side.
                pen.rect((-16.0, -7.0), (-9.0, 7.0));
                pen.filled_rect((-16.0, 0.0), (-9.0, 7.0));
                if pen.captions {
                    let text = match (*on_delay_s > 0.0, *off_delay_s > 0.0) {
                        (true, false) => format!("on {on_delay_s} s"),
                        (false, true) => format!("off {off_delay_s} s"),
                        _ => format!("{on_delay_s}/{off_delay_s} s"),
                    };
                    pen.text(
                        (12.0, 0.0),
                        &text,
                        6.5,
                        egui::Align2::LEFT_CENTER,
                        pen.color,
                    );
                }
            }
        }
        ComponentKind::SolenoidCoil => {
            coil(pen, energized(view));
            pen.line((-9.0, 7.0), (9.0, -7.0));
        }
        ComponentKind::Lamp => {
            if energized(view) {
                pen.painter
                    .circle_filled(pen.s((0.0, 0.0)), 7.0 * pen.zoom, pen.lamp_on);
            }
            pen.circle((0.0, 0.0), 7.0);
            pen.line((-5.0, -5.0), (5.0, 5.0));
            pen.line((-5.0, 5.0), (5.0, -5.0));
            pen.line((0.0, -7.0), (0.0, -20.0));
            pen.line((0.0, 7.0), (0.0, 20.0));
        }
        _ => draw_more(pen, kind, view, open_ports),
    }
}

/// The rest of [`draw`]: pressure, flow and vacuum components and special actuators.
fn draw_more(pen: &Pen, kind: &ComponentKind, view: PartView, open_ports: &[bool]) {
    match kind {
        ComponentKind::MultiPositionCylinder { .. } => multi_cylinder(pen, position(view)),
        ComponentKind::FluidicMuscle { .. } => muscle(pen, position(view)),
        ComponentKind::VacuumGenerator { .. } => {
            pen.line((-30.0, 0.0), (-14.0, 0.0));
            pen.rect((-14.0, -10.0), (14.0, 10.0));
            pen.polyline(&[(-10.0, -6.0), (0.0, -2.0), (10.0, -6.0)]);
            pen.polyline(&[(-10.0, 6.0), (0.0, 2.0), (10.0, 6.0)]);
            pen.flow((-12.0, 0.0), (12.0, 0.0));
            pen.line((0.0, 2.0), (0.0, 20.0));
            pen.line((14.0, 0.0), (30.0, 0.0));
            if open_ports.get(1).copied().unwrap_or(true) {
                pen.triangle((30.0, -4.0), (30.0, 4.0), (36.0, 0.0), false);
            }
        }
        ComponentKind::SuctionCup { .. } => {
            pen.line((0.0, -20.0), (0.0, -6.0));
            pen.polyline(&[(-12.0, 6.0), (-4.0, -6.0), (4.0, -6.0), (12.0, 6.0)]);
            if let PartView::Cup {
                vacuum_bar,
                part,
                holding,
            } = view
            {
                if part {
                    // A part that is not held hangs a little below the cup.
                    let drop = if holding { 0.0 } else { 4.0 };
                    pen.filled_rect((-14.0, 7.0 + drop), (14.0, 12.0 + drop));
                }
                pen.text(
                    (14.0, -10.0),
                    &format!("-{vacuum_bar:.2} bar"),
                    7.0,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
            }
        }
        ComponentKind::VacuumSwitch {
            normally_closed,
            threshold_bar,
        } => {
            let closed = contact_closed(view, *normally_closed);
            contact(pen, *normally_closed, closed);
            pen.dashed((-4.0, 0.0), (-24.0, 0.0));
            pen.rect((-34.0, -6.0), (-24.0, 6.0));
            pen.text(
                (-29.0, 0.0),
                "-p",
                6.5,
                egui::Align2::CENTER_CENTER,
                pen.color,
            );
            pen.line((-34.0, 0.0), (-40.0, 0.0));
            if pen.captions {
                pen.text(
                    (-29.0, -8.0),
                    &format!("-{threshold_bar} bar"),
                    6.5,
                    egui::Align2::CENTER_BOTTOM,
                    pen.color,
                );
            }
        }
        ComponentKind::Orifice {
            diameter_mm,
            nozzle,
        } => {
            pen.line((0.0, 30.0), (0.0, -30.0));
            if *nozzle {
                throttle(pen, 0.0, false);
            } else {
                pen.polyline(&[(-9.0, -6.0), (-2.0, 0.0), (-9.0, 6.0)]);
                pen.polyline(&[(9.0, -6.0), (2.0, 0.0), (9.0, 6.0)]);
            }
            if pen.captions {
                pen.text(
                    (11.0, 0.0),
                    &format!("Ø{diameter_mm}"),
                    7.0,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
            }
        }
        ComponentKind::ShutOffValve { open } => {
            let open = match view {
                PartView::Open { open } => open,
                _ => *open,
            };
            pen.line((0.0, 30.0), (0.0, 7.0));
            pen.line((0.0, -7.0), (0.0, -30.0));
            pen.triangle((-6.0, -7.0), (6.0, -7.0), (0.0, 0.0), !open);
            pen.triangle((-6.0, 7.0), (6.0, 7.0), (0.0, 0.0), !open);
            // Hand lever: along the line when open, across it when closed.
            if open {
                pen.line((0.0, 0.0), (10.0, -4.0));
            } else {
                pen.line((0.0, 0.0), (10.0, 0.0));
            }
        }
        ComponentKind::DoubleFlowControl { .. } => {
            pen.line((0.0, 40.0), (0.0, -40.0));
            throttle_at(pen, 0.0, 15.0);
            throttle_at(pen, 0.0, -15.0);
            pen.polyline(&[(0.0, 27.0), (16.0, 27.0), (16.0, 3.0), (0.0, 3.0)]);
            pen.polyline(&[(0.0, -3.0), (16.0, -3.0), (16.0, -27.0), (0.0, -27.0)]);
            // Lower bypass frees 2 -> 1 (downwards), upper frees 1 -> 2.
            pen.polyline(&[(10.0, 16.0), (16.0, 8.0), (22.0, 16.0)]);
            pen.circle((16.0, 16.0), 4.0);
            check(pen, 16.0, -15.0);
        }
        ComponentKind::PressureControlValve { set_bar, opening } => {
            pen.line((0.0, 30.0), (0.0, 10.0));
            pen.line((0.0, -10.0), (0.0, -30.0));
            pen.rect((-10.0, -10.0), (10.0, 10.0));
            if *opening {
                // Normally closed, piloted from the inlet.
                pen.flow((4.0, 10.0), (4.0, -10.0));
                pen.dashed((0.0, 20.0), (-14.0, 20.0));
                pen.dashed((-14.0, 20.0), (-14.0, 6.0));
                pen.dashed((-14.0, 6.0), (-10.0, 6.0));
            } else {
                // Normally open, piloted from the outlet.
                pen.flow((0.0, 10.0), (0.0, -10.0));
                pen.dashed((0.0, -20.0), (-14.0, -20.0));
                pen.dashed((-14.0, -20.0), (-14.0, 6.0));
                pen.dashed((-14.0, 6.0), (-10.0, 6.0));
            }
            set_spring(pen, 14.0, 8.0, -8.0);
            pen.line((10.0, 0.0), (11.0, 0.0));
            if pen.captions {
                pen.text(
                    (20.0, -12.0),
                    &format!("{set_bar:.1} bar"),
                    7.0,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
            }
        }
        ComponentKind::TimeDelayValve {
            normally_open,
            opening_pct,
        } => {
            let mut spec = ValveSpec::pilot(fluidcraft_model::Ways::W32);
            spec.normally_open = *normally_open;
            valve(pen, &spec, spool(view), open_ports);
            // Adjustable throttle and reservoir on the pilot line, in one housing.
            pen.line((-60.0, 0.0), (-58.0, 0.0));
            pen.rect((-58.0, -3.0), (-52.0, 3.0));
            pen.flow((-58.0, 3.0), (-52.0, -3.0));
            pen.line((-45.0, 0.0), (-45.0, -8.0));
            pen.line((-49.0, -9.0), (-41.0, -9.0));
            pen.arc((-49.0, -12.0), 3.0, 90.0, 270.0);
            pen.arc((-41.0, -12.0), 3.0, -90.0, 90.0);
            pen.line((-49.0, -15.0), (-41.0, -15.0));
            pen.dashed_rect((-62.0, -24.0), (48.0, 28.0));
            if pen.captions {
                pen.text(
                    (-45.0, -17.0),
                    &format!("{opening_pct:.0} %"),
                    6.5,
                    egui::Align2::CENTER_BOTTOM,
                    pen.color,
                );
            }
        }
        ComponentKind::QuickExhaustValve => {
            pen.rect((-10.0, -12.0), (10.0, 12.0));
            pen.line((0.0, 30.0), (0.0, 12.0));
            pen.line((0.0, -12.0), (0.0, -30.0));
            pen.line((10.0, 0.0), (30.0, 0.0));
            pen.circle((0.0, 3.0), 3.5);
            pen.polyline(&[(-6.0, 9.0), (0.0, 6.5), (6.0, 9.0)]);
            if open_ports.get(2).copied().unwrap_or(true) {
                pen.triangle((30.0, -4.0), (30.0, 4.0), (36.0, 0.0), false);
            }
        }
        ComponentKind::Silencer => {
            pen.line((0.0, -10.0), (0.0, -6.0));
            pen.rect((-5.0, -6.0), (5.0, 8.0));
            for x in [-2.5, 0.0, 2.5] {
                pen.thin_line((x, -4.0), (x, 6.0));
            }
        }
        ComponentKind::Plug => {
            pen.line((0.0, -10.0), (0.0, -3.0));
            pen.filled_rect((-5.0, -3.0), (5.0, 0.0));
        }
        ComponentKind::FlowMeter => {
            pen.line((0.0, 30.0), (0.0, 9.0));
            pen.line((0.0, -9.0), (0.0, -30.0));
            pen.circle((0.0, 0.0), 9.0);
            pen.flow((0.0, 6.0), (0.0, -6.0));
            if let PartView::Flow { l_min } = view {
                pen.text(
                    (12.0, 0.0),
                    &format!("{l_min:.0} l/min"),
                    7.5,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
            }
        }
        ComponentKind::Conditioner { element } => conditioner(pen, *element),
        ComponentKind::Manifold { outlets } => {
            let n = f32::from((*outlets).clamp(2, 8));
            let half = (n - 1.0) * 10.0 + 8.0;
            pen.rect((-half, -8.0), (half, 8.0));
            pen.line((0.0, 8.0), (0.0, 20.0));
            for i in 0..(n as usize) {
                let x = (i as f32 - (n - 1.0) / 2.0) * 20.0;
                pen.line((x, -8.0), (x, -20.0));
                pen.thin_line((0.0, 0.0), (x, -8.0));
            }
        }
        _ => draw_blocks(pen, kind, view, open_ports),
    }
}

/// Hydraulic supply parts, logic blocks and proportional valves.
fn draw_blocks(pen: &Pen, kind: &ComponentKind, view: PartView, open_ports: &[bool]) {
    if draw_signal_blocks(pen, kind, view) {
        return;
    }
    match kind {
        ComponentKind::TwoHandBlock { .. } => {
            logic_box(pen, (-30.0, -12.0), (30.0, 12.0), "& t", active(view));
            pen.line((-40.0, 0.0), (-30.0, 0.0));
            pen.line((30.0, 0.0), (40.0, 0.0));
            pen.line((0.0, 12.0), (0.0, 20.0));
            pen.line((0.0, -12.0), (0.0, -20.0));
        }
        ComponentKind::AnalogSetpoint { volts } => {
            // A potentiometer: resistor with a wiper arrow.
            pen.rect((-12.0, -4.0), (12.0, 4.0));
            pen.flow((-8.0, 9.0), (8.0, -9.0));
            pen.line((12.0, 0.0), (20.0, 0.0));
            signal_caption(pen, view, Some(*volts));
        }
        ComponentKind::AnalogPressureSensor { .. } => {
            sensor_box(pen, "p");
            pen.line((0.0, 10.0), (0.0, 20.0));
            signal_caption(pen, view, None);
        }
        ComponentKind::AnalogPositionSensor { cylinder } => {
            sensor_box(pen, "s");
            if pen.captions && !cylinder.is_empty() {
                pen.text(
                    (0.0, 12.0),
                    cylinder,
                    6.5,
                    egui::Align2::CENTER_TOP,
                    pen.color,
                );
            }
            signal_caption(pen, view, None);
        }
        ComponentKind::AnalogFlowSensor { .. } => {
            pen.line((0.0, 30.0), (0.0, 10.0));
            pen.line((0.0, -10.0), (0.0, -30.0));
            sensor_box(pen, "Q");
            signal_caption(pen, view, None);
        }
        ComponentKind::Controller { .. } => {
            pen.rect((-20.0, -16.0), (20.0, 16.0));
            pen.text(
                (0.0, -2.0),
                "PID",
                8.0,
                egui::Align2::CENTER_CENTER,
                pen.color,
            );
            // A small step response inside.
            pen.polyline(&[(-12.0, 11.0), (-6.0, 11.0), (-6.0, 6.0), (12.0, 6.0)]);
            pen.line((-30.0, -10.0), (-20.0, -10.0));
            pen.line((-30.0, 10.0), (-20.0, 10.0));
            pen.line((20.0, 0.0), (30.0, 0.0));
            if pen.captions
                && let PartView::Signal { volts } = view
            {
                pen.text(
                    (22.0, -3.0),
                    &format!("{volts:+.2} V"),
                    6.5,
                    egui::Align2::LEFT_BOTTOM,
                    pen.color,
                );
            }
        }
        ComponentKind::AnalogComparator {
            normally_closed,
            threshold_v,
        } => {
            contact(
                pen,
                *normally_closed,
                contact_closed(view, *normally_closed),
            );
            pen.dashed((-4.0, 0.0), (-20.0, 0.0));
            pen.rect((-34.0, -6.0), (-20.0, 6.0));
            pen.text(
                (-27.0, 0.0),
                "U>",
                6.0,
                egui::Align2::CENTER_CENTER,
                pen.color,
            );
            pen.line((-40.0, 0.0), (-34.0, 0.0));
            if pen.captions {
                pen.text(
                    (-27.0, -8.0),
                    &format!("{threshold_v} V"),
                    6.5,
                    egui::Align2::CENTER_BOTTOM,
                    pen.color,
                );
            }
        }
        ComponentKind::LogicGroup { and } => {
            logic_box(
                pen,
                (-50.0, -10.0),
                (50.0, 10.0),
                if *and { "&" } else { "\u{2265}1" },
                false,
            );
            for x in [-40.0, 0.0, 40.0] {
                pen.line((x, 10.0), (x, 20.0));
            }
            pen.line((0.0, -10.0), (0.0, -20.0));
        }
        ComponentKind::StepSequencer { steps } => {
            let n = fluidcraft_model::component::sequencer_steps(*steps);
            let active = match view {
                PartView::Count { count, .. } => count,
                _ => 0,
            };
            let right = 30.0 * f32::from(n) - 50.0;
            for i in 0..n {
                let x = -40.0 + 30.0 * f32::from(i);
                if u32::from(i) + 1 == active {
                    pen.painter.rect_filled(
                        egui::Rect::from_two_pos(pen.s((x - 10.0, -12.0)), pen.s((x + 20.0, 12.0))),
                        0.0,
                        pen.energized,
                    );
                }
                pen.line((x - 10.0, -12.0), (x - 10.0, 12.0));
                pen.text(
                    (x + 5.0, 0.0),
                    &(i + 1).to_string(),
                    8.0,
                    egui::Align2::CENTER_CENTER,
                    pen.color,
                );
                pen.line((x, -12.0), (x, -20.0));
                pen.line((x + 10.0, 12.0), (x + 10.0, 20.0));
            }
            pen.rect((-70.0, -12.0), (right, 12.0));
            pen.text(
                (-62.0, -3.0),
                "St",
                6.5,
                egui::Align2::LEFT_CENTER,
                pen.color,
            );
            pen.line((-80.0, 0.0), (-70.0, 0.0));
            pen.line((-80.0, 10.0), (-70.0, 10.0));
            pen.line((-60.0, 12.0), (-60.0, 20.0));
        }
        ComponentKind::Drain { automatic } => {
            pen.line((0.0, -10.0), (0.0, -6.0));
            pen.polyline(&[(-7.0, -6.0), (7.0, -6.0), (0.0, 4.0), (-7.0, -6.0)]);
            pen.line((0.0, 4.0), (0.0, 9.0));
            pen.line((-3.0, 9.0), (3.0, 9.0));
            if *automatic {
                pen.circle((0.0, -2.5), 1.8);
            }
        }
        ComponentKind::TandemCylinder { .. } => tandem_cylinder(pen, position(view)),
        ComponentKind::ValveDrive { valve: spec, .. } => {
            draw(pen, &drive_cylinder(), view, &[false, false]);
            // Inside passages: valve port 4 to chamber A, port 2 to chamber B.
            pen.polyline(&[(-30.0, 20.0), (-30.0, 30.0), (-10.0, 30.0), (-10.0, 40.0)]);
            pen.polyline(&[(30.0, 20.0), (30.0, 30.0), (10.0, 30.0), (10.0, 40.0)]);
            let o = fluidcraft_model::component::VALVE_DRIVE_VALVE;
            let mut outside = open_ports.iter().copied();
            let valve_open: Vec<bool> = (0..spec.ports().len())
                .map(|i| {
                    if i == 1 || i == 3 {
                        false
                    } else {
                        outside.next().unwrap_or(true)
                    }
                })
                .collect();
            valve(&pen.shifted((o.x, o.y)), spec, 0.0, &valve_open);
        }
        ComponentKind::StepperModule { start } => {
            let text = if *start { "Step (start)" } else { "Step" };
            logic_box(pen, (-40.0, -12.0), (40.0, 12.0), text, active(view));
            pen.line((-50.0, 0.0), (-40.0, 0.0));
            pen.line((40.0, 0.0), (50.0, 0.0));
            pen.line((20.0, -12.0), (20.0, -20.0));
            pen.line((-20.0, -12.0), (-20.0, -20.0));
            pen.line((0.0, 12.0), (0.0, 20.0));
        }
        ComponentKind::PneumaticCounter { preset } => {
            let text = match view {
                PartView::Count { count, preset } => format!("{count}/{preset}"),
                _ => format!("0/{preset}"),
            };
            let done = matches!(view, PartView::Count { count, preset } if count >= preset);
            logic_box(pen, (-30.0, -12.0), (30.0, 12.0), &text, done);
            pen.line((-40.0, 0.0), (-30.0, 0.0));
            pen.line((30.0, 0.0), (40.0, 0.0));
            pen.line((0.0, 12.0), (0.0, 20.0));
            pen.line((0.0, -12.0), (0.0, -20.0));
        }
        ComponentKind::ProportionalValve { command_pct, .. } => {
            valve(pen, &proportional_spec(), spool(view), open_ports);
            // The analog command input, wired to the left solenoid.
            let (min, _) = bounds(&ComponentKind::Valve(proportional_spec()));
            let u = fluidcraft_model::component::PROPORTIONAL_U;
            if u.x < min.x {
                pen.thin_line((u.x, u.y), (min.x, u.y));
            }
            // Proportional: a long arrow across the body.
            pen.flow((-30.0, 18.0), (70.0, -18.0));
            if pen.captions {
                pen.text(
                    (20.0, -22.0),
                    &format!("{command_pct:+.0} %"),
                    7.0,
                    egui::Align2::CENTER_BOTTOM,
                    pen.color,
                );
            }
        }
        ComponentKind::ProportionalRegulator { command_v } => {
            regulator(pen, *command_v, false, true);
            pen.thin_line((-30.0, 0.0), (-22.0, 0.0));
            pen.rect((20.0, -6.0), (28.0, 6.0));
            pen.flow((19.0, 8.0), (29.0, -8.0));
            if pen.captions {
                pen.text(
                    (30.0, 0.0),
                    &format!("{command_v:.1} V"),
                    7.0,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
            }
        }
        ComponentKind::PowerUnit {
            flow_l_min,
            max_bar,
        } => {
            // Pump with motor, relief valve and tank in one dashed housing.
            pen.circle((-10.0, 4.0), 8.0);
            pen.triangle((-10.0, -4.0), (-14.0, 2.0), (-6.0, 2.0), true);
            pen.line((-10.0, -4.0), (-10.0, -30.0));
            pen.line((-18.0, 4.0), (-24.0, 4.0));
            pen.circle((-28.0, 4.0), 4.0);
            pen.text(
                (-28.0, 4.0),
                "M",
                5.5,
                egui::Align2::CENTER_CENTER,
                pen.color,
            );
            pen.line((-10.0, 12.0), (-10.0, 18.0));
            // Relief from P into the return line: normally closed (offset arrow),
            // opened by inlet pressure (dashed pilot) against an adjustable spring.
            // Drawn small to fit the housing, so arrow and spring are drawn by hand.
            pen.line((-10.0, -16.0), (-4.0, -16.0));
            pen.rect((-4.0, -21.0), (6.0, -11.0));
            pen.thin_line((-2.0, -13.5), (2.0, -13.5));
            pen.triangle((4.5, -13.5), (2.0, -15.0), (2.0, -12.0), true);
            pen.line((6.0, -16.0), (10.0, -16.0));
            pen.dot((-10.0, -16.0), 1.0);
            pen.dot((10.0, -16.0), 1.0);
            pen.dashed((-7.0, -16.0), (-7.0, -7.0));
            pen.dashed((-7.0, -7.0), (1.0, -7.0));
            pen.dashed((1.0, -7.0), (1.0, -11.0));
            pen.polyline(&[
                (1.0, -21.0),
                (-1.5, -21.8),
                (3.5, -22.6),
                (-1.5, -23.4),
                (3.5, -24.2),
                (1.0, -25.0),
            ]);
            pen.line((10.0, -30.0), (10.0, 14.0));
            tank_mark(pen, 10.0, 12.0);
            pen.polyline(&[(-15.0, 18.0), (-15.0, 22.0), (-5.0, 22.0), (-5.0, 18.0)]);
            pen.dashed_rect((-34.0, -26.0), (20.0, 24.0));
            if pen.captions {
                pen.text(
                    (22.0, -10.0),
                    &format!("{flow_l_min} l/min"),
                    7.0,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
                pen.text(
                    (22.0, 0.0),
                    &format!("{max_bar} bar"),
                    7.0,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
            }
        }
        ComponentKind::Tank => {
            pen.polyline(&[(-12.0, -6.0), (-12.0, 6.0), (12.0, 6.0), (12.0, -6.0)]);
            pen.line((0.0, -20.0), (0.0, 2.0));
        }
        ComponentKind::Accumulator {
            volume_l,
            precharge_bar,
        } => {
            pen.arc((0.0, -6.0), 8.0, 180.0, 360.0);
            pen.arc((0.0, 6.0), 8.0, 0.0, 180.0);
            pen.line((-8.0, -6.0), (-8.0, 6.0));
            pen.line((8.0, -6.0), (8.0, 6.0));
            pen.line((-8.0, 0.0), (8.0, 0.0));
            pen.line((0.0, 14.0), (0.0, 30.0));
            if pen.captions {
                pen.text(
                    (11.0, -4.0),
                    &format!("{volume_l} l"),
                    7.0,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
                pen.text(
                    (11.0, 5.0),
                    &format!("{precharge_bar} bar"),
                    7.0,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
            }
        }
        ComponentKind::FlowControlValve { flow_l_min, bypass } => {
            pen.line((0.0, 30.0), (0.0, 12.0));
            pen.line((0.0, -12.0), (0.0, -30.0));
            pen.rect((-10.0, -12.0), (10.0, 12.0));
            throttle_at(pen, 0.0, 0.0);
            // Compensation: a small arrow along the flow.
            pen.flow((-6.0, 9.0), (-6.0, 3.0));
            if *bypass {
                pen.polyline(&[(0.0, 20.0), (16.0, 20.0), (16.0, -20.0), (0.0, -20.0)]);
                pen.polyline(&[(10.0, 3.0), (16.0, -5.0), (22.0, 3.0)]);
                pen.circle((16.0, 3.0), 4.0);
            }
            if pen.captions {
                pen.text(
                    (-12.0, -16.0),
                    &format!("{flow_l_min} l/min"),
                    7.0,
                    egui::Align2::RIGHT_CENTER,
                    pen.color,
                );
            }
        }
        _ => oil::draw(pen, kind, view),
    }
}

/// The proportional 5/3 valve drawn with the configurable-valve geometry: closed centre,
/// proportional solenoids on both sides.
pub fn proportional_spec() -> ValveSpec {
    let mut spec = ValveSpec::new(
        fluidcraft_model::Ways::W53,
        vec![
            Actuator::Solenoid {
                label: String::new(),
            },
            Actuator::Spring,
        ],
        vec![
            Actuator::Solenoid {
                label: String::new(),
            },
            Actuator::Spring,
        ],
    );
    spec.centre = fluidcraft_model::Centre::Closed;
    spec
}

fn active(view: PartView) -> bool {
    matches!(view, PartView::Open { open: true })
}

/// A logic block: box, caption, and a lamp-like marker that fills while active.
fn logic_box(pen: &Pen, a: P, b: P, text: &str, on: bool) {
    pen.rect(a, b);
    pen.text(
        ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0),
        text,
        7.5,
        egui::Align2::CENTER_CENTER,
        pen.color,
    );
    let c = (b.0 - 5.0, a.1 + 5.0);
    if on {
        pen.dot(c, 2.5);
    } else {
        pen.circle(c, 2.5);
    }
}

/// Air preparation elements: variations on a diamond across the flow line.
fn conditioner(pen: &Pen, element: fluidcraft_model::Conditioning) {
    use fluidcraft_model::Conditioning as C;
    pen.line((0.0, 30.0), (0.0, 10.0));
    pen.line((0.0, -10.0), (0.0, -30.0));
    pen.polyline(&[
        (0.0, -10.0),
        (10.0, 0.0),
        (0.0, 10.0),
        (-10.0, 0.0),
        (0.0, -10.0),
    ]);
    let drain = |auto: bool| {
        pen.line((0.0, 10.0), (0.0, 10.0));
        pen.thin_line((4.0, 6.0), (12.0, 14.0));
        pen.triangle((9.0, 14.0), (15.0, 14.0), (12.0, 18.0), false);
        if auto {
            pen.circle((8.0, 10.0), 1.8);
        }
    };
    match element {
        C::Filter => pen.dashed((-10.0, 0.0), (10.0, 0.0)),
        C::FilterManualDrain => {
            pen.dashed((-10.0, 0.0), (10.0, 0.0));
            drain(false);
        }
        C::FilterAutoDrain => {
            pen.dashed((-10.0, 0.0), (10.0, 0.0));
            drain(true);
        }
        C::WaterSeparator => {
            pen.line((-7.0, 3.0), (7.0, 3.0));
            drain(false);
        }
        C::Lubricator => {
            pen.line((0.0, -6.0), (0.0, 4.0));
            pen.line((-3.0, 4.0), (3.0, 4.0));
        }
        C::Dryer => {
            pen.dashed((-10.0, 0.0), (10.0, 0.0));
            pen.triangle((-2.0, 3.0), (2.0, 3.0), (0.0, 7.0), true);
        }
        C::Cooler => {
            pen.line((-10.0, 0.0), (10.0, 0.0));
            pen.flow((0.0, 0.0), (0.0, 7.0));
            pen.flow((0.0, 0.0), (0.0, -7.0));
        }
    }
}

fn energized(view: PartView) -> bool {
    matches!(view, PartView::Energized { on: true })
}

fn contact_closed(view: PartView, normally_closed: bool) -> bool {
    match view {
        PartView::Contact { closed } => closed,
        _ => normally_closed,
    }
}

/// Two- and three-point controllers and the analog function blocks; false for other kinds.
fn draw_signal_blocks(pen: &Pen, kind: &ComponentKind, view: PartView) -> bool {
    match kind {
        ComponentKind::TwoPointController { hysteresis_v } => {
            contact(pen, false, contact_closed(view, false));
            point_controller_box(pen);
            pen.dashed((-4.0, 0.0), (-14.0, 0.0));
            // Hysteresis loop: off along the bottom, on along the top.
            pen.polyline(&[(-31.0, 6.0), (-22.0, 6.0), (-22.0, -6.0), (-17.0, -6.0)]);
            pen.polyline(&[(-22.0, -6.0), (-26.0, -6.0), (-26.0, 6.0)]);
            if pen.captions {
                pen.text(
                    (8.0, 0.0),
                    &format!("±{:.2} V", hysteresis_v / 2.0),
                    6.5,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
            }
        }
        ComponentKind::ThreePointController { deadband_v, .. } => {
            let (raise, lower) = match view {
                PartView::ThreePoint { raise, lower } => (raise, lower),
                _ => (false, false),
            };
            contact(pen, false, raise);
            contact(&pen.shifted((20.0, 0.0)), false, lower);
            point_controller_box(pen);
            pen.dashed((-14.0, 0.0), (16.0, 0.0));
            // Three levels: raise, hold (the dead band), lower.
            pen.polyline(&[
                (-31.0, -6.0),
                (-27.0, -6.0),
                (-27.0, 0.0),
                (-21.0, 0.0),
                (-21.0, 6.0),
                (-17.0, 6.0),
            ]);
            if pen.captions {
                pen.text(
                    (28.0, 0.0),
                    &format!("±{deadband_v:.2} V"),
                    6.5,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
                pen.text((6.0, -14.0), "+", 6.5, egui::Align2::LEFT_CENTER, pen.color);
                pen.text(
                    (26.0, -14.0),
                    "\u{2212}",
                    6.5,
                    egui::Align2::LEFT_CENTER,
                    pen.color,
                );
            }
        }
        ComponentKind::AnalogSum { gain_a, gain_b, .. } => {
            pen.rect((-20.0, -14.0), (20.0, 14.0));
            pen.text(
                (0.0, 0.0),
                "\u{03a3}",
                11.0,
                egui::Align2::CENTER_CENTER,
                pen.color,
            );
            pen.line((-30.0, -10.0), (-20.0, -10.0));
            pen.line((-30.0, 10.0), (-20.0, 10.0));
            pen.line((20.0, 0.0), (30.0, 0.0));
            let sign = |g: f64| if g < 0.0 { "\u{2212}" } else { "+" };
            pen.text(
                (-17.0, -10.0),
                sign(*gain_a),
                6.5,
                egui::Align2::LEFT_CENTER,
                pen.color,
            );
            pen.text(
                (-17.0, 10.0),
                sign(*gain_b),
                6.5,
                egui::Align2::LEFT_CENTER,
                pen.color,
            );
            block_output(pen, view);
        }
        ComponentKind::AnalogScale { gain, .. } => {
            signal_block_frame(pen);
            // Gain through the middle, flat at the limits.
            pen.polyline(&[(-14.0, 7.0), (-6.0, 7.0), (6.0, -7.0), (14.0, -7.0)]);
            if pen.captions {
                pen.text(
                    (0.0, -14.0),
                    &format!("K = {gain}"),
                    6.5,
                    egui::Align2::CENTER_BOTTOM,
                    pen.color,
                );
            }
            block_output(pen, view);
        }
        ComponentKind::AnalogRateLimiter { rate_v_s } => {
            signal_block_frame(pen);
            // A step in (dashed) and the ramp that follows it.
            pen.dashed((-8.0, 7.0), (-8.0, -7.0));
            pen.polyline(&[(-14.0, 7.0), (-8.0, 7.0), (6.0, -7.0), (14.0, -7.0)]);
            if pen.captions {
                pen.text(
                    (0.0, -14.0),
                    &format!("{rate_v_s} V/s"),
                    6.5,
                    egui::Align2::CENTER_BOTTOM,
                    pen.color,
                );
            }
            block_output(pen, view);
        }
        ComponentKind::AnalogLag { time_s } => {
            signal_block_frame(pen);
            // A first-order step response.
            let curve: Vec<(f32, f32)> = (0..=8)
                .map(|i| {
                    let t = i as f32 / 8.0;
                    (-10.0 + 24.0 * t, 7.0 - 14.0 * (1.0 - (-3.0 * t).exp()))
                })
                .collect();
            pen.line((-14.0, 7.0), (-10.0, 7.0));
            pen.polyline(&curve);
            if pen.captions {
                pen.text(
                    (0.0, -14.0),
                    &format!("T = {time_s} s"),
                    6.5,
                    egui::Align2::CENTER_BOTTOM,
                    pen.color,
                );
            }
            block_output(pen, view);
        }
        _ => return false,
    }
    true
}

/// The box of a two- or three-point controller, with its W and X inputs.
fn point_controller_box(pen: &Pen) {
    pen.rect((-34.0, -10.0), (-14.0, 10.0));
    pen.line((-40.0, -10.0), (-34.0, -10.0));
    pen.line((-40.0, 10.0), (-34.0, 10.0));
}

/// The box of a one-input function block, with its U input and Y output.
fn signal_block_frame(pen: &Pen) {
    pen.rect((-20.0, -12.0), (20.0, 12.0));
    pen.line((-30.0, 0.0), (-20.0, 0.0));
    pen.line((20.0, 0.0), (30.0, 0.0));
}

/// A block's output voltage next to Y while simulating.
fn block_output(pen: &Pen, view: PartView) {
    if pen.captions
        && let PartView::Signal { volts } = view
    {
        pen.text(
            (22.0, -3.0),
            &format!("{volts:+.2} V"),
            6.5,
            egui::Align2::LEFT_BOTTOM,
            pen.color,
        );
    }
}

/// A contact between terminals at (0, -20) and (0, 20), pivoting at (0, 8).
fn contact(pen: &Pen, normally_closed: bool, closed: bool) {
    pen.line((0.0, -20.0), (0.0, -8.0));
    pen.line((0.0, 8.0), (0.0, 20.0));
    if normally_closed {
        // The blade rests against a hook on the far terminal.
        pen.line((0.0, -8.0), (5.0, -8.0));
        let tip = if closed { (5.0, -8.0) } else { (-7.0, -6.0) };
        pen.line((0.0, 8.0), tip);
    } else {
        let tip = if closed { (0.0, -8.0) } else { (-7.0, -6.0) };
        pen.line((0.0, 8.0), tip);
    }
}

/// What operates a contact, drawn to its left.
fn contact_operator(pen: &Pen, op: &ContactOperation) {
    match op {
        ContactOperation::PushButton | ContactOperation::Latching => {
            pen.dashed((-4.0, 0.0), (-13.0, 0.0));
            pen.line((-13.0, -4.0), (-13.0, 4.0));
            pen.arc((-13.0, 0.0), 4.0, 90.0, 270.0);
            if matches!(op, ContactOperation::Latching) {
                pen.polyline(&[
                    (-12.0, -7.0),
                    (-10.0, -9.0),
                    (-8.0, -7.0),
                    (-6.0, -9.0),
                    (-4.0, -7.0),
                ]);
            }
        }
        ContactOperation::Relay { label } => {
            if pen.captions {
                pen.text(
                    (-5.0, 0.0),
                    label,
                    7.0,
                    egui::Align2::RIGHT_CENTER,
                    pen.color,
                );
            }
        }
        ContactOperation::Proximity { sensor, mark } => {
            pen.dashed((-4.0, 0.0), (-9.0, 0.0));
            // A diamond (operated by proximity) with what it senses inside.
            pen.polyline(&[
                (-9.0, 0.0),
                (-15.0, -6.0),
                (-21.0, 0.0),
                (-15.0, 6.0),
                (-9.0, 0.0),
            ]);
            match sensor {
                ProximitySensor::Magnetic => {
                    pen.rect((-18.0, -1.5), (-12.0, 1.5));
                    pen.filled_rect((-18.0, -1.5), (-15.0, 1.5));
                }
                ProximitySensor::Inductive => {
                    pen.arc((-17.0, 0.0), 1.5, 180.0, 360.0);
                    pen.arc((-14.0, 0.0), 1.5, 180.0, 360.0);
                }
                ProximitySensor::Capacitive => {
                    pen.line((-16.0, -2.5), (-16.0, 2.5));
                    pen.line((-14.0, -2.5), (-14.0, 2.5));
                }
                ProximitySensor::Optical => {
                    pen.flow((-18.0, -2.0), (-13.0, 2.0));
                }
            }
            if pen.captions && !mark.is_empty() {
                pen.text(
                    (-15.0, -7.0),
                    mark,
                    6.5,
                    egui::Align2::CENTER_BOTTOM,
                    pen.color,
                );
            }
        }
        ContactOperation::Limit { mark } => {
            pen.dashed((-4.0, 0.0), (-12.0, 0.0));
            pen.circle((-15.0, 0.0), 3.0);
            if pen.captions && !mark.is_empty() {
                pen.text(
                    (-15.0, -4.0),
                    mark,
                    6.5,
                    egui::Align2::CENTER_BOTTOM,
                    pen.color,
                );
            }
        }
    }
}

/// Coil box between terminals at (0, -20) and (0, 20).
fn coil(pen: &Pen, on: bool) {
    if on {
        pen.painter.rect_filled(
            egui::Rect::from_two_pos(pen.s((-9.0, -7.0)), pen.s((9.0, 7.0))),
            0.0,
            pen.energized,
        );
    }
    pen.rect((-9.0, -7.0), (9.0, 7.0));
    pen.line((0.0, -20.0), (0.0, -7.0));
    pen.line((0.0, 7.0), (0.0, 20.0));
}

fn spool(view: PartView) -> f32 {
    match view {
        PartView::Valve { spool, .. } => spool.clamp(-1.0, 1.0) as f32,
        _ => 0.0,
    }
}

fn position(view: PartView) -> f32 {
    match view {
        PartView::Cylinder { position, .. } => position.clamp(0.0, 1.0) as f32,
        _ => 0.0,
    }
}

/// One actuator in its slot. `inner` is the slot edge touching the valve body, `dir` is -1
/// on the left side and +1 on the right; `port_x` is the side's pilot port.
fn actuator(pen: &Pen, a: &Actuator, inner: f32, dir: f32, port_x: f32) {
    let x = |d: f32| inner + dir * d;
    match a {
        Actuator::PushButton => {
            pen.line((inner, 0.0), (x(5.0), 0.0));
            pen.line((x(5.0), -4.0), (x(5.0), 4.0));
            let (from, to) = if dir < 0.0 {
                (90.0, 270.0)
            } else {
                (-90.0, 90.0)
            };
            pen.arc((x(5.0), 0.0), 4.0, from, to);
        }
        Actuator::Lever => {
            pen.line((inner, 0.0), (x(4.0), 0.0));
            pen.line((x(4.0), 0.0), (x(9.0), -7.0));
            pen.dot((x(9.0), -7.0), 1.5);
        }
        Actuator::Roller { mark } => {
            pen.line((inner, 0.0), (x(5.0), 0.0));
            pen.circle((x(7.5), 0.0), 2.5);
            if pen.captions && !mark.is_empty() {
                pen.text(
                    (x(7.5), -5.0),
                    mark,
                    6.5,
                    egui::Align2::CENTER_BOTTOM,
                    pen.color,
                );
            }
        }
        Actuator::Pilot => {
            let outer = x(8.0);
            pen.rect((inner.min(outer), -4.0), (inner.max(outer), 4.0));
            pen.triangle((x(1.5), 0.0), (x(6.0), -2.6), (x(6.0), 2.6), pen.hydraulic);
            pen.dashed((outer, 0.0), (port_x, 0.0));
        }
        Actuator::Spring => pen.spring(inner, x(SLOT), 4.0),
        Actuator::Solenoid { label } => {
            let outer = x(8.0);
            pen.rect((inner.min(outer), -4.0), (inner.max(outer), 4.0));
            pen.line((inner.min(outer), 4.0), (inner.max(outer), -4.0));
            if pen.captions && !label.is_empty() {
                pen.text(
                    (x(4.0), -5.0),
                    label,
                    6.5,
                    egui::Align2::CENTER_BOTTOM,
                    pen.color,
                );
            }
        }
    }
}

/// The configurable directional valve. `s` is the spool position from the simulation.
fn valve(pen: &Pen, spec: &ValveSpec, s: f32, open_ports: &[bool]) {
    let lay = spec.layout();
    let w = lay.box_width;
    let dx = w * s;
    let ports = spec.ports();
    let boxes = spec.boxes();
    let edge_y = |i: usize| match ports.get(i) {
        Some(p) if p.offset.y < 0.0 => -15.0,
        _ => 15.0,
    };
    let px = |i: usize| ports.get(i).map_or(0.0, |p| p.offset.x);
    // Box a starts at -w; the others follow to the right.
    for (k, b) in boxes.iter().enumerate() {
        let x0 = -w + w * k as f32 + dx;
        pen.rect((x0, -15.0), (x0 + w, 15.0));
        for (from, to) in &b.flows {
            pen.flow((x0 + px(*from), edge_y(*from)), (x0 + px(*to), edge_y(*to)));
        }
        for p in &b.blocked {
            pen.block(x0 + px(*p), edge_y(*p));
        }
    }
    let left_inner = lay.left_edge + dx;
    for (k, a) in spec.left.iter().enumerate() {
        actuator(pen, a, left_inner - SLOT * k as f32, -1.0, lay.left_pilot_x);
    }
    let right_inner = lay.right_edge + dx;
    for (k, a) in spec.right.iter().enumerate() {
        actuator(
            pen,
            a,
            right_inner + SLOT * k as f32,
            1.0,
            lay.right_pilot_x,
        );
    }
    if spec.detent {
        // Notched detent bar above the body, fixed to the housing.
        let y = -19.0;
        let x0 = lay.left_edge - SLOT;
        pen.polyline(&[
            (x0, y),
            (x0 + 2.0, y + 2.5),
            (x0 + 4.0, y),
            (x0 + 6.0, y + 2.5),
            (x0 + 8.0, y),
        ]);
    }
    // Port stubs stay fixed while the body slides.
    for (i, p) in ports.iter().enumerate() {
        if p.role == PortRole::Pilot {
            continue;
        }
        let (x, y) = (p.offset.x, p.offset.y);
        let inner = if y < 0.0 { -15.0 } else { 15.0 };
        pen.thin_line((x, inner), (x, y));
        if open_ports.get(i).copied().unwrap_or(true)
            && let Some(fitting) = spec.exhaust_for(i)
        {
            exhaust(pen, x, y, fitting);
        }
    }
}

/// Return to tank at an open port: a short pipe into an open-topped tank.
fn tank_mark(pen: &Pen, x: f32, y: f32) {
    pen.line((x, y), (x, y + 6.0));
    pen.polyline(&[
        (x - 5.0, y + 3.0),
        (x - 5.0, y + 8.0),
        (x + 5.0, y + 8.0),
        (x + 5.0, y + 3.0),
    ]);
}

/// What an open exhaust port is fitted with, drawn below the port.
fn exhaust(pen: &Pen, x: f32, y: f32, fitting: Exhaust) {
    match fitting {
        Exhaust::Plain if pen.hydraulic => tank_mark(pen, x, y),
        Exhaust::Plain => pen.triangle((x - 4.0, y), (x + 4.0, y), (x, y + 6.0), false),
        Exhaust::Silencer => {
            pen.line((x, y), (x, y + 2.0));
            pen.rect((x - 4.0, y + 2.0), (x + 4.0, y + 10.0));
            for dx in [-2.0, 0.0, 2.0] {
                pen.thin_line((x + dx, y + 3.5), (x + dx, y + 8.5));
            }
        }
        Exhaust::Throttled { .. } => {
            pen.line((x, y), (x, y + 10.0));
            pen.arc((x - 6.0, y + 5.0), 5.0, -50.0, 50.0);
            pen.arc((x + 6.0, y + 5.0), 5.0, 130.0, 230.0);
            pen.flow((x - 5.0, y + 9.0), (x + 5.0, y + 1.0));
            pen.triangle(
                (x - 4.0, y + 10.0),
                (x + 4.0, y + 10.0),
                (x, y + 15.0),
                false,
            );
        }
        Exhaust::Plugged => {
            pen.line((x, y), (x, y + 3.0));
            pen.filled_rect((x - 4.0, y + 3.0), (x + 4.0, y + 5.0));
        }
    }
}

/// Marks on the rod: a tick where the rod end is when the piston is at the mark.
fn cylinder_marks(pen: &Pen, stroke_mm: f64, marks: &[Mark]) {
    if stroke_mm <= 0.0 || marks.is_empty() {
        return;
    }
    // A faint scale over the rod's travel ties the marks to the cylinder.
    pen.dashed((46.0, -6.5), (86.0, -6.5));
    for m in marks {
        let f = (m.position_mm / stroke_mm).clamp(0.0, 1.0) as f32;
        let x = 46.0 + 40.0 * f;
        pen.thin_line((x, -4.0), (x, -9.0));
        if pen.captions && !m.label.is_empty() {
            pen.text(
                (x, -10.0),
                &m.label,
                6.5,
                egui::Align2::CENTER_BOTTOM,
                pen.color,
            );
        }
    }
}

fn cylinder(pen: &Pen, double: bool, through_rod: bool, pos: f32) {
    if through_rod {
        pen.polyline(&[(-40.0, -2.5), (-40.0, -10.0), (40.0, -10.0), (40.0, -2.5)]);
        pen.polyline(&[(-40.0, 2.5), (-40.0, 10.0), (40.0, 10.0), (40.0, 2.5)]);
    } else {
        pen.polyline(&[
            (40.0, -2.5),
            (40.0, -10.0),
            (-40.0, -10.0),
            (-40.0, 10.0),
            (40.0, 10.0),
            (40.0, 2.5),
        ]);
    }
    let px = -36.0 + 40.0 * pos;
    pen.filled_rect((px - 2.0, -9.0), (px + 2.0, 9.0));
    pen.rect((px + 2.0, -2.5), (px + 82.0, 2.5));
    if through_rod {
        pen.rect((px - 82.0 + 40.0, -2.5), (px - 2.0, 2.5));
    }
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

/// Single-acting cylinder with the spring on the cap side: air at B retracts it.
fn spring_extend_cylinder(pen: &Pen, pos: f32) {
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
    pen.thin_line((30.0, 10.0), (30.0, 20.0));
    let (x0, x1) = (-39.0, px - 3.0);
    let n = 6;
    let mut pts = vec![(x0, 0.0)];
    for i in 0..n {
        let x = x0 + (x1 - x0) * (i as f32 + 0.5) / n as f32;
        pts.push((x, if i % 2 == 0 { -6.5 } else { 6.5 }));
    }
    pts.push((x1, 0.0));
    pen.polyline(&pts);
}

/// Rodless cylinder: closed tube with a carriage riding on top.
fn rodless(pen: &Pen, pos: f32) {
    pen.rect((-40.0, -10.0), (40.0, 10.0));
    let px = -32.0 + 64.0 * pos;
    pen.filled_rect((px - 2.0, -9.0), (px + 2.0, 9.0));
    pen.rect((px - 8.0, -16.0), (px + 8.0, -10.0));
    pen.thin_line((-30.0, 10.0), (-30.0, 20.0));
    pen.thin_line((30.0, 10.0), (30.0, 20.0));
}

/// Two cylinders in a row; the rod of the second comes out on the right.
fn multi_cylinder(pen: &Pen, pos: f32) {
    pen.rect((-60.0, -10.0), (-2.0, 10.0));
    pen.polyline(&[
        (60.0, -2.5),
        (60.0, -10.0),
        (2.0, -10.0),
        (2.0, 10.0),
        (60.0, 10.0),
        (60.0, 2.5),
    ]);
    pen.line((-2.0, 0.0), (2.0, 0.0));
    let px = 6.0 + 50.0 * pos;
    pen.filled_rect((px - 2.0, -9.0), (px + 2.0, 9.0));
    pen.rect((px + 2.0, -2.5), (px + 56.0, 2.5));
    pen.filled_rect((-56.0, -9.0), (-52.0, 9.0));
    for x in [-50.0, -10.0, 10.0, 50.0] {
        pen.thin_line((x, 10.0), (x, 20.0));
    }
}

/// An analog sensor: a box with what it measures and its output U on the right.
fn sensor_box(pen: &Pen, quantity: &str) {
    pen.rect((-12.0, -10.0), (12.0, 10.0));
    pen.text(
        (-4.0, 0.0),
        quantity,
        8.0,
        egui::Align2::CENTER_CENTER,
        pen.color,
    );
    pen.flow((2.0, 0.0), (10.0, 0.0));
    pen.line((12.0, 0.0), (20.0, 0.0));
}

/// The signal voltage above an analog symbol: live while simulating, else `fallback`.
fn signal_caption(pen: &Pen, view: PartView, fallback: Option<f64>) {
    if !pen.captions {
        return;
    }
    let volts = match view {
        PartView::Signal { volts } => Some(volts),
        _ => fallback,
    };
    if let Some(v) = volts {
        pen.text(
            (0.0, -12.0),
            &format!("{v:+.2} V"),
            6.5,
            egui::Align2::CENTER_BOTTOM,
            pen.color,
        );
    }
}

/// Two-piston cylinder: two chambers in one barrel, both pistons on one rod.
fn tandem_cylinder(pen: &Pen, pos: f32) {
    pen.rect((-60.0, -10.0), (-2.0, 10.0));
    pen.polyline(&[
        (60.0, -2.5),
        (60.0, -10.0),
        (2.0, -10.0),
        (2.0, 10.0),
        (60.0, 10.0),
        (60.0, 2.5),
    ]);
    let travel = 50.0 * pos;
    let (rear, front) = (-56.0 + travel, 6.0 + travel);
    pen.filled_rect((rear - 2.0, -9.0), (rear + 2.0, 9.0));
    pen.filled_rect((front - 2.0, -9.0), (front + 2.0, 9.0));
    // One rod through the middle wall, out of the front.
    pen.rect((rear + 2.0, -2.5), (front + 58.0, 2.5));
    for x in [-50.0, -10.0, 10.0, 50.0] {
        pen.thin_line((x, 10.0), (x, 20.0));
    }
}

/// Fluidic muscle: a hose that gets shorter and fatter as it contracts.
fn muscle(pen: &Pen, pos: f32) {
    pen.line((-40.0, 0.0), (-32.0, 0.0));
    pen.line((-32.0, -8.0), (-32.0, 8.0));
    let end = 32.0 - 16.0 * pos;
    let bulge = 6.0 + 4.0 * pos;
    let n = 12;
    let side = |sign: f32| -> Vec<(f32, f32)> {
        (0..=n)
            .map(|i| {
                let t = i as f32 / n as f32;
                let x = -32.0 + (end + 32.0) * t;
                (
                    x,
                    sign * (3.0 + (bulge - 3.0) * (std::f32::consts::PI * t).sin()),
                )
            })
            .collect()
    };
    pen.polyline(&side(-1.0));
    pen.polyline(&side(1.0));
    pen.line((end, -8.0), (end, 8.0));
    pen.line((end, 0.0), (end + 8.0, 0.0));
    pen.filled_rect((end + 8.0, -5.0), (end + 14.0, 5.0));
}

/// Throttle arcs around a vertical line at (x, y), adjustable.
fn throttle_at(pen: &Pen, x: f32, y: f32) {
    pen.arc((x - 9.0, y), 8.0, -60.0, 60.0);
    pen.arc((x + 9.0, y), 8.0, 120.0, 240.0);
    pen.flow((x - 9.0, y + 9.0), (x + 9.0, y - 9.0));
}

/// End cushions: small blocks inside both end caps.
fn cushions(pen: &Pen, on: bool) {
    if on {
        pen.rect((-39.0, -4.0), (-35.0, 4.0));
        pen.rect((35.0, -6.0), (39.0, -3.0));
        pen.rect((35.0, 3.0), (39.0, 6.0));
    }
}

/// Adjustable spring for pressure valves, from (x, y0) upwards to y1.
fn set_spring(pen: &Pen, x: f32, y0: f32, y1: f32) {
    let n = 5;
    let mut pts = vec![(x, y0)];
    for i in 0..n {
        let y = y0 + (y1 - y0) * (i as f32 + 0.5) / n as f32;
        pts.push((x + if i % 2 == 0 { -3.5 } else { 3.5 }, y));
    }
    pts.push((x, y1));
    pen.polyline(&pts);
    pen.flow((x - 6.0, y0 - 1.0), (x + 6.0, y1 + 1.0));
}

/// Pressure regulator (relieving): flows 1 → 2, pilot from 2, adjustable spring.
fn regulator(pen: &Pen, set_bar: f64, service_unit: bool, relieving: bool) {
    pen.line((0.0, 30.0), (0.0, 12.0));
    pen.line((0.0, -12.0), (0.0, -30.0));
    pen.rect((-12.0, -12.0), (12.0, 12.0));
    pen.flow((-3.0, 12.0), (-3.0, -12.0));
    // Pilot from the outlet to the bottom of the spool, spring on top.
    pen.dashed((0.0, -20.0), (-18.0, -20.0));
    pen.dashed((-18.0, -20.0), (-18.0, 6.0));
    pen.dashed((-18.0, 6.0), (-12.0, 6.0));
    set_spring(pen, 16.0, 10.0, -10.0);
    pen.line((12.0, 0.0), (13.0, 0.0));
    if relieving {
        // Relief: vents the outlet side.
        pen.thin_line((5.0, -12.0), (5.0, 5.0));
        pen.triangle((2.0, 5.0), (8.0, 5.0), (5.0, 10.0), false);
    }
    if service_unit {
        // Filter below, gauge on the side, all in one housing.
        pen.polyline(&[
            (0.0, 15.0),
            (-6.0, 21.0),
            (0.0, 27.0),
            (6.0, 21.0),
            (0.0, 15.0),
        ]);
        pen.dashed((-6.0, 21.0), (6.0, 21.0));
        pen.circle((22.0, -20.0), 4.0);
        pen.line((4.0, -20.0), (18.0, -20.0));
        pen.dashed_rect((-21.0, -28.0), (27.0, 29.0));
    }
    if pen.captions {
        pen.text(
            (-21.0, -26.0),
            &format!("{set_bar:.1} bar"),
            7.0,
            egui::Align2::RIGHT_TOP,
            pen.color,
        );
    }
}

/// Pressure relief valve: normally closed, opened by inlet pressure against a spring.
fn relief(pen: &Pen, set_bar: f64) {
    pen.line((0.0, 30.0), (0.0, 10.0));
    pen.rect((-10.0, -10.0), (10.0, 10.0));
    pen.flow((4.0, 10.0), (4.0, -10.0));
    pen.line((4.0, -10.0), (4.0, -10.0));
    pen.thin_line((10.0, 0.0), (15.0, 0.0));
    pen.triangle((15.0, -4.0), (15.0, 4.0), (20.0, 0.0), false);
    pen.dashed((0.0, 20.0), (-14.0, 20.0));
    pen.dashed((-14.0, 20.0), (-14.0, 6.0));
    pen.dashed((-14.0, 6.0), (-10.0, 6.0));
    set_spring(pen, 0.0, -10.0, -22.0);
    if pen.captions {
        pen.text(
            (12.0, -14.0),
            &format!("{set_bar:.1} bar"),
            7.0,
            egui::Align2::LEFT_CENTER,
            pen.color,
        );
    }
}

/// Semi-rotary actuator: a swinging vane over `swing_deg`, ports A and B below.
fn semi_rotary(pen: &Pen, swing_deg: f64, pos: f32) {
    pen.circle((0.0, 0.0), 14.0);
    pen.polyline(&[(-20.0, 30.0), (-20.0, 14.0), (-10.0, 10.0)]);
    pen.polyline(&[(20.0, 30.0), (20.0, 14.0), (10.0, 10.0)]);
    let half = (swing_deg as f32 / 2.0).to_radians();
    // Range of the swing, measured from straight up.
    let n = 16;
    let pts: Vec<(f32, f32)> = (0..=n)
        .map(|i| {
            let a = -half + 2.0 * half * i as f32 / n as f32;
            (17.0 * a.sin(), -17.0 * a.cos())
        })
        .collect();
    pen.polyline(&pts);
    let a = -half + 2.0 * half * pos;
    pen.line((0.0, 0.0), (12.0 * a.sin(), -12.0 * a.cos()));
    pen.dot((0.0, 0.0), 2.0);
}

/// Air motor: circle with inward triangles (reversible), shaft and a turning mark.
fn air_motor(pen: &Pen, view: PartView) {
    pen.circle((0.0, 0.0), 14.0);
    // Energy triangles: hollow for air, filled for oil (ISO 1219).
    pen.triangle((0.0, -8.0), (-4.0, -14.0), (4.0, -14.0), pen.hydraulic);
    pen.triangle((0.0, 8.0), (-4.0, 14.0), (4.0, 14.0), pen.hydraulic);
    pen.polyline(&[(-20.0, 30.0), (-20.0, 14.0), (-10.0, 10.0)]);
    pen.polyline(&[(20.0, 30.0), (20.0, 14.0), (10.0, 10.0)]);
    pen.line((14.0, -2.0), (24.0, -2.0));
    pen.line((14.0, 2.0), (24.0, 2.0));
    if let PartView::Motor { rpm, angle } = view {
        let a = angle as f32;
        pen.line(
            (6.0 * a.cos(), 6.0 * a.sin()),
            (11.0 * a.cos(), 11.0 * a.sin()),
        );
        pen.text(
            (0.0, -17.0),
            &format!("{rpm:.0} rpm"),
            7.0,
            egui::Align2::CENTER_BOTTOM,
            pen.color,
        );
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
pub fn preview(
    painter: &Painter,
    rect: egui::Rect,
    kind: &ComponentKind,
    color: Color32,
    hydraulic: bool,
) {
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
        hydraulic,
        energized: Color32::TRANSPARENT,
        lamp_on: Color32::TRANSPARENT,
    };
    let open: Vec<bool> = kind.ports().iter().map(|_| true).collect();
    draw(&pen, kind, PartView::None, &open);
}
