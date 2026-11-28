//! Per-component behaviour: which edges a component adds, how valves switch, how pistons move.

use std::collections::HashMap;

use fluidcraft_model::{Actuator, ComponentKind, Exhaust, PortRole, ValveSpec};

use crate::{ATM, Edge, Node, P_ATM, PartView};

/// Sonic conductances, m³/(s·Pa). 1e-8 is 1 dm³/(s·bar), a typical G1/8 valve.
const C_SUPPLY: f64 = 3.0e-8;
const C_VALVE: f64 = 0.8e-8;
const C_THROTTLE_FULL: f64 = 0.8e-8;
const C_CHECK: f64 = 0.8e-8;
const C_LOGIC: f64 = 0.6e-8;
const C_CYLINDER_PORT: f64 = 1.5e-8;
const C_SILENCER: f64 = 1.2e-8;
/// Check valve cracking pressure, Pa.
const CHECK_CRACK: f64 = 0.1e5;
/// Spool travel time between two adjacent positions, s.
const T_SWITCH: f64 = 0.008;
/// Pilot switching hysteresis (gauge Pa): switch on above, release below.
const PILOT_ON: f64 = 1.8e5;
const PILOT_OFF: f64 = 1.2e5;
/// Pressure difference that moves the ball of a shuttle or two-pressure valve, Pa.
const LOGIC_DEADBAND: f64 = 500.0;
/// Piston speed below which the piston is considered at rest, m/s.
const V_REST: f64 = 1.0e-4;
/// A roller is operated while the rod is within this distance of its mark, m.
const MARK_WINDOW: f64 = 1.0e-3;

/// Label interners shared while the network is built.
#[derive(Default)]
pub(crate) struct Labels {
    /// Cylinder marks: set by cylinders, read by rollers and limit switches.
    pub marks: Marks,
    /// Valve solenoid coils: set by the electrical circuit, read by valve actuators.
    pub coils: Marks,
    /// Relays: set by relay coils, read by relay contacts.
    pub relays: Marks,
}

/// Labels → dense ids.
#[derive(Default)]
pub(crate) struct Marks {
    ids: HashMap<String, usize>,
}

impl Marks {
    pub fn id(&mut self, label: &str) -> usize {
        let n = self.ids.len();
        *self.ids.entry(label.to_string()).or_insert(n)
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }
}

/// Switching signals of one step: cylinder marks reached and solenoid coils energized.
pub(crate) struct Signals<'a> {
    pub marks: &'a [bool],
    pub coils: &'a [bool],
}

pub(crate) enum Part {
    Static,
    /// Fixed-pressure source node.
    Supply {
        node: usize,
    },
    /// An adjustable restriction (throttle, throttle of a one-way flow control).
    Restriction {
        edge: usize,
    },
    Gauge {
        node: usize,
    },
    Valve(Box<Valve>),
    Logic(Logic),
    Cylinder(Cylinder),
}

/// Inputs on one side of a valve.
#[derive(Default)]
struct Side {
    manual: bool,
    pressed: bool,
    pilot: Option<usize>,
    pilot_on: bool,
    rollers: Vec<usize>,
    /// Solenoid coil labels (ids in [`Labels::coils`]).
    solenoids: Vec<usize>,
    spring: bool,
}

impl Side {
    fn build(actuators: &[Actuator], pilot: Option<usize>, labels: &mut Labels) -> Self {
        let mut s = Side::default();
        for a in actuators {
            match a {
                Actuator::PushButton | Actuator::Lever => s.manual = true,
                Actuator::Roller { mark } => {
                    if !mark.is_empty() {
                        s.rollers.push(labels.marks.id(mark));
                    }
                }
                Actuator::Solenoid { label } => {
                    if !label.is_empty() {
                        s.solenoids.push(labels.coils.id(label));
                    }
                }
                Actuator::Pilot => s.pilot = pilot,
                Actuator::Spring => s.spring = true,
            }
        }
        s
    }

    /// Whether this side is signalling now (springs do not count). With a detent the manual
    /// actuator is handled by [`Valve::set_pressed`] instead.
    fn active(&mut self, gauge: &dyn Fn(usize) -> f64, sig: &Signals, detent: bool) -> bool {
        if let Some(n) = self.pilot {
            let p = gauge(n);
            if p > PILOT_ON {
                self.pilot_on = true;
            } else if p < PILOT_OFF {
                self.pilot_on = false;
            }
        }
        let manual = self.manual && self.pressed && !detent;
        let on = |list: &[usize], states: &[bool]| {
            list.iter()
                .any(|m| states.get(*m).copied().unwrap_or(false))
        };
        manual || self.pilot_on || on(&self.rollers, sig.marks) || on(&self.solenoids, sig.coils)
    }
}

pub(crate) struct Valve {
    three: bool,
    detent: bool,
    /// 2 positions: 0 = box b (rest) ..= 1 = box a. 3 positions: -1 = b, 0 = c, 1 = a.
    spool: f64,
    /// Position the detent holds, once something has moved the valve.
    held: Option<f64>,
    left: Side,
    right: Side,
    passages: Vec<Passage>,
}

struct Passage {
    edge: usize,
    /// Box index: 0 = a, 1 = c or b, 2 = b.
    pos_box: usize,
    /// Conductance factor from an exhaust fitting.
    factor: f64,
    /// The open exhaust port this passage vents through, if any.
    open_exhaust: Option<usize>,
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
    piston_mass: f64,
    spring_n: f64,
    coulomb: f64,
    viscous: f64,
    dead_a: f64,
    dead_b: f64,
    x: f64,
    v: f64,
    /// Mark id and position, m.
    marks: Vec<(usize, f64)>,
}

fn push(edges: &mut Vec<Edge>, e: Edge) -> usize {
    edges.push(e);
    edges.len() - 1
}

fn port(ports: &[usize], i: usize) -> usize {
    ports.get(i).copied().unwrap_or(ATM)
}

/// Series combination of two sonic conductances (flows add in quadrature).
fn series(a: f64, b: f64) -> f64 {
    if a <= 0.0 || b <= 0.0 {
        return 0.0;
    }
    1.0 / (1.0 / (a * a) + 1.0 / (b * b)).sqrt()
}

/// Dynamic viscosity of air at 20 °C, Pa·s.
const MU_AIR: f64 = 1.81e-5;
/// Fittings of a reservoir: generous, the tank should not throttle anything.
const C_RESERVOIR: f64 = 3.0e-8;

/// A tube as a chain of laminar segments with the tube's volume split between the nodes.
/// Flow per segment: `q = π d⁴ (p1² - p2²) / (256 μ ℓ R T)` (isothermal Hagen–Poiseuille),
/// limited by the bore acting as an orifice.
fn tube(a: usize, b: usize, length: f64, d: f64, nodes: &mut Vec<Node>, edges: &mut Vec<Edge>) {
    let length = length.max(0.01);
    let d = d.max(1e-4);
    let segments = (length / 0.5).ceil().clamp(2.0, 8.0) as usize;
    let seg_len = length / segments as f64;
    let area = std::f64::consts::PI * d * d / 4.0;
    let k =
        std::f64::consts::PI * d.powi(4) / (256.0 * MU_AIR * seg_len * crate::R_AIR * crate::T_AIR);
    // Orifice of the bore: C ≈ 0.126 d² dm³/(s·bar) with d in mm.
    let c_bore = 0.126 * (d * 1000.0).powi(2) * 1.0e-8;
    let mut prev = a;
    for i in 0..segments {
        let next = if i + 1 == segments {
            b
        } else {
            nodes.push(Node::volume(area * seg_len));
            nodes.len() - 1
        };
        let mut e = Edge::new(prev, next, c_bore);
        e.laminar = Some(k);
        push(edges, e);
        prev = next;
    }
}

fn throttle_c(opening_pct: f64) -> f64 {
    C_THROTTLE_FULL * (opening_pct / 100.0).clamp(0.0, 1.0)
}

/// Conductance factor for a passage that ends in an open exhaust port with `fitting`.
fn exhaust_factor(fitting: Exhaust) -> f64 {
    let c = match fitting {
        Exhaust::Plain => return 1.0,
        Exhaust::Silencer => C_SILENCER,
        Exhaust::Throttled { opening_pct } => {
            C_THROTTLE_FULL * (opening_pct / 100.0).clamp(0.0, 1.0)
        }
        Exhaust::Plugged => 0.0,
    };
    series(C_VALVE, c) / C_VALVE
}

impl Part {
    pub fn build(
        kind: &ComponentKind,
        ports: &[usize],
        nodes: &mut Vec<Node>,
        edges: &mut Vec<Edge>,
        labels: &mut Labels,
    ) -> Self {
        match kind {
            ComponentKind::AirSupply { pressure_bar } => {
                nodes.push(Node::fixed(P_ATM + pressure_bar.max(0.0) * 1.0e5));
                let src = nodes.len() - 1;
                push(edges, Edge::new(src, port(ports, 0), C_SUPPLY));
                Part::Supply { node: src }
            }
            ComponentKind::Valve(spec) => {
                Part::Valve(Box::new(Valve::build(spec, ports, edges, labels)))
            }
            ComponentKind::SingleActingCylinder {
                bore_mm,
                rod_mm,
                stroke_mm,
                load_kg,
                spring_n,
                marks: m,
            } => Part::Cylinder(Cylinder::build(
                CylinderSpec {
                    bore: bore_mm / 1000.0,
                    rod: rod_mm / 1000.0,
                    stroke: stroke_mm / 1000.0,
                    load: *load_kg,
                    spring: *spring_n,
                    marks: m
                        .iter()
                        .map(|m| (labels.marks.id(&m.label), m.position_mm / 1000.0))
                        .collect(),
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
                marks: m,
            } => Part::Cylinder(Cylinder::build(
                CylinderSpec {
                    bore: bore_mm / 1000.0,
                    rod: rod_mm / 1000.0,
                    stroke: stroke_mm / 1000.0,
                    load: *load_kg,
                    spring: 0.0,
                    marks: m
                        .iter()
                        .map(|m| (labels.marks.id(&m.label), m.position_mm / 1000.0))
                        .collect(),
                },
                port(ports, 0),
                Some(port(ports, 1)),
                nodes,
                edges,
            )),
            ComponentKind::OneWayFlowControl { opening_pct } => {
                let (p1, p2) = (port(ports, 0), port(ports, 1));
                let edge = push(edges, Edge::new(p1, p2, throttle_c(*opening_pct)));
                let mut check = Edge::new(p1, p2, C_CHECK);
                check.check = Some(CHECK_CRACK);
                push(edges, check);
                Part::Restriction { edge }
            }
            ComponentKind::Throttle { opening_pct } => {
                let c = throttle_c(*opening_pct);
                let edge = push(edges, Edge::new(port(ports, 0), port(ports, 1), c));
                Part::Restriction { edge }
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
            ComponentKind::Reservoir { volume_l } => {
                nodes.push(Node::volume((volume_l / 1000.0).max(1e-7)));
                let tank = nodes.len() - 1;
                push(edges, Edge::new(port(ports, 0), tank, C_RESERVOIR));
                push(edges, Edge::new(port(ports, 1), tank, C_RESERVOIR));
                Part::Static
            }
            ComponentKind::Tube {
                length_m,
                inner_diameter_mm,
            } => {
                tube(
                    port(ports, 0),
                    port(ports, 1),
                    *length_m,
                    inner_diameter_mm / 1000.0,
                    nodes,
                    edges,
                );
                Part::Static
            }
            // The electrical circuit is solved separately (crate::electric).
            ComponentKind::Junction
            | ComponentKind::ElectricSupply
            | ComponentKind::ElectricGround
            | ComponentKind::Contact { .. }
            | ComponentKind::PressureSwitch { .. }
            | ComponentKind::RelayCoil { .. }
            | ComponentKind::SolenoidCoil
            | ComponentKind::Lamp => Part::Static,
        }
    }

    /// Apply settings that can change while the simulation runs. Returns false if this part
    /// has nothing to retune for `kind` (a different kind of component).
    pub fn retune(&mut self, kind: &ComponentKind, nodes: &mut [Node], edges: &mut [Edge]) -> bool {
        match (self, kind) {
            (Part::Supply { node }, ComponentKind::AirSupply { pressure_bar }) => {
                if let Some(n) = nodes.get_mut(*node) {
                    n.p = P_ATM + pressure_bar.max(0.0) * 1.0e5;
                }
                true
            }
            (
                Part::Restriction { edge },
                ComponentKind::Throttle { opening_pct }
                | ComponentKind::OneWayFlowControl { opening_pct },
            ) => {
                if let Some(e) = edges.get_mut(*edge) {
                    e.c = throttle_c(*opening_pct);
                }
                true
            }
            (Part::Valve(v), ComponentKind::Valve(spec)) => {
                v.retune(spec);
                true
            }
            (
                Part::Cylinder(c),
                ComponentKind::SingleActingCylinder {
                    load_kg, spring_n, ..
                },
            ) => {
                c.mass = c.piston_mass + load_kg.max(0.0);
                c.spring_n = spring_n.max(0.0);
                true
            }
            (Part::Cylinder(c), ComponentKind::DoubleActingCylinder { load_kg, .. }) => {
                c.mass = c.piston_mass + load_kg.max(0.0);
                true
            }
            _ => false,
        }
    }

    pub fn force_valve_position(&mut self, position: f64) {
        if let Part::Valve(v) = self {
            v.force_position(position);
        }
    }

    /// Which sides have manual actuators: (left, right).
    pub fn manual_sides(&self) -> (bool, bool) {
        match self {
            Part::Valve(v) => (v.left.manual, v.right.manual),
            _ => (false, false),
        }
    }

    pub fn set_pressed(&mut self, left: bool, pressed: bool) {
        if let Part::Valve(v) = self {
            v.set_pressed(left, pressed);
        }
    }

    pub fn view(&self, nodes: &[Node]) -> PartView {
        let gauge = |n: usize| nodes.get(n).map_or(0.0, |n| (n.p - P_ATM) / 1.0e5);
        match self {
            Part::Static | Part::Supply { .. } | Part::Restriction { .. } => PartView::None,
            Part::Gauge { node } => PartView::Gauge { bar: gauge(*node) },
            Part::Valve(v) => PartView::Valve {
                spool: v.spool,
                three_position: v.three,
            },
            Part::Logic(l) => PartView::Logic { open_input: l.open },
            Part::Cylinder(c) => PartView::Cylinder {
                position: if c.stroke > 0.0 { c.x / c.stroke } else { 0.0 },
                speed: c.v,
            },
        }
    }

    /// Set the marks this cylinder's rod is at.
    pub fn mark_activity(&self, active: &mut [bool]) {
        if let Part::Cylinder(c) = self {
            for (id, at) in &c.marks {
                if (c.x - at).abs() <= MARK_WINDOW
                    && let Some(a) = active.get_mut(*id)
                {
                    *a = true;
                }
            }
        }
    }

    pub fn update_edges(&mut self, dt: f64, nodes: &[Node], sig: &Signals, edges: &mut [Edge]) {
        let gauge = |n: usize| nodes.get(n).map_or(0.0, |n| n.p - P_ATM);
        match self {
            Part::Valve(v) => v.update(dt, &gauge, sig, edges),
            Part::Logic(l) => l.update(&gauge, edges),
            Part::Static
            | Part::Supply { .. }
            | Part::Restriction { .. }
            | Part::Gauge { .. }
            | Part::Cylinder(_) => {}
        }
    }

    pub fn update_mechanics(&mut self, dt: f64, nodes: &mut [Node]) {
        if let Part::Cylinder(c) = self {
            c.update(dt, nodes);
        }
    }
}

impl Valve {
    fn build(
        spec: &ValveSpec,
        ports: &[usize],
        edges: &mut Vec<Edge>,
        labels: &mut Labels,
    ) -> Self {
        let defs = spec.ports();
        let main = defs.iter().filter(|d| d.role != PortRole::Pilot).count();
        let left_pilot = spec.has_left_pilot().then(|| port(ports, main));
        let right_pilot = spec
            .has_right_pilot()
            .then(|| port(ports, main + usize::from(spec.has_left_pilot())));
        let mut passages = Vec::new();
        for (b, paths) in spec.boxes().iter().enumerate() {
            for (from, to) in &paths.flows {
                // An exhaust fitting only matters while the port is open (no line).
                let open_exhaust = [*from, *to]
                    .into_iter()
                    .find(|i| spec.exhaust_for(*i).is_some() && port(ports, *i) == ATM);
                let factor = open_exhaust
                    .and_then(|i| spec.exhaust_for(i))
                    .map_or(1.0, exhaust_factor);
                let mut edge = Edge::new(port(ports, *from), port(ports, *to), 0.0);
                edge.vents = spec.exhaust_for(*from).is_some() || spec.exhaust_for(*to).is_some();
                passages.push(Passage {
                    edge: push(edges, edge),
                    pos_box: b,
                    factor,
                    open_exhaust,
                });
            }
        }
        Self {
            three: spec.ways.positions() == 3,
            detent: spec.detent,
            spool: 0.0,
            held: None,
            left: Side::build(&spec.left, left_pilot, labels),
            right: Side::build(&spec.right, right_pilot, labels),
            passages,
        }
    }

    /// Put the spool straight into `position` (paused editing). Physics takes over again on
    /// the next step: a spring returns it, a detent or a memory valve keeps it.
    fn force_position(&mut self, position: f64) {
        let lo = if self.three { -1.0 } else { 0.0 };
        if !position.is_finite() {
            return;
        }
        self.spool = position.clamp(lo, 1.0).round();
        if self.detent {
            self.held = Some(self.spool);
        }
    }

    fn retune(&mut self, spec: &ValveSpec) {
        for p in &mut self.passages {
            if let Some(i) = p.open_exhaust {
                p.factor = spec.exhaust_for(i).map_or(1.0, exhaust_factor);
            }
        }
    }

    /// Position selected by the left (box a) or right (box b) side.
    fn side_position(&self, left: bool) -> f64 {
        match (left, self.three) {
            (true, _) => 1.0,
            (false, true) => -1.0,
            (false, false) => 0.0,
        }
    }

    fn set_pressed(&mut self, left: bool, pressed: bool) {
        let this = if left {
            &mut self.left
        } else {
            &mut self.right
        };
        if !this.manual {
            return;
        }
        let was = this.pressed;
        this.pressed = pressed;
        if self.detent && pressed && !was {
            // A click moves the valve to this side's position, or back from it: to the centre
            // of a 3-position valve, to the other position of a 2-position one.
            let mine = self.side_position(left);
            let current = self.held.unwrap_or(self.spool);
            let back = if self.three {
                0.0
            } else {
                self.side_position(!left)
            };
            self.held = Some(if (current - mine).abs() < 0.5 {
                back
            } else {
                mine
            });
        }
    }

    fn target(&mut self, gauge: &dyn Fn(usize) -> f64, sig: &Signals) -> f64 {
        let l = self.left.active(gauge, sig, self.detent);
        let r = self.right.active(gauge, sig, self.detent);
        let (a, rest_b) = if self.three { (1.0, -1.0) } else { (1.0, 0.0) };
        let target = match (l, r) {
            (true, false) => Some(a),
            (false, true) => Some(rest_b),
            _ => None,
        };
        if self.detent {
            // A signal overpowers the detent, which then holds the new position.
            if let Some(t) = target {
                self.held = Some(t);
            }
            if let Some(h) = self.held {
                return h;
            }
        }
        match (l, r) {
            (true, false) => a,
            (false, true) => rest_b,
            // Both signalling, or neither with no spring: the valve stays where it is (memory).
            (true, true) => self.spool,
            (false, false) => {
                if self.three {
                    if self.left.spring || self.right.spring {
                        0.0
                    } else {
                        self.spool
                    }
                } else if self.right.spring {
                    0.0
                } else if self.left.spring {
                    1.0
                } else {
                    self.spool
                }
            }
        }
    }

    fn update(&mut self, dt: f64, gauge: &dyn Fn(usize) -> f64, sig: &Signals, edges: &mut [Edge]) {
        let target = self.target(gauge, sig);
        let step = dt / T_SWITCH;
        self.spool = if self.spool < target {
            (self.spool + step).min(target)
        } else {
            (self.spool - step).max(target)
        };
        // Each box is open only near its own position, so the spool passes through a
        // closed overlap when it changes over and supply never shorts to exhaust.
        let s = self.spool;
        let open = |b: usize| -> f64 {
            let f = if self.three {
                match b {
                    0 => 2.0 * s - 1.0,
                    1 => 1.0 - 2.0 * s.abs(),
                    _ => -2.0 * s - 1.0,
                }
            } else if b == 0 {
                2.0 * s - 1.0
            } else {
                1.0 - 2.0 * s
            };
            f.clamp(0.0, 1.0)
        };
        for p in &self.passages {
            if let Some(edge) = edges.get_mut(p.edge) {
                edge.c = C_VALVE * p.factor * open(p.pos_box);
            }
        }
    }
}

impl Logic {
    fn update(&mut self, gauge: &dyn Fn(usize) -> f64, edges: &mut [Edge]) {
        let (p0, p1) = (gauge(self.inputs[0]), gauge(self.inputs[1]));
        // OR: the higher input pushes the ball over and blocks the other side.
        // AND: the higher input is blocked, so the lower one reaches the outlet.
        if p0 > p1 + LOGIC_DEADBAND {
            self.open = if self.or { 0 } else { 1 };
        } else if p1 > p0 + LOGIC_DEADBAND {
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
    pub marks: Vec<(usize, f64)>,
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
            piston_mass,
            spring_n: s.spring.max(0.0),
            coulomb,
            viscous: 50.0 * area_cap / 3.14e-4,
            dead_a,
            dead_b,
            x: 0.0,
            v: 0.0,
            marks: s.marks,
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
