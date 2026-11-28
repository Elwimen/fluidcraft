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

mod flow;
mod parts;

use std::collections::HashMap;

use fluidcraft_model::{ComponentId, Document, PortRef};

pub use flow::mass_flow;
use parts::{Marks, Part};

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

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub p: f64,
    pub v: f64,
    pub fixed: bool,
    /// Mass flow into the node accumulated during one step, kg/s.
    pub inflow: f64,
}

impl Node {
    fn fixed(p: f64) -> Self {
        Self {
            p,
            v: 1.0,
            fixed: true,
            inflow: 0.0,
        }
    }

    fn volume(v: f64) -> Self {
        Self {
            p: P_ATM,
            v,
            fixed: false,
            inflow: 0.0,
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
        }
    }
}

/// The simulation network and the state of every component.
pub struct Simulation {
    pub(crate) nodes: Vec<Node>,
    pub(crate) edges: Vec<Edge>,
    parts: Vec<(ComponentId, Part)>,
    port_node: HashMap<PortRef, usize>,
    time: f64,
    /// Mass flow currently escaping to atmosphere through open ports, kg/s.
    leak: f64,
    /// Per mark id: is some cylinder rod at that mark this step.
    marks_active: Vec<bool>,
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
    None,
}

impl Simulation {
    /// Build the network for a circuit. Never fails: an incomplete circuit simply vents.
    pub fn new(doc: &Document) -> Self {
        let mut sim = Self {
            nodes: vec![Node::fixed(P_ATM)],
            edges: Vec::new(),
            parts: Vec::new(),
            port_node: HashMap::new(),
            time: 0.0,
            leak: 0.0,
            marks_active: Vec::new(),
            history: History::default(),
            next_sample: 0.0,
        };
        sim.build_nets(doc);
        let mut marks = Marks::default();
        for c in &doc.components {
            let ports: Vec<usize> = (0..c.port_count())
                .map(|i| {
                    sim.node_of(PortRef {
                        component: c.id,
                        port: i,
                    })
                })
                .collect();
            let part = Part::build(&c.kind, &ports, &mut sim.nodes, &mut sim.edges, &mut marks);
            let kind = match part.view(&sim.nodes) {
                PartView::Cylinder { .. } => Some(TraceKind::Cylinder),
                PartView::Valve { three_position, .. } => Some(TraceKind::Valve { three_position }),
                _ => None,
            };
            if let Some(kind) = kind {
                sim.history.traces.push(Trace {
                    id: c.id,
                    kind,
                    values: Vec::new(),
                });
            }
            sim.parts.push((c.id, part));
        }
        sim.marks_active = vec![false; marks.len()];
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
        for t in &mut self.history.traces {
            let v = self
                .parts
                .iter()
                .find(|(id, _)| *id == t.id)
                .map_or(0.0, |(_, p)| match p.view(&self.nodes) {
                    PartView::Cylinder { position, .. } => position,
                    PartView::Valve { spool, .. } => spool,
                    _ => 0.0,
                });
            t.values.push(v as f32);
        }
        self.next_sample = self.time + SAMPLE_INTERVAL;
    }

    /// Group connected ports into nodes with a union-find over line endpoints.
    fn build_nets(&mut self, doc: &Document) {
        let mut index: HashMap<PortRef, usize> = HashMap::new();
        let mut all: Vec<PortRef> = Vec::new();
        for c in &doc.components {
            for i in 0..c.port_count() {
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
        for (i, n) in lines_at.iter().enumerate() {
            *root_lines.entry(find(&mut parent, i)).or_default() += n;
        }
        for (i, p) in all.iter().enumerate() {
            let root = find(&mut parent, i);
            let lines = root_lines.get(&root).copied().unwrap_or(0);
            if lines == 0 {
                // An unconnected port is open to atmosphere.
                self.port_node.insert(*p, ATM);
                continue;
            }
            let node = *root_node.entry(root).or_insert_with(|| {
                // Each line is counted at both ends.
                let tubes = (lines / 2).max(1) as f64;
                self.nodes
                    .push(Node::volume(NET_BASE_VOLUME + TUBE_VOLUME * tubes));
                self.nodes.len() - 1
            });
            self.port_node.insert(*p, node);
        }
    }

    fn node_of(&self, p: PortRef) -> usize {
        self.port_node.get(&p).copied().unwrap_or(ATM)
    }

    pub fn time(&self) -> f64 {
        self.time
    }

    /// Mass flow escaping through open ports that are not exhausts, in standard litres per
    /// minute: a sign of a forgotten line.
    pub fn leak_l_per_min(&self) -> f64 {
        self.leak / flow::RHO_ANR * 1000.0 * 60.0
    }

    /// Gauge pressure (bar) at a port.
    pub fn port_bar(&self, p: PortRef) -> f64 {
        let n = self.node_of(p);
        self.nodes.get(n).map_or(0.0, |n| (n.p - P_ATM) / 1.0e5)
    }

    /// Whether the port's tubing is open to atmosphere (no line attached).
    pub fn port_is_open(&self, p: PortRef) -> bool {
        self.node_of(p) == ATM
    }

    pub fn view(&self, id: ComponentId) -> PartView {
        self.parts
            .iter()
            .find(|(cid, _)| *cid == id)
            .map_or(PartView::None, |(_, p)| p.view(&self.nodes))
    }

    /// Press or release the manual actuator on the `left` or right side of a valve. With a
    /// detent a press latches that side (and releases the other); otherwise it acts while held.
    pub fn set_pressed(&mut self, id: ComponentId, left: bool, pressed: bool) {
        if let Some((_, part)) = self.parts.iter_mut().find(|(cid, _)| *cid == id) {
            part.set_pressed(left, pressed);
        }
    }

    /// Which sides of a component have manual actuators: (left, right).
    pub fn manual_sides(&self, id: ComponentId) -> (bool, bool) {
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
        match self.parts.iter_mut().find(|(cid, _)| *cid == id) {
            Some((_, part)) => part.retune(kind, &mut self.nodes, &mut self.edges),
            None => false,
        }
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
        for (_, part) in &mut self.parts {
            part.update_edges(dt, &self.nodes, &self.marks_active, &mut self.edges);
        }
        for n in &mut self.nodes {
            n.inflow = 0.0;
        }
        let mut leak = 0.0;
        for e in &self.edges {
            let (Some(na), Some(nb)) = (self.nodes.get(e.a), self.nodes.get(e.b)) else {
                continue;
            };
            let q = flow::edge_flow(e, na, nb, dt);
            if q == 0.0 {
                continue;
            }
            if !e.vents {
                if e.b == ATM && q > 0.0 {
                    leak += q;
                } else if e.a == ATM && q < 0.0 {
                    leak -= q;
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
        for n in &mut self.nodes {
            if !n.fixed {
                n.p = (n.p + dt * R_AIR * T_AIR * n.inflow / n.v).max(MIN_PRESSURE);
            }
        }
        for (_, part) in &mut self.parts {
            part.update_mechanics(dt, &mut self.nodes);
        }
        self.time += dt;
        if self.time >= self.next_sample {
            self.record();
        }
    }
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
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
