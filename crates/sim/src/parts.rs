//! Per-component behaviour: which edges a component adds, how valves switch, how pistons move.

use std::collections::HashMap;

use fluidcraft_model::{Actuator, ComponentKind, Exhaust, PortRole, ValveSpec};

use crate::pneumatic::{
    Accumulator, AirOilTank, C_CUP_OPEN, C_EJECTOR_SUPPLY, C_LOGIC_OUT, C_MOTOR_LEAK, C_QUICK_IN,
    Counter, Cup, Ejector, FlowControl, Motor, Muscle, Output, PilotedCheck, Proportional, Pump,
    QuickExhaust, Regulator, Relief, Sequencer, Signal, Stepper, Tuning, TwoHand,
};
use crate::{ATM, Edge, Node, P_ATM, PartView};
use fluidcraft_model::valve::DEFAULT_FLOW_L_MIN;
use fluidcraft_model::{CylinderOptions, Ways};

/// Sonic conductances, m³/(s·Pa). 1e-8 is 1 dm³/(s·bar), a typical G1/8 valve.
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
/// Volume of the passages from a drive's mounted valve to its chambers, m³.
const DRIVE_PASSAGE: f64 = 2.0e-6;

/// Label interners shared while the network is built.
#[derive(Default)]
pub(crate) struct Labels {
    /// Cylinder marks: set by cylinders, read by rollers and limit switches.
    pub marks: Marks,
    /// Valve solenoid coils: set by the electrical circuit, read by valve actuators.
    pub coils: Marks,
    /// Relays: set by relay coils, read by relay contacts.
    pub relays: Marks,
    /// The circuit carries oil.
    pub oil: bool,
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
        edge: usize,
    },
    /// An adjustable restriction (throttle, throttle of a one-way flow control).
    Restriction {
        edge: usize,
    },
    Gauge {
        node: usize,
    },
    Valve(Box<Valve>),
    /// Time-delay valve: a 3/2 valve piloted from an internal reservoir that fills through
    /// the throttle edge.
    Delay {
        valve: Box<Valve>,
        throttle: usize,
    },
    Logic(Logic),
    Cylinder(Cylinder),
    Regulator(Regulator),
    Relief(Relief),
    QuickExhaust(QuickExhaust),
    PilotedCheck(PilotedCheck),
    Meter {
        edge: usize,
        oil: bool,
    },
    Pump(Pump),
    Accumulator(Accumulator),
    FlowControl(FlowControl),
    Motor(Motor),
    /// Multi-position cylinder: two cylinders whose strokes add up.
    Multi(Box<(Cylinder, Cylinder)>),
    Muscle(Muscle),
    Ejector(Ejector),
    Cup(Cup),
    ShutOff {
        edge: usize,
        open: bool,
        pressed: bool,
    },
    DoubleRestriction {
        a: usize,
        b: usize,
    },
    TwoHand(TwoHand),
    /// Hydraulic power unit: pump and its relief valve.
    PowerUnit(Pump, Relief),
    /// Pilot-operated relief: main stage, and the pilot stage on the vent line when the
    /// vent port X is connected.
    PilotRelief(Box<(Relief, Option<Relief>)>),
    AirOilTank(AirOilTank),
    Stepper(Stepper),
    Counter(Counter),
    Sequencer(Sequencer),
    /// Two-piston cylinder: two cylinders on one rod, kept together.
    Tandem(Box<(Cylinder, Cylinder)>),
    /// A drive with its own valve: the valve feeds the cylinder's chambers.
    Drive(Box<(Valve, Cylinder)>),
    Proportional(Proportional),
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
    fn active(
        &mut self,
        gauge: &dyn Fn(usize) -> f64,
        sig: &Signals,
        detent: bool,
        pilot_on: f64,
    ) -> bool {
        if let Some(n) = self.pilot {
            let p = gauge(n);
            if p > pilot_on {
                self.pilot_on = true;
            } else if p < pilot_on * (PILOT_OFF / PILOT_ON) {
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
    oil: bool,
    /// Full conductance of an open passage, from the nominal flow.
    c: f64,
    /// Pilot switching pressure, gauge Pa.
    pilot_pa: f64,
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
    /// `true`: shuttle valves (OR, the highest input wins); `false`: two-pressure valves
    /// (AND, the lowest input reaches the outlet).
    or: bool,
    inputs: Vec<usize>,
    edges: Vec<usize>,
    open: usize,
}

pub(crate) struct Cylinder {
    chamber_a: Option<usize>,
    chamber_b: Option<usize>,
    edge_a: Option<usize>,
    edge_b: Option<usize>,
    /// Return spring: -1 retracts (pushes against extension), +1 extends, 0 none.
    spring_sign: f64,
    /// Pressure areas on each side, and the rod cross-sections exposed to atmosphere.
    area_a: f64,
    area_b: f64,
    rod_a: f64,
    rod_b: f64,
    stroke: f64,
    mass: f64,
    piston_mass: f64,
    spring_n: f64,
    /// External force against extension, N.
    force_n: f64,
    coulomb: f64,
    viscous: f64,
    dead_a: f64,
    dead_b: f64,
    x: f64,
    v: f64,
    /// Mark id and position, m.
    marks: Vec<(usize, f64)>,
    /// Cushion length, m, and the cushion throttle's conductance.
    cushion: f64,
    cushion_c: f64,
    /// Chambers hold oil: compressing them raises the pressure through the bulk modulus.
    oil: bool,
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
/// Dynamic viscosity of hydraulic oil (ISO VG 32 at about 40 °C), Pa·s.
const MU_OIL: f64 = 0.027;
/// Fittings of a reservoir: generous, the tank should not throttle anything.
const C_RESERVOIR: f64 = 3.0e-8;

/// A tube as a chain of laminar segments with the tube's volume split between the nodes.
/// Flow per segment: `q = π d⁴ (p1² - p2²) / (256 μ ℓ R T)` (isothermal Hagen–Poiseuille),
/// limited by the bore acting as an orifice.
fn tube(
    a: usize,
    b: usize,
    length: f64,
    d: f64,
    nodes: &mut Vec<Node>,
    edges: &mut Vec<Edge>,
    oil: bool,
) {
    let length = length.max(0.01);
    let d = d.max(1e-4);
    let segments = (length / 0.5).ceil().clamp(2.0, 8.0) as usize;
    let seg_len = length / segments as f64;
    let area = std::f64::consts::PI * d * d / 4.0;
    // Air: mass flow per Pa², isothermal gas; oil: volume flow per Pa (Hagen–Poiseuille).
    let k = if oil {
        std::f64::consts::PI * d.powi(4) / (128.0 * MU_OIL * seg_len)
    } else {
        std::f64::consts::PI * d.powi(4) / (256.0 * MU_AIR * seg_len * crate::R_AIR * crate::T_AIR)
    };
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

/// Valve conductance for a nominal flow. Air: standard l/min at 6 bar in and 1 bar drop
/// (C_VALVE is a 200 l/min valve). Oil: l/min at 5 bar drop.
fn valve_c(flow_l_min: f64, oil: bool) -> f64 {
    if oil {
        crate::flow::oil_conductance(flow_l_min.max(0.0) / 60_000.0, 5.0e5)
    } else {
        C_VALVE * (flow_l_min / DEFAULT_FLOW_L_MIN).max(0.0)
    }
}

/// Supply conductance so that it delivers `flow_l_min` (ANR) when choked at its pressure.
fn supply_c(pressure_bar: f64, flow_l_min: f64) -> f64 {
    let p_abs = (P_ATM + pressure_bar.max(0.0) * 1.0e5).max(P_ATM);
    flow_l_min.max(0.0) / 60_000.0 / p_abs
}

/// Throttle of a time-delay valve's reservoir at full opening, and the reservoir volume.
const C_DELAY_FULL: f64 = 0.1e-8;
const DELAY_VOLUME: f64 = 0.1e-3;
/// Switching pressure of a time-delay valve, bar.
const DELAY_SWITCH_BAR: f64 = 3.0;
const C_METER: f64 = 3.0e-8;
const C_SHUTOFF: f64 = 2.0e-8;
/// Tank connections and accumulator ports: wide open.
const C_TANK: f64 = 3.0e-8;

/// Output of a logic block: fed from `supply`, vented when off.
fn output(supply: usize, out: usize, edges: &mut Vec<Edge>) -> Output {
    let feed = push(edges, Edge::new(supply, out, 0.0));
    let mut vent = Edge::new(out, ATM, C_LOGIC_OUT);
    vent.vents = true;
    Output {
        feed,
        vent: push(edges, vent),
    }
}

fn cylinder_spec(
    bore_mm: f64,
    rod_mm: f64,
    stroke_mm: f64,
    load_kg: f64,
    options: &CylinderOptions,
) -> CylinderSpec {
    let mut s = CylinderSpec::new(
        bore_mm / 1000.0,
        rod_mm / 1000.0,
        stroke_mm / 1000.0,
        load_kg,
    );
    s.cushion = options.cushion_mm / 1000.0;
    s.cushion_pct = options.cushion_pct;
    s.force = options.force_n;
    s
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
        let mut part = Self::build_part(kind, ports, nodes, edges, labels);
        if labels.oil {
            match &mut part {
                Part::Cylinder(c) => c.use_oil(),
                Part::Multi(pair) | Part::Tandem(pair) => {
                    pair.0.use_oil();
                    pair.1.use_oil();
                }
                Part::Drive(pair) => pair.1.use_oil(),
                _ => {}
            }
        }
        part
    }

    fn build_part(
        kind: &ComponentKind,
        ports: &[usize],
        nodes: &mut Vec<Node>,
        edges: &mut Vec<Edge>,
        labels: &mut Labels,
    ) -> Self {
        match kind {
            ComponentKind::AirSupply {
                pressure_bar,
                flow_l_min,
            } => {
                nodes.push(Node::fixed(P_ATM + pressure_bar.max(0.0) * 1.0e5));
                let src = nodes.len() - 1;
                let c = supply_c(*pressure_bar, *flow_l_min);
                let edge = push(edges, Edge::new(src, port(ports, 0), c));
                Part::Supply { node: src, edge }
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
                options,
                spring_extends,
            } => {
                let mut spec = cylinder_spec(*bore_mm, *rod_mm, *stroke_mm, *load_kg, options);
                spec.spring = *spring_n;
                spec.spring_extends = *spring_extends;
                spec.marks = m
                    .iter()
                    .map(|m| (labels.marks.id(&m.label), m.position_mm / 1000.0))
                    .collect();
                // Air works on the cap side, or on the rod side when the spring extends it.
                let (a, b) = if *spring_extends {
                    (None, Some(port(ports, 0)))
                } else {
                    (Some(port(ports, 0)), None)
                };
                Part::Cylinder(Cylinder::build(spec, a, b, nodes, edges))
            }
            ComponentKind::DoubleActingCylinder {
                bore_mm,
                rod_mm,
                stroke_mm,
                load_kg,
                marks: m,
                options,
                through_rod,
                rodless,
            } => {
                let mut spec = cylinder_spec(*bore_mm, *rod_mm, *stroke_mm, *load_kg, options);
                spec.through_rod = *through_rod;
                spec.rodless = *rodless;
                spec.marks = m
                    .iter()
                    .map(|m| (labels.marks.id(&m.label), m.position_mm / 1000.0))
                    .collect();
                Part::Cylinder(Cylinder::build(
                    spec,
                    Some(port(ports, 0)),
                    Some(port(ports, 1)),
                    nodes,
                    edges,
                ))
            }
            ComponentKind::SemiRotaryActuator {
                swing_deg,
                displacement_cm3,
                inertia_kgcm2,
            } => {
                // Mapped onto a cylinder: a 100 mm "stroke" for the full swing.
                let stroke = 0.1;
                let area = displacement_cm3 * 1.0e-6 / stroke;
                let radius = stroke / swing_deg.to_radians().max(0.1);
                let mass = inertia_kgcm2 * 1.0e-4 / (radius * radius);
                let mut spec = CylinderSpec::new(0.0, 0.0, stroke, 0.0);
                spec.through_rod = true;
                spec.rotary = Some((area, mass));
                Part::Cylinder(Cylinder::build(
                    spec,
                    Some(port(ports, 0)),
                    Some(port(ports, 1)),
                    nodes,
                    edges,
                ))
            }
            ComponentKind::AirMotor {
                displacement_cm3,
                load_nm,
            } => {
                let (a, b) = (port(ports, 0), port(ports, 1));
                // Internal leakage: in oil a real motor passes well under 1 l/min at
                // working pressure, so it gets its own figure (0.15 l/min at 100 bar).
                let leak = if labels.oil {
                    crate::flow::oil_conductance(0.15 / 60_000.0, 1.0e7)
                } else {
                    C_MOTOR_LEAK
                };
                push(edges, Edge::new(a, b, leak));
                let disp = displacement_cm3 * 1.0e-6 / std::f64::consts::TAU;
                Part::Motor(Motor {
                    oil: labels.oil,
                    a,
                    b,
                    disp,
                    load: load_nm.max(0.0),
                    inertia: 1.0e-5 + disp * 0.02,
                    omega: 0.0,
                    angle: 0.0,
                })
            }
            ComponentKind::PilotedCheckValve {
                crack_bar,
                pilot_bar,
                pilot_closes,
            } => {
                let (p1, p2) = (port(ports, 0), port(ports, 1));
                let mut check = Edge::new(p1, p2, C_CHECK);
                check.check = Some(crack_bar * 1.0e5);
                let forward = push(edges, check);
                // Pilot to open adds a reverse path; pilot to close shuts the forward one.
                let edge = if *pilot_closes {
                    forward
                } else {
                    push(edges, Edge::new(p2, p1, 0.0))
                };
                Part::PilotedCheck(PilotedCheck {
                    pilot: port(ports, 2),
                    edge,
                    closes: *pilot_closes,
                    threshold: pilot_bar * 1.0e5,
                    piloted: false,
                    c: C_CHECK,
                })
            }
            ComponentKind::PressureRegulator {
                set_bar, relieving, ..
            } => {
                let (p1, p2) = (port(ports, 0), port(ports, 1));
                let feed = push(edges, Edge::new(p1, p2, 0.0));
                let relief = relieving.then(|| {
                    let mut relief = Edge::new(p2, ATM, 0.0);
                    relief.vents = true;
                    push(edges, relief)
                });
                Part::Regulator(Regulator {
                    tuning: Tuning::for_medium(labels.oil),
                    out: p2,
                    feed,
                    relief,
                    set: set_bar * 1.0e5,
                })
            }
            ComponentKind::PressureControlValve { set_bar, opening } => {
                let (p1, p2) = (port(ports, 0), port(ports, 1));
                let edge = push(edges, Edge::new(p1, p2, 0.0));
                if *opening {
                    // Sequence function: like a relief valve that discharges into port 2.
                    Part::Relief(Relief::new(
                        p1,
                        edge,
                        set_bar * 1.0e5,
                        Tuning::for_medium(labels.oil),
                    ))
                } else {
                    Part::Regulator(Regulator {
                        tuning: Tuning::for_medium(labels.oil),
                        out: p2,
                        feed: edge,
                        relief: None,
                        set: set_bar * 1.0e5,
                    })
                }
            }
            ComponentKind::MultiPositionCylinder {
                bore_mm,
                stroke1_mm,
                stroke2_mm,
                load_kg,
            } => {
                let half = load_kg / 2.0;
                let first = CylinderSpec::new(
                    bore_mm / 1000.0,
                    bore_mm * 0.4 / 1000.0,
                    stroke1_mm / 1000.0,
                    half,
                );
                let second = CylinderSpec::new(
                    bore_mm / 1000.0,
                    bore_mm * 0.4 / 1000.0,
                    stroke2_mm / 1000.0,
                    half,
                );
                let c1 = Cylinder::build(
                    first,
                    Some(port(ports, 0)),
                    Some(port(ports, 1)),
                    nodes,
                    edges,
                );
                let c2 = Cylinder::build(
                    second,
                    Some(port(ports, 2)),
                    Some(port(ports, 3)),
                    nodes,
                    edges,
                );
                Part::Multi(Box::new((c1, c2)))
            }
            ComponentKind::FluidicMuscle {
                diameter_mm,
                length_mm,
                load_kg,
            } => {
                let d = diameter_mm / 1000.0;
                let length = length_mm / 1000.0;
                let a0 = std::f64::consts::PI * d * d / 4.0;
                let v0 = a0 * length;
                nodes.push(Node::volume(v0));
                let chamber = nodes.len() - 1;
                push(edges, Edge::new(port(ports, 0), chamber, C_CYLINDER_PORT));
                Part::Muscle(Muscle {
                    chamber,
                    k: 8.0 * a0,
                    max_contraction: 0.25 * length,
                    v0,
                    mass: load_kg.max(0.0) + 0.1,
                    weight: load_kg.max(0.0) * 9.81,
                    x: 0.0,
                    v: 0.0,
                })
            }
            ComponentKind::VacuumGenerator { max_vacuum_bar } => {
                let (supply, exhaust, vac) = (port(ports, 0), port(ports, 1), port(ports, 2));
                let mut consumption = Edge::new(supply, exhaust, C_EJECTOR_SUPPLY);
                consumption.vents = true;
                push(edges, consumption);
                nodes.push(Node::fixed(P_ATM));
                let sink = nodes.len() - 1;
                let mut suction = Edge::new(vac, sink, 0.0);
                suction.vents = true;
                Part::Ejector(Ejector {
                    supply,
                    sink,
                    edge: push(edges, suction),
                    max_vacuum: max_vacuum_bar * 1.0e5,
                })
            }
            ComponentKind::SuctionCup {
                diameter_mm,
                load_kg,
            } => {
                let d = diameter_mm / 1000.0;
                let area = std::f64::consts::PI * d * d / 4.0;
                nodes.push(Node::volume(area * 0.005 + 0.2e-6));
                let chamber = nodes.len() - 1;
                push(edges, Edge::new(port(ports, 0), chamber, C_CYLINDER_PORT));
                let mut leak = Edge::new(chamber, ATM, C_CUP_OPEN);
                leak.vents = true;
                Part::Cup(Cup {
                    chamber,
                    leak: push(edges, leak),
                    area,
                    weight: load_kg.max(0.0) * 9.81,
                    part: false,
                    pressed: false,
                })
            }
            ComponentKind::Orifice { diameter_mm, .. } => {
                let c = 0.126 * diameter_mm * diameter_mm * 1.0e-8;
                push(edges, Edge::new(port(ports, 0), port(ports, 1), c));
                Part::Static
            }
            ComponentKind::ShutOffValve { open } => {
                let edge = push(
                    edges,
                    Edge::new(
                        port(ports, 0),
                        port(ports, 1),
                        if *open { C_SHUTOFF } else { 0.0 },
                    ),
                );
                Part::ShutOff {
                    edge,
                    open: *open,
                    pressed: false,
                }
            }
            ComponentKind::DoubleFlowControl {
                opening_12_pct,
                opening_21_pct,
            } => {
                let (p1, p2) = (port(ports, 0), port(ports, 1));
                nodes.push(Node::volume(0.5e-6));
                let mid = nodes.len() - 1;
                // 1 -> 2 passes throttle a, then check valve b; 2 -> 1 the other way round.
                let a = push(edges, Edge::new(p1, mid, throttle_c(*opening_12_pct)));
                let mut free_a = Edge::new(mid, p1, C_CHECK);
                free_a.check = Some(CHECK_CRACK);
                push(edges, free_a);
                let b = push(edges, Edge::new(p2, mid, throttle_c(*opening_21_pct)));
                let mut free_b = Edge::new(mid, p2, C_CHECK);
                free_b.check = Some(CHECK_CRACK);
                push(edges, free_b);
                Part::DoubleRestriction { a, b }
            }
            ComponentKind::PressureReliefValve { set_bar } => {
                let inlet = port(ports, 0);
                let mut e = Edge::new(inlet, ATM, 0.0);
                e.vents = true;
                Part::Relief(Relief::new(
                    inlet,
                    push(edges, e),
                    set_bar * 1.0e5,
                    Tuning::for_medium(labels.oil),
                ))
            }
            ComponentKind::TimeDelayValve {
                normally_open,
                opening_pct,
            } => {
                nodes.push(Node::volume(DELAY_VOLUME));
                let tank = nodes.len() - 1;
                let pilot = port(ports, 3);
                let throttle = push(
                    edges,
                    Edge::new(
                        pilot,
                        tank,
                        C_DELAY_FULL * (opening_pct / 100.0).clamp(0.0, 1.0),
                    ),
                );
                // Resets quickly: the reservoir empties back through a check valve.
                let mut reset = Edge::new(tank, pilot, C_CHECK);
                reset.check = Some(0.05e5);
                push(edges, reset);
                let mut spec = ValveSpec::pilot(Ways::W32);
                spec.normally_open = *normally_open;
                spec.pilot_bar = DELAY_SWITCH_BAR;
                let vports = [port(ports, 0), port(ports, 1), port(ports, 2), tank];
                Part::Delay {
                    valve: Box::new(Valve::build(&spec, &vports, edges, labels)),
                    throttle,
                }
            }
            ComponentKind::QuickExhaustValve => {
                let (p1, p2, p3) = (port(ports, 0), port(ports, 1), port(ports, 2));
                // The seal passes 1 -> 2 only; flow back from 2 flips it over to 3.
                let mut feed = Edge::new(p1, p2, C_QUICK_IN);
                feed.check = Some(0.0);
                let feed = push(edges, feed);
                let mut dump = Edge::new(p2, p3, 0.0);
                dump.vents = true;
                Part::QuickExhaust(QuickExhaust {
                    p1,
                    p2,
                    feed,
                    dump: push(edges, dump),
                    dumping: false,
                })
            }
            ComponentKind::Silencer => {
                let mut e = Edge::new(port(ports, 0), ATM, C_SILENCER);
                e.vents = true;
                push(edges, e);
                Part::Static
            }
            ComponentKind::Plug => Part::Static,
            ComponentKind::Conditioner { element } => {
                use fluidcraft_model::Conditioning;
                let c = match element {
                    Conditioning::Dryer => 1.5e-8,
                    Conditioning::Cooler => 2.5e-8,
                    _ => 2.0e-8,
                };
                push(edges, Edge::new(port(ports, 0), port(ports, 1), c));
                Part::Static
            }
            ComponentKind::Manifold { .. } => {
                nodes.push(Node::volume(2.0e-6));
                let block = nodes.len() - 1;
                // Unused outlets are plugged, so only wired ports join the block.
                for p in ports.iter().filter(|p| **p != ATM) {
                    push(edges, Edge::new(*p, block, 3.0e-8));
                }
                Part::Static
            }
            ComponentKind::TwoHandBlock { window_s } => Part::TwoHand(TwoHand {
                inputs: [Signal::new(port(ports, 1)), Signal::new(port(ports, 2))],
                out: output(port(ports, 0), port(ports, 3), edges),
                window: *window_s,
                clock: 0.0,
                since: [None, None],
                on: false,
            }),
            ComponentKind::StepperModule { start } => Part::Stepper(Stepper {
                yn: Signal::new(port(ports, 1)),
                zn: Signal::new(port(ports, 2)),
                x: Signal::new(port(ports, 3)),
                out: output(port(ports, 0), port(ports, 4), edges),
                set: *start,
            }),
            ComponentKind::PneumaticCounter { preset } => Part::Counter(Counter {
                count_in: Signal::new(port(ports, 1)),
                reset: Signal::new(port(ports, 2)),
                out: output(port(ports, 0), port(ports, 3), edges),
                count: 0,
                preset: *preset,
            }),
            ComponentKind::ProportionalValve {
                command_pct,
                flow_l_min,
            } => {
                let p = |i| port(ports, i);
                let (p1, p2, p3, p4, p5) = (p(0), p(1), p(2), p(3), p(4));
                let mut vented = |a, b| {
                    let mut e = Edge::new(a, b, 0.0);
                    e.vents = b == p3 || b == p5;
                    push(edges, e)
                };
                let plus = [vented(p1, p4), vented(p2, p3)];
                let minus = [vented(p1, p2), vented(p4, p5)];
                Part::Proportional(Proportional {
                    oil: labels.oil,
                    plus,
                    minus,
                    c: valve_c(*flow_l_min, labels.oil),
                    command: command_pct / 100.0,
                    spool: 0.0,
                })
            }
            ComponentKind::ProportionalRegulator { command_v } => {
                let (p1, p2) = (port(ports, 0), port(ports, 1));
                let feed = push(edges, Edge::new(p1, p2, 0.0));
                let mut relief = Edge::new(p2, ATM, 0.0);
                relief.vents = true;
                Part::Regulator(Regulator {
                    tuning: Tuning::for_medium(labels.oil),
                    out: p2,
                    feed,
                    relief: Some(push(edges, relief)),
                    set: command_v.clamp(0.0, 10.0) * 1.0e5,
                })
            }
            ComponentKind::FlowMeter | ComponentKind::AnalogFlowSensor { .. } => Part::Meter {
                edge: push(edges, Edge::new(port(ports, 0), port(ports, 1), C_METER)),
                oil: labels.oil,
            },
            ComponentKind::PowerUnit {
                flow_l_min,
                max_bar,
            } => {
                let (p, t) = (port(ports, 0), port(ports, 1));
                // The return line drains into the unit's own tank.
                let mut ret = Edge::new(t, ATM, C_TANK);
                ret.vents = true;
                push(edges, ret);
                // Built-in relief valve from the pressure line to the tank.
                let mut relief = Edge::new(p, ATM, 0.0);
                relief.vents = true;
                let relief = push(edges, relief);
                Part::PowerUnit(
                    Pump::fixed(p, flow_l_min / 60_000.0),
                    Relief::new(p, relief, max_bar * 1.0e5, Tuning::for_medium(true)),
                )
            }
            ComponentKind::HydraulicPump {
                flow_l_min,
                variable,
                displacement_pct,
                compensator_bar,
            } => {
                let mut pump = Pump::fixed(port(ports, 0), flow_l_min / 60_000.0);
                if *variable {
                    pump.fraction = displacement_pct / 100.0;
                }
                pump.compensator = compensator_bar.max(0.0) * 1.0e5;
                Part::Pump(pump)
            }
            ComponentKind::CounterbalanceValve {
                set_bar,
                pilot_ratio,
            } => {
                let (p1, p2, x) = (port(ports, 0), port(ports, 1), port(ports, 2));
                let edge = push(edges, Edge::new(p1, p2, 0.0));
                // Free flow 2 → 1 lifts the load.
                let mut check = Edge::new(p2, p1, C_CHECK);
                check.check = Some(CHECK_CRACK);
                push(edges, check);
                let mut r = Relief::new(p1, edge, set_bar * 1.0e5, Tuning::for_medium(true));
                // An open pilot port has nothing pushing on it.
                if x != ATM {
                    r.pilot = Some((x, *pilot_ratio));
                }
                Part::Relief(r)
            }
            ComponentKind::PilotRelief { set_bar } => pilot_relief(ports, *set_bar, edges),
            ComponentKind::AirOilTank { volume_l } => {
                let (air_port, oil_port) = (port(ports, 0), port(ports, 1));
                let volume = (volume_l / 1000.0).max(1e-6);
                nodes.push(Node::volume(volume / 2.0));
                let air = nodes.len() - 1;
                let mut oil_node = Node::fixed(P_ATM);
                oil_node.oil = true;
                nodes.push(oil_node);
                let oil = nodes.len() - 1;
                push(edges, Edge::new(air_port, air, C_RESERVOIR));
                push(edges, Edge::new(oil, oil_port, C_TANK));
                Part::AirOilTank(AirOilTank {
                    air,
                    oil_node: oil,
                    oil_port,
                    volume,
                    oil: volume / 2.0,
                })
            }
            ComponentKind::PressureIntensifier {
                ratio,
                air_bore_mm,
                stroke_mm,
            } => intensifier(ports, *ratio, *air_bore_mm, *stroke_mm, nodes, edges),
            ComponentKind::Tank => {
                let mut e = Edge::new(port(ports, 0), ATM, C_TANK);
                e.vents = true;
                push(edges, e);
                Part::Static
            }
            ComponentKind::Accumulator {
                volume_l,
                precharge_bar,
            } => {
                let p0 = P_ATM + precharge_bar * 1.0e5;
                nodes.push(Node::fixed(p0));
                let gas = nodes.len() - 1;
                let pt = port(ports, 0);
                push(edges, Edge::new(pt, gas, C_TANK));
                Part::Accumulator(Accumulator {
                    port: pt,
                    gas,
                    v0: volume_l / 1000.0,
                    p0,
                    stored: 0.0,
                })
            }
            ComponentKind::FlowControlValve { flow_l_min, bypass } => {
                let (a, b) = (port(ports, 0), port(ports, 1));
                let edge = push(edges, Edge::new(a, b, 0.0));
                if *bypass {
                    let mut check = Edge::new(b, a, C_CHECK);
                    check.check = Some(CHECK_CRACK);
                    push(edges, check);
                }
                Part::FlowControl(FlowControl {
                    a,
                    b,
                    edge,
                    q: flow_l_min / 60_000.0,
                    oil: labels.oil,
                })
            }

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
            ComponentKind::CheckValve { crack_bar } => {
                let mut check = Edge::new(port(ports, 0), port(ports, 1), C_CHECK);
                check.check = Some(crack_bar * 1.0e5);
                push(edges, check);
                Part::Static
            }
            ComponentKind::ShuttleValve | ComponentKind::TwoPressureValve => {
                let (i1, i2, out) = (port(ports, 0), port(ports, 1), port(ports, 2));
                let e1 = push(edges, Edge::new(i1, out, 0.0));
                let e2 = push(edges, Edge::new(i2, out, 0.0));
                Part::Logic(Logic {
                    or: matches!(kind, ComponentKind::ShuttleValve),
                    inputs: vec![i1, i2],
                    edges: vec![e1, e2],
                    open: 0,
                })
            }
            ComponentKind::LogicGroup { and } => {
                let out = port(ports, 3);
                let inputs: Vec<usize> = (0..3).map(|i| port(ports, i)).collect();
                let edges_in = inputs
                    .iter()
                    .map(|i| push(edges, Edge::new(*i, out, 0.0)))
                    .collect();
                Part::Logic(Logic {
                    or: !and,
                    inputs,
                    edges: edges_in,
                    open: 0,
                })
            }
            ComponentKind::StepSequencer { steps } => {
                let n = usize::from(fluidcraft_model::component::sequencer_steps(*steps));
                let supply = port(ports, 0);
                let mut outs = Vec::with_capacity(n);
                let mut acks = Vec::with_capacity(n);
                for i in 0..n {
                    outs.push(output(supply, port(ports, 3 + 2 * i), edges));
                    acks.push(Signal::new(port(ports, 4 + 2 * i)));
                }
                Part::Sequencer(Sequencer {
                    start: Signal::new(port(ports, 1)),
                    reset: Signal::new(port(ports, 2)),
                    acks,
                    outs,
                    step: 0,
                })
            }
            ComponentKind::Drain { .. } => Part::Static,
            ComponentKind::TandemCylinder {
                bore_mm,
                rod_mm,
                stroke_mm,
                load_kg,
                marks: m,
                options,
            } => {
                let marks: Vec<(usize, f64)> = m
                    .iter()
                    .map(|m| (labels.marks.id(&m.label), m.position_mm / 1000.0))
                    .collect();
                // The rear piston's rod passes into the front chamber: both have a rod side.
                // Each piston carries half the load and half the outside force.
                let half = CylinderOptions {
                    force_n: options.force_n / 2.0,
                    ..options.clone()
                };
                let spec = |marks| {
                    let mut s = cylinder_spec(*bore_mm, *rod_mm, *stroke_mm, load_kg / 2.0, &half);
                    s.marks = marks;
                    s
                };
                let rear = Cylinder::build(
                    spec(marks),
                    Some(port(ports, 0)),
                    Some(port(ports, 1)),
                    nodes,
                    edges,
                );
                let front = Cylinder::build(
                    spec(Vec::new()),
                    Some(port(ports, 2)),
                    Some(port(ports, 3)),
                    nodes,
                    edges,
                );
                Part::Tandem(Box::new((rear, front)))
            }
            ComponentKind::ValveDrive {
                bore_mm,
                stroke_mm,
                load_kg,
                marks: m,
                valve,
            } => {
                // Valve ports 2 and 4 are passages inside the drive.
                let inner = |nodes: &mut Vec<Node>| {
                    nodes.push(Node::volume(DRIVE_PASSAGE));
                    nodes.len() - 1
                };
                let (p2, p4) = (inner(nodes), inner(nodes));
                let mut valve_ports = vec![port(ports, 0), p2, port(ports, 1), p4, port(ports, 2)];
                valve_ports.extend(ports.iter().skip(3).copied());
                let v = Valve::build(valve, &valve_ports, edges, labels);
                let mut spec =
                    CylinderSpec::new(bore_mm / 1000.0, 0.0, stroke_mm / 1000.0, *load_kg);
                spec.rodless = true;
                spec.marks = m
                    .iter()
                    .map(|m| (labels.marks.id(&m.label), m.position_mm / 1000.0))
                    .collect();
                let c = Cylinder::build(spec, Some(p4), Some(p2), nodes, edges);
                Part::Drive(Box::new((v, c)))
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
                    labels.oil,
                );
                Part::Static
            }
            // The electrical circuit is solved separately (crate::electric).
            ComponentKind::Junction
            | ComponentKind::ElectricSupply
            | ComponentKind::ElectricGround
            | ComponentKind::Contact { .. }
            | ComponentKind::PressureSwitch { .. }
            | ComponentKind::VacuumSwitch { .. }
            | ComponentKind::RelayCoil { .. }
            | ComponentKind::CounterCoil { .. }
            | ComponentKind::SolenoidCoil
            | ComponentKind::Lamp
            | ComponentKind::AnalogComparator { .. }
            | ComponentKind::TwoPointController { .. }
            | ComponentKind::ThreePointController { .. } => Part::Static,
            // The analog signals are solved separately (crate::analog).
            ComponentKind::AnalogSetpoint { .. }
            | ComponentKind::AnalogPressureSensor { .. }
            | ComponentKind::AnalogPositionSensor { .. }
            | ComponentKind::Controller { .. }
            | ComponentKind::AnalogSum { .. }
            | ComponentKind::AnalogScale { .. }
            | ComponentKind::AnalogRateLimiter { .. }
            | ComponentKind::AnalogLag { .. } => Part::Static,
        }
    }

    /// Apply settings that can change while the simulation runs. Returns false if this part
    /// has nothing to retune for `kind` (a different kind of component).
    pub fn retune(&mut self, kind: &ComponentKind, nodes: &mut [Node], edges: &mut [Edge]) -> bool {
        match (self, kind) {
            (
                Part::Supply { node, edge },
                ComponentKind::AirSupply {
                    pressure_bar,
                    flow_l_min,
                },
            ) => {
                if let Some(n) = nodes.get_mut(*node) {
                    n.p = P_ATM + pressure_bar.max(0.0) * 1.0e5;
                }
                if let Some(e) = edges.get_mut(*edge) {
                    e.c = supply_c(*pressure_bar, *flow_l_min);
                }
                true
            }
            (Part::Regulator(r), ComponentKind::PressureRegulator { set_bar, .. }) => {
                r.set = set_bar * 1.0e5;
                true
            }
            (Part::Relief(r), ComponentKind::PressureReliefValve { set_bar }) => {
                r.set = set_bar * 1.0e5;
                true
            }
            (Part::Delay { throttle, .. }, ComponentKind::TimeDelayValve { opening_pct, .. }) => {
                if let Some(e) = edges.get_mut(*throttle) {
                    e.c = C_DELAY_FULL * (opening_pct / 100.0).clamp(0.0, 1.0);
                }
                true
            }
            (Part::PilotedCheck(p), ComponentKind::PilotedCheckValve { pilot_bar, .. }) => {
                p.threshold = pilot_bar * 1.0e5;
                true
            }
            (Part::Regulator(r), ComponentKind::PressureControlValve { set_bar, .. }) => {
                r.set = set_bar * 1.0e5;
                true
            }
            (Part::Relief(r), ComponentKind::PressureControlValve { set_bar, .. }) => {
                r.set = set_bar * 1.0e5;
                true
            }
            (
                Part::DoubleRestriction { a, b },
                ComponentKind::DoubleFlowControl {
                    opening_12_pct,
                    opening_21_pct,
                },
            ) => {
                if let Some(e) = edges.get_mut(*a) {
                    e.c = throttle_c(*opening_12_pct);
                }
                if let Some(e) = edges.get_mut(*b) {
                    e.c = throttle_c(*opening_21_pct);
                }
                true
            }
            (
                Part::Proportional(p),
                ComponentKind::ProportionalValve {
                    command_pct,
                    flow_l_min,
                },
            ) => {
                p.command = command_pct / 100.0;
                p.c = valve_c(*flow_l_min, p.oil);
                true
            }
            (Part::Regulator(r), ComponentKind::ProportionalRegulator { command_v }) => {
                r.set = command_v.clamp(0.0, 10.0) * 1.0e5;
                true
            }
            (
                Part::Tandem(pair),
                ComponentKind::TandemCylinder {
                    load_kg, options, ..
                },
            ) => {
                for c in [&mut pair.0, &mut pair.1] {
                    c.mass = c.piston_mass + load_kg.max(0.0) / 2.0;
                    c.force_n = options.force_n / 2.0;
                }
                true
            }
            (Part::Drive(pair), ComponentKind::ValveDrive { load_kg, .. }) => {
                pair.1.mass = pair.1.piston_mass + load_kg.max(0.0);
                true
            }
            (Part::Counter(c), ComponentKind::PneumaticCounter { preset }) => {
                c.preset = *preset;
                true
            }
            (Part::TwoHand(t), ComponentKind::TwoHandBlock { window_s }) => {
                t.window = *window_s;
                true
            }
            (
                Part::PowerUnit(pump, relief),
                ComponentKind::PowerUnit {
                    flow_l_min,
                    max_bar,
                },
            ) => {
                pump.q = flow_l_min / 60_000.0;
                relief.set = max_bar * 1.0e5;
                true
            }
            (
                Part::Pump(pump),
                ComponentKind::HydraulicPump {
                    flow_l_min,
                    variable,
                    displacement_pct,
                    compensator_bar,
                },
            ) => {
                pump.q = flow_l_min / 60_000.0;
                pump.fraction = if *variable {
                    displacement_pct / 100.0
                } else {
                    1.0
                };
                pump.compensator = compensator_bar.max(0.0) * 1.0e5;
                true
            }
            (Part::Relief(r), ComponentKind::CounterbalanceValve { set_bar, .. }) => {
                r.set = set_bar * 1.0e5;
                true
            }
            (Part::PilotRelief(pair), ComponentKind::PilotRelief { set_bar }) => {
                match &mut pair.1 {
                    Some(pilot) => pilot.set = set_bar * 1.0e5,
                    None => pair.0.set = set_bar * 1.0e5,
                }
                true
            }
            (Part::FlowControl(f), ComponentKind::FlowControlValve { flow_l_min, .. }) => {
                f.q = flow_l_min / 60_000.0;
                true
            }
            (Part::Ejector(e), ComponentKind::VacuumGenerator { max_vacuum_bar }) => {
                e.max_vacuum = max_vacuum_bar * 1.0e5;
                true
            }
            (Part::Cup(c), ComponentKind::SuctionCup { load_kg, .. }) => {
                c.weight = load_kg.max(0.0) * 9.81;
                true
            }
            (Part::Muscle(m), ComponentKind::FluidicMuscle { load_kg, .. }) => {
                m.weight = load_kg.max(0.0) * 9.81;
                m.mass = load_kg.max(0.0) + 0.1;
                true
            }
            (Part::Motor(m), ComponentKind::AirMotor { load_nm, .. }) => {
                m.load = load_nm.max(0.0);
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
                    load_kg,
                    spring_n,
                    options,
                    ..
                },
            ) => {
                c.mass = c.piston_mass + load_kg.max(0.0);
                c.spring_n = spring_n.max(0.0);
                c.force_n = options.force_n;
                c.cushion_c = cushion_c(options.cushion_pct);
                true
            }
            (
                Part::Cylinder(c),
                ComponentKind::DoubleActingCylinder {
                    load_kg, options, ..
                },
            ) => {
                c.mass = c.piston_mass + load_kg.max(0.0);
                c.force_n = options.force_n;
                c.cushion_c = cushion_c(options.cushion_pct);
                true
            }
            _ => false,
        }
    }

    /// An analog command for a proportional valve, -1 ..= 1.
    pub fn set_valve_command(&mut self, command: f64) {
        if let Part::Proportional(p) = self {
            p.command = command.clamp(-1.0, 1.0);
        }
    }

    /// An analog set pressure for a proportional regulator, Pa (gauge).
    pub fn set_pressure_command(&mut self, set: f64) {
        if let Part::Regulator(r) = self {
            r.set = set.max(0.0);
        }
    }

    pub fn force_valve_position(&mut self, position: f64) {
        if let Part::Drive(pair) = self {
            pair.0.force_position(position);
            return;
        }
        if let Part::Valve(v) | Part::Delay { valve: v, .. } = self {
            v.force_position(position);
        }
    }

    /// Oil a pump could not deliver anywhere this step (its outlet is open), m³/s.
    pub fn spilled(&self) -> f64 {
        match self {
            Part::Pump(p) | Part::PowerUnit(p, _) => p.spilled,
            _ => 0.0,
        }
    }

    /// Which sides have manual actuators: (left, right).
    pub fn manual_sides(&self) -> (bool, bool) {
        match self {
            Part::Valve(v) => (v.left.manual, v.right.manual),
            Part::Drive(pair) => (pair.0.left.manual, pair.0.right.manual),
            Part::Cup(_) | Part::ShutOff { .. } => (true, false),
            _ => (false, false),
        }
    }

    pub fn set_pressed(&mut self, left: bool, pressed: bool) {
        match self {
            Part::Valve(v) => v.set_pressed(left, pressed),
            Part::Drive(pair) => pair.0.set_pressed(left, pressed),
            Part::Cup(c) => c.set_pressed(pressed),
            Part::ShutOff {
                open, pressed: was, ..
            } => {
                if pressed && !*was {
                    *open = !*open;
                }
                *was = pressed;
            }
            _ => {}
        }
    }

    pub fn view(&self, nodes: &[Node], edges: &[Edge]) -> PartView {
        let gauge = |n: usize| nodes.get(n).map_or(0.0, |n| (n.p - P_ATM) / 1.0e5);
        match self {
            Part::Static
            | Part::Supply { .. }
            | Part::Restriction { .. }
            | Part::Regulator(_)
            | Part::Relief(_)
            | Part::QuickExhaust(_)
            | Part::PilotedCheck(_) => PartView::None,
            Part::Meter { edge, oil } => {
                let q = edges.get(*edge).map_or(0.0, |e| e.q);
                PartView::Flow {
                    l_min: if *oil {
                        q * 60_000.0
                    } else {
                        q / crate::flow::RHO_ANR * 60_000.0
                    },
                }
            }
            Part::Pump(p) | Part::PowerUnit(p, _) => PartView::Flow {
                l_min: p.delivered * 60_000.0,
            },
            Part::AirOilTank(t) => PartView::Level { fill: t.level() },
            Part::PilotRelief(_) => PartView::None,
            Part::Accumulator(a) => PartView::Gauge { bar: gauge(a.gas) },
            Part::FlowControl(_) => PartView::None,
            Part::Motor(m) => PartView::Motor {
                rpm: m.rpm(),
                angle: m.angle,
            },
            Part::Multi(pair) => {
                let (a, b) = (&pair.0, &pair.1);
                let total = (a.stroke + b.stroke).max(1e-6);
                PartView::Cylinder {
                    position: (a.x + b.x) / total,
                    speed: a.v + b.v,
                }
            }
            Part::Muscle(m) => PartView::Cylinder {
                position: m.x / m.max_contraction.max(1e-6),
                speed: m.v,
            },
            Part::Cup(c) => PartView::Cup {
                vacuum_bar: c.vacuum_bar(nodes),
                part: c.part,
                holding: c.holding(nodes),
            },
            Part::ShutOff { open, .. } => PartView::Open { open: *open },
            Part::Ejector(_) | Part::DoubleRestriction { .. } => PartView::None,
            Part::TwoHand(t) => PartView::Open { open: t.on },
            Part::Stepper(st) => PartView::Open { open: st.set },
            Part::Counter(c) => PartView::Count {
                count: c.count,
                preset: c.preset,
            },
            Part::Sequencer(s) => PartView::Count {
                count: u32::try_from(s.step).unwrap_or(0),
                preset: u32::try_from(s.outs.len()).unwrap_or(0),
            },
            Part::Tandem(pair) => PartView::Cylinder {
                position: pair.0.x / pair.0.stroke.max(1e-6),
                speed: pair.0.v,
            },
            Part::Drive(pair) => PartView::Cylinder {
                position: pair.1.x / pair.1.stroke.max(1e-6),
                speed: pair.1.v,
            },
            Part::Proportional(p) => PartView::Valve {
                spool: p.spool,
                three_position: true,
            },
            Part::Gauge { node } => PartView::Gauge { bar: gauge(*node) },
            Part::Valve(v) | Part::Delay { valve: v, .. } => PartView::Valve {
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
        let cylinder = match self {
            Part::Cylinder(c) => Some(c),
            Part::Tandem(pair) => Some(&pair.0),
            Part::Drive(pair) => Some(&pair.1),
            _ => None,
        };
        if let Some(c) = cylinder {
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
            Part::Valve(v) | Part::Delay { valve: v, .. } => v.update(dt, &gauge, sig, edges),
            Part::Drive(pair) => {
                pair.0.update(dt, &gauge, sig, edges);
                pair.1.update_edges(edges);
            }
            Part::Tandem(pair) => {
                pair.0.update_edges(edges);
                pair.1.update_edges(edges);
            }
            Part::Sequencer(s) => s.update(nodes, edges),
            Part::Logic(l) => l.update(&gauge, edges),
            Part::Cylinder(c) => c.update_edges(edges),
            Part::Regulator(r) => r.update(nodes, edges),
            Part::Relief(r) => r.update(nodes, edges),
            Part::QuickExhaust(q) => q.update(nodes, edges),
            Part::PilotedCheck(p) => p.update(nodes, edges),
            Part::Multi(pair) => {
                pair.0.update_edges(edges);
                pair.1.update_edges(edges);
            }
            Part::Cup(c) => c.update(edges),
            Part::TwoHand(t) => t.update(dt, nodes, edges),
            Part::Stepper(st) => st.update(nodes, edges),
            Part::Counter(c) => c.update(nodes, edges),
            Part::Proportional(p) => p.update(dt, edges),
            Part::PowerUnit(_, relief) => relief.update(nodes, edges),
            Part::PilotRelief(pair) => {
                pair.0.update(nodes, edges);
                if let Some(pilot) = &pair.1 {
                    pilot.update(nodes, edges);
                }
            }
            Part::AirOilTank(_) => {}
            Part::FlowControl(f) => f.update(nodes, edges),
            Part::Pump(_) | Part::Accumulator(_) => {}
            Part::ShutOff { edge, open, .. } => {
                if let Some(e) = edges.get_mut(*edge) {
                    e.c = if *open { C_SHUTOFF } else { 0.0 };
                }
            }
            Part::Static
            | Part::Supply { .. }
            | Part::Restriction { .. }
            | Part::Gauge { .. }
            | Part::Meter { .. }
            | Part::Motor(_)
            | Part::Muscle(_)
            | Part::Ejector(_)
            | Part::DoubleRestriction { .. } => {}
        }
    }

    pub fn update_mechanics(&mut self, dt: f64, nodes: &mut [Node], edges: &mut [Edge]) {
        match self {
            Part::Cylinder(c) => c.update(dt, nodes),
            Part::Motor(m) => m.update(dt, nodes),
            Part::Multi(pair) => {
                pair.0.update(dt, nodes);
                pair.1.update(dt, nodes);
            }
            Part::Tandem(pair) => {
                // Each piston moves under its own forces, then the rod makes them share one
                // motion: with equal masses that is the motion of one body under both.
                pair.0.update(dt, nodes);
                pair.1.update(dt, nodes);
                let (a, b) = (&mut pair.0, &mut pair.1);
                let (x, v) = ((a.x + b.x) / 2.0, (a.v + b.v) / 2.0);
                a.x = x;
                b.x = x;
                a.v = v;
                b.v = v;
            }
            Part::Drive(pair) => pair.1.update(dt, nodes),
            Part::Muscle(m) => m.update(dt, nodes),
            Part::Ejector(e) => e.update(nodes, edges),
            Part::Pump(p) | Part::PowerUnit(p, _) => p.update(dt, nodes),
            Part::Accumulator(a) => a.update(dt, nodes),
            Part::AirOilTank(t) => t.update(dt, nodes),
            _ => {}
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
            c: valve_c(spec.flow_l_min, labels.oil),
            oil: labels.oil,
            pilot_pa: spec.pilot_bar * 1.0e5,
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
        self.c = valve_c(spec.flow_l_min, self.oil);
        self.pilot_pa = spec.pilot_bar * 1.0e5;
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
        let l = self.left.active(gauge, sig, self.detent, self.pilot_pa);
        let r = self.right.active(gauge, sig, self.detent, self.pilot_pa);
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
                edge.c = self.c * p.factor * open(p.pos_box);
            }
        }
    }
}

impl Logic {
    fn update(&mut self, gauge: &dyn Fn(usize) -> f64, edges: &mut [Edge]) {
        // OR: the higher input pushes the ball over and blocks the other side.
        // AND: the higher input is blocked, so the lower one reaches the outlet.
        // Switch only when another input beats the open one by the dead band.
        let score = |i: usize| {
            let p = self.inputs.get(i).map_or(0.0, |n| gauge(*n));
            if self.or { p } else { -p }
        };
        let current = score(self.open);
        if let Some(best) = (0..self.inputs.len())
            .filter(|i| score(*i) > current + LOGIC_DEADBAND)
            .max_by(|a, b| score(*a).total_cmp(&score(*b)))
        {
            self.open = best;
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
    pub cushion: f64,
    pub cushion_pct: f64,
    pub force: f64,
    pub through_rod: bool,
    pub rodless: bool,
    pub spring_extends: bool,
    /// A rotary actuator mapped onto the linear model: (piston area, equivalent mass).
    pub rotary: Option<(f64, f64)>,
}

impl CylinderSpec {
    pub fn new(bore: f64, rod: f64, stroke: f64, load: f64) -> Self {
        Self {
            bore,
            rod,
            stroke,
            load,
            spring: 0.0,
            marks: Vec::new(),
            cushion: 0.0,
            cushion_pct: 10.0,
            force: 0.0,
            through_rod: false,
            rodless: false,
            spring_extends: false,
            rotary: None,
        }
    }
}

impl Cylinder {
    fn build(
        s: CylinderSpec,
        port_a: Option<usize>,
        port_b: Option<usize>,
        nodes: &mut Vec<Node>,
        edges: &mut Vec<Edge>,
    ) -> Self {
        let area = |d: f64| std::f64::consts::PI * d * d / 4.0;
        let stroke = s.stroke.max(1e-3);
        let rod = if s.rodless {
            0.0
        } else {
            s.rod.clamp(0.0, s.bore * 0.95)
        };
        let (area_cap, area_rod, piston_mass) = match s.rotary {
            Some((a, _)) => (a.max(1e-7), 0.0, 0.05),
            None => (area(s.bore.max(1e-3)), area(rod), 0.05 + 4.0 * s.bore),
        };
        let annulus = (area_cap - area_rod).max(area_cap * 0.05);
        // A through rod takes the same area from both sides.
        let area_a = if s.through_rod { annulus } else { area_cap };
        let area_b = annulus;
        // Dead volume: a few millimetres of bore at each end plus the port.
        let dead_a = area_a * 0.003 + 0.3e-6;
        let dead_b = area_b * 0.003 + 0.3e-6;
        // A spring-extended cylinder starts out; everything else starts retracted.
        let x0 = if s.spring_extends { stroke } else { 0.0 };
        let (chamber_a, edge_a) = match port_a {
            Some(pa) => {
                nodes.push(Node::volume(dead_a + area_a * x0));
                let ca = nodes.len() - 1;
                (
                    Some(ca),
                    Some(push(edges, Edge::new(pa, ca, C_CYLINDER_PORT))),
                )
            }
            None => (None, None),
        };
        let (chamber_b, edge_b) = match port_b {
            Some(pb) => {
                nodes.push(Node::volume(dead_b + area_b * (stroke - x0)));
                let cb = nodes.len() - 1;
                (
                    Some(cb),
                    Some(push(edges, Edge::new(pb, cb, C_CYLINDER_PORT))),
                )
            }
            None => (None, None),
        };
        let spring_sign = if s.spring <= 0.0 {
            0.0
        } else if s.spring_extends {
            1.0
        } else {
            -1.0
        };
        // Seal friction: a few percent of the force at 6 bar, at least 1 N.
        let coulomb = (0.03 * area_cap * 6.0e5).max(1.0);
        let mass = match s.rotary {
            Some((_, m)) => m.max(piston_mass),
            None => piston_mass + s.load.max(0.0),
        };
        Self {
            chamber_a,
            chamber_b,
            edge_a,
            edge_b,
            spring_sign,
            area_a,
            area_b,
            rod_a: area_cap - area_a,
            rod_b: area_cap - area_b,
            stroke,
            mass,
            piston_mass,
            spring_n: s.spring.max(0.0),
            force_n: s.force,
            coulomb,
            viscous: 50.0 * area_cap / 3.14e-4,
            dead_a,
            dead_b,
            x: x0,
            v: 0.0,
            marks: s.marks,
            cushion: s.cushion.clamp(0.0, stroke / 2.0),
            cushion_c: cushion_c(s.cushion_pct),
            oil: false,
        }
    }

    fn pressure(nodes: &[Node], n: usize) -> f64 {
        nodes.get(n).map_or(P_ATM, |n| n.p)
    }

    /// Switch to oil: chambers become stiff and the seals of a hydraulic cylinder rub with
    /// about 1 % of the force at 100 bar.
    fn use_oil(&mut self) {
        self.oil = true;
        let area = self.area_a.max(self.area_b);
        self.coulomb = (0.01 * area * 1.0e7).max(10.0);
        self.viscous = 2_000.0 * area / 1.26e-3;
    }

    /// New pressure of a chamber whose volume goes from `old` to `new`.
    fn compress(oil: bool, p: f64, old: f64, new: f64) -> f64 {
        if oil {
            (p + crate::BETA_OIL * (old - new) / new).max(1_000.0)
        } else {
            p * old / new
        }
    }

    /// End cushioning: over the last `cushion` of the stroke the air leaving the closing
    /// chamber passes a small adjustable throttle; refilling and the rest of the stroke
    /// are unrestricted.
    fn update_edges(&self, edges: &mut [Edge]) {
        let cushioned = |zone: bool| {
            if self.cushion > 0.0 && zone {
                self.cushion_c
            } else {
                C_CYLINDER_PORT
            }
        };
        if let Some(e) = self.edge_a.and_then(|i| edges.get_mut(i)) {
            e.c = cushioned(self.x < self.cushion && self.v < 0.0);
        }
        if let Some(e) = self.edge_b.and_then(|i| edges.get_mut(i)) {
            e.c = cushioned(self.x > self.stroke - self.cushion && self.v > 0.0);
        }
    }

    fn update(&mut self, dt: f64, nodes: &mut [Node]) {
        // Atmosphere acts on the rod ends; the spring side of a single-acting cylinder vents.
        let pa = self.chamber_a.map_or(P_ATM, |a| Self::pressure(nodes, a));
        let pb = self.chamber_b.map_or(P_ATM, |b| Self::pressure(nodes, b));
        let mut drive =
            pa * self.area_a + P_ATM * self.rod_a - pb * self.area_b - P_ATM * self.rod_b;
        drive -= self.force_n;
        // The spring stiffens as it is compressed.
        let compressed = if self.spring_sign > 0.0 {
            (self.stroke - self.x) / self.stroke
        } else {
            self.x / self.stroke
        };
        drive += self.spring_sign * self.spring_n * (1.0 + 0.5 * compressed);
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
        let va_old = self.dead_a + self.area_a * self.x;
        let va_new = self.dead_a + self.area_a * x;
        if let Some(a) = self.chamber_a {
            let p = Self::pressure(nodes, a);
            let oil = nodes.get(a).is_some_and(|n| n.oil);
            let p = Self::compress(oil, p, va_old, va_new);
            if let Some(n) = nodes.get_mut(a) {
                n.p = p;
                n.v = va_new;
            }
        }
        if let Some(b) = self.chamber_b {
            let vb_old = self.dead_b + self.area_b * (self.stroke - self.x);
            let vb_new = self.dead_b + self.area_b * (self.stroke - x);
            let oil = nodes.get(b).is_some_and(|n| n.oil);
            let p = Self::compress(oil, Self::pressure(nodes, b), vb_old, vb_new);
            if let Some(n) = nodes.get_mut(b) {
                n.p = p;
                n.v = vb_new;
            }
        }
        self.x = x;
        self.v = v;
    }
}

/// Pilot-operated relief valve. With the vent port X plugged it is a relief valve at
/// `set_bar`. With X connected, a pilot orifice feeds the vent line from P, a pilot stage
/// limits it to `set_bar`, and the main stage opens once P is [`MAIN_SPRING`] above the
/// vent line: vented to the tank it unloads, held by a remote valve it follows that.
fn pilot_relief(ports: &[usize], set_bar: f64, edges: &mut Vec<Edge>) -> Part {
    let (p, x) = (port(ports, 0), port(ports, 1));
    let mut main = Edge::new(p, ATM, 0.0);
    main.vents = true;
    let main = push(edges, main);
    let oil = Tuning::for_medium(true);
    if x == ATM {
        return Part::PilotRelief(Box::new((Relief::new(p, main, set_bar * 1.0e5, oil), None)));
    }
    push(edges, Edge::new(p, x, C_PILOT_ORIFICE));
    let mut cone = Edge::new(x, ATM, 0.0);
    cone.vents = true;
    let cone = push(edges, cone);
    let mut stage = Relief::new(p, main, MAIN_SPRING, oil);
    stage.reference = Some(x);
    let pilot = Relief::new(
        x,
        cone,
        set_bar * 1.0e5,
        Tuning {
            c: C_PILOT_CONE,
            band: oil.band,
        },
    );
    Part::PilotRelief(Box::new((stage, Some(pilot))))
}

/// Main-stage spring of a pilot-operated relief valve, Pa.
const MAIN_SPRING: f64 = 3.0e5;
/// Pilot orifice (about 0.5 l/min of oil at 50 bar) and pilot cone of a pilot-operated
/// relief valve.
const C_PILOT_ORIFICE: f64 = 3.7e-11;
const C_PILOT_CONE: f64 = 4.0e-10;

/// Pressure intensifier: a spring-return air piston (port 1, area A) driving an oil
/// plunger (port 2, area A / ratio). Modelled as a cylinder whose rod-side chamber is the
/// oil plunger; the back of the air piston vents.
fn intensifier(
    ports: &[usize],
    ratio: f64,
    air_bore_mm: f64,
    stroke_mm: f64,
    nodes: &mut Vec<Node>,
    edges: &mut Vec<Edge>,
) -> Part {
    let bore = air_bore_mm / 1000.0;
    let mut spec = CylinderSpec::new(bore, bore * 0.5, stroke_mm / 1000.0, 1.0);
    let area_air = std::f64::consts::PI * bore * bore / 4.0;
    // Return spring: about 0.3 bar of air pressure.
    spec.spring = 0.3e5 * area_air + 20.0;
    let mut c = Cylinder::build(
        spec,
        Some(port(ports, 0)),
        Some(port(ports, 1)),
        nodes,
        edges,
    );
    let plunger = area_air / ratio.max(1.0);
    c.area_a = area_air;
    c.area_b = plunger;
    c.rod_a = 0.0;
    c.rod_b = area_air - plunger;
    c.dead_b = plunger * 0.003 + 0.3e-6;
    if let Some(n) = c.chamber_b.and_then(|b| nodes.get_mut(b)) {
        n.oil = true;
        n.v = c.dead_b + plunger * c.stroke;
    }
    Part::Cylinder(c)
}

fn cushion_c(pct: f64) -> f64 {
    C_THROTTLE_FULL * 0.3 * (pct / 100.0).clamp(0.0, 1.0)
}
