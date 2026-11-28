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
    pub relief: usize,
    pub set: f64,
}

impl Regulator {
    pub fn update(&self, nodes: &[Node], edges: &mut [Edge]) {
        let error = self.set - gauge(nodes, self.out);
        set_c(
            edges,
            self.feed,
            C_REGULATOR * (error / BAND).clamp(0.0, 1.0),
        );
        set_c(
            edges,
            self.relief,
            C_RELIEF * ((-error - RELIEF_OFFSET) / BAND).clamp(0.0, 1.0),
        );
    }
}

/// Pressure relief valve: opens port 1 to atmosphere above the set pressure.
pub(crate) struct Relief {
    pub inlet: usize,
    pub edge: usize,
    pub set: f64,
}

impl Relief {
    pub fn update(&self, nodes: &[Node], edges: &mut [Edge]) {
        let over = gauge(nodes, self.inlet) - self.set;
        set_c(edges, self.edge, C_RELIEF * (over / BAND).clamp(0.0, 1.0));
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

/// Check valve that a pilot signal also opens backwards (2 → 1).
pub(crate) struct PilotedCheck {
    pub pilot: usize,
    pub reverse: usize,
    pub threshold: f64,
    pub open: bool,
    pub c: f64,
}

impl PilotedCheck {
    pub fn update(&mut self, nodes: &[Node], edges: &mut [Edge]) {
        let p = gauge(nodes, self.pilot);
        if p > self.threshold {
            self.open = true;
        } else if p < self.threshold - PILOT_HYSTERESIS {
            self.open = false;
        }
        set_c(edges, self.reverse, if self.open { self.c } else { 0.0 });
    }
}

/// Air motor: a displacement machine between ports A and B with a load torque.
pub(crate) struct Motor {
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
        // Breakaway friction: a few percent of the torque at 6 bar, plus the load.
        let resist = self.load + 0.03 * 6.0e5 * self.disp;
        let viscous = 0.02 * 6.0e5 * self.disp / 100.0;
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
