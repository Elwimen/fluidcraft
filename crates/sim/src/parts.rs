//! Per-component behaviour: which edges a component adds, how valves switch, how pistons move.

use fluidcraft_model::{Actuation, ComponentKind};

use crate::{ATM, Edge, Node, P_ATM, PartView};

/// Sonic conductances, m³/(s·Pa). 1e-8 is 1 dm³/(s·bar), a typical G1/8 valve.
const C_SUPPLY: f64 = 3.0e-8;
const C_VALVE: f64 = 0.8e-8;
const C_THROTTLE_FULL: f64 = 0.8e-8;
const C_CHECK: f64 = 0.8e-8;
const C_LOGIC: f64 = 0.6e-8;
const C_CYLINDER_PORT: f64 = 1.5e-8;
/// Check valve cracking pressure, Pa.
const CHECK_CRACK: f64 = 0.1e5;
/// Spool travel time between the two positions, s.
const T_SWITCH: f64 = 0.008;
/// Pilot switching hysteresis (gauge Pa): switch on above, release below.
const PILOT_ON: f64 = 1.8e5;
const PILOT_OFF: f64 = 1.2e5;
/// Pressure difference that moves the ball of a shuttle or two-pressure valve, Pa.
const LOGIC_DEADBAND: f64 = 500.0;
/// Piston speed below which the piston is considered at rest, m/s.
const V_REST: f64 = 1.0e-4;

pub(crate) enum Part {
    Static,
    Gauge { node: usize },
    Valve(Valve),
    Logic(Logic),
    Cylinder(Cylinder),
}

#[derive(Clone, Copy, PartialEq)]
enum Pos {
    Rest,
    Actuated,
}

pub(crate) struct Valve {
    actuation: Actuation,
    spool: f64,
    pressed: bool,
    latched: bool,
    /// Pilot that switches to the actuated position (12 on a 3/2, 14 on a 5/2).
    pilot_on: Option<usize>,
    /// Pilot that switches back (12 on a double-pilot 5/2).
    pilot_off: Option<usize>,
    passages: Vec<(usize, Pos)>,
}

pub(crate) struct Logic {
    /// `true`: shuttle valve (OR, higher input wins); `false`: two-pressure valve (AND).
    or: bool,
    inputs: [usize; 2],
    edges: [usize; 2],
    open: usize,
}

pub(crate) struct Cylinder {
    chamber_a: usize,
    chamber_b: Option<usize>,
    area_cap: f64,
    area_annulus: f64,
    area_rod: f64,
    stroke: f64,
    mass: f64,
    spring_n: f64,
    coulomb: f64,
    viscous: f64,
    dead_a: f64,
    dead_b: f64,
    x: f64,
    v: f64,
}

fn push(edges: &mut Vec<Edge>, e: Edge) -> usize {
    edges.push(e);
    edges.len() - 1
}

fn port(ports: &[usize], i: usize) -> usize {
    ports.get(i).copied().unwrap_or(ATM)
}

impl Part {
    pub fn build(
        kind: &ComponentKind,
        ports: &[usize],
        nodes: &mut Vec<Node>,
        edges: &mut Vec<Edge>,
    ) -> Self {
        match kind {
            ComponentKind::AirSupply { pressure_bar } => {
                nodes.push(Node::fixed(P_ATM + pressure_bar.max(0.0) * 1.0e5));
                let src = nodes.len() - 1;
                push(edges, Edge::new(src, port(ports, 0), C_SUPPLY));
                Part::Static
            }
            ComponentKind::Valve32 {
                actuation,
                normally_open,
            } => {
                let (p1, p2, p3) = (port(ports, 0), port(ports, 1), port(ports, 2));
                let (supply_pos, exhaust_pos) = if *normally_open {
                    (Pos::Rest, Pos::Actuated)
                } else {
                    (Pos::Actuated, Pos::Rest)
                };
                let passages = vec![
                    (push(edges, Edge::new(p1, p2, 0.0)), supply_pos),
                    (push(edges, Edge::new(p2, p3, 0.0)), exhaust_pos),
                ];
                let pilot = ports.get(3).copied();
                Part::Valve(Valve::new(*actuation, pilot, None, passages))
            }
            ComponentKind::Valve52 { actuation } => {
                let p = |i| port(ports, i);
                let (p1, p2, p3, p4, p5) = (p(0), p(1), p(2), p(3), p(4));
                let passages = vec![
                    (push(edges, Edge::new(p1, p2, 0.0)), Pos::Rest),
                    (push(edges, Edge::new(p4, p5, 0.0)), Pos::Rest),
                    (push(edges, Edge::new(p1, p4, 0.0)), Pos::Actuated),
                    (push(edges, Edge::new(p2, p3, 0.0)), Pos::Actuated),
                ];
                Part::Valve(Valve::new(
                    *actuation,
                    ports.get(5).copied(),
                    ports.get(6).copied(),
                    passages,
                ))
            }
            ComponentKind::SingleActingCylinder {
                bore_mm,
                rod_mm,
                stroke_mm,
                load_kg,
                spring_n,
            } => Part::Cylinder(Cylinder::build(
                CylinderSpec {
                    bore: bore_mm / 1000.0,
                    rod: rod_mm / 1000.0,
                    stroke: stroke_mm / 1000.0,
                    load: *load_kg,
                    spring: *spring_n,
                },
                port(ports, 0),
                None,
                nodes,
                edges,
            )),
            ComponentKind::DoubleActingCylinder {
                bore_mm,
                rod_mm,
                stroke_mm,
                load_kg,
            } => Part::Cylinder(Cylinder::build(
                CylinderSpec {
                    bore: bore_mm / 1000.0,
                    rod: rod_mm / 1000.0,
                    stroke: stroke_mm / 1000.0,
                    load: *load_kg,
                    spring: 0.0,
                },
                port(ports, 0),
                Some(port(ports, 1)),
                nodes,
                edges,
            )),
            ComponentKind::OneWayFlowControl { opening_pct } => {
                let (p1, p2) = (port(ports, 0), port(ports, 1));
                let c = C_THROTTLE_FULL * (opening_pct / 100.0).clamp(0.0, 1.0);
                push(edges, Edge::new(p1, p2, c));
                let mut check = Edge::new(p1, p2, C_CHECK);
                check.check = Some(CHECK_CRACK);
                push(edges, check);
                Part::Static
            }
            ComponentKind::Throttle { opening_pct } => {
                let c = C_THROTTLE_FULL * (opening_pct / 100.0).clamp(0.0, 1.0);
                push(edges, Edge::new(port(ports, 0), port(ports, 1), c));
                Part::Static
            }
            ComponentKind::CheckValve => {
                let mut check = Edge::new(port(ports, 0), port(ports, 1), C_CHECK);
                check.check = Some(CHECK_CRACK);
                push(edges, check);
                Part::Static
            }
            ComponentKind::ShuttleValve | ComponentKind::TwoPressureValve => {
                let (i1, i2, out) = (port(ports, 0), port(ports, 1), port(ports, 2));
                let e1 = push(edges, Edge::new(i1, out, 0.0));
                let e2 = push(edges, Edge::new(i2, out, 0.0));
                Part::Logic(Logic {
                    or: matches!(kind, ComponentKind::ShuttleValve),
                    inputs: [i1, i2],
                    edges: [e1, e2],
                    open: 0,
                })
            }
            ComponentKind::PressureGauge => Part::Gauge {
                node: port(ports, 0),
            },
            ComponentKind::Junction => Part::Static,
        }
    }

    pub fn is_manual(&self) -> bool {
        matches!(self, Part::Valve(v) if v.actuation.is_manual())
    }

    pub fn set_pressed(&mut self, pressed: bool) {
        if let Part::Valve(v) = self {
            if v.actuation == Actuation::Toggle && pressed && !v.pressed {
                v.latched = !v.latched;
            }
            v.pressed = pressed;
        }
    }

    pub fn view(&self, nodes: &[Node]) -> PartView {
        let gauge = |n: usize| nodes.get(n).map_or(0.0, |n| (n.p - P_ATM) / 1.0e5);
        match self {
            Part::Static => PartView::None,
            Part::Gauge { node } => PartView::Gauge { bar: gauge(*node) },
            Part::Valve(v) => PartView::Valve { spool: v.spool },
            Part::Logic(l) => PartView::Logic { open_input: l.open },
            Part::Cylinder(c) => PartView::Cylinder {
                position: if c.stroke > 0.0 { c.x / c.stroke } else { 0.0 },
                speed: c.v,
            },
        }
    }

    pub fn update_edges(&mut self, dt: f64, nodes: &[Node], edges: &mut [Edge]) {
        let gauge = |n: usize| nodes.get(n).map_or(0.0, |n| n.p - P_ATM);
        match self {
            Part::Valve(v) => v.update(dt, &gauge, edges),
            Part::Logic(l) => l.update(&gauge, edges),
            Part::Static | Part::Gauge { .. } | Part::Cylinder(_) => {}
        }
    }

    pub fn update_mechanics(&mut self, dt: f64, nodes: &mut [Node]) {
        if let Part::Cylinder(c) = self {
            c.update(dt, nodes);
        }
    }
}

impl Valve {
    fn new(
        actuation: Actuation,
        pilot_on: Option<usize>,
        pilot_off: Option<usize>,
        passages: Vec<(usize, Pos)>,
    ) -> Self {
        Self {
            actuation,
            spool: 0.0,
            pressed: false,
            latched: false,
            pilot_on,
            pilot_off,
            passages,
        }
    }

    fn target(&mut self, gauge: &dyn Fn(usize) -> f64) -> f64 {
        let on = |v: bool| if v { 1.0 } else { 0.0 };
        match self.actuation {
            Actuation::PushButton => on(self.pressed),
            Actuation::Toggle => on(self.latched),
            Actuation::Pilot | Actuation::DoublePilot => {
                let p_on = self.pilot_on.map_or(0.0, gauge);
                match self.pilot_off {
                    // Memory valve: each side wins only when the other is not signalling.
                    Some(off) if self.actuation == Actuation::DoublePilot => {
                        let p_off = gauge(off);
                        if p_on > PILOT_ON && p_off < PILOT_OFF {
                            self.latched = true;
                        } else if p_off > PILOT_ON && p_on < PILOT_OFF {
                            self.latched = false;
                        }
                    }
                    _ => {
                        if p_on > PILOT_ON {
                            self.latched = true;
                        } else if p_on < PILOT_OFF {
                            self.latched = false;
                        }
                    }
                }
                on(self.latched)
            }
        }
    }

    fn update(&mut self, dt: f64, gauge: &dyn Fn(usize) -> f64, edges: &mut [Edge]) {
        let target = self.target(gauge);
        let step = dt / T_SWITCH;
        self.spool = if self.spool < target {
            (self.spool + step).min(target)
        } else {
            (self.spool - step).max(target)
        };
        // Closed centre while the spool crosses over, so supply never shorts to exhaust.
        let rest = (1.0 - 2.0 * self.spool).clamp(0.0, 1.0);
        let act = (2.0 * self.spool - 1.0).clamp(0.0, 1.0);
        for (e, pos) in &self.passages {
            if let Some(edge) = edges.get_mut(*e) {
                edge.c = C_VALVE
                    * match pos {
                        Pos::Rest => rest,
                        Pos::Actuated => act,
                    };
            }
        }
    }
}

impl Logic {
    fn update(&mut self, gauge: &dyn Fn(usize) -> f64, edges: &mut [Edge]) {
        let (p0, p1) = (gauge(self.inputs[0]), gauge(self.inputs[1]));
        // OR: the higher input pushes the ball over and blocks the other side.
        // AND: the higher input is blocked, so the lower one reaches the outlet.
        let first_higher = p0 > p1 + LOGIC_DEADBAND;
        let second_higher = p1 > p0 + LOGIC_DEADBAND;
        if first_higher {
            self.open = if self.or { 0 } else { 1 };
        } else if second_higher {
            self.open = if self.or { 1 } else { 0 };
        }
        for (i, e) in self.edges.iter().enumerate() {
            if let Some(edge) = edges.get_mut(*e) {
                edge.c = if i == self.open { C_LOGIC } else { 0.0 };
            }
        }
    }
}

pub(crate) struct CylinderSpec {
    pub bore: f64,
    pub rod: f64,
    pub stroke: f64,
    pub load: f64,
    pub spring: f64,
}

impl Cylinder {
    fn build(
        s: CylinderSpec,
        port_a: usize,
        port_b: Option<usize>,
        nodes: &mut Vec<Node>,
        edges: &mut Vec<Edge>,
    ) -> Self {
        let area = |d: f64| std::f64::consts::PI * d * d / 4.0;
        let area_cap = area(s.bore.max(1e-3));
        let area_rod = area(s.rod.clamp(0.0, s.bore * 0.95));
        let area_annulus = (area_cap - area_rod).max(area_cap * 0.05);
        // Dead volume: a few millimetres of bore at each end plus the port.
        let dead_a = area_cap * 0.003 + 0.3e-6;
        let dead_b = area_annulus * 0.003 + 0.3e-6;
        let stroke = s.stroke.max(1e-3);
        nodes.push(Node::volume(dead_a));
        let chamber_a = nodes.len() - 1;
        push(edges, Edge::new(port_a, chamber_a, C_CYLINDER_PORT));
        let chamber_b = port_b.map(|pb| {
            nodes.push(Node::volume(dead_b + area_annulus * stroke));
            let cb = nodes.len() - 1;
            push(edges, Edge::new(pb, cb, C_CYLINDER_PORT));
            cb
        });
        // Seal friction: a few percent of the force at 6 bar, at least 1 N.
        let coulomb = (0.03 * area_cap * 6.0e5).max(1.0);
        let piston_mass = 0.05 + 4.0 * s.bore;
        Self {
            chamber_a,
            chamber_b,
            area_cap,
            area_annulus,
            area_rod,
            stroke,
            mass: piston_mass + s.load.max(0.0),
            spring_n: s.spring.max(0.0),
            coulomb,
            viscous: 50.0 * area_cap / 3.14e-4,
            dead_a,
            dead_b,
            x: 0.0,
            v: 0.0,
        }
    }

    fn pressure(nodes: &[Node], n: usize) -> f64 {
        nodes.get(n).map_or(P_ATM, |n| n.p)
    }

    fn update(&mut self, dt: f64, nodes: &mut [Node]) {
        let pa = Self::pressure(nodes, self.chamber_a);
        let mut drive = pa * self.area_cap;
        match self.chamber_b {
            Some(b) => {
                drive -= Self::pressure(nodes, b) * self.area_annulus + P_ATM * self.area_rod;
            }
            None => {
                // Rod side vents; the return spring stiffens over the stroke.
                drive -= P_ATM * self.area_cap;
                drive -= self.spring_n * (1.0 + 0.5 * self.x / self.stroke);
            }
        }
        let force = if self.v.abs() < V_REST {
            if drive.abs() <= self.coulomb {
                0.0
            } else {
                drive - self.coulomb * drive.signum()
            }
        } else {
            drive - self.coulomb * self.v.signum() - self.viscous * self.v
        };
        let v_old = self.v;
        let mut v = self.v + dt * force / self.mass;
        // Friction stops the piston; it must not push it backwards.
        if v_old != 0.0 && v.signum() != v_old.signum() && drive.abs() <= self.coulomb {
            v = 0.0;
        }
        let mut x = self.x + dt * v;
        if x <= 0.0 {
            x = 0.0;
            v = v.max(0.0);
        } else if x >= self.stroke {
            x = self.stroke;
            v = v.min(0.0);
        }
        // Isothermal compression of the chambers by the piston movement.
        let va_old = self.dead_a + self.area_cap * self.x;
        let va_new = self.dead_a + self.area_cap * x;
        if let Some(n) = nodes.get_mut(self.chamber_a) {
            n.p *= va_old / va_new;
            n.v = va_new;
        }
        if let Some(b) = self.chamber_b {
            let vb_old = self.dead_b + self.area_annulus * (self.stroke - self.x);
            let vb_new = self.dead_b + self.area_annulus * (self.stroke - x);
            if let Some(n) = nodes.get_mut(b) {
                n.p *= vb_old / vb_new;
                n.v = vb_new;
            }
        }
        self.x = x;
        self.v = v;
    }
}
