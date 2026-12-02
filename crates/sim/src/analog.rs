//! Analog control signals (0-10 V, ±10 V for valve commands).
//!
//! Analog terminals are wired like the 24 V circuit and share its net numbering, but a net
//! carries a voltage set by the one source driving it: a setpoint, a sensor or a controller
//! output. Each step the sources are read first (in circuit order), then the controllers,
//! then the consumers take their commands: proportional valves and pressure regulators whose
//! `U` input is wired to a driven net, and analog comparators (in the 24 V circuit). A net
//! nobody drives reads 0 V; with two drivers the later one wins.

use std::collections::HashMap;

use fluidcraft_model::component::MAX_VOLTS;
use fluidcraft_model::{Component, ComponentId, ComponentKind, PortRef};

use crate::parts::Part;
use crate::{Edge, Node, P_ATM, PartView};

/// Kinds of signal source.
enum Source {
    Setpoint(f64),
    /// Gauge pressure at a node, full scale in Pa.
    Pressure {
        node: usize,
        full: f64,
    },
    /// Position of the cylinder part at this index.
    Position {
        part: usize,
    },
    /// Flow through the meter part at this index, full scale in l/min.
    Flow {
        part: usize,
        full: f64,
    },
}

struct Driver {
    id: ComponentId,
    out: Option<usize>,
    source: Source,
    volts: f64,
}

/// How autotuned gains follow from the relay test's ultimate gain Ku and period Tu
/// (textbook rules: Ziegler and Nichols 1942; the "some" and "no overshoot" variants;
/// Tyreus and Luyben 1992).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TuningRule {
    /// Fast, about a quarter decay ratio: Kp = 0.6 Ku, Ti = Tu/2, Td = Tu/8.
    ZieglerNichols,
    /// Kp = Ku/3, Ti = Tu/2, Td = Tu/3.
    #[default]
    SomeOvershoot,
    /// Kp = 0.2 Ku, Ti = Tu/2, Td = Tu/3.
    NoOvershoot,
    /// Robust, slow integral: Kp = Ku/2.2, Ti = 2.2 Tu, Td = Tu/6.3.
    TyreusLuyben,
}

impl TuningRule {
    pub const ALL: [TuningRule; 4] = [
        TuningRule::ZieglerNichols,
        TuningRule::SomeOvershoot,
        TuningRule::NoOvershoot,
        TuningRule::TyreusLuyben,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TuningRule::ZieglerNichols => "Ziegler-Nichols (fast)",
            TuningRule::SomeOvershoot => "Some overshoot",
            TuningRule::NoOvershoot => "No overshoot",
            TuningRule::TyreusLuyben => "Tyreus-Luyben (robust)",
        }
    }

    /// The rule's name in tools and files.
    pub fn id(self) -> &'static str {
        match self {
            TuningRule::ZieglerNichols => "ziegler_nichols",
            TuningRule::SomeOvershoot => "some_overshoot",
            TuningRule::NoOvershoot => "no_overshoot",
            TuningRule::TyreusLuyben => "tyreus_luyben",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.id() == id)
    }

    /// (Kp, Ki, Kd) from the ultimate gain and period, within the controller's limits.
    pub fn gains(self, ku: f64, tu: f64) -> (f64, f64, f64) {
        let (kp, ti, td) = match self {
            TuningRule::ZieglerNichols => (0.6 * ku, tu / 2.0, tu / 8.0),
            TuningRule::SomeOvershoot => (ku / 3.0, tu / 2.0, tu / 3.0),
            TuningRule::NoOvershoot => (0.2 * ku, tu / 2.0, tu / 3.0),
            TuningRule::TyreusLuyben => (ku / 2.2, 2.2 * tu, tu / 6.3),
        };
        let kp = kp.clamp(0.0, 1000.0);
        (
            kp,
            (kp / ti.max(1e-6)).clamp(0.0, 1000.0),
            (kp * td).clamp(0.0, 100.0),
        )
    }
}

/// A controller's autotune: running, or how it ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Autotune {
    /// The relay test is on: full oscillation cycles seen so far.
    Running { cycles: usize },
    /// Tuned: the gains are in use; `ku` and `tu` (s) are what the test measured.
    Done {
        kp: f64,
        ki: f64,
        kd: f64,
        ku: f64,
        tu: f64,
    },
    /// No usable oscillation; the controller kept its gains.
    Failed(String),
}

/// Cycles that settle the oscillation before measuring, then cycles measured.
const TUNE_SKIP: usize = 2;
const TUNE_MEASURE: usize = 3;
/// Give up after this many cycles without a steady oscillation, or this much time.
const TUNE_MAX_CYCLES: usize = 14;
const TUNE_TIMEOUT_S: f64 = 120.0;
/// Relay hysteresis on the error, V: keeps the relay from chattering.
const TUNE_HYSTERESIS_V: f64 = 0.02;
/// The relay is stuck when it has not switched for this long (or three times its longest
/// half cycle so far): its levels do not straddle the output that holds the loop.
const TUNE_STALL_S: f64 = 2.0;

/// The relay test (Astrom and Hagglund): the output switches between `bias + d` and
/// `bias - d` with the sign of the error, the loop settles into a limit cycle of amplitude
/// `a` and period Tu, and Ku = 4 d / (pi a). A relay that gets stuck on one side moves its
/// bias toward the error and starts measuring again.
struct Relay {
    rule: TuningRule,
    bias: f64,
    d: f64,
    min: f64,
    max: f64,
    high: bool,
    t: f64,
    /// When the relay last switched, and its longest half cycle so far.
    last_switch: f64,
    longest_half: f64,
    /// Times the relay switched high.
    rises: Vec<f64>,
    /// X's peak-to-peak swing in each complete cycle.
    swings: Vec<f64>,
    x_max: f64,
    x_min: f64,
}

impl Relay {
    fn new(rule: TuningRule, out: f64, min: f64, max: f64, e: f64, x: f64) -> Self {
        let span = (max - min).max(0.0);
        let mid = (min + max) / 2.0;
        let mut bias = out.clamp(min, max);
        let mut d = (0.2 * span).min(bias - min).min(max - bias);
        if d < 0.05 * span {
            bias = mid;
            d = 0.2 * span;
        }
        Relay {
            rule,
            bias,
            d,
            min,
            max,
            high: e > 0.0,
            t: 0.0,
            last_switch: 0.0,
            longest_half: 0.0,
            rises: Vec::new(),
            swings: Vec::new(),
            x_max: x,
            x_min: x,
        }
    }

    fn output(&self) -> f64 {
        if self.high {
            self.bias + self.d
        } else {
            self.bias - self.d
        }
    }

    fn cycles(&self) -> usize {
        self.rises.len().saturating_sub(1)
    }

    /// One step: switch on the error, track X; Some when the test has ended.
    fn step(&mut self, dt: f64, e: f64, x: f64) -> Option<Autotune> {
        self.t += dt;
        self.x_max = self.x_max.max(x);
        self.x_min = self.x_min.min(x);
        let switch_low = self.high && e < -TUNE_HYSTERESIS_V;
        let switch_high = !self.high && e > TUNE_HYSTERESIS_V;
        if switch_low || switch_high {
            self.longest_half = self.longest_half.max(self.t - self.last_switch);
            self.last_switch = self.t;
        } else if self.t - self.last_switch > TUNE_STALL_S.max(3.0 * self.longest_half) {
            // Stuck: move the bias half a step toward the error and measure afresh.
            let step = if e > 0.0 { self.d / 2.0 } else { -self.d / 2.0 };
            self.bias = (self.bias + step).clamp(self.min + self.d, self.max - self.d);
            self.last_switch = self.t;
            self.longest_half = 0.0;
            self.rises.clear();
            self.swings.clear();
            self.x_max = x;
            self.x_min = x;
        }
        if switch_low {
            self.high = false;
        } else if switch_high {
            self.high = true;
            if !self.rises.is_empty() && self.swings.len() < TUNE_MAX_CYCLES {
                self.swings.push(self.x_max - self.x_min);
            }
            if self.rises.len() <= TUNE_MAX_CYCLES {
                self.rises.push(self.t);
            }
            self.x_max = x;
            self.x_min = x;
            if let Some(end) = self.measure() {
                return Some(end);
            }
        }
        if self.t > TUNE_TIMEOUT_S {
            return Some(Autotune::Failed(format!(
                "no steady oscillation within {TUNE_TIMEOUT_S:.0} s: check that Y drives the \
                 loop and X measures it"
            )));
        }
        None
    }

    /// After a new cycle: the result once the last cycles agree.
    fn measure(&self) -> Option<Autotune> {
        let cycles = self.cycles();
        if cycles < TUNE_SKIP + TUNE_MEASURE {
            return None;
        }
        let periods: Vec<f64> = self
            .rises
            .windows(2)
            .map(|w| w[1] - w[0])
            .skip(cycles - TUNE_MEASURE)
            .collect();
        let swings: Vec<f64> = self
            .swings
            .iter()
            .skip(cycles - TUNE_MEASURE)
            .copied()
            .collect();
        let spread = |v: &[f64]| {
            let hi = v.iter().copied().fold(f64::MIN, f64::max);
            let lo = v.iter().copied().fold(f64::MAX, f64::min);
            if lo > 0.0 { hi / lo } else { f64::INFINITY }
        };
        let steady = spread(&periods) < 1.2 && spread(&swings) < 1.2;
        if !steady {
            return (cycles >= TUNE_MAX_CYCLES).then(|| {
                Autotune::Failed(
                    "the oscillation did not settle: the loop may be nonlinear or noisy here"
                        .into(),
                )
            });
        }
        let tu = periods.iter().sum::<f64>() / periods.len() as f64;
        let a = swings.iter().sum::<f64>() / swings.len() as f64 / 2.0;
        let a_eff = (a * a - TUNE_HYSTERESIS_V * TUNE_HYSTERESIS_V)
            .max(0.0)
            .sqrt();
        if a_eff < 1e-4 || tu <= 0.0 {
            return Some(Autotune::Failed("X hardly moved during the test".into()));
        }
        let ku = 4.0 * self.d / (std::f64::consts::PI * a_eff);
        let (kp, ki, kd) = self.rule.gains(ku, tu);
        Some(Autotune::Done { kp, ki, kd, ku, tu })
    }
}

struct Controller {
    id: ComponentId,
    w: Option<usize>,
    x: Option<usize>,
    y: Option<usize>,
    kp: f64,
    ki: f64,
    kd: f64,
    /// Setpoint weight b of the proportional term, and the derivative filter's time
    /// constant (s).
    b: f64,
    tf: f64,
    min: f64,
    max: f64,
    integral: f64,
    /// X at the last step, and the filtered derivative term's −dX/dt.
    last_x: Option<f64>,
    d_filtered: f64,
    out: f64,
    /// X and Y reach another terminal (autotune needs a loop to test).
    wired: bool,
    /// The relay test, while autotuning.
    relay: Option<Relay>,
    /// How the last autotune ended, and whether the caller has taken it.
    outcome: Option<Autotune>,
    taken: bool,
}

/// What a function block computes.
enum BlockKind {
    Sum {
        a: f64,
        b: f64,
        offset: f64,
    },
    Scale {
        gain: f64,
        offset: f64,
        min: f64,
        max: f64,
    },
    Rate {
        rate: f64,
    },
    Lag {
        time: f64,
    },
}

impl BlockKind {
    fn of(kind: &ComponentKind) -> Option<Self> {
        Some(match kind {
            ComponentKind::AnalogSum {
                gain_a,
                gain_b,
                offset_v,
            } => BlockKind::Sum {
                a: *gain_a,
                b: *gain_b,
                offset: *offset_v,
            },
            ComponentKind::AnalogScale {
                gain,
                offset_v,
                min_v,
                max_v,
            } => BlockKind::Scale {
                gain: *gain,
                offset: *offset_v,
                min: *min_v,
                max: max_v.max(*min_v),
            },
            ComponentKind::AnalogRateLimiter { rate_v_s } => BlockKind::Rate { rate: *rate_v_s },
            ComponentKind::AnalogLag { time_s } => BlockKind::Lag { time: *time_s },
            _ => return None,
        })
    }
}

/// A function block: inputs (A, B or U) to Y.
struct Block {
    id: ComponentId,
    inputs: [Option<usize>; 2],
    y: Option<usize>,
    kind: BlockKind,
    out: f64,
}

/// What a consumer does with its input voltage.
#[derive(Clone, Copy)]
enum Use {
    /// Proportional 5/3 valve: ±10 V is ±100 % spool command.
    ValveCommand,
    /// Proportional pressure regulator: 0-10 V is 0-10 bar.
    PressureSetpoint,
}

struct Consumer {
    part: usize,
    net: usize,
    usage: Use,
}

#[derive(Default)]
pub(crate) struct Analog {
    /// Per net (the electrical numbering): its voltage.
    values: Vec<f64>,
    drivers: Vec<Driver>,
    blocks: Vec<Block>,
    controllers: Vec<Controller>,
    consumers: Vec<Consumer>,
}

impl Analog {
    pub fn is_empty(&self) -> bool {
        self.drivers.is_empty() && self.blocks.is_empty() && self.controllers.is_empty()
    }

    /// Build from the circuit. `net_of` maps a terminal to its net, `node_of` an air port to
    /// its node; `parts` are the simulation's parts in component order.
    pub fn build(
        components: &[Component],
        nets: usize,
        net_of: &HashMap<PortRef, usize>,
        node_of: &dyn Fn(PortRef) -> usize,
        parts: &[(ComponentId, Part)],
    ) -> Self {
        let mut a = Analog {
            values: vec![0.0; nets],
            ..Analog::default()
        };
        let term = |id: ComponentId, port: usize| {
            net_of
                .get(&PortRef {
                    component: id,
                    port,
                })
                .copied()
        };
        let part_of = |id: ComponentId| parts.iter().position(|(cid, _)| *cid == id);
        let mut driver = |id, out, source| {
            a.drivers.push(Driver {
                id,
                out,
                source,
                volts: 0.0,
            });
        };
        for c in components {
            let id = c.id;
            match &c.kind {
                ComponentKind::AnalogSetpoint { volts } => {
                    driver(id, term(id, 0), Source::Setpoint(*volts));
                }
                ComponentKind::AnalogPressureSensor { range_bar } => {
                    let node = node_of(PortRef {
                        component: id,
                        port: 0,
                    });
                    let full = range_bar * 1.0e5;
                    driver(id, term(id, 1), Source::Pressure { node, full });
                }
                ComponentKind::AnalogPositionSensor { cylinder } => {
                    // The cylinder with that label; no such cylinder: the sensor reads 0 V.
                    let target = components
                        .iter()
                        .find(|o| !cylinder.is_empty() && o.label == *cylinder)
                        .and_then(|o| part_of(o.id))
                        .filter(|p| {
                            parts.get(*p).is_some_and(|(_, part)| {
                                matches!(
                                    part,
                                    Part::Cylinder(_)
                                        | Part::Multi(_)
                                        | Part::Tandem(_)
                                        | Part::Drive(_)
                                )
                            })
                        });
                    let source = match target {
                        Some(part) => Source::Position { part },
                        None => Source::Setpoint(0.0),
                    };
                    driver(id, term(id, 0), source);
                }
                ComponentKind::AnalogFlowSensor { range_l_min } => {
                    let source = match part_of(id) {
                        Some(part) => Source::Flow {
                            part,
                            full: *range_l_min,
                        },
                        None => Source::Setpoint(0.0),
                    };
                    driver(id, term(id, 2), source);
                }
                _ => {}
            }
        }
        for c in components {
            if let Some(kind) = BlockKind::of(&c.kind) {
                let (inputs, y) = match kind {
                    BlockKind::Sum { .. } => ([term(c.id, 0), term(c.id, 1)], term(c.id, 2)),
                    _ => ([term(c.id, 0), None], term(c.id, 1)),
                };
                a.blocks.push(Block {
                    id: c.id,
                    inputs,
                    y,
                    kind,
                    out: 0.0,
                });
            }
        }
        // Terminals per net: a net with one terminal is an unwired port.
        let mut terminals = vec![0usize; nets];
        for n in net_of.values() {
            if let Some(count) = terminals.get_mut(*n) {
                *count += 1;
            }
        }
        let wired = |n: Option<usize>| n.and_then(|n| terminals.get(n)).is_some_and(|c| *c > 1);
        for c in components {
            if let ComponentKind::Controller {
                kp,
                ki,
                kd,
                out_min_v,
                out_max_v,
                setpoint_weight,
                d_filter_s,
            } = &c.kind
            {
                a.controllers.push(Controller {
                    id: c.id,
                    w: term(c.id, 0),
                    x: term(c.id, 1),
                    y: term(c.id, 2),
                    kp: *kp,
                    ki: *ki,
                    kd: *kd,
                    b: *setpoint_weight,
                    tf: *d_filter_s,
                    min: *out_min_v,
                    max: out_max_v.max(*out_min_v),
                    integral: 0.0,
                    last_x: None,
                    d_filtered: 0.0,
                    out: 0.0,
                    wired: wired(term(c.id, 1)) && wired(term(c.id, 2)),
                    relay: None,
                    outcome: None,
                    taken: true,
                });
            }
        }
        // Consumers only take over when something drives their input.
        let driven: Vec<usize> = a
            .drivers
            .iter()
            .filter_map(|d| d.out)
            .chain(a.blocks.iter().filter_map(|b| b.y))
            .chain(a.controllers.iter().filter_map(|c| c.y))
            .collect();
        for c in components {
            let (port, usage) = match c.kind {
                ComponentKind::ProportionalValve { .. } => (5, Use::ValveCommand),
                ComponentKind::ProportionalRegulator { .. } => (2, Use::PressureSetpoint),
                _ => continue,
            };
            if let (Some(net), Some(part)) = (term(c.id, port), part_of(c.id))
                && driven.contains(&net)
            {
                a.consumers.push(Consumer { part, net, usage });
            }
        }
        a
    }

    /// The voltage on a net (0 V if nothing drives it).
    pub fn volts(&self, net: usize) -> f64 {
        self.values.get(net).copied().unwrap_or(0.0)
    }

    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// Read the sources, run the controllers.
    pub fn step(&mut self, dt: f64, nodes: &[Node], edges: &[Edge], parts: &[(ComponentId, Part)]) {
        let view = |p: usize| {
            parts
                .get(p)
                .map_or(PartView::None, |(_, part)| part.view(nodes, edges))
        };
        for d in &mut self.drivers {
            let v = match d.source {
                Source::Setpoint(v) => v,
                Source::Pressure { node, full } => {
                    let gauge = nodes.get(node).map_or(0.0, |n| n.p - P_ATM);
                    10.0 * gauge / full.max(1.0)
                }
                Source::Position { part } => match view(part) {
                    PartView::Cylinder { position, .. } => 10.0 * position,
                    _ => 0.0,
                },
                Source::Flow { part, full } => match view(part) {
                    PartView::Flow { l_min } => 10.0 * l_min / full.max(1e-6),
                    _ => 0.0,
                },
            };
            d.volts = clamp_volts(v);
            if let Some(slot) = d.out.and_then(|n| self.values.get_mut(n)) {
                *slot = d.volts;
            }
        }
        // Blocks, then controllers, in circuit order: a value one of them has not computed
        // yet this step is last step's (10 µs old), so feedback through blocks needs no
        // ordering and an algebraic loop cannot hang.
        for b in &mut self.blocks {
            let at = |n: Option<usize>| n.and_then(|n| self.values.get(n)).copied().unwrap_or(0.0);
            let (u, v) = (at(b.inputs[0]), at(b.inputs[1]));
            let out = match b.kind {
                BlockKind::Sum { a, b: kb, offset } => a * u + kb * v + offset,
                BlockKind::Scale {
                    gain,
                    offset,
                    min,
                    max,
                } => (gain * u + offset).clamp(min, max),
                BlockKind::Rate { rate } => {
                    let most = rate.max(0.0) * dt;
                    b.out + (u - b.out).clamp(-most, most)
                }
                BlockKind::Lag { time } => {
                    if time > 0.0 {
                        b.out + (u - b.out) * (1.0 - (-dt / time).exp())
                    } else {
                        u
                    }
                }
            };
            b.out = clamp_volts(out);
            if let Some(slot) = b.y.and_then(|n| self.values.get_mut(n)) {
                *slot = b.out;
            }
        }
        for c in &mut self.controllers {
            let at = |n: Option<usize>| n.and_then(|n| self.values.get(n)).copied().unwrap_or(0.0);
            let (w, x) = (at(c.w), at(c.x));
            let e = w - x;
            if let Some(relay) = &mut c.relay {
                let ended = relay.step(dt, e, at(c.x));
                c.out = clamp_volts(relay.output().clamp(c.min, c.max));
                if let Some(end) = ended {
                    let bias = relay.bias;
                    if let Autotune::Done { kp, ki, kd, .. } = end {
                        c.kp = kp;
                        c.ki = ki;
                        c.kd = kd;
                    }
                    // Bumpless back to PID: the integral starts where the relay's mean was.
                    c.integral = if c.ki > 0.0 {
                        ((bias - c.kp * (c.b * w - x)) / c.ki).clamp(-1.0e4, 1.0e4)
                    } else {
                        0.0
                    };
                    c.last_x = Some(x);
                    c.d_filtered = 0.0;
                    c.relay = None;
                    c.outcome = Some(end);
                    c.taken = false;
                }
                if let Some(slot) = c.y.and_then(|n| self.values.get_mut(n)) {
                    *slot = c.out;
                }
                continue;
            }
            // Derivative on the measurement, through a first-order filter.
            let raw = c.last_x.map_or(0.0, |last| -(x - last) / dt.max(1e-9));
            c.last_x = Some(x);
            let alpha = if c.tf > 0.0 { dt / (c.tf + dt) } else { 1.0 };
            c.d_filtered += (raw - c.d_filtered) * alpha;
            let unclamped = c.kp * (c.b * w - x) + c.ki * c.integral + c.kd * c.d_filtered;
            let out = unclamped.clamp(c.min, c.max);
            // Anti-windup: integrate only while the output is not pushing against a limit
            // in the same direction as the error.
            let saturated = (unclamped > c.max && e > 0.0) || (unclamped < c.min && e < 0.0);
            if !saturated {
                c.integral = (c.integral + e * dt).clamp(-1.0e4, 1.0e4);
            }
            c.out = clamp_volts(out);
            if let Some(slot) = c.y.and_then(|n| self.values.get_mut(n)) {
                *slot = c.out;
            }
        }
    }

    /// Start a relay autotune of a controller whose X and Y are wired. False if `id` is
    /// not such a controller.
    pub fn start_autotune(&mut self, id: ComponentId, rule: TuningRule) -> bool {
        let values = &self.values;
        let at = |n: Option<usize>| n.and_then(|n| values.get(n)).copied().unwrap_or(0.0);
        let Some(c) = self.controllers.iter_mut().find(|c| c.id == id) else {
            return false;
        };
        if !c.wired || c.max <= c.min {
            return false;
        }
        let e = at(c.w) - at(c.x);
        c.relay = Some(Relay::new(rule, c.out, c.min, c.max, e, at(c.x)));
        c.outcome = None;
        c.taken = true;
        true
    }

    /// Stop an autotune; the controller keeps its gains.
    pub fn cancel_autotune(&mut self, id: ComponentId) {
        if let Some(c) = self.controllers.iter_mut().find(|c| c.id == id)
            && let Some(relay) = c.relay.take()
        {
            c.integral = if c.ki > 0.0 {
                (relay.bias / c.ki).clamp(-1.0e4, 1.0e4)
            } else {
                0.0
            };
            c.last_x = None;
            c.d_filtered = 0.0;
        }
    }

    /// A controller's autotune: running, or how the last one ended.
    pub fn autotune(&self, id: ComponentId) -> Option<Autotune> {
        let c = self.controllers.iter().find(|c| c.id == id)?;
        match &c.relay {
            Some(r) => Some(Autotune::Running { cycles: r.cycles() }),
            None => c.outcome.clone(),
        }
    }

    /// Autotunes that ended since the last call, once each: the caller writes tuned
    /// gains back to the circuit.
    pub fn take_autotunes(&mut self) -> Vec<(ComponentId, Autotune)> {
        let mut out = Vec::new();
        for c in &mut self.controllers {
            if !c.taken
                && let Some(o) = &c.outcome
            {
                out.push((c.id, o.clone()));
                c.taken = true;
            }
        }
        out
    }

    /// Hand the commands to the proportional valves and regulators.
    pub fn drive(&self, parts: &mut [(ComponentId, Part)]) {
        for c in &self.consumers {
            let v = self.volts(c.net);
            if let Some((_, part)) = parts.get_mut(c.part) {
                match c.usage {
                    Use::ValveCommand => part.set_valve_command(v / MAX_VOLTS),
                    Use::PressureSetpoint => part.set_pressure_command(v.clamp(0.0, 10.0) * 1.0e5),
                }
            }
        }
    }

    /// The voltage a source or controller puts out.
    pub fn view(&self, id: ComponentId) -> Option<f64> {
        self.drivers
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.volts)
            .or_else(|| self.blocks.iter().find(|b| b.id == id).map(|b| b.out))
            .or_else(|| self.controllers.iter().find(|c| c.id == id).map(|c| c.out))
    }

    /// Live settings: setpoint voltage, sensor ranges, controller gains and limits.
    pub fn retune(&mut self, id: ComponentId, kind: &ComponentKind) -> bool {
        if let Some(d) = self.drivers.iter_mut().find(|d| d.id == id) {
            match (&mut d.source, kind) {
                (Source::Setpoint(v), ComponentKind::AnalogSetpoint { volts }) => *v = *volts,
                (
                    Source::Pressure { full, .. },
                    ComponentKind::AnalogPressureSensor { range_bar },
                ) => {
                    *full = range_bar * 1.0e5;
                }
                (Source::Flow { full, .. }, ComponentKind::AnalogFlowSensor { range_l_min }) => {
                    *full = *range_l_min;
                }
                _ => return false,
            }
            return true;
        }
        if let Some(b) = self.blocks.iter_mut().find(|b| b.id == id) {
            return match BlockKind::of(kind) {
                Some(k) if std::mem::discriminant(&k) == std::mem::discriminant(&b.kind) => {
                    b.kind = k;
                    true
                }
                _ => false,
            };
        }
        if let (
            Some(c),
            ComponentKind::Controller {
                kp,
                ki,
                kd,
                out_min_v,
                out_max_v,
                setpoint_weight,
                d_filter_s,
            },
        ) = (self.controllers.iter_mut().find(|c| c.id == id), kind)
        {
            c.kp = *kp;
            c.ki = *ki;
            c.kd = *kd;
            c.b = *setpoint_weight;
            c.tf = *d_filter_s;
            c.min = *out_min_v;
            c.max = out_max_v.max(*out_min_v);
            return true;
        }
        false
    }
}

fn clamp_volts(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(-MAX_VOLTS, MAX_VOLTS)
    } else {
        0.0
    }
}
