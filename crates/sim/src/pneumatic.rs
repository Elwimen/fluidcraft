//! Pressure valves, the quick-exhaust valve, the piloted check valve and the air motor.
//!
//! Each holds the indices of the edges it controls and sets their conductance every step
//! from the pressures it sees, like the directional valves do.

use crate::{Edge, Node, P_ATM, R_AIR, T_AIR};

/// Conductances, m³/(s·Pa).
pub(crate) const C_REGULATOR: f64 = 1.5e-8;
pub(crate) const C_RELIEF: f64 = 2.0e-8;
pub(crate) const C_QUICK_IN: f64 = 0.8e-8;
pub(crate) const C_QUICK_OUT: f64 = 2.5e-8;
pub(crate) const C_MOTOR_LEAK: f64 = 0.02e-8;
/// Proportional band of the pressure valves: fully open this far from the set point, Pa.
const BAND: f64 = 0.2e5;
/// A relieving regulator starts venting this far above its set pressure, Pa.
const RELIEF_OFFSET: f64 = 0.1e5;
/// Pressure difference that switches a quick-exhaust valve over, Pa.
const QUICK_SWITCH: f64 = 0.1e5;
/// Pilot release hysteresis, Pa.
const PILOT_HYSTERESIS: f64 = 0.6e5;

fn gauge(nodes: &[Node], n: usize) -> f64 {
    nodes.get(n).map_or(0.0, |n| n.p - P_ATM)
}

fn set_c(edges: &mut [Edge], e: usize, c: f64) {
    if let Some(edge) = edges.get_mut(e) {
        edge.c = c;
    }
}

/// Pressure regulator with relief: throttles 1 → 2 to hold 2 at the set pressure and vents
/// 2 when it is pushed above it.
pub(crate) struct Regulator {
    pub out: usize,
    pub feed: usize,
    /// Vent of a relieving regulator.
    pub relief: Option<usize>,
    pub set: f64,
    pub tuning: Tuning,
}

/// How hard pressure valves act: full opening `c` over a proportional `band` (Pa). Oil is
/// stiff, so its valves get a wider band and less opening to stay stable.
#[derive(Clone, Copy)]
pub(crate) struct Tuning {
    pub c: f64,
    pub band: f64,
}

impl Tuning {
    pub fn for_medium(oil: bool) -> Self {
        if oil {
            Tuning {
                c: 2.0e-9,
                band: 8.0e5,
            }
        } else {
            Tuning {
                c: C_RELIEF,
                band: BAND,
            }
        }
    }
}

impl Regulator {
    pub fn update(&self, nodes: &[Node], edges: &mut [Edge]) {
        let t = self.tuning;
        let error = self.set - gauge(nodes, self.out);
        let feed = if t.band > BAND {
            t.c * 4.0
        } else {
            C_REGULATOR
        };
        set_c(edges, self.feed, feed * (error / t.band).clamp(0.0, 1.0));
        if let Some(relief) = self.relief {
            set_c(
                edges,
                relief,
                t.c * ((-error - RELIEF_OFFSET) / t.band).clamp(0.0, 1.0),
            );
        }
    }
}

/// Pressure relief valve: opens port 1 to atmosphere above the set pressure. The same
/// control serves sequence, counterbalance and pilot-operated relief valves: the opening
/// signal is `inlet + ratio · pilot - reference` (gauge).
pub(crate) struct Relief {
    pub inlet: usize,
    pub edge: usize,
    pub set: f64,
    pub tuning: Tuning,
    /// External pilot helping to open (counterbalance valve), with its area ratio.
    pub pilot: Option<(usize, f64)>,
    /// Pressure on the spring side (main stage of a pilot-operated relief valve).
    pub reference: Option<usize>,
}

impl Relief {
    pub fn new(inlet: usize, edge: usize, set: f64, tuning: Tuning) -> Self {
        Self {
            inlet,
            edge,
            set,
            tuning,
            pilot: None,
            reference: None,
        }
    }

    pub fn update(&self, nodes: &[Node], edges: &mut [Edge]) {
        let pilot = self
            .pilot
            .map_or(0.0, |(n, ratio)| ratio * gauge(nodes, n).max(0.0));
        let reference = self.reference.map_or(0.0, |n| gauge(nodes, n));
        let over = gauge(nodes, self.inlet) + pilot - reference - self.set;
        let t = self.tuning;
        set_c(edges, self.edge, t.c * (over / t.band).clamp(0.0, 1.0));
    }
}

/// Quick-exhaust valve: supply passes 1 → 2; as soon as 1 drops below 2, the seal flips and
/// 2 exhausts straight out of 3 through a large opening.
pub(crate) struct QuickExhaust {
    pub p1: usize,
    pub p2: usize,
    pub feed: usize,
    pub dump: usize,
    pub dumping: bool,
}

impl QuickExhaust {
    pub fn update(&mut self, nodes: &[Node], edges: &mut [Edge]) {
        let (a, b) = (gauge(nodes, self.p1), gauge(nodes, self.p2));
        if self.dumping && a > b - QUICK_SWITCH / 2.0 {
            self.dumping = false;
        } else if !self.dumping && b > a + QUICK_SWITCH {
            self.dumping = true;
        }
        set_c(
            edges,
            self.feed,
            if self.dumping { 0.0 } else { C_QUICK_IN },
        );
        set_c(
            edges,
            self.dump,
            if self.dumping { C_QUICK_OUT } else { 0.0 },
        );
    }
}

/// Check valve with a pilot: pilot to open adds a reverse path (2 → 1); pilot to close
/// shuts the forward path.
pub(crate) struct PilotedCheck {
    pub pilot: usize,
    /// The reverse edge (pilot to open) or the forward check edge (pilot to close).
    pub edge: usize,
    pub closes: bool,
    pub threshold: f64,
    pub piloted: bool,
    pub c: f64,
}

impl PilotedCheck {
    pub fn update(&mut self, nodes: &[Node], edges: &mut [Edge]) {
        let p = gauge(nodes, self.pilot);
        if p > self.threshold {
            self.piloted = true;
        } else if p < self.threshold - PILOT_HYSTERESIS {
            self.piloted = false;
        }
        let open = self.piloted != self.closes;
        set_c(edges, self.edge, if open { self.c } else { 0.0 });
    }
}

/// Air motor: a displacement machine between ports A and B with a load torque.
pub(crate) struct Motor {
    pub oil: bool,
    pub a: usize,
    pub b: usize,
    /// Displacement per radian, m³.
    pub disp: f64,
    pub load: f64,
    pub inertia: f64,
    /// Rad/s, + when A is driving.
    pub omega: f64,
    pub angle: f64,
}

impl Motor {
    pub fn rpm(&self) -> f64 {
        self.omega * 60.0 / std::f64::consts::TAU
    }

    pub fn update(&mut self, dt: f64, nodes: &mut [Node]) {
        let pa = nodes.get(self.a).map_or(P_ATM, |n| n.p);
        let pb = nodes.get(self.b).map_or(P_ATM, |n| n.p);
        let torque = (pa - pb) * self.disp;
        // Breakaway friction: a few percent of the torque at working pressure, plus the load.
        let working = if self.oil { 1.0e7 } else { 6.0e5 };
        let resist = self.load + 0.03 * working * self.disp;
        let viscous = 0.02 * working * self.disp / 100.0;
        let net = if self.omega.abs() < 1e-3 {
            if torque.abs() <= resist {
                0.0
            } else {
                torque - resist * torque.signum()
            }
        } else {
            torque - resist * self.omega.signum() - viscous * self.omega
        };
        let old = self.omega;
        let mut omega = self.omega + dt * net / self.inertia.max(1e-7);
        if old != 0.0 && omega.signum() != old.signum() && torque.abs() <= resist {
            omega = 0.0;
        }
        self.omega = omega;
        self.angle = (self.angle + omega * dt) % std::f64::consts::TAU;
        // The motor carries its swept volume from the inlet to the outlet chamber.
        let (from, to) = if omega >= 0.0 {
            (self.a, self.b)
        } else {
            (self.b, self.a)
        };
        if self.oil {
            let dv = self.disp * omega.abs() * dt;
            for (n, sign) in [(from, -1.0), (to, 1.0)] {
                if let Some(node) = nodes.get_mut(n)
                    && !node.fixed
                {
                    node.p = (node.p + sign * crate::BETA_OIL * dv / node.v).max(1_000.0);
                }
            }
            return;
        }
        let p_in = nodes.get(from).map_or(P_ATM, |n| n.p);
        let mut dm = p_in / (R_AIR * T_AIR) * self.disp * omega.abs() * dt;
        if let Some(n) = nodes.get(from)
            && !n.fixed
        {
            // Never take more than half of what is there in one step.
            dm = dm.min(0.5 * n.p * n.v / (R_AIR * T_AIR));
        }
        for (n, sign) in [(from, -1.0), (to, 1.0)] {
            if let Some(node) = nodes.get_mut(n)
                && !node.fixed
            {
                node.p = (node.p + sign * dm * R_AIR * T_AIR / node.v).max(1_000.0);
            }
        }
    }
}

/// Supply pressure at which an ejector reaches its rated vacuum, Pa (gauge).
const EJECTOR_RATED: f64 = 5.0e5;
pub(crate) const C_EJECTOR: f64 = 0.5e-8;
pub(crate) const C_EJECTOR_SUPPLY: f64 = 0.15e-8;

/// Vacuum generator: supply air through the nozzle entrains air from port V. Modelled as a
/// sink whose pressure falls with supply pressure, down to the rated vacuum; with no supply
/// the vacuum port breathes back through the nozzle.
pub(crate) struct Ejector {
    pub supply: usize,
    /// Fixed-pressure node standing for the suction side of the nozzle.
    pub sink: usize,
    pub edge: usize,
    pub max_vacuum: f64,
}

impl Ejector {
    pub fn update(&self, nodes: &mut [Node], edges: &mut [Edge]) {
        let drive = (gauge(nodes, self.supply) / EJECTOR_RATED).clamp(0.0, 1.0);
        if let Some(n) = nodes.get_mut(self.sink) {
            n.p = P_ATM - self.max_vacuum * drive;
        }
        set_c(edges, self.edge, C_EJECTOR * (0.3 + 0.7 * drive));
    }
}

/// Suction cup: open, it leaks freely; with a workpiece on it, it seals and holds the part
/// while the vacuum force exceeds its weight.
pub(crate) struct Cup {
    pub chamber: usize,
    pub leak: usize,
    pub area: f64,
    pub weight: f64,
    pub part: bool,
    pub pressed: bool,
}

pub(crate) const C_CUP_OPEN: f64 = 1.0e-8;
const C_CUP_SEALED: f64 = 1.0e-12;

impl Cup {
    pub fn set_pressed(&mut self, pressed: bool) {
        if pressed && !self.pressed {
            self.part = !self.part;
        }
        self.pressed = pressed;
    }

    pub fn update(&self, edges: &mut [Edge]) {
        set_c(
            edges,
            self.leak,
            if self.part { C_CUP_SEALED } else { C_CUP_OPEN },
        );
    }

    pub fn vacuum_bar(&self, nodes: &[Node]) -> f64 {
        -gauge(nodes, self.chamber) / 1.0e5
    }

    pub fn holding(&self, nodes: &[Node]) -> bool {
        self.part && -gauge(nodes, self.chamber) * self.area > self.weight
    }
}

/// Fluidic muscle: a braided hose that shortens and pulls as it is pressurised. Pulling
/// force falls from its maximum at rest to zero at full contraction (a quarter of its
/// length); the hose volume grows as it contracts.
pub(crate) struct Muscle {
    pub chamber: usize,
    /// Pulling force per pascal at rest, m².
    pub k: f64,
    pub max_contraction: f64,
    pub v0: f64,
    pub mass: f64,
    pub weight: f64,
    pub x: f64,
    pub v: f64,
}

impl Muscle {
    fn volume(&self, x: f64) -> f64 {
        self.v0 * (1.0 + 0.5 * x / self.max_contraction)
    }

    pub fn update(&mut self, dt: f64, nodes: &mut [Node]) {
        let p = gauge(nodes, self.chamber).max(0.0);
        let pull = self.k * p * (1.0 - self.x / self.max_contraction).max(0.0);
        let drive = pull - self.weight;
        let friction = 2.0 + 0.02 * self.k * 6.0e5;
        let force = if self.v.abs() < 1e-4 {
            if drive.abs() <= friction {
                0.0
            } else {
                drive - friction * drive.signum()
            }
        } else {
            drive - friction * self.v.signum() - 200.0 * self.v
        };
        let mut v = self.v + dt * force / self.mass.max(0.01);
        let mut x = self.x + dt * v;
        if x <= 0.0 {
            x = 0.0;
            v = v.max(0.0);
        } else if x >= self.max_contraction {
            x = self.max_contraction;
            v = v.min(0.0);
        }
        let (old, new) = (self.volume(self.x), self.volume(x));
        if let Some(n) = nodes.get_mut(self.chamber) {
            n.p *= old / new;
            n.v = new;
        }
        self.x = x;
        self.v = v;
    }
}

/// Pilot signal levels of the logic blocks (two-hand, stepper, counter), gauge Pa.
const SIGNAL_ON: f64 = 1.8e5;
const SIGNAL_OFF: f64 = 1.2e5;
pub(crate) const C_LOGIC_OUT: f64 = 0.6e-8;

/// A pilot input with hysteresis.
#[derive(Default)]
pub(crate) struct Signal {
    pub node: usize,
    pub on: bool,
}

impl Signal {
    pub fn new(node: usize) -> Self {
        Self { node, on: false }
    }

    /// Update; returns true on a rising edge.
    fn update(&mut self, nodes: &[Node]) -> bool {
        let p = gauge(nodes, self.node);
        let was = self.on;
        if p > SIGNAL_ON {
            self.on = true;
        } else if p < SIGNAL_OFF {
            self.on = false;
        }
        self.on && !was
    }
}

/// An output fed from supply when on and vented when off.
pub(crate) struct Output {
    pub feed: usize,
    pub vent: usize,
}

impl Output {
    fn set(&self, on: bool, edges: &mut [Edge]) {
        set_c(edges, self.feed, if on { C_LOGIC_OUT } else { 0.0 });
        set_c(edges, self.vent, if on { 0.0 } else { C_LOGIC_OUT });
    }
}

/// Two-hand control block: both inputs within the time window, held.
pub(crate) struct TwoHand {
    pub inputs: [Signal; 2],
    pub out: Output,
    pub window: f64,
    pub clock: f64,
    /// Time each input came on.
    pub since: [Option<f64>; 2],
    pub on: bool,
}

impl TwoHand {
    pub fn update(&mut self, dt: f64, nodes: &[Node], edges: &mut [Edge]) {
        self.clock += dt;
        for (i, input) in self.inputs.iter_mut().enumerate() {
            if input.update(nodes)
                && let Some(s) = self.since.get_mut(i)
            {
                *s = Some(self.clock);
            }
            if !input.on
                && let Some(s) = self.since.get_mut(i)
            {
                *s = None;
            }
        }
        self.on = match self.since {
            [Some(a), Some(b)] => (a - b).abs() <= self.window,
            _ => false,
        };
        self.out.set(self.on, edges);
    }
}

/// Stepper module: one step of a sequence controller.
pub(crate) struct Stepper {
    pub yn: Signal,
    pub zn: Signal,
    pub x: Signal,
    pub out: Output,
    pub set: bool,
}

impl Stepper {
    pub fn update(&mut self, nodes: &[Node], edges: &mut [Edge]) {
        self.yn.update(nodes);
        self.zn.update(nodes);
        self.x.update(nodes);
        // Reset has priority: the next step taking over clears this one.
        if self.zn.on {
            self.set = false;
        } else if self.yn.on && self.x.on {
            self.set = true;
        }
        self.out.set(self.set, edges);
    }
}

/// Step sequencer: one step active at a time, each feeding its output until acknowledged.
pub(crate) struct Sequencer {
    pub start: Signal,
    pub reset: Signal,
    pub acks: Vec<Signal>,
    pub outs: Vec<Output>,
    /// Active step, 1-based; 0 while waiting for a start.
    pub step: usize,
}

impl Sequencer {
    pub fn update(&mut self, nodes: &[Node], edges: &mut [Edge]) {
        let started = self.start.update(nodes);
        self.reset.update(nodes);
        for a in &mut self.acks {
            a.update(nodes);
        }
        let n = self.outs.len();
        if self.reset.on {
            self.step = 0;
        } else if self.step == 0 {
            if started {
                self.step = 1;
            }
        } else if self.acks.get(self.step - 1).is_some_and(|a| a.on) {
            // One step per update: the next step waits for its own acknowledgement.
            self.step = if self.step < n { self.step + 1 } else { 0 };
        }
        for (i, out) in self.outs.iter().enumerate() {
            out.set(i + 1 == self.step, edges);
        }
    }
}

/// Pneumatic counter.
pub(crate) struct Counter {
    pub count_in: Signal,
    pub reset: Signal,
    pub out: Output,
    pub count: u32,
    pub preset: u32,
}

impl Counter {
    pub fn update(&mut self, nodes: &[Node], edges: &mut [Edge]) {
        let pulse = self.count_in.update(nodes);
        self.reset.update(nodes);
        if self.reset.on {
            self.count = 0;
        } else if pulse {
            self.count = self.count.saturating_add(1).min(9999);
        }
        self.out.set(self.count >= self.preset, edges);
    }
}

/// Proportional 5/3 valve: the spool follows the command; flow areas open in proportion.
pub(crate) struct Proportional {
    pub oil: bool,
    /// 1 → 4, 2 → 3 (positive spool) and 1 → 2, 4 → 5 (negative spool).
    pub plus: [usize; 2],
    pub minus: [usize; 2],
    pub c: f64,
    pub command: f64,
    pub spool: f64,
}

/// Proportional spool: full travel in this time, s.
const PROP_TRAVEL: f64 = 0.03;

impl Proportional {
    pub fn update(&mut self, dt: f64, edges: &mut [Edge]) {
        let step = dt / PROP_TRAVEL;
        let target = self.command.clamp(-1.0, 1.0);
        self.spool = if self.spool < target {
            (self.spool + step).min(target)
        } else {
            (self.spool - step).max(target)
        };
        // A small overlap keeps the valve closed around the middle.
        let open = |s: f64| ((s - 0.05) / 0.95).clamp(0.0, 1.0);
        for e in self.plus {
            set_c(edges, e, self.c * open(self.spool));
        }
        for e in self.minus {
            set_c(edges, e, self.c * open(-self.spool));
        }
    }
}

/// Hydraulic pump: a flow pushed into its outlet node. Full delivery `q` times the
/// displacement setting; a pressure compensator cuts the delivery back to zero over the
/// last [`COMPENSATOR_BAND`] below its setting.
pub(crate) struct Pump {
    pub out: usize,
    /// Full delivery, m³/s.
    pub q: f64,
    /// Displacement setting, 0 ..= 1.
    pub fraction: f64,
    /// Compensator setting (gauge Pa); 0 for none.
    pub compensator: f64,
    /// Delivery in the last step, m³/s.
    pub delivered: f64,
    /// Oil the pump could not put anywhere (outlet open to the tank), m³/s.
    pub spilled: f64,
}

/// Pressure span over which a compensator swivels the pump from full flow to none, Pa.
pub(crate) const COMPENSATOR_BAND: f64 = 5.0e5;

impl Pump {
    pub fn fixed(out: usize, q: f64) -> Self {
        Self {
            out,
            q,
            fraction: 1.0,
            compensator: 0.0,
            delivered: q,
            spilled: 0.0,
        }
    }

    pub fn update(&mut self, dt: f64, nodes: &mut [Node]) {
        self.spilled = 0.0;
        let mut q = self.q * self.fraction.clamp(0.0, 1.0);
        if self.compensator > 0.0 {
            let p = gauge(nodes, self.out);
            q *= ((self.compensator - p) / COMPENSATOR_BAND).clamp(0.0, 1.0);
        }
        self.delivered = q;
        match nodes.get_mut(self.out) {
            Some(n) if !n.fixed => {
                n.p = (n.p + crate::BETA_OIL * q * dt / n.v).min(crate::OIL_MAX_PRESSURE);
            }
            _ => self.spilled = q,
        }
    }
}

/// Air-oil tank: the air chamber (an air node whose volume is what the oil leaves) and the
/// oil outlet (a fixed oil node held at the air pressure while there is oil).
pub(crate) struct AirOilTank {
    pub air: usize,
    pub oil_node: usize,
    pub oil_port: usize,
    pub volume: f64,
    /// Oil in the tank, m³.
    pub oil: f64,
}

impl AirOilTank {
    pub fn update(&mut self, dt: f64, nodes: &mut [Node]) {
        let inflow = nodes.get(self.oil_node).map_or(0.0, |n| n.inflow);
        let max = 0.95 * self.volume;
        let oil = (self.oil + inflow * dt).clamp(0.0, max);
        let (old_air, new_air) = (self.volume - self.oil, self.volume - oil);
        self.oil = oil;
        let mut p_air = P_ATM;
        if let Some(n) = nodes.get_mut(self.air) {
            // Isothermal: the air chamber grows as oil leaves.
            n.p = (n.p * old_air / new_air.max(1e-9)).max(1_000.0);
            n.v = new_air.max(1e-9);
            p_air = n.p;
        }
        let port_p = nodes.get(self.oil_port).map_or(P_ATM, |n| n.p);
        let p = if self.oil > 1e-3 * self.volume {
            p_air
        } else {
            // Empty: nothing more can be pushed out.
            port_p.min(p_air)
        };
        if let Some(n) = nodes.get_mut(self.oil_node) {
            n.p = p;
        }
    }

    /// Fill level, 0 ..= 1.
    pub fn level(&self) -> f64 {
        if self.volume > 0.0 {
            self.oil / self.volume
        } else {
            0.0
        }
    }
}

/// Gas-charged accumulator. Its gas side is a fixed-pressure node whose pressure follows
/// the oil stored: `p = p0 V0 / (V0 - V_oil)` (isothermal gas), and no oil is stored
/// below the precharge.
pub(crate) struct Accumulator {
    pub port: usize,
    pub gas: usize,
    pub v0: f64,
    pub p0: f64,
    pub stored: f64,
}

impl Accumulator {
    pub fn update(&mut self, dt: f64, nodes: &mut [Node]) {
        let inflow = nodes.get(self.gas).map_or(0.0, |n| n.inflow);
        self.stored = (self.stored + inflow * dt).clamp(0.0, 0.9 * self.v0);
        let port_p = nodes.get(self.port).map_or(P_ATM, |n| n.p);
        let p = if self.stored > 0.0 {
            self.p0 * self.v0 / (self.v0 - self.stored)
        } else {
            // Empty: the gas holds the precharge and the oil side follows the line.
            port_p.min(self.p0)
        };
        if let Some(n) = nodes.get_mut(self.gas) {
            n.p = p;
        }
    }
}

/// Pressure-compensated flow control: opens its edge just enough to pass the set flow
/// 1 → 2 whatever the pressure drop.
pub(crate) struct FlowControl {
    pub a: usize,
    pub b: usize,
    pub edge: usize,
    /// m³/s.
    pub q: f64,
    pub oil: bool,
}

const C_FLOW_CONTROL_MAX: f64 = 2.0e-8;

impl FlowControl {
    pub fn update(&self, nodes: &[Node], edges: &mut [Edge]) {
        let dp = gauge(nodes, self.a) - gauge(nodes, self.b);
        let c = if self.oil {
            crate::flow::oil_conductance(self.q, dp)
        } else {
            // Air: a throttle sized for the set flow at 1 bar drop.
            self.q / 1.0e5
        };
        set_c(edges, self.edge, c.min(C_FLOW_CONTROL_MAX));
    }
}
