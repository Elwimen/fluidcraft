//! Pneumatic circuit simulation.
//!
//! The circuit becomes a lumped-parameter network:
//! * **nodes** are volumes of air with an absolute pressure: every group of ports joined by
//!   lines is one node, cylinder chambers are nodes whose volume follows the piston, and two
//!   fixed nodes hold atmosphere and supply pressure;
//! * **edges** are restrictions between nodes (valve passages, throttles, check valves,
//!   fittings). Mass flow through an edge follows the ISO 6358 model with a sonic
//!   conductance `C` and critical pressure ratio `b`.
//!
//! Air is treated as an ideal gas at constant temperature. Every port that has no line is
//! open to atmosphere, so an unconnected valve outlet blows off, as on a real bench.
//! The model is written from textbook physics, not from any other simulator.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
#![forbid(unsafe_code)]

mod analog;
mod electric;
mod flow;
mod parts;
mod pneumatic;

use std::collections::HashMap;

use fluidcraft_model::{ComponentId, Document, Domain, PortRef};

pub use analog::{Autotune, TuningRule};
use electric::Electric;
pub use electric::ElectricView;
pub use flow::mass_flow;
use parts::{Labels, Part, Signals};

/// Atmospheric pressure, Pa.
pub const P_ATM: f64 = 101_325.0;
/// Specific gas constant of air, J/(kg·K).
pub const R_AIR: f64 = 287.05;
/// Air temperature, K (20 °C).
pub const T_AIR: f64 = 293.15;
/// Integration step, s.
pub const DT: f64 = 1.0e-5;
/// Largest simulated time advanced by one [`Simulation::advance`] call, s.
pub const MAX_ADVANCE: f64 = 0.1;

const ATM: usize = 0;
/// Volume of one port group (fittings), m³, plus [`TUBE_VOLUME`] for every line in it.
const NET_BASE_VOLUME: f64 = 0.5e-6;
const TUBE_VOLUME: f64 = 1.5e-6;
const MIN_PRESSURE: f64 = 1_000.0;
/// Effective bulk modulus of oil in a circuit (oil with hoses and some air), Pa.
pub const BETA_OIL: f64 = 7.0e8;
/// Hydraulic line volumes: fittings plus each line, m³.
const OIL_NET_BASE_VOLUME: f64 = 5.0e-6;
const OIL_TUBE_VOLUME: f64 = 1.5e-5;
/// Highest pressure the simulation lets oil reach without a relief valve, Pa abs.
pub(crate) const OIL_MAX_PRESSURE: f64 = 1.0e8;

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub p: f64,
    pub v: f64,
    pub fixed: bool,
    /// Mass flow into the node accumulated during one step, kg/s (oil: m³/s).
    pub inflow: f64,
    /// Holds oil (nearly incompressible) rather than air.
    pub oil: bool,
}

impl Node {
    fn fixed(p: f64) -> Self {
        Self {
            p,
            v: 1.0,
            fixed: true,
            inflow: 0.0,
            oil: false,
        }
    }

    fn volume(v: f64) -> Self {
        Self {
            p: P_ATM,
            v,
            fixed: false,
            inflow: 0.0,
            oil: false,
        }
    }
}

/// A flow restriction between two nodes.
#[derive(Clone, Debug)]
pub(crate) struct Edge {
    pub a: usize,
    pub b: usize,
    /// Sonic conductance, m³/(s·Pa). Zero means closed.
    pub c: f64,
    /// Critical pressure ratio.
    pub b_crit: f64,
    /// `Some(cracking pressure)` makes this a check valve that only passes a → b.
    pub check: Option<f64>,
    /// Flow to atmosphere here is a valve exhausting as designed, not a leak.
    pub vents: bool,
    /// Laminar tube flow `q = k (p_a² - p_b²)` (kg/s with pressures in Pa), limited by
    /// `c` acting as the bore's orifice conductance.
    pub laminar: Option<f64>,
    /// Mass flow a → b in the last step, kg/s.
    pub q: f64,
}

impl Edge {
    pub fn new(a: usize, b: usize, c: f64) -> Self {
        Self {
            a,
            b,
            c,
            b_crit: 0.3,
            check: None,
            vents: false,
            laminar: None,
            q: 0.0,
        }
    }
}

/// The simulation network and the state of every component.
pub struct Simulation {
    pub(crate) nodes: Vec<Node>,
    pub(crate) edges: Vec<Edge>,
    /// Some network carries oil (hydraulics).
    oil: bool,
    /// Medium of every fluid port.
    media: fluidcraft_model::Media,
    parts: Vec<(ComponentId, Part)>,
    port_node: HashMap<PortRef, usize>,
    time: f64,
    /// Air escaping to atmosphere through open ports, kg/s.
    leak: f64,
    /// Oil escaping to the tank through open ports, m³/s.
    leak_oil: f64,
    /// Per mark id: is some cylinder rod at that mark this step.
    marks_active: Vec<bool>,
    /// Per solenoid label: energized this step.
    coils: Vec<bool>,
    electric: Electric,
    /// Electrical (24 V and analog) terminal → net.
    elec_net: HashMap<PortRef, usize>,
    analog: analog::Analog,
    history: History,
    next_sample: f64,
}

/// Seconds between two samples of [`History`].
pub const SAMPLE_INTERVAL: f64 = 0.005;
/// Samples kept; older ones are dropped in blocks (about three minutes).
pub const MAX_SAMPLES: usize = 36_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceKind {
    /// Piston position, 0 (retracted) ..= 1 (extended).
    Cylinder,
    /// Spool position: 0 ..= 1, or -1 ..= 1 for a 3-position valve.
    Valve { three_position: bool },
    /// Gauge pressure, bar.
    Pressure,
    /// Vacuum, bar below atmosphere.
    Vacuum,
    /// Switching state: 0 off, 1 on (contacts, coils, lamps, logic blocks).
    Binary,
    /// Flow, l/min.
    Flow,
    /// Speed, rpm.
    Speed,
    /// A count.
    Count,
    /// An analog signal, V.
    Voltage,
}

impl TraceKind {
    /// Unit shown next to the values.
    pub fn unit(self) -> &'static str {
        match self {
            TraceKind::Cylinder | TraceKind::Valve { .. } | TraceKind::Binary => "",
            TraceKind::Pressure | TraceKind::Vacuum => "bar",
            TraceKind::Flow => "l/min",
            TraceKind::Speed => "rpm",
            TraceKind::Count => "",
            TraceKind::Voltage => "V",
        }
    }

    fn of(view: PartView) -> Option<(TraceKind, f64)> {
        let on = |b: bool| if b { 1.0 } else { 0.0 };
        Some(match view {
            PartView::Cylinder { position, .. } => (TraceKind::Cylinder, position),
            PartView::Level { fill } => (TraceKind::Cylinder, fill),
            PartView::Valve {
                spool,
                three_position,
            } => (TraceKind::Valve { three_position }, spool),
            PartView::Gauge { bar } => (TraceKind::Pressure, bar),
            PartView::Cup { vacuum_bar, .. } => (TraceKind::Vacuum, vacuum_bar),
            PartView::Contact { closed } => (TraceKind::Binary, on(closed)),
            // Raise +1, hold 0, lower −1: drawn like a three-position valve.
            PartView::ThreePoint { raise, lower } => (
                TraceKind::Valve {
                    three_position: true,
                },
                on(raise) - on(lower),
            ),
            PartView::Energized { on: e } => (TraceKind::Binary, on(e)),
            PartView::Open { open } => (TraceKind::Binary, on(open)),
            PartView::Flow { l_min } => (TraceKind::Flow, l_min),
            PartView::Motor { rpm, .. } => (TraceKind::Speed, rpm),
            PartView::Count { count, .. } => (TraceKind::Count, f64::from(count)),
            PartView::Signal { volts } => (TraceKind::Voltage, volts),
            PartView::Logic { .. } | PartView::None => return None,
        })
    }
}

#[derive(Clone, Debug)]
pub struct Trace {
    pub id: ComponentId,
    pub kind: TraceKind,
    pub values: Vec<f32>,
}

/// Recorded positions of every cylinder and valve, for the displacement-step diagram.
#[derive(Clone, Debug, Default)]
pub struct History {
    pub times: Vec<f32>,
    pub traces: Vec<Trace>,
}

impl History {
    /// Comma-separated values: a time column, then one column per trace.
    pub fn to_csv(&self, name: impl Fn(&Trace) -> String) -> String {
        let mut out = String::from("time_s");
        for t in &self.traces {
            let unit = t.kind.unit();
            let mut header = name(t).replace([',', '"', '\n'], " ");
            if !unit.is_empty() {
                header.push_str(&format!(" [{unit}]"));
            }
            out.push(',');
            out.push_str(&header);
        }
        out.push('\n');
        for (i, time) in self.times.iter().enumerate() {
            out.push_str(&format!("{time:.4}"));
            for t in &self.traces {
                out.push(',');
                if let Some(v) = t.values.get(i) {
                    out.push_str(&format!("{v:.5}"));
                }
            }
            out.push('\n');
        }
        out
    }

    fn drop_oldest(&mut self, n: usize) {
        let n = n.min(self.times.len());
        self.times.drain(..n);
        for t in &mut self.traces {
            let k = n.min(t.values.len());
            t.values.drain(..k);
        }
    }
}

/// What the UI shows for one component.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PartView {
    /// Spool: 0 (box b) ..= 1 (box a); with three positions -1 (b), 0 (centre), 1 (a).
    Valve {
        spool: f64,
        three_position: bool,
    },
    /// Piston position as a fraction of the stroke, and its speed in m/s.
    Cylinder {
        position: f64,
        speed: f64,
    },
    /// Which input of a shuttle or two-pressure valve is passing (0 or 1).
    Logic {
        open_input: usize,
    },
    /// Gauge pressure in bar.
    Gauge {
        bar: f64,
    },
    /// Flow through a flow meter, l/min (ANR), + from port 1 to port 2.
    Flow {
        l_min: f64,
    },
    /// Suction cup: vacuum (bar below atmosphere), workpiece present, and held.
    Cup {
        vacuum_bar: f64,
        part: bool,
        holding: bool,
    },
    /// Shut-off valve, two-hand block or stepper module: open / output on.
    Open {
        open: bool,
    },
    /// Pneumatic counter.
    Count {
        count: u32,
        preset: u32,
    },
    /// Fill level of an air-oil tank, 0 ..= 1.
    Level {
        fill: f64,
    },
    /// Air motor speed and shaft angle (rad).
    Motor {
        rpm: f64,
        angle: f64,
    },
    /// Analog signal source or controller: its output voltage.
    Signal {
        volts: f64,
    },
    /// Electrical contact: conducting or not.
    Contact {
        closed: bool,
    },
    /// Three-point controller: its raise (13-14) and lower (23-24) contacts.
    ThreePoint {
        raise: bool,
        lower: bool,
    },
    /// Relay coil, valve solenoid or lamp: energized or not.
    Energized {
        on: bool,
    },
    None,
}

impl Simulation {
    /// Build the network for a circuit. Never fails: an incomplete circuit simply vents.
    pub fn new(doc: &Document) -> Self {
        let mut sim = Self {
            nodes: vec![Node::fixed(P_ATM)],
            edges: Vec::new(),
            oil: false,
            media: doc.media(),
            parts: Vec::new(),
            port_node: HashMap::new(),
            time: 0.0,
            leak: 0.0,
            leak_oil: 0.0,
            marks_active: Vec::new(),
            coils: Vec::new(),
            electric: Electric::default(),
            elec_net: HashMap::new(),
            analog: analog::Analog::default(),
            history: History::default(),
            next_sample: 0.0,
        };
        let elec_nets = sim.build_nets(doc);
        sim.oil = sim.nodes.iter().any(|n| n.oil);
        let mut labels = Labels::default();
        for c in &doc.components {
            // Converters set the medium of their own nodes, side by side.
            let converter = c.kind.is_converter();
            labels.oil = !converter && sim.media.is_oil(c.id);
            sim.oil |= sim.media.is_oil(c.id);
            let first_new = sim.nodes.len();
            let ports: Vec<usize> = (0..c.port_count())
                .map(|i| {
                    sim.node_of(PortRef {
                        component: c.id,
                        port: i,
                    })
                })
                .collect();
            let part = Part::build(&c.kind, &ports, &mut sim.nodes, &mut sim.edges, &mut labels);
            if !converter {
                for n in sim.nodes.iter_mut().skip(first_new) {
                    n.oil = labels.oil;
                }
            }
            sim.parts.push((c.id, part));
        }
        let electrical: Vec<_> = doc
            .components
            .iter()
            .filter(|c| c.kind.is_electrical())
            .map(|c| (c.id, &c.kind, c.label.clone()))
            .collect();
        let port_node = sim.port_node.clone();
        let node_of = |p: PortRef| port_node.get(&p).copied().unwrap_or(ATM);
        sim.electric =
            Electric::build(&electrical, elec_nets, &sim.elec_net, &node_of, &mut labels);
        sim.electric.finish(&labels);
        sim.analog = analog::Analog::build(
            &doc.components,
            elec_nets,
            &sim.elec_net,
            &node_of,
            &sim.parts,
        );
        sim.marks_active = vec![false; labels.marks.len()];
        sim.coils = vec![false; labels.coils.len()];
        // Everything with a state goes into the history (the state diagram).
        for c in &doc.components {
            if let Some((kind, _)) = TraceKind::of(sim.view(c.id)) {
                sim.history.traces.push(Trace {
                    id: c.id,
                    kind,
                    values: Vec::new(),
                });
            }
        }
        sim.record();
        sim
    }

    /// The recorded diagram data.
    pub fn history(&self) -> &History {
        &self.history
    }

    fn record(&mut self) {
        if self.history.times.len() >= MAX_SAMPLES {
            self.history.drop_oldest(MAX_SAMPLES / 4);
        }
        self.history.times.push(self.time as f32);
        let values: Vec<f32> = self
            .history
            .traces
            .iter()
            .map(|t| TraceKind::of(self.view(t.id)).map_or(0.0, |(_, v)| v as f32))
            .collect();
        for (t, v) in self.history.traces.iter_mut().zip(values) {
            t.values.push(v);
        }
        self.next_sample = self.time + SAMPLE_INTERVAL;
    }

    /// Group connected ports into nodes with a union-find over line endpoints. Networks with
    /// electrical terminals become electrical nets instead; returns how many there are.
    fn build_nets(&mut self, doc: &Document) -> usize {
        let mut index: HashMap<PortRef, usize> = HashMap::new();
        let mut all: Vec<PortRef> = Vec::new();
        let mut electric: Vec<bool> = Vec::new();
        for c in &doc.components {
            for (i, def) in c.kind.ports().iter().enumerate() {
                electric.push(matches!(
                    def.role.domain(),
                    Domain::Electric | Domain::Analog
                ));
                let p = PortRef {
                    component: c.id,
                    port: i,
                };
                index.insert(p, all.len());
                all.push(p);
            }
        }
        let mut parent: Vec<usize> = (0..all.len()).collect();
        let mut lines_at = vec![0usize; all.len()];
        for l in &doc.lines {
            let (Some(&a), Some(&b)) = (index.get(&l.a), index.get(&l.b)) else {
                continue;
            };
            if let Some(n) = lines_at.get_mut(a) {
                *n += 1;
            }
            if let Some(n) = lines_at.get_mut(b) {
                *n += 1;
            }
            let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
            if let Some(slot) = parent.get_mut(ra) {
                *slot = rb;
            }
        }
        let mut root_node: HashMap<usize, usize> = HashMap::new();
        let mut root_lines: HashMap<usize, usize> = HashMap::new();
        let mut root_electric: HashMap<usize, bool> = HashMap::new();
        for (i, n) in lines_at.iter().enumerate() {
            let root = find(&mut parent, i);
            *root_lines.entry(root).or_default() += n;
            if electric.get(i).copied().unwrap_or(false) {
                root_electric.insert(root, true);
            }
        }
        let mut elec_root: HashMap<usize, usize> = HashMap::new();
        for (i, p) in all.iter().enumerate() {
            let root = find(&mut parent, i);
            if root_electric.get(&root).copied().unwrap_or(false) {
                // Every terminal gets a net, wired or not, so open terminals stay dead.
                let n = elec_root.len();
                let net = *elec_root.entry(root).or_insert(n);
                self.elec_net.insert(*p, net);
                continue;
            }
            let lines = root_lines.get(&root).copied().unwrap_or(0);
            if lines == 0 {
                // An unconnected port is open to atmosphere.
                self.port_node.insert(*p, ATM);
                continue;
            }
            let oil = self.media.of_port(*p) == Some(fluidcraft_model::Medium::Hydraulic);
            let node = *root_node.entry(root).or_insert_with(|| {
                // Each line is counted at both ends.
                let tubes = (lines / 2).max(1) as f64;
                let v = if oil {
                    OIL_NET_BASE_VOLUME + OIL_TUBE_VOLUME * tubes
                } else {
                    NET_BASE_VOLUME + TUBE_VOLUME * tubes
                };
                let mut n = Node::volume(v);
                n.oil = oil;
                self.nodes.push(n);
                self.nodes.len() - 1
            });
            self.port_node.insert(*p, node);
        }
        elec_root.len()
    }

    fn node_of(&self, p: PortRef) -> usize {
        self.port_node.get(&p).copied().unwrap_or(ATM)
    }

    pub fn time(&self) -> f64 {
        self.time
    }

    /// Flow escaping through open ports that are not exhausts: a sign of a forgotten line.
    /// Air in standard litres per minute plus oil in litres per minute.
    pub fn leak_l_per_min(&self) -> f64 {
        self.leak / flow::RHO_ANR * 1000.0 * 60.0 + self.leak_oil * 60_000.0
    }

    /// Some network of the circuit carries oil.
    pub fn is_hydraulic(&self) -> bool {
        self.oil
    }

    /// The component works in oil (for converters: their oil side).
    pub fn is_oil(&self, id: ComponentId) -> bool {
        self.media.is_oil(id)
    }

    /// The port carries oil.
    pub fn port_is_oil(&self, p: PortRef) -> bool {
        self.media.of_port(p) == Some(fluidcraft_model::Medium::Hydraulic)
    }

    /// The medium of every fluid port, as worked out when the simulation was built.
    pub fn media(&self) -> &fluidcraft_model::Media {
        &self.media
    }

    /// Gauge pressure (bar) at a port.
    pub fn port_bar(&self, p: PortRef) -> f64 {
        let n = self.node_of(p);
        self.nodes.get(n).map_or(0.0, |n| (n.p - P_ATM) / 1.0e5)
    }

    /// For an electrical terminal: whether its wire is at +24 V. `None` for air ports.
    pub fn terminal_live(&self, p: PortRef) -> Option<bool> {
        self.elec_net.get(&p).map(|n| self.electric.net_live(*n))
    }

    /// The control circuit connects +24 V straight to 0 V somewhere: everything is off.
    pub fn short_circuit(&self) -> bool {
        self.electric.short_circuit()
    }

    /// Whether the port's tubing is open to atmosphere (no line attached).
    pub fn port_is_open(&self, p: PortRef) -> bool {
        self.node_of(p) == ATM
    }

    pub fn view(&self, id: ComponentId) -> PartView {
        if let Some(v) = self.electric.view(id) {
            return match v {
                ElectricView::Contact { closed } => PartView::Contact { closed },
                ElectricView::ThreePoint { raise, lower } => PartView::ThreePoint { raise, lower },
                ElectricView::Load { energized } => PartView::Energized { on: energized },
                ElectricView::Count { count, preset } => PartView::Count { count, preset },
            };
        }
        if let Some(volts) = self.analog.view(id) {
            return PartView::Signal { volts };
        }
        self.parts
            .iter()
            .find(|(cid, _)| *cid == id)
            .map_or(PartView::None, |(_, p)| p.view(&self.nodes, &self.edges))
    }

    /// Press or release the manual actuator on the `left` or right side of a valve. With a
    /// detent a press latches that side (and releases the other); otherwise it acts while held.
    pub fn set_pressed(&mut self, id: ComponentId, left: bool, pressed: bool) {
        if self.electric.is_manual(id) {
            self.electric.set_pressed(id, pressed);
            return;
        }
        if let Some((_, part)) = self.parts.iter_mut().find(|(cid, _)| *cid == id) {
            part.set_pressed(left, pressed);
        }
    }

    /// Which sides of a component have manual actuators: (left, right).
    pub fn manual_sides(&self, id: ComponentId) -> (bool, bool) {
        if self.electric.is_manual(id) {
            return (true, false);
        }
        self.parts
            .iter()
            .find(|(cid, _)| *cid == id)
            .map_or((false, false), |(_, p)| p.manual_sides())
    }

    /// Change the live-tunable settings of a component while simulating: supply pressure,
    /// throttle openings, valve exhaust fittings, cylinder load and spring. Structural changes
    /// (ports, way type, actuators, bore, stroke) need a new simulation. Returns false if
    /// the component is unknown or `kind` is a different kind of component.
    pub fn retune(&mut self, id: ComponentId, kind: &fluidcraft_model::ComponentKind) -> bool {
        if kind.validate().is_err() {
            return false;
        }
        if kind.is_electrical() {
            return self.electric.retune(id, kind);
        }
        if self.analog.retune(id, kind) {
            return true;
        }
        match self.parts.iter_mut().find(|(cid, _)| *cid == id) {
            Some((_, part)) => part.retune(kind, &mut self.nodes, &mut self.edges),
            None => false,
        }
    }

    /// Start a relay autotune of a PID controller (its X and Y wired). The controller
    /// switches its output around its present value until the loop oscillates steadily,
    /// then takes the gains `rule` gives and goes back to PID. False if `id` is not such a
    /// controller.
    pub fn start_autotune(&mut self, id: ComponentId, rule: TuningRule) -> bool {
        self.analog.start_autotune(id, rule)
    }

    /// Stop a running autotune; the controller keeps its gains.
    pub fn cancel_autotune(&mut self, id: ComponentId) {
        self.analog.cancel_autotune(id);
    }

    /// A controller's autotune: running, or how the last one ended.
    pub fn autotune(&self, id: ComponentId) -> Option<Autotune> {
        self.analog.autotune(id)
    }

    /// Autotunes that ended since the last call, once each, so the caller can write the
    /// tuned gains back to the circuit.
    pub fn take_autotunes(&mut self) -> Vec<(ComponentId, Autotune)> {
        self.analog.take_autotunes()
    }

    /// Put a valve straight into a position (1 = box a, 0 = rest or centre, -1 = box b of a
    /// 3-position valve). Meant for a paused simulation; physics resumes from there.
    pub fn set_valve_position(&mut self, id: ComponentId, position: f64) {
        if let Some((_, part)) = self.parts.iter_mut().find(|(cid, _)| *cid == id) {
            part.force_valve_position(position);
        }
    }

    pub fn is_manual(&self, id: ComponentId) -> bool {
        let (l, r) = self.manual_sides(id);
        l || r
    }

    /// Advance simulated time by `seconds` (clamped to [`MAX_ADVANCE`]).
    pub fn advance(&mut self, seconds: f64) {
        if !seconds.is_finite() || seconds <= 0.0 {
            return;
        }
        let steps = (seconds.min(MAX_ADVANCE) / DT).round().max(1.0) as usize;
        for _ in 0..steps {
            self.step(DT);
        }
    }

    fn step(&mut self, dt: f64) {
        self.marks_active.iter_mut().for_each(|m| *m = false);
        for (_, part) in &self.parts {
            part.mark_activity(&mut self.marks_active);
        }
        if !self.analog.is_empty() {
            self.analog.step(dt, &self.nodes, &self.edges, &self.parts);
            self.analog.drive(&mut self.parts);
        }
        if !self.electric.is_empty() {
            self.electric.step(
                dt,
                &self.nodes,
                &self.marks_active,
                self.analog.values(),
                &mut self.coils,
            );
        }
        let sig = Signals {
            marks: &self.marks_active,
            coils: &self.coils,
        };
        for (_, part) in &mut self.parts {
            part.update_edges(dt, &self.nodes, &sig, &mut self.edges);
        }
        for n in &mut self.nodes {
            n.inflow = 0.0;
        }
        let (mut leak, mut leak_oil) = (0.0, 0.0);
        for e in &mut self.edges {
            let (Some(na), Some(nb)) = (self.nodes.get(e.a), self.nodes.get(e.b)) else {
                continue;
            };
            // Air and oil only meet at the atmosphere / tank node.
            let oil = na.oil || nb.oil;
            let q = flow::edge_flow(e, na, nb, dt, oil);
            e.q = q;
            if q == 0.0 {
                continue;
            }
            if !e.vents {
                let out = if e.b == ATM && q > 0.0 {
                    q
                } else if e.a == ATM && q < 0.0 {
                    -q
                } else {
                    0.0
                };
                if oil {
                    leak_oil += out;
                } else {
                    leak += out;
                }
            }
            if let Some(n) = self.nodes.get_mut(e.a) {
                n.inflow -= q;
            }
            if let Some(n) = self.nodes.get_mut(e.b) {
                n.inflow += q;
            }
        }
        self.leak = leak;
        self.leak_oil = leak_oil;
        for n in &mut self.nodes {
            if !n.fixed {
                n.p = if n.oil {
                    (n.p + dt * BETA_OIL * n.inflow / n.v).clamp(MIN_PRESSURE, OIL_MAX_PRESSURE)
                } else {
                    (n.p + dt * R_AIR * T_AIR * n.inflow / n.v).max(MIN_PRESSURE)
                };
            }
        }
        for (_, part) in &mut self.parts {
            part.update_mechanics(dt, &mut self.nodes, &mut self.edges);
            self.leak_oil += part.spilled();
        }
        self.time += dt;
        if self.time >= self.next_sample {
            self.record();
        }
    }
}

pub(crate) fn find(parent: &mut [usize], mut i: usize) -> usize {
    // Iterative with path halving; bounded by the array length.
    for _ in 0..parent.len() {
        let Some(&p) = parent.get(i) else { return i };
        if p == i {
            return i;
        }
        let gp = parent.get(p).copied().unwrap_or(p);
        if let Some(slot) = parent.get_mut(i) {
            *slot = gp;
        }
        i = gp;
    }
    i
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_hydraulic;
