//! Component kinds, their parameters and their port layouts.
//!
//! Symbols follow the ISO 1219-1 conventions (a public standard). Port layouts here are the
//! single source of truth: the renderer draws each symbol around these positions and the
//! simulator uses the same port indices.

use serde::{Deserialize, Serialize};

use crate::electric::ContactOperation;
use crate::valve::{MAX_MARK_LABEL, ValveSpec, Ways};
use crate::{ModelError, Point};

/// What a port is for. Used by the simulator and to decorate unconnected ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortRole {
    Supply,
    Working,
    Exhaust,
    Pilot,
    Gauge,
    Junction,
    /// Electrical terminal (24 V control circuit).
    Electric,
    /// Analog signal terminal (0-10 V, ±10 V for valve commands).
    Analog,
}

/// Which kind of line a port takes. Junctions take either, but one line network never
/// mixes air and electricity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Domain {
    Pneumatic,
    Electric,
    Analog,
    Any,
}

impl PortRole {
    pub fn domain(self) -> Domain {
        match self {
            PortRole::Electric => Domain::Electric,
            PortRole::Analog => Domain::Analog,
            PortRole::Junction => Domain::Any,
            PortRole::Supply
            | PortRole::Working
            | PortRole::Exhaust
            | PortRole::Pilot
            | PortRole::Gauge => Domain::Pneumatic,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PortDef {
    /// ISO 5599 / ISO 11727 port number as printed next to the port.
    pub name: &'static str,
    /// Offset from the component origin before rotation.
    pub offset: Point,
    pub role: PortRole,
}

impl PortDef {
    /// Unit direction a line leaves this port in, before rotation. Ports above or below the
    /// symbol's centre line face up or down; ports on it (pilots, logic inputs) face sideways;
    /// a port at the origin (junction) has no preferred direction.
    pub fn facing(&self) -> Point {
        let o = self.offset;
        if o.y != 0.0 {
            Point::new(0.0, o.y.signum())
        } else if o.x != 0.0 {
            Point::new(o.x.signum(), 0.0)
        } else {
            Point::default()
        }
    }
}

const fn port(name: &'static str, x: f32, y: f32, role: PortRole) -> PortDef {
    PortDef {
        name,
        offset: Point::new(x, y),
        role,
    }
}

pub const MAX_MARKS: usize = 8;

/// The analog command input of the proportional 5/3 valve, left of its solenoid.
pub const PROPORTIONAL_U: Point = Point::new(-50.0, 0.0);

/// Where the mounted valve of a [`ComponentKind::ValveDrive`] sits, from the drive's origin.
pub const VALVE_DRIVE_VALVE: Point = Point::new(-20.0, 60.0);
/// Most steps of a step sequencer.
pub const MAX_SEQUENCER_STEPS: u8 = 8;
const STEP_OUT: [&str; 8] = ["A1", "A2", "A3", "A4", "A5", "A6", "A7", "A8"];
const STEP_ACK: [&str; 8] = ["X1", "X2", "X3", "X4", "X5", "X6", "X7", "X8"];

/// A step sequencer's step count, kept in range.
pub fn sequencer_steps(steps: u8) -> u8 {
    steps.clamp(2, MAX_SEQUENCER_STEPS)
}

/// A named position on a cylinder's stroke. Roller valves with the same label are operated
/// while the rod is at this position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub label: String,
    pub position_mm: f64,
}

/// A component and its parameters. Units are in the field names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ComponentKind {
    AirSupply {
        pressure_bar: f64,
        /// What the compressor can deliver, l/min (ANR).
        #[serde(default = "default_supply_flow")]
        flow_l_min: f64,
    },
    Valve(ValveSpec),
    SingleActingCylinder {
        bore_mm: f64,
        rod_mm: f64,
        stroke_mm: f64,
        load_kg: f64,
        spring_n: f64,
        #[serde(default)]
        marks: Vec<Mark>,
        #[serde(default)]
        options: CylinderOptions,
        /// The spring extends it and air at port B retracts it.
        #[serde(default)]
        spring_extends: bool,
    },
    DoubleActingCylinder {
        bore_mm: f64,
        rod_mm: f64,
        stroke_mm: f64,
        load_kg: f64,
        #[serde(default)]
        marks: Vec<Mark>,
        #[serde(default)]
        options: CylinderOptions,
        /// Rod through both ends: equal areas on both sides.
        #[serde(default)]
        through_rod: bool,
        /// Rodless cylinder (linear drive): full bore area on both sides.
        #[serde(default)]
        rodless: bool,
    },
    /// Two cylinders back to back: four positions (0, stroke 1, stroke 2, both).
    MultiPositionCylinder {
        bore_mm: f64,
        stroke1_mm: f64,
        stroke2_mm: f64,
        load_kg: f64,
    },
    /// Fluidic muscle: a hose that shortens under pressure, pulling `load_kg`.
    FluidicMuscle {
        diameter_mm: f64,
        length_mm: f64,
        load_kg: f64,
    },
    /// Vacuum generator (ejector): supply at 1 draws a vacuum at port V, exhaust at 3.
    VacuumGenerator {
        /// Deepest vacuum it reaches at 5 bar supply, bar below atmosphere.
        #[serde(default = "default_vacuum")]
        max_vacuum_bar: f64,
    },
    /// Suction cup. Click it while simulating to put a workpiece on it or take it off.
    SuctionCup {
        diameter_mm: f64,
        load_kg: f64,
    },
    /// Vacuum switch: operates its contact below `threshold_bar` of vacuum.
    VacuumSwitch {
        #[serde(default)]
        normally_closed: bool,
        threshold_bar: f64,
    },
    /// Fixed restriction (orifice, or a nozzle when `nozzle`).
    Orifice {
        diameter_mm: f64,
        #[serde(default)]
        nozzle: bool,
    },
    /// Manual shut-off (ball) valve; click it while simulating to open or close it.
    ShutOffValve {
        #[serde(default = "default_true")]
        open: bool,
    },
    /// Double one-way flow control: one throttle for each direction.
    DoubleFlowControl {
        opening_12_pct: f64,
        opening_21_pct: f64,
    },
    /// 2-way pressure-control valve: `opening` opens 1 → 2 once port 1 exceeds `set_bar`
    /// (sequence function); otherwise it closes once port 2 exceeds it (reducing function,
    /// non-relieving).
    PressureControlValve {
        set_bar: f64,
        opening: bool,
    },
    /// Semi-rotary (swivel) actuator: turns through `swing_deg` with ports A and B.
    SemiRotaryActuator {
        swing_deg: f64,
        /// Swept volume for the full swing, cm³.
        displacement_cm3: f64,
        /// Load inertia, kg·cm².
        inertia_kgcm2: f64,
    },
    /// Air motor, reversible: air in at A turns it one way, in at B the other.
    AirMotor {
        /// Displacement per revolution, cm³.
        displacement_cm3: f64,
        /// Load torque, N·m.
        load_nm: f64,
    },
    OneWayFlowControl {
        opening_pct: f64,
    },
    Throttle {
        opening_pct: f64,
    },
    CheckValve {
        /// Opening (cracking) pressure, bar.
        #[serde(default = "default_crack")]
        crack_bar: f64,
    },
    /// Check valve that a pilot signal at port 21 opens in the reverse direction too.
    PilotedCheckValve {
        #[serde(default = "default_crack")]
        crack_bar: f64,
        #[serde(default = "default_pilot")]
        pilot_bar: f64,
        /// The pilot closes it instead of opening it backwards.
        #[serde(default)]
        pilot_closes: bool,
    },
    /// Pressure regulator (reducing valve) with relief: holds port 2 at `set_bar`.
    /// `service_unit` draws it as filter–regulator–gauge service unit.
    PressureRegulator {
        set_bar: f64,
        #[serde(default)]
        service_unit: bool,
        /// Vents port 2 when it is pushed above the set pressure.
        #[serde(default = "default_true")]
        relieving: bool,
    },
    /// Pressure relief valve: vents port 1 above `set_bar`.
    PressureReliefValve {
        set_bar: f64,
    },
    /// Time-delay valve: a pilot signal at 12 fills a small reservoir through a throttle;
    /// the 3/2 valve switches when it reaches switching pressure.
    TimeDelayValve {
        #[serde(default)]
        normally_open: bool,
        opening_pct: f64,
    },
    /// Quick-exhaust valve: 1 → 2 for supply; when 1 drops, 2 exhausts straight out of 3.
    QuickExhaustValve,
    /// Air preparation element in the line: filter, separator, lubricator, dryer, cooler.
    Conditioner {
        element: Conditioning,
    },
    /// Distributor block: one inlet, `outlets` outlets; unused outlets are plugged.
    Manifold {
        outlets: u8,
    },
    /// Two-hand control block: output 2 only while both inputs 11 and 12 are on and they
    /// came on within `window_s` of each other.
    TwoHandBlock {
        #[serde(default = "default_two_hand_window")]
        window_s: f64,
    },
    /// Stepper module (sequence controller step): set by Yn and X together, reset by Zn;
    /// while set its output A carries supply P. `start` makes it the step set at power-up.
    StepperModule {
        #[serde(default)]
        start: bool,
    },
    /// Pneumatic counter: counts pulses at Z, output A on from `preset`, reset by Y.
    PneumaticCounter {
        preset: u32,
    },
    /// Three-input logic group (two logic valves cascaded): OR (shuttle valves, the highest
    /// input reaches 2) or, with `and`, AND (two-pressure valves, the lowest reaches 2).
    LogicGroup {
        #[serde(default)]
        and: bool,
    },
    /// Step sequencer: `steps` steps in one block. A pulse at St starts step 1; step k
    /// feeds output Ak from P until its acknowledgement Xk arrives, then the next step
    /// takes over; after the last one it waits for St again. L resets it.
    StepSequencer {
        steps: u8,
    },
    /// Condensate drain on its own (a water trap at a low point); closed to air.
    Drain {
        #[serde(default)]
        automatic: bool,
    },
    /// Two-piston (tandem) cylinder: two pistons on one rod, A1/B1 and A2/B2; with both
    /// pistons pressurised it pushes about twice as hard as one of the same bore.
    TandemCylinder {
        bore_mm: f64,
        rod_mm: f64,
        stroke_mm: f64,
        load_kg: f64,
        #[serde(default)]
        marks: Vec<Mark>,
        #[serde(default)]
        options: CylinderOptions,
    },
    /// Rodless linear drive with a mounted 5-port valve: valve ports 4 and 2 feed the
    /// drive's chambers inside; outside are 1, 3, 5 and the valve's pilots.
    ValveDrive {
        bore_mm: f64,
        stroke_mm: f64,
        load_kg: f64,
        #[serde(default)]
        marks: Vec<Mark>,
        valve: ValveSpec,
    },
    /// Proportional 5/3 valve: the spool follows `command_pct` (-100 = b … +100 = a).
    ProportionalValve {
        command_pct: f64,
        #[serde(default = "default_prop_flow")]
        flow_l_min: f64,
    },
    /// Proportional pressure regulator: 0–10 V command sets 0–10 bar at port 2.
    ProportionalRegulator {
        command_v: f64,
    },
    /// Hydraulic power unit: motor-driven pump with its own relief valve and tank.
    /// Pressure line P, return line T.
    PowerUnit {
        flow_l_min: f64,
        max_bar: f64,
    },
    /// Hydraulic pump drawing from the tank. `flow_l_min` is the full delivery; a
    /// variable pump delivers `displacement_pct` of it, and a pressure compensator
    /// (`compensator_bar` > 0) swivels it back to zero flow as the outlet reaches that
    /// pressure.
    HydraulicPump {
        flow_l_min: f64,
        #[serde(default)]
        variable: bool,
        #[serde(default = "default_full_pct")]
        displacement_pct: f64,
        #[serde(default)]
        compensator_bar: f64,
    },
    /// Counterbalance valve: holds the load pressure at port 1 up to `set_bar`; pressure
    /// at pilot X helps open it (`pilot_ratio` : 1), so a pressurised opposite line lowers
    /// the load under control. Flow 2 → 1 passes freely through the built-in check valve.
    CounterbalanceValve {
        set_bar: f64,
        pilot_ratio: f64,
    },
    /// Pilot-operated relief valve P → tank. Vent port X: plugged (no line) it relieves
    /// at `set_bar`; vented to the tank it unloads the pump; to a remote relief valve it
    /// relieves at the lower of the two settings.
    PilotRelief {
        set_bar: f64,
    },
    /// Air-oil tank (converter): compressed air on port 1 pushes oil out of port 2 at
    /// the same pressure. Holds `volume_l`, half full of oil at the start.
    AirOilTank {
        volume_l: f64,
    },
    /// Pressure intensifier (air-driven booster): air on port 1 drives a piston whose
    /// plunger delivers oil on port 2 at `ratio` times the air pressure. Spring return.
    PressureIntensifier {
        ratio: f64,
        air_bore_mm: f64,
        stroke_mm: f64,
    },
    /// Hydraulic tank (reservoir at atmospheric pressure).
    Tank,
    /// Gas-charged accumulator: stores oil above its precharge pressure.
    Accumulator {
        volume_l: f64,
        precharge_bar: f64,
    },
    /// Pressure-compensated flow control valve: holds the flow 1 → 2 at `flow_l_min`
    /// whatever the pressure drop; with `bypass`, flow 2 → 1 passes freely.
    FlowControlValve {
        flow_l_min: f64,
        #[serde(default)]
        bypass: bool,
    },
    /// Silencer screwed into a port.
    Silencer,
    /// Blanking plug: closes a port.
    Plug,
    /// Inline flow meter.
    FlowMeter,
    ShuttleValve,
    TwoPressureValve,
    PressureGauge,
    Junction,
    /// Air reservoir (tank): a volume with two ports.
    Reservoir {
        volume_l: f64,
    },
    /// A long or capillary line: distributed resistance and volume.
    Tube {
        length_m: f64,
        inner_diameter_mm: f64,
    },
    /// +24 V rail of the control circuit.
    ElectricSupply,
    /// 0 V rail of the control circuit.
    ElectricGround,
    /// A switch contact; what operates it is in `operation`.
    Contact {
        #[serde(default)]
        normally_closed: bool,
        operation: ContactOperation,
    },
    /// Pressure switch: closes (or opens) a contact above `threshold_bar` at its air port.
    PressureSwitch {
        #[serde(default)]
        normally_closed: bool,
        threshold_bar: f64,
    },
    /// Relay coil; its contacts refer to the component label (K1 …). With delays it is a
    /// timer relay.
    RelayCoil {
        #[serde(default)]
        on_delay_s: f64,
        #[serde(default)]
        off_delay_s: f64,
    },
    /// Electrical counter: pulses on A1/A2 count up, a voltage on R1/R2 resets it. Its
    /// contacts (relay contacts with its label) switch once the count reaches `preset`.
    CounterCoil {
        preset: u32,
    },
    /// Valve solenoid coil; valve actuators refer to its component label (Y1 …).
    SolenoidCoil,
    /// Analog setpoint: a fixed voltage at U, adjustable while simulating.
    AnalogSetpoint {
        volts: f64,
    },
    /// Analog pressure sensor: 0 … `range_bar` gauge pressure at P gives 0 … 10 V at U.
    AnalogPressureSensor {
        range_bar: f64,
    },
    /// Analog position sensor (displacement encoder) on the cylinder labelled `cylinder`:
    /// 0 … 10 V at U over its stroke.
    AnalogPositionSensor {
        cylinder: String,
    },
    /// Inline analog flow sensor: 0 … `range_l_min` (ANR, 1 → 2) gives 0 … 10 V at U.
    AnalogFlowSensor {
        range_l_min: f64,
    },
    /// PID controller: Y = Kp·(b·W − X) + Ki·∫e − Kd·dX/dt with e = W − X, limited to the
    /// output range. The derivative acts on the measurement (no kick on a setpoint step),
    /// through a first-order filter of `d_filter_s`; `setpoint_weight` (b) softens the
    /// proportional answer to setpoint steps.
    Controller {
        kp: f64,
        #[serde(default)]
        ki: f64,
        #[serde(default)]
        kd: f64,
        #[serde(default = "default_out_min")]
        out_min_v: f64,
        #[serde(default = "default_out_max")]
        out_max_v: f64,
        #[serde(default = "default_one")]
        setpoint_weight: f64,
        #[serde(default)]
        d_filter_s: f64,
    },
    /// Two-point (on/off) controller: its contact closes when X falls `hysteresis_v / 2`
    /// below W and opens when X rises as far above it. Swap W and X to act on "too high".
    TwoPointController {
        hysteresis_v: f64,
    },
    /// Three-point controller: contact 13-14 ("raise") closes when X is more than
    /// `deadband_v` below W, contact 23-24 ("lower") when it is that far above; each opens
    /// again `hysteresis_v` inside the dead band. Drives a 5/3 solenoid valve to a position.
    ThreePointController {
        deadband_v: f64,
        hysteresis_v: f64,
    },
    /// Summing point: Y = gain_a·A + gain_b·B + offset (a gain of −1 subtracts).
    AnalogSum {
        gain_a: f64,
        gain_b: f64,
        #[serde(default)]
        offset_v: f64,
    },
    /// Gain and limiter: Y = gain·U + offset, held within `min_v` … `max_v`.
    AnalogScale {
        gain: f64,
        #[serde(default)]
        offset_v: f64,
        #[serde(default = "default_out_min")]
        min_v: f64,
        #[serde(default = "default_out_max")]
        max_v: f64,
    },
    /// Rate limiter (ramp): Y follows U at most `rate_v_s` volts per second.
    AnalogRateLimiter {
        rate_v_s: f64,
    },
    /// First-order lag (PT1): Y approaches U with time constant `time_s`.
    AnalogLag {
        time_s: f64,
    },
    /// Analog comparator: a 24 V contact switched while the voltage at U is above
    /// `threshold_v`.
    AnalogComparator {
        #[serde(default)]
        normally_closed: bool,
        threshold_v: f64,
    },
    /// Indicator lamp.
    Lamp,
}

/// What an air-preparation element is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Conditioning {
    Filter,
    FilterManualDrain,
    FilterAutoDrain,
    WaterSeparator,
    Lubricator,
    Dryer,
    Cooler,
}

impl Conditioning {
    pub const ALL: [Conditioning; 7] = [
        Conditioning::Filter,
        Conditioning::FilterManualDrain,
        Conditioning::FilterAutoDrain,
        Conditioning::WaterSeparator,
        Conditioning::Lubricator,
        Conditioning::Dryer,
        Conditioning::Cooler,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Conditioning::Filter => "Air filter",
            Conditioning::FilterManualDrain => "Filter, manual drain",
            Conditioning::FilterAutoDrain => "Filter, automatic drain",
            Conditioning::WaterSeparator => "Water separator",
            Conditioning::Lubricator => "Lubricator",
            Conditioning::Dryer => "Air dryer",
            Conditioning::Cooler => "Cooler",
        }
    }
}

/// Options shared by the cylinders.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CylinderOptions {
    /// Length of each adjustable end cushion, mm (0: no cushioning).
    #[serde(default)]
    pub cushion_mm: f64,
    /// Opening of the cushion throttles, %.
    #[serde(default = "default_cushion_pct")]
    pub cushion_pct: f64,
    /// External force against extension, N (negative helps it).
    #[serde(default)]
    pub force_n: f64,
}

impl Default for CylinderOptions {
    fn default() -> Self {
        Self {
            cushion_mm: 0.0,
            cushion_pct: default_cushion_pct(),
            force_n: 0.0,
        }
    }
}

impl CylinderOptions {
    fn validate(&self, stroke_mm: f64) -> Result<(), ModelError> {
        range(
            "cushion_mm",
            self.cushion_mm,
            0.0,
            (stroke_mm / 2.0).max(0.0),
        )?;
        range("cushion_pct", self.cushion_pct, 0.0, 100.0)?;
        range("force_n", self.force_n, -100_000.0, 100_000.0)
    }
}

/// A proximity sensor contact (normally open) without a mark yet.
fn proximity(sensor: crate::ProximitySensor) -> ComponentKind {
    ComponentKind::Contact {
        normally_closed: false,
        operation: ContactOperation::Proximity {
            sensor,
            mark: String::new(),
        },
    }
}

fn default_out_min() -> f64 {
    -10.0
}

fn default_out_max() -> f64 {
    10.0
}

fn default_one() -> f64 {
    1.0
}

/// Largest analog voltage magnitude anywhere, V.
pub const MAX_VOLTS: f64 = 10.0;

fn default_two_hand_window() -> f64 {
    0.5
}

fn default_full_pct() -> f64 {
    100.0
}

fn default_prop_flow() -> f64 {
    400.0
}

fn default_true() -> bool {
    true
}

fn default_vacuum() -> f64 {
    0.85
}

fn default_supply_flow() -> f64 {
    1000.0
}

fn default_crack() -> f64 {
    0.1
}

fn default_pilot() -> f64 {
    1.8
}

fn default_cushion_pct() -> f64 {
    10.0
}

/// Library categories in palette order.
pub const LIBRARY_CATEGORIES: [&str; 13] = [
    "Supply",
    "Directional valves",
    "Pressure valves",
    "Flow and logic",
    "Valve groups",
    "Proportional",
    "Actuators",
    "Air-over-oil",
    "Vacuum",
    "Measuring",
    "Lines",
    "Electrical",
    "Analog",
];

/// The library categories that are the same for air and oil: 24 V control and analog
/// signals. The library shows them on a tab of their own.
pub const CONTROL_CATEGORIES: [&str; 2] = ["Electrical", "Analog"];

/// A category of the control library (shared by both media).
pub fn is_control_category(category: &str) -> bool {
    CONTROL_CATEGORIES.contains(&category)
}

/// One entry in the component library palette.
pub struct LibraryEntry {
    pub category: &'static str,
    pub name: &'static str,
    pub kind: ComponentKind,
}

impl ComponentKind {
    pub fn supply(pressure_bar: f64) -> Self {
        ComponentKind::AirSupply {
            pressure_bar,
            flow_l_min: default_supply_flow(),
        }
    }

    pub fn check_valve() -> Self {
        ComponentKind::CheckValve {
            crack_bar: default_crack(),
        }
    }

    pub fn single_acting(stroke_mm: f64) -> Self {
        ComponentKind::SingleActingCylinder {
            bore_mm: 20.0,
            rod_mm: 8.0,
            stroke_mm,
            load_kg: 0.5,
            spring_n: 15.0,
            marks: Vec::new(),
            options: CylinderOptions::default(),
            spring_extends: false,
        }
    }

    pub fn double_acting(stroke_mm: f64) -> Self {
        Self::cylinder(20.0, 8.0, stroke_mm, 0.5)
    }

    pub fn cylinder(bore_mm: f64, rod_mm: f64, stroke_mm: f64, load_kg: f64) -> Self {
        ComponentKind::DoubleActingCylinder {
            bore_mm,
            rod_mm,
            stroke_mm,
            load_kg,
            marks: Vec::new(),
            options: CylinderOptions::default(),
            through_rod: false,
            rodless: false,
        }
    }

    pub fn pump(flow_l_min: f64, variable: bool, compensator_bar: f64) -> Self {
        ComponentKind::HydraulicPump {
            flow_l_min,
            variable,
            displacement_pct: 100.0,
            compensator_bar,
        }
    }

    /// Components with an air side and an oil side: they join pneumatic and hydraulic
    /// networks in one circuit. In both libraries.
    pub fn air_over_oil_library() -> Vec<LibraryEntry> {
        vec![
            LibraryEntry {
                category: "Air-over-oil",
                name: "Air-oil tank",
                kind: ComponentKind::AirOilTank { volume_l: 0.5 },
            },
            LibraryEntry {
                category: "Air-over-oil",
                name: "Pressure intensifier",
                kind: ComponentKind::PressureIntensifier {
                    ratio: 10.0,
                    air_bore_mm: 80.0,
                    stroke_mm: 60.0,
                },
            },
        ]
    }

    /// The medium this component belongs to on its own: supplies, tanks and parts made
    /// for one medium. The medium of every network follows from these (see
    /// [`crate::Media`]); parts that work with both (valves, cylinders …) return `None`.
    pub fn native_medium(&self) -> Option<crate::Medium> {
        use crate::Medium::{Hydraulic, Pneumatic};
        match self {
            ComponentKind::PowerUnit { .. }
            | ComponentKind::HydraulicPump { .. }
            | ComponentKind::Tank
            | ComponentKind::Accumulator { .. } => Some(Hydraulic),
            ComponentKind::AirSupply { .. }
            | ComponentKind::VacuumGenerator { .. }
            | ComponentKind::SuctionCup { .. }
            | ComponentKind::VacuumSwitch { .. }
            | ComponentKind::FluidicMuscle { .. }
            | ComponentKind::Reservoir { .. }
            | ComponentKind::Silencer
            | ComponentKind::QuickExhaustValve
            | ComponentKind::TimeDelayValve { .. }
            | ComponentKind::TwoHandBlock { .. }
            | ComponentKind::StepperModule { .. }
            | ComponentKind::PneumaticCounter { .. }
            | ComponentKind::LogicGroup { .. }
            | ComponentKind::StepSequencer { .. }
            | ComponentKind::Drain { .. }
            | ComponentKind::TandemCylinder { .. }
            | ComponentKind::ValveDrive { .. } => Some(Pneumatic),
            ComponentKind::Conditioner { element } => match element {
                Conditioning::Filter | Conditioning::Cooler => None,
                _ => Some(Pneumatic),
            },
            _ => None,
        }
    }

    /// For components with an air side and an oil side: the medium of port `i`.
    pub fn port_medium(&self, i: usize) -> Option<crate::Medium> {
        use crate::Medium::{Hydraulic, Pneumatic};
        match self {
            ComponentKind::AirOilTank { .. } | ComponentKind::PressureIntensifier { .. } => {
                Some(if i == 0 { Pneumatic } else { Hydraulic })
            }
            _ => None,
        }
    }

    /// Port `i` is a network of its own as far as air and oil go: the pilot ports of a
    /// directional valve, so air pilots can switch an oil valve (and oil pilots an air one).
    pub fn pilot_port_of_its_own(&self, i: usize) -> bool {
        let pilot = |spec: &crate::ValveSpec| {
            spec.ports()
                .get(i)
                .is_some_and(|d| d.role == PortRole::Pilot)
        };
        match self {
            ComponentKind::Valve(spec) => pilot(spec),
            // The drive's outside ports are its valve's 1, 3, 5 and pilots.
            ComponentKind::ValveDrive { .. } => self
                .ports()
                .get(i)
                .is_some_and(|d| d.role == PortRole::Pilot),
            _ => false,
        }
    }

    /// Port `i` is closed while no line is attached (a pilot port that is plugged, not
    /// open to atmosphere): the editor does not mark it as an open port.
    pub fn closed_when_unconnected(&self, i: usize) -> bool {
        matches!(
            (self, i),
            (ComponentKind::PilotRelief { .. }, 1) | (ComponentKind::CounterbalanceValve { .. }, 2)
        )
    }

    /// The parameters that may change while the circuit is simulating (as the live settings
    /// panel offers them), by their names in the file format; `options.force_n` names a field
    /// inside `options`. Everything else needs the simulation stopped.
    pub fn live_fields(&self) -> &'static [&'static str] {
        match self {
            ComponentKind::AirSupply { .. } => &["pressure_bar", "flow_l_min"],
            ComponentKind::Valve(_) => &["flow_l_min", "pilot_bar", "exhausts"],
            ComponentKind::SingleActingCylinder { .. } => &[
                "load_kg",
                "spring_n",
                "options.force_n",
                "options.cushion_pct",
            ],
            ComponentKind::DoubleActingCylinder { .. } => {
                &["load_kg", "options.force_n", "options.cushion_pct"]
            }
            ComponentKind::PressureRegulator { .. }
            | ComponentKind::PressureReliefValve { .. }
            | ComponentKind::PressureControlValve { .. }
            | ComponentKind::CounterbalanceValve { .. }
            | ComponentKind::PilotRelief { .. } => &["set_bar"],
            ComponentKind::DoubleFlowControl { .. } => &["opening_12_pct", "opening_21_pct"],
            ComponentKind::Throttle { .. }
            | ComponentKind::OneWayFlowControl { .. }
            | ComponentKind::TimeDelayValve { .. } => &["opening_pct"],
            ComponentKind::VacuumGenerator { .. } => &["max_vacuum_bar"],
            ComponentKind::PowerUnit { .. } => &["flow_l_min", "max_bar"],
            ComponentKind::HydraulicPump { .. } => {
                &["flow_l_min", "displacement_pct", "compensator_bar"]
            }
            ComponentKind::FlowControlValve { .. } => &["flow_l_min"],
            ComponentKind::ProportionalValve { .. } => &["command_pct", "flow_l_min"],
            ComponentKind::ProportionalRegulator { .. } => &["command_v"],
            ComponentKind::PneumaticCounter { .. } => &["preset"],
            ComponentKind::TandemCylinder { .. } => &["load_kg", "options"],
            ComponentKind::ValveDrive { .. } => &["load_kg"],
            ComponentKind::TwoHandBlock { .. } => &["window_s"],
            ComponentKind::SuctionCup { .. } | ComponentKind::FluidicMuscle { .. } => &["load_kg"],
            ComponentKind::VacuumSwitch { .. } | ComponentKind::PressureSwitch { .. } => {
                &["threshold_bar"]
            }
            ComponentKind::PilotedCheckValve { .. } => &["pilot_bar"],
            ComponentKind::AirMotor { .. } => &["load_nm"],
            ComponentKind::RelayCoil { .. } => &["on_delay_s", "off_delay_s"],
            ComponentKind::CounterCoil { .. } => &["preset"],
            ComponentKind::AnalogSetpoint { .. } => &["volts"],
            ComponentKind::AnalogPressureSensor { .. } => &["range_bar"],
            ComponentKind::AnalogFlowSensor { .. } => &["range_l_min"],
            ComponentKind::Controller { .. } => &[
                "kp",
                "ki",
                "kd",
                "out_min_v",
                "out_max_v",
                "setpoint_weight",
                "d_filter_s",
            ],
            ComponentKind::TwoPointController { .. } => &["hysteresis_v"],
            ComponentKind::ThreePointController { .. } => &["deadband_v", "hysteresis_v"],
            ComponentKind::AnalogSum { .. } => &["gain_a", "gain_b", "offset_v"],
            ComponentKind::AnalogScale { .. } => &["gain", "offset_v", "min_v", "max_v"],
            ComponentKind::AnalogRateLimiter { .. } => &["rate_v_s"],
            ComponentKind::AnalogLag { .. } => &["time_s"],
            ComponentKind::AnalogComparator { .. } => &["threshold_v"],
            _ => &[],
        }
    }

    /// Joins an air network to an oil network.
    pub fn is_converter(&self) -> bool {
        self.port_medium(0).is_some()
    }

    /// The library for a circuit's medium.
    pub fn library_for(medium: crate::Medium) -> Vec<LibraryEntry> {
        match medium {
            crate::Medium::Pneumatic => Self::library(),
            crate::Medium::Hydraulic => Self::hydraulic_library(),
        }
    }

    /// The 24 V and analog parts, the same list for both media; only the defaults that
    /// read the fluid (pressure switch, analog pressure and flow sensors) follow `medium`.
    pub fn control_library(medium: crate::Medium) -> Vec<LibraryEntry> {
        let mut v: Vec<_> = Self::library()
            .into_iter()
            .filter(|e| is_control_category(e.category))
            .collect();
        if medium == crate::Medium::Hydraulic {
            for e in &mut v {
                match &mut e.kind {
                    ComponentKind::PressureSwitch { threshold_bar, .. } => *threshold_bar = 40.0,
                    ComponentKind::AnalogPressureSensor { range_bar } => *range_bar = 100.0,
                    ComponentKind::AnalogFlowSensor { range_l_min } => *range_l_min = 20.0,
                    _ => {}
                }
            }
        }
        v
    }

    /// Hydraulic components, with hydraulic sizes and pressures.
    pub fn hydraulic_library() -> Vec<LibraryEntry> {
        use crate::valve::{Actuator, Centre};
        let e = |category, name, kind| LibraryEntry {
            category,
            name,
            kind,
        };
        let four_three = |centre: Centre, left: Actuator, right: Actuator| {
            let mut v = ValveSpec::new(
                Ways::W43,
                vec![left, Actuator::Spring],
                vec![right, Actuator::Spring],
            );
            v.centre = centre;
            v.flow_l_min = 40.0;
            ComponentKind::Valve(v)
        };
        let hyd = |mut v: ValveSpec| {
            v.flow_l_min = 40.0;
            ComponentKind::Valve(v)
        };
        let cylinder = Self::cylinder(40.0, 22.0, 200.0, 20.0);
        let mut single = Self::single_acting(100.0);
        if let ComponentKind::SingleActingCylinder {
            bore_mm,
            rod_mm,
            load_kg,
            spring_n,
            ..
        } = &mut single
        {
            *bore_mm = 40.0;
            *rod_mm = 22.0;
            *load_kg = 20.0;
            *spring_n = 200.0;
        }
        let mut v = vec![
            e(
                "Supply",
                "Hydraulic power unit",
                ComponentKind::PowerUnit {
                    flow_l_min: 10.0,
                    max_bar: 60.0,
                },
            ),
            e(
                "Supply",
                "Hydraulic pump",
                ComponentKind::pump(10.0, false, 0.0),
            ),
            e(
                "Supply",
                "Variable pump",
                ComponentKind::pump(10.0, true, 0.0),
            ),
            e(
                "Supply",
                "Pressure-compensated pump",
                ComponentKind::pump(10.0, true, 50.0),
            ),
            e("Supply", "Tank", ComponentKind::Tank),
            e(
                "Supply",
                "Accumulator",
                ComponentKind::Accumulator {
                    volume_l: 0.7,
                    precharge_bar: 20.0,
                },
            ),
            e(
                "Supply",
                "Filter",
                ComponentKind::Conditioner {
                    element: Conditioning::Filter,
                },
            ),
            e(
                "Supply",
                "Cooler",
                ComponentKind::Conditioner {
                    element: Conditioning::Cooler,
                },
            ),
            e(
                "Directional valves",
                "4/3-way, lever, tandem centre",
                four_three(Centre::Tandem, Actuator::Lever, Actuator::Lever),
            ),
            e(
                "Directional valves",
                "4/3-way, lever, closed centre",
                four_three(Centre::Closed, Actuator::Lever, Actuator::Lever),
            ),
            e(
                "Directional valves",
                "4/3-way, lever, float centre",
                four_three(Centre::Exhausted, Actuator::Lever, Actuator::Lever),
            ),
            e(
                "Directional valves",
                "4/3-way, solenoids, tandem centre",
                four_three(
                    Centre::Tandem,
                    Actuator::Solenoid { label: "Y1".into() },
                    Actuator::Solenoid { label: "Y2".into() },
                ),
            ),
            e(
                "Directional valves",
                "4/2-way, lever with detent",
                hyd(ValveSpec::lever_detent(Ways::W42)),
            ),
            e(
                "Directional valves",
                "4/2-way, solenoid",
                hyd(ValveSpec::solenoid(Ways::W42, "Y1")),
            ),
            e(
                "Directional valves",
                "3/2-way, pushbutton",
                hyd(ValveSpec::push_button(Ways::W32)),
            ),
            e(
                "Directional valves",
                "2/2-way, pushbutton",
                hyd(ValveSpec::push_button(Ways::W22)),
            ),
            e(
                "Pressure valves",
                "Pressure relief valve",
                ComponentKind::PressureReliefValve { set_bar: 50.0 },
            ),
            e(
                "Pressure valves",
                "Pilot-operated relief valve",
                ComponentKind::PilotRelief { set_bar: 60.0 },
            ),
            e(
                "Pressure valves",
                "Counterbalance valve",
                ComponentKind::CounterbalanceValve {
                    set_bar: 40.0,
                    pilot_ratio: 3.0,
                },
            ),
            e(
                "Pressure valves",
                "Pressure reducing valve",
                ComponentKind::PressureRegulator {
                    set_bar: 30.0,
                    service_unit: false,
                    relieving: false,
                },
            ),
            e(
                "Pressure valves",
                "Sequence valve",
                ComponentKind::PressureControlValve {
                    set_bar: 30.0,
                    opening: true,
                },
            ),
            e("Flow and logic", "Check valve", Self::check_valve()),
            e(
                "Flow and logic",
                "Piloted check valve",
                ComponentKind::PilotedCheckValve {
                    crack_bar: default_crack(),
                    pilot_bar: 10.0,
                    pilot_closes: false,
                },
            ),
            e(
                "Flow and logic",
                "Throttle",
                ComponentKind::Throttle { opening_pct: 30.0 },
            ),
            e(
                "Flow and logic",
                "One-way flow control",
                ComponentKind::OneWayFlowControl { opening_pct: 30.0 },
            ),
            e(
                "Flow and logic",
                "Flow control valve",
                ComponentKind::FlowControlValve {
                    flow_l_min: 4.0,
                    bypass: true,
                },
            ),
            e(
                "Flow and logic",
                "Shut-off valve",
                ComponentKind::ShutOffValve { open: true },
            ),
            e("Actuators", "Double-acting cylinder", cylinder),
            e("Actuators", "Single-acting cylinder", single),
            e(
                "Actuators",
                "Hydraulic motor",
                ComponentKind::AirMotor {
                    displacement_cm3: 8.0,
                    load_nm: 5.0,
                },
            ),
            e("Measuring", "Pressure gauge", ComponentKind::PressureGauge),
            e("Measuring", "Flow meter", ComponentKind::FlowMeter),
            e("Lines", "Junction", ComponentKind::Junction),
            e("Lines", "Manifold", ComponentKind::Manifold { outlets: 4 }),
        ];
        v.extend(Self::air_over_oil_library());
        // Electrical and analog control is the same for both media.
        v.extend(Self::control_library(crate::Medium::Hydraulic));
        let rank = |c: &str| {
            LIBRARY_CATEGORIES
                .iter()
                .position(|x| *x == c)
                .unwrap_or(LIBRARY_CATEGORIES.len())
        };
        v.sort_by_key(|e| rank(e.category));
        v
    }

    /// The pneumatic library, grouped by category, in palette order.
    pub fn library() -> Vec<LibraryEntry> {
        let e = |category, name, kind| LibraryEntry {
            category,
            name,
            kind,
        };
        let valve = |name, spec| e("Directional valves", name, ComponentKind::Valve(spec));
        let mut centred = ValveSpec::new(
            Ways::W53,
            vec![
                crate::valve::Actuator::Lever,
                crate::valve::Actuator::Spring,
            ],
            vec![
                crate::valve::Actuator::Lever,
                crate::valve::Actuator::Spring,
            ],
        );
        centred.centre = crate::valve::Centre::Closed;
        let mut v = vec![
            e(
                "Supply",
                "Compressed air supply",
                ComponentKind::supply(6.0),
            ),
            valve("2/2-way, pushbutton", ValveSpec::push_button(Ways::W22)),
            valve("3/2-way, pushbutton", ValveSpec::push_button(Ways::W32)),
            valve(
                "3/2-way, lever with detent",
                ValveSpec::lever_detent(Ways::W32),
            ),
            valve("3/2-way, roller", ValveSpec::roller(Ways::W32, "")),
            valve("3/2-way, pilot", ValveSpec::pilot(Ways::W32)),
            valve("4/2-way, pushbutton", ValveSpec::push_button(Ways::W42)),
            valve(
                "5/2-way, lever with detent",
                ValveSpec::lever_detent(Ways::W52),
            ),
            valve("5/2-way, pilot", ValveSpec::pilot(Ways::W52)),
            valve("5/2-way, double pilot", ValveSpec::double_pilot(Ways::W52)),
            valve("5/3-way, levers, closed centre", centred),
            valve("3/2-way, solenoid", ValveSpec::solenoid(Ways::W32, "Y1")),
            valve("5/2-way, solenoid", ValveSpec::solenoid(Ways::W52, "Y1")),
            valve(
                "5/2-way, double solenoid",
                ValveSpec::new(
                    Ways::W52,
                    vec![crate::valve::Actuator::Solenoid { label: "Y1".into() }],
                    vec![crate::valve::Actuator::Solenoid { label: "Y2".into() }],
                ),
            ),
            e(
                "Actuators",
                "Single-acting cylinder",
                ComponentKind::single_acting(50.0),
            ),
            e(
                "Actuators",
                "Double-acting cylinder",
                ComponentKind::double_acting(100.0),
            ),
            e(
                "Flow and logic",
                "One-way flow control",
                ComponentKind::OneWayFlowControl { opening_pct: 30.0 },
            ),
            e(
                "Flow and logic",
                "Throttle",
                ComponentKind::Throttle { opening_pct: 30.0 },
            ),
            e(
                "Flow and logic",
                "Check valve",
                ComponentKind::check_valve(),
            ),
            e(
                "Flow and logic",
                "Shuttle valve (OR)",
                ComponentKind::ShuttleValve,
            ),
            e(
                "Flow and logic",
                "Two-pressure valve (AND)",
                ComponentKind::TwoPressureValve,
            ),
            e(
                "Supply",
                "Air reservoir",
                ComponentKind::Reservoir { volume_l: 0.4 },
            ),
            e(
                "Supply",
                "Air filter",
                ComponentKind::Conditioner {
                    element: Conditioning::Filter,
                },
            ),
            e(
                "Supply",
                "Filter, manual drain",
                ComponentKind::Conditioner {
                    element: Conditioning::FilterManualDrain,
                },
            ),
            e(
                "Supply",
                "Filter, automatic drain",
                ComponentKind::Conditioner {
                    element: Conditioning::FilterAutoDrain,
                },
            ),
            e(
                "Supply",
                "Water separator",
                ComponentKind::Conditioner {
                    element: Conditioning::WaterSeparator,
                },
            ),
            e(
                "Supply",
                "Lubricator",
                ComponentKind::Conditioner {
                    element: Conditioning::Lubricator,
                },
            ),
            e(
                "Supply",
                "Air dryer",
                ComponentKind::Conditioner {
                    element: Conditioning::Dryer,
                },
            ),
            e(
                "Supply",
                "Cooler",
                ComponentKind::Conditioner {
                    element: Conditioning::Cooler,
                },
            ),
            e(
                "Supply",
                "Air service unit",
                ComponentKind::PressureRegulator {
                    set_bar: 5.0,
                    service_unit: true,
                    relieving: true,
                },
            ),
            e(
                "Pressure valves",
                "Pressure regulator",
                ComponentKind::PressureRegulator {
                    set_bar: 4.0,
                    service_unit: false,
                    relieving: true,
                },
            ),
            e(
                "Pressure valves",
                "Pressure regulator, non-relieving",
                ComponentKind::PressureRegulator {
                    set_bar: 4.0,
                    service_unit: false,
                    relieving: false,
                },
            ),
            e(
                "Pressure valves",
                "Pressure control valve, opening",
                ComponentKind::PressureControlValve {
                    set_bar: 4.0,
                    opening: true,
                },
            ),
            e(
                "Pressure valves",
                "Pressure control valve, closing",
                ComponentKind::PressureControlValve {
                    set_bar: 4.0,
                    opening: false,
                },
            ),
            e(
                "Flow and logic",
                "Orifice",
                ComponentKind::Orifice {
                    diameter_mm: 1.0,
                    nozzle: false,
                },
            ),
            e(
                "Flow and logic",
                "Nozzle",
                ComponentKind::Orifice {
                    diameter_mm: 1.0,
                    nozzle: true,
                },
            ),
            e(
                "Flow and logic",
                "Double one-way flow control",
                ComponentKind::DoubleFlowControl {
                    opening_12_pct: 30.0,
                    opening_21_pct: 30.0,
                },
            ),
            e(
                "Flow and logic",
                "Shut-off valve",
                ComponentKind::ShutOffValve { open: true },
            ),
            e(
                "Flow and logic",
                "Check valve, pilot to close",
                ComponentKind::PilotedCheckValve {
                    crack_bar: default_crack(),
                    pilot_bar: default_pilot(),
                    pilot_closes: true,
                },
            ),
            e(
                "Actuators",
                "Single-acting cylinder, spring extends",
                ComponentKind::SingleActingCylinder {
                    bore_mm: 20.0,
                    rod_mm: 8.0,
                    stroke_mm: 50.0,
                    load_kg: 0.5,
                    spring_n: 15.0,
                    marks: Vec::new(),
                    options: CylinderOptions::default(),
                    spring_extends: true,
                },
            ),
            e(
                "Actuators",
                "Rodless cylinder",
                ComponentKind::DoubleActingCylinder {
                    bore_mm: 25.0,
                    rod_mm: 10.0,
                    stroke_mm: 200.0,
                    load_kg: 1.0,
                    marks: Vec::new(),
                    options: CylinderOptions::default(),
                    through_rod: false,
                    rodless: true,
                },
            ),
            e(
                "Actuators",
                "Multi-position cylinder",
                ComponentKind::MultiPositionCylinder {
                    bore_mm: 20.0,
                    stroke1_mm: 50.0,
                    stroke2_mm: 100.0,
                    load_kg: 0.5,
                },
            ),
            e(
                "Actuators",
                "Fluidic muscle",
                ComponentKind::FluidicMuscle {
                    diameter_mm: 20.0,
                    length_mm: 200.0,
                    load_kg: 10.0,
                },
            ),
            e(
                "Vacuum",
                "Vacuum generator",
                ComponentKind::VacuumGenerator {
                    max_vacuum_bar: default_vacuum(),
                },
            ),
            e(
                "Vacuum",
                "Suction cup",
                ComponentKind::SuctionCup {
                    diameter_mm: 30.0,
                    load_kg: 1.0,
                },
            ),
            e(
                "Vacuum",
                "Vacuum switch",
                ComponentKind::VacuumSwitch {
                    normally_closed: false,
                    threshold_bar: 0.5,
                },
            ),
            e(
                "Pressure valves",
                "Pressure relief valve",
                ComponentKind::PressureReliefValve { set_bar: 4.0 },
            ),
            e(
                "Pressure valves",
                "Sequence valve",
                ComponentKind::Valve(ValveSpec::sequence(4.0)),
            ),
            e(
                "Flow and logic",
                "Time-delay valve (NC)",
                ComponentKind::TimeDelayValve {
                    normally_open: false,
                    opening_pct: 20.0,
                },
            ),
            e(
                "Flow and logic",
                "Time-delay valve (NO)",
                ComponentKind::TimeDelayValve {
                    normally_open: true,
                    opening_pct: 20.0,
                },
            ),
            e(
                "Flow and logic",
                "Quick-exhaust valve",
                ComponentKind::QuickExhaustValve,
            ),
            e(
                "Flow and logic",
                "Piloted check valve",
                ComponentKind::PilotedCheckValve {
                    crack_bar: default_crack(),
                    pilot_bar: default_pilot(),
                    pilot_closes: false,
                },
            ),
            e(
                "Actuators",
                "Semi-rotary actuator",
                ComponentKind::SemiRotaryActuator {
                    swing_deg: 180.0,
                    displacement_cm3: 20.0,
                    inertia_kgcm2: 5.0,
                },
            ),
            e(
                "Actuators",
                "Air motor",
                ComponentKind::AirMotor {
                    displacement_cm3: 10.0,
                    load_nm: 0.2,
                },
            ),
            e("Measuring", "Flow meter", ComponentKind::FlowMeter),
            e("Supply", "Manifold", ComponentKind::Manifold { outlets: 4 }),
            e(
                "Valve groups",
                "Two-hand control block",
                ComponentKind::TwoHandBlock {
                    window_s: default_two_hand_window(),
                },
            ),
            e(
                "Valve groups",
                "Stepper module",
                ComponentKind::StepperModule { start: false },
            ),
            e(
                "Valve groups",
                "Stepper module (start step)",
                ComponentKind::StepperModule { start: true },
            ),
            e(
                "Valve groups",
                "Pneumatic counter",
                ComponentKind::PneumaticCounter { preset: 3 },
            ),
            e(
                "Valve groups",
                "Step sequencer (4 steps)",
                ComponentKind::StepSequencer { steps: 4 },
            ),
            e(
                "Valve groups",
                "3-fold shuttle valve group (OR)",
                ComponentKind::LogicGroup { and: false },
            ),
            e(
                "Valve groups",
                "3-fold two-pressure group (AND)",
                ComponentKind::LogicGroup { and: true },
            ),
            e(
                "Supply",
                "Condensate drain, manual",
                ComponentKind::Drain { automatic: false },
            ),
            e(
                "Supply",
                "Condensate drain, automatic",
                ComponentKind::Drain { automatic: true },
            ),
            e(
                "Actuators",
                "Two-piston cylinder (tandem)",
                ComponentKind::TandemCylinder {
                    bore_mm: 32.0,
                    rod_mm: 12.0,
                    stroke_mm: 100.0,
                    load_kg: 1.0,
                    marks: Vec::new(),
                    options: CylinderOptions::default(),
                },
            ),
            e(
                "Actuators",
                "Rodless drive with mounted valve",
                ComponentKind::ValveDrive {
                    bore_mm: 25.0,
                    stroke_mm: 200.0,
                    load_kg: 1.0,
                    marks: Vec::new(),
                    valve: ValveSpec::solenoid(Ways::W52, "Y1"),
                },
            ),
            e(
                "Proportional",
                "Proportional 5/3-way valve",
                ComponentKind::ProportionalValve {
                    command_pct: 0.0,
                    flow_l_min: default_prop_flow(),
                },
            ),
            e(
                "Proportional",
                "Proportional pressure regulator",
                ComponentKind::ProportionalRegulator { command_v: 4.0 },
            ),
            e(
                "Analog",
                "Setpoint",
                ComponentKind::AnalogSetpoint { volts: 5.0 },
            ),
            e(
                "Analog",
                "Pressure sensor (analog)",
                ComponentKind::AnalogPressureSensor { range_bar: 10.0 },
            ),
            e(
                "Analog",
                "Position sensor (analog)",
                ComponentKind::AnalogPositionSensor {
                    cylinder: String::new(),
                },
            ),
            e(
                "Analog",
                "Flow sensor (analog)",
                ComponentKind::AnalogFlowSensor { range_l_min: 200.0 },
            ),
            e(
                "Analog",
                "PID controller",
                ComponentKind::Controller {
                    kp: 2.0,
                    ki: 0.0,
                    kd: 0.0,
                    out_min_v: -10.0,
                    out_max_v: 10.0,
                    setpoint_weight: 1.0,
                    d_filter_s: 0.01,
                },
            ),
            e(
                "Analog",
                "Two-point controller (on/off)",
                ComponentKind::TwoPointController { hysteresis_v: 0.5 },
            ),
            e(
                "Analog",
                "Three-point controller",
                ComponentKind::ThreePointController {
                    deadband_v: 0.3,
                    hysteresis_v: 0.1,
                },
            ),
            e(
                "Analog",
                "Summing point",
                ComponentKind::AnalogSum {
                    gain_a: 1.0,
                    gain_b: 1.0,
                    offset_v: 0.0,
                },
            ),
            e(
                "Analog",
                "Gain and limiter",
                ComponentKind::AnalogScale {
                    gain: 1.0,
                    offset_v: 0.0,
                    min_v: -10.0,
                    max_v: 10.0,
                },
            ),
            e(
                "Analog",
                "Rate limiter (ramp)",
                ComponentKind::AnalogRateLimiter { rate_v_s: 2.0 },
            ),
            e(
                "Analog",
                "Lag (PT1)",
                ComponentKind::AnalogLag { time_s: 0.5 },
            ),
            e(
                "Analog",
                "Comparator (threshold contact)",
                ComponentKind::AnalogComparator {
                    normally_closed: false,
                    threshold_v: 5.0,
                },
            ),
            e("Lines", "Silencer", ComponentKind::Silencer),
            e("Lines", "Blanking plug", ComponentKind::Plug),
            e("Measuring", "Pressure gauge", ComponentKind::PressureGauge),
            e("Lines", "Junction", ComponentKind::Junction),
            e(
                "Lines",
                "Tube (long / capillary)",
                ComponentKind::Tube {
                    length_m: 5.0,
                    inner_diameter_mm: 2.0,
                },
            ),
            e("Electrical", "+24 V", ComponentKind::ElectricSupply),
            e("Electrical", "0 V", ComponentKind::ElectricGround),
            e(
                "Electrical",
                "Pushbutton (NO)",
                ComponentKind::Contact {
                    normally_closed: false,
                    operation: ContactOperation::PushButton,
                },
            ),
            e(
                "Electrical",
                "Pushbutton (NC)",
                ComponentKind::Contact {
                    normally_closed: true,
                    operation: ContactOperation::PushButton,
                },
            ),
            e(
                "Electrical",
                "Latching switch",
                ComponentKind::Contact {
                    normally_closed: false,
                    operation: ContactOperation::Latching,
                },
            ),
            e(
                "Electrical",
                "Relay",
                ComponentKind::RelayCoil {
                    on_delay_s: 0.0,
                    off_delay_s: 0.0,
                },
            ),
            e(
                "Electrical",
                "Relay contact (NO)",
                ComponentKind::Contact {
                    normally_closed: false,
                    operation: ContactOperation::Relay { label: "K1".into() },
                },
            ),
            e(
                "Electrical",
                "Relay contact (NC)",
                ComponentKind::Contact {
                    normally_closed: true,
                    operation: ContactOperation::Relay { label: "K1".into() },
                },
            ),
            e(
                "Electrical",
                "Timer relay (on delay)",
                ComponentKind::RelayCoil {
                    on_delay_s: 1.0,
                    off_delay_s: 0.0,
                },
            ),
            e(
                "Electrical",
                "Timer relay (off delay)",
                ComponentKind::RelayCoil {
                    on_delay_s: 0.0,
                    off_delay_s: 1.0,
                },
            ),
            e(
                "Electrical",
                "Counter",
                ComponentKind::CounterCoil { preset: 3 },
            ),
            e(
                "Electrical",
                "Limit switch",
                ComponentKind::Contact {
                    normally_closed: false,
                    operation: ContactOperation::Limit {
                        mark: String::new(),
                    },
                },
            ),
            e(
                "Electrical",
                "Pressure switch",
                ComponentKind::PressureSwitch {
                    normally_closed: false,
                    threshold_bar: 4.0,
                },
            ),
            e(
                "Electrical",
                "Proximity sensor (magnetic)",
                proximity(crate::ProximitySensor::Magnetic),
            ),
            e(
                "Electrical",
                "Proximity sensor (inductive)",
                proximity(crate::ProximitySensor::Inductive),
            ),
            e(
                "Electrical",
                "Proximity sensor (capacitive)",
                proximity(crate::ProximitySensor::Capacitive),
            ),
            e(
                "Electrical",
                "Proximity sensor (optical)",
                proximity(crate::ProximitySensor::Optical),
            ),
            e("Electrical", "Valve solenoid", ComponentKind::SolenoidCoil),
            e("Electrical", "Indicator lamp", ComponentKind::Lamp),
        ];
        v.extend(Self::air_over_oil_library());
        // Keep each category together, in palette order; entries keep their order within it.
        let rank = |c: &str| {
            LIBRARY_CATEGORIES
                .iter()
                .position(|x| *x == c)
                .unwrap_or(LIBRARY_CATEGORIES.len())
        };
        v.sort_by_key(|e| rank(e.category));
        v
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            ComponentKind::AirSupply { .. } => "Compressed air supply",
            ComponentKind::Valve(v) => v.display_name(),
            ComponentKind::SingleActingCylinder { .. } => "Single-acting cylinder",
            ComponentKind::DoubleActingCylinder { rodless: true, .. } => "Rodless cylinder",
            ComponentKind::DoubleActingCylinder { .. } => "Double-acting cylinder",
            ComponentKind::OneWayFlowControl { .. } => "One-way flow control",
            ComponentKind::Throttle { .. } => "Throttle",
            ComponentKind::CheckValve { .. } => "Check valve",
            ComponentKind::PilotedCheckValve { pilot_closes, .. } => {
                if *pilot_closes {
                    "Check valve, pilot to close"
                } else {
                    "Piloted check valve"
                }
            }
            ComponentKind::MultiPositionCylinder { .. } => "Multi-position cylinder",
            ComponentKind::PowerUnit { .. } => "Hydraulic power unit",
            ComponentKind::HydraulicPump {
                variable,
                compensator_bar,
                ..
            } => {
                if *compensator_bar > 0.0 {
                    "Pressure-compensated pump"
                } else if *variable {
                    "Variable pump"
                } else {
                    "Hydraulic pump"
                }
            }
            ComponentKind::CounterbalanceValve { .. } => "Counterbalance valve",
            ComponentKind::PilotRelief { .. } => "Pilot-operated relief valve",
            ComponentKind::AirOilTank { .. } => "Air-oil tank",
            ComponentKind::PressureIntensifier { .. } => "Pressure intensifier",
            ComponentKind::Tank => "Tank",
            ComponentKind::Accumulator { .. } => "Accumulator",
            ComponentKind::FlowControlValve { .. } => "Flow control valve",
            ComponentKind::Conditioner { element } => element.label(),
            ComponentKind::Manifold { .. } => "Manifold",
            ComponentKind::TwoHandBlock { .. } => "Two-hand control block",
            ComponentKind::StepperModule { .. } => "Stepper module",
            ComponentKind::PneumaticCounter { .. } => "Pneumatic counter",
            ComponentKind::LogicGroup { and: false } => "3-fold shuttle valve group",
            ComponentKind::LogicGroup { and: true } => "3-fold two-pressure group",
            ComponentKind::StepSequencer { .. } => "Step sequencer",
            ComponentKind::Drain { automatic: false } => "Condensate drain",
            ComponentKind::Drain { automatic: true } => "Automatic condensate drain",
            ComponentKind::TandemCylinder { .. } => "Two-piston cylinder",
            ComponentKind::ValveDrive { .. } => "Rodless drive with valve",
            ComponentKind::ProportionalValve { .. } => "Proportional 5/3-way valve",
            ComponentKind::ProportionalRegulator { .. } => "Proportional pressure regulator",
            ComponentKind::FluidicMuscle { .. } => "Fluidic muscle",
            ComponentKind::VacuumGenerator { .. } => "Vacuum generator",
            ComponentKind::SuctionCup { .. } => "Suction cup",
            ComponentKind::VacuumSwitch { .. } => "Vacuum switch",
            ComponentKind::Orifice { nozzle, .. } => {
                if *nozzle {
                    "Nozzle"
                } else {
                    "Orifice"
                }
            }
            ComponentKind::ShutOffValve { .. } => "Shut-off valve",
            ComponentKind::DoubleFlowControl { .. } => "Double one-way flow control",
            ComponentKind::PressureControlValve { opening, .. } => {
                if *opening {
                    "Pressure control valve, opening"
                } else {
                    "Pressure control valve, closing"
                }
            }
            ComponentKind::PressureRegulator { service_unit, .. } => {
                if *service_unit {
                    "Air service unit"
                } else {
                    "Pressure regulator"
                }
            }
            ComponentKind::PressureReliefValve { .. } => "Pressure relief valve",
            ComponentKind::TimeDelayValve { .. } => "Time-delay valve",
            ComponentKind::QuickExhaustValve => "Quick-exhaust valve",
            ComponentKind::Silencer => "Silencer",
            ComponentKind::Plug => "Blanking plug",
            ComponentKind::FlowMeter => "Flow meter",
            ComponentKind::SemiRotaryActuator { .. } => "Semi-rotary actuator",
            ComponentKind::AirMotor { .. } => "Motor",
            ComponentKind::ShuttleValve => "Shuttle valve",
            ComponentKind::TwoPressureValve => "Two-pressure valve",
            ComponentKind::PressureGauge => "Pressure gauge",
            ComponentKind::Junction => "Junction",
            ComponentKind::Reservoir { .. } => "Air reservoir",
            ComponentKind::Tube { .. } => "Tube",
            ComponentKind::ElectricSupply => "+24 V",
            ComponentKind::ElectricGround => "0 V",
            ComponentKind::Contact { operation, .. } => operation.label(),
            ComponentKind::PressureSwitch { .. } => "Pressure switch",
            ComponentKind::RelayCoil {
                on_delay_s,
                off_delay_s,
            } => {
                if *on_delay_s > 0.0 || *off_delay_s > 0.0 {
                    "Timer relay"
                } else {
                    "Relay"
                }
            }
            ComponentKind::CounterCoil { .. } => "Counter",
            ComponentKind::AnalogSetpoint { .. } => "Setpoint",
            ComponentKind::AnalogPressureSensor { .. } => "Analog pressure sensor",
            ComponentKind::AnalogPositionSensor { .. } => "Analog position sensor",
            ComponentKind::AnalogFlowSensor { .. } => "Analog flow sensor",
            ComponentKind::Controller { .. } => "PID controller",
            ComponentKind::TwoPointController { .. } => "Two-point controller",
            ComponentKind::ThreePointController { .. } => "Three-point controller",
            ComponentKind::AnalogSum { .. } => "Summing point",
            ComponentKind::AnalogScale { .. } => "Gain and limiter",
            ComponentKind::AnalogRateLimiter { .. } => "Rate limiter",
            ComponentKind::AnalogLag { .. } => "Lag (PT1)",
            ComponentKind::AnalogComparator { .. } => "Analog comparator",
            ComponentKind::SolenoidCoil => "Valve solenoid",
            ComponentKind::Lamp => "Indicator lamp",
        }
    }

    /// Prefix for automatic labels (`1V1`-style numbering is a later milestone).
    pub fn label_prefix(&self) -> &'static str {
        match self {
            ComponentKind::AirSupply { .. } => "P",
            ComponentKind::Valve(_)
            | ComponentKind::OneWayFlowControl { .. }
            | ComponentKind::Throttle { .. }
            | ComponentKind::CheckValve { .. }
            | ComponentKind::PilotedCheckValve { .. }
            | ComponentKind::PressureRegulator { .. }
            | ComponentKind::PressureReliefValve { .. }
            | ComponentKind::TimeDelayValve { .. }
            | ComponentKind::QuickExhaustValve
            | ComponentKind::Orifice { .. }
            | ComponentKind::ShutOffValve { .. }
            | ComponentKind::DoubleFlowControl { .. }
            | ComponentKind::PressureControlValve { .. }
            | ComponentKind::VacuumGenerator { .. }
            | ComponentKind::TwoHandBlock { .. }
            | ComponentKind::StepperModule { .. }
            | ComponentKind::PneumaticCounter { .. }
            | ComponentKind::LogicGroup { .. }
            | ComponentKind::StepSequencer { .. }
            | ComponentKind::ProportionalValve { .. }
            | ComponentKind::ProportionalRegulator { .. }
            | ComponentKind::ShuttleValve
            | ComponentKind::TwoPressureValve => "V",
            ComponentKind::TandemCylinder { .. } | ComponentKind::ValveDrive { .. } => "A",
            ComponentKind::Drain { .. } => "",
            ComponentKind::MultiPositionCylinder { .. }
            | ComponentKind::FluidicMuscle { .. }
            | ComponentKind::SuctionCup { .. } => "A",
            ComponentKind::VacuumSwitch { .. } => "B",
            ComponentKind::SemiRotaryActuator { .. } | ComponentKind::AirMotor { .. } => "A",
            ComponentKind::Silencer
            | ComponentKind::Plug
            | ComponentKind::Conditioner { .. }
            | ComponentKind::Manifold { .. }
            | ComponentKind::Tank => "",
            ComponentKind::PowerUnit { .. } | ComponentKind::HydraulicPump { .. } => "P",
            ComponentKind::Accumulator { .. } => "Z",
            ComponentKind::FlowControlValve { .. }
            | ComponentKind::CounterbalanceValve { .. }
            | ComponentKind::PilotRelief { .. } => "V",
            ComponentKind::AirOilTank { .. } => "Z",
            ComponentKind::PressureIntensifier { .. } => "A",
            ComponentKind::FlowMeter => "F",
            ComponentKind::SingleActingCylinder { .. }
            | ComponentKind::DoubleActingCylinder { .. } => "A",
            ComponentKind::PressureGauge => "G",
            ComponentKind::Junction
            | ComponentKind::Tube { .. }
            | ComponentKind::ElectricSupply
            | ComponentKind::ElectricGround => "",
            ComponentKind::Reservoir { .. } => "Z",
            ComponentKind::Contact {
                operation: ContactOperation::Proximity { .. },
                ..
            } => "B",
            ComponentKind::Contact { .. } => "S",
            ComponentKind::PressureSwitch { .. } => "B",
            ComponentKind::RelayCoil { .. } | ComponentKind::CounterCoil { .. } => "K",
            ComponentKind::AnalogSetpoint { .. } => "W",
            ComponentKind::AnalogPressureSensor { .. }
            | ComponentKind::AnalogPositionSensor { .. }
            | ComponentKind::AnalogFlowSensor { .. } => "B",
            ComponentKind::Controller { .. }
            | ComponentKind::TwoPointController { .. }
            | ComponentKind::ThreePointController { .. }
            | ComponentKind::AnalogSum { .. }
            | ComponentKind::AnalogScale { .. }
            | ComponentKind::AnalogRateLimiter { .. }
            | ComponentKind::AnalogLag { .. } => "N",
            ComponentKind::AnalogComparator { .. } => "K",
            ComponentKind::SolenoidCoil => "Y",
            ComponentKind::Lamp => "H",
        }
    }

    /// Whether this is part of the electrical control circuit.
    pub fn is_electrical(&self) -> bool {
        matches!(
            self,
            ComponentKind::ElectricSupply
                | ComponentKind::ElectricGround
                | ComponentKind::Contact { .. }
                | ComponentKind::PressureSwitch { .. }
                | ComponentKind::VacuumSwitch { .. }
                | ComponentKind::RelayCoil { .. }
                | ComponentKind::CounterCoil { .. }
                | ComponentKind::AnalogComparator { .. }
                | ComponentKind::TwoPointController { .. }
                | ComponentKind::ThreePointController { .. }
                | ComponentKind::SolenoidCoil
                | ComponentKind::Lamp
        )
    }

    /// Stroke and marks of a cylinder.
    pub fn cylinder_marks(&self) -> Option<(f64, &[Mark])> {
        match self {
            ComponentKind::SingleActingCylinder {
                stroke_mm, marks, ..
            }
            | ComponentKind::DoubleActingCylinder {
                stroke_mm, marks, ..
            }
            | ComponentKind::TandemCylinder {
                stroke_mm, marks, ..
            }
            | ComponentKind::ValveDrive {
                stroke_mm, marks, ..
            } => Some((*stroke_mm, marks)),
            _ => None,
        }
    }

    /// Port layout before rotation. Indices are stable: lines refer to ports by index.
    pub fn ports(&self) -> Vec<PortDef> {
        use PortRole::{Analog, Electric, Exhaust, Gauge, Junction, Pilot, Supply, Working};
        match self {
            ComponentKind::AirSupply { .. } => vec![port("1", 0.0, -20.0, Supply)],
            ComponentKind::Valve(v) => v.ports(),
            ComponentKind::SingleActingCylinder { spring_extends, .. } => {
                if *spring_extends {
                    vec![port("B", 30.0, 20.0, Working)]
                } else {
                    vec![port("A", -30.0, 20.0, Working)]
                }
            }
            ComponentKind::LogicGroup { .. } => vec![
                port("1", -40.0, 20.0, Pilot),
                port("1", 0.0, 20.0, Pilot),
                port("1", 40.0, 20.0, Pilot),
                port("2", 0.0, -20.0, Working),
            ],
            ComponentKind::StepSequencer { steps } => {
                let n = usize::from(sequencer_steps(*steps));
                let mut v = vec![
                    port("P", -60.0, 20.0, Supply),
                    port("St", -80.0, 0.0, Pilot),
                    port("L", -80.0, 10.0, Pilot),
                ];
                for i in 0..n {
                    let x = -40.0 + 30.0 * i as f32;
                    v.push(port(
                        STEP_OUT.get(i).copied().unwrap_or(""),
                        x,
                        -20.0,
                        Working,
                    ));
                    v.push(port(
                        STEP_ACK.get(i).copied().unwrap_or(""),
                        x + 10.0,
                        20.0,
                        Pilot,
                    ));
                }
                v
            }
            ComponentKind::Drain { .. } => vec![port("1", 0.0, -10.0, Working)],
            ComponentKind::TandemCylinder { .. } => vec![
                port("A1", -50.0, 20.0, Working),
                port("B1", -10.0, 20.0, Working),
                port("A2", 10.0, 20.0, Working),
                port("B2", 50.0, 20.0, Working),
            ],
            ComponentKind::ValveDrive { valve, .. } => valve
                .ports()
                .into_iter()
                .enumerate()
                .filter(|(i, _)| *i != 1 && *i != 3)
                .map(|(_, p)| PortDef {
                    offset: p.offset.add(VALVE_DRIVE_VALVE),
                    ..p
                })
                .collect(),
            ComponentKind::MultiPositionCylinder { .. } => vec![
                port("A1", -50.0, 20.0, Working),
                port("B1", -10.0, 20.0, Working),
                port("A2", 10.0, 20.0, Working),
                port("B2", 50.0, 20.0, Working),
            ],
            ComponentKind::FluidicMuscle { .. } => vec![port("1", -40.0, 0.0, Working)],
            ComponentKind::VacuumGenerator { .. } => vec![
                port("1", -30.0, 0.0, Supply),
                port("3", 30.0, 0.0, Exhaust),
                port("V", 0.0, 20.0, Working),
            ],
            ComponentKind::SuctionCup { .. } => vec![port("1", 0.0, -20.0, Working)],
            ComponentKind::Orifice { .. }
            | ComponentKind::ShutOffValve { .. }
            | ComponentKind::PressureControlValve { .. } => vec![
                port("1", 0.0, 30.0, Working),
                port("2", 0.0, -30.0, Working),
            ],
            ComponentKind::DoubleFlowControl { .. } => vec![
                port("1", 0.0, 40.0, Working),
                port("2", 0.0, -40.0, Working),
            ],
            ComponentKind::DoubleActingCylinder { .. } => vec![
                port("A", -30.0, 20.0, Working),
                port("B", 30.0, 20.0, Working),
            ],
            ComponentKind::OneWayFlowControl { .. }
            | ComponentKind::Throttle { .. }
            | ComponentKind::CheckValve { .. }
            | ComponentKind::FlowMeter => vec![
                port("1", 0.0, 30.0, Working),
                port("2", 0.0, -30.0, Working),
            ],
            ComponentKind::PilotedCheckValve { .. } => vec![
                port("1", 0.0, 30.0, Working),
                port("2", 0.0, -30.0, Working),
                port("21", -30.0, 0.0, Pilot),
            ],
            ComponentKind::PressureRegulator { .. } => {
                vec![port("1", 0.0, 30.0, Supply), port("2", 0.0, -30.0, Working)]
            }
            ComponentKind::PressureReliefValve { .. } => vec![port("1", 0.0, 30.0, Working)],
            ComponentKind::TimeDelayValve { .. } => vec![
                port("1", 10.0, 20.0, Supply),
                port("2", 10.0, -20.0, Working),
                port("3", 20.0, 20.0, Exhaust),
                port("12", -60.0, 0.0, Pilot),
            ],
            ComponentKind::QuickExhaustValve => vec![
                port("1", 0.0, 30.0, Working),
                port("2", 0.0, -30.0, Working),
                port("3", 30.0, 0.0, Exhaust),
            ],
            ComponentKind::Silencer | ComponentKind::Plug => vec![port("", 0.0, -10.0, Working)],
            ComponentKind::Conditioner { .. } => {
                vec![port("1", 0.0, 30.0, Supply), port("2", 0.0, -30.0, Working)]
            }
            ComponentKind::PowerUnit { .. } => vec![
                port("P", -10.0, -30.0, Supply),
                port("T", 10.0, -30.0, Exhaust),
            ],
            ComponentKind::HydraulicPump { .. } => vec![port("P", 0.0, -20.0, Supply)],
            // Drawn in the line down from the cylinder: load side 1 on top.
            ComponentKind::CounterbalanceValve { .. } => vec![
                port("1", 0.0, -30.0, Working),
                port("2", 0.0, 30.0, Working),
                port("X", -30.0, 0.0, Pilot),
            ],
            ComponentKind::PilotRelief { .. } => {
                vec![port("P", 0.0, 30.0, Working), port("X", -30.0, 0.0, Pilot)]
            }
            ComponentKind::AirOilTank { .. } => vec![
                port("1", 0.0, -30.0, Working),
                port("2", 0.0, 30.0, Working),
            ],
            // Air into the left end cap, oil out of the right one.
            ComponentKind::PressureIntensifier { .. } => vec![
                port("1", -50.0, 0.0, Working),
                port("2", 54.0, 0.0, Working),
            ],
            ComponentKind::Tank => vec![port("T", 0.0, -20.0, Working)],
            ComponentKind::Accumulator { .. } => vec![port("1", 0.0, 30.0, Working)],
            ComponentKind::FlowControlValve { .. } => vec![
                port("1", 0.0, 30.0, Working),
                port("2", 0.0, -30.0, Working),
            ],
            ComponentKind::Manifold { outlets } => {
                const NAMES: [&str; 8] = ["2", "3", "4", "5", "6", "7", "8", "9"];
                let n = (*outlets).clamp(2, 8) as usize;
                let mut v = vec![port("1", 0.0, 20.0, Supply)];
                for (i, name) in NAMES.iter().take(n).enumerate() {
                    let x = (i as f32 - (n as f32 - 1.0) / 2.0) * 20.0;
                    v.push(port(name, x, -20.0, Working));
                }
                v
            }
            ComponentKind::TwoHandBlock { .. } => vec![
                port("1", 0.0, 20.0, Supply),
                port("11", -40.0, 0.0, Pilot),
                port("12", 40.0, 0.0, Pilot),
                port("2", 0.0, -20.0, Working),
            ],
            ComponentKind::StepperModule { .. } => vec![
                port("P", 0.0, 20.0, Supply),
                port("Yn", -50.0, 0.0, Pilot),
                port("Zn", 50.0, 0.0, Pilot),
                port("X", 20.0, -20.0, Pilot),
                port("A", -20.0, -20.0, Working),
            ],
            ComponentKind::PneumaticCounter { .. } => vec![
                port("P", 0.0, 20.0, Supply),
                port("Z", -40.0, 0.0, Pilot),
                port("Y", 40.0, 0.0, Pilot),
                port("A", 0.0, -20.0, Working),
            ],
            ComponentKind::ProportionalValve { .. } => vec![
                port("1", 20.0, 20.0, Supply),
                port("2", 30.0, -20.0, Working),
                port("3", 30.0, 20.0, Exhaust),
                port("4", 10.0, -20.0, Working),
                port("5", 10.0, 20.0, Exhaust),
                port("U", PROPORTIONAL_U.x, PROPORTIONAL_U.y, Analog),
            ],
            ComponentKind::ProportionalRegulator { .. } => {
                vec![
                    port("1", 0.0, 30.0, Supply),
                    port("2", 0.0, -30.0, Working),
                    port("U", -30.0, 0.0, Analog),
                ]
            }
            ComponentKind::SemiRotaryActuator { .. } | ComponentKind::AirMotor { .. } => vec![
                port("A", -20.0, 30.0, Working),
                port("B", 20.0, 30.0, Working),
            ],
            ComponentKind::ShuttleValve | ComponentKind::TwoPressureValve => vec![
                port("1", -30.0, 0.0, Pilot),
                port("1", 30.0, 0.0, Pilot),
                port("2", 0.0, -20.0, Working),
            ],
            ComponentKind::PressureGauge => vec![port("", 0.0, 20.0, Gauge)],
            ComponentKind::Junction => vec![port("", 0.0, 0.0, Junction)],
            ComponentKind::Reservoir { .. } => vec![
                port("1", 0.0, 20.0, Working),
                port("2", 0.0, -20.0, Working),
            ],
            ComponentKind::Tube { .. } => vec![
                port("1", 0.0, 30.0, Working),
                port("2", 0.0, -30.0, Working),
            ],
            ComponentKind::ElectricSupply => vec![port("+", 0.0, 10.0, Electric)],
            ComponentKind::ElectricGround => vec![port("0V", 0.0, -10.0, Electric)],
            ComponentKind::Contact {
                normally_closed, ..
            }
            | ComponentKind::PressureSwitch {
                normally_closed, ..
            }
            | ComponentKind::VacuumSwitch {
                normally_closed, ..
            } => {
                let (a, b) = if *normally_closed {
                    ("11", "12")
                } else {
                    ("13", "14")
                };
                let mut v = vec![port(a, 0.0, -20.0, Electric), port(b, 0.0, 20.0, Electric)];
                if matches!(
                    self,
                    ComponentKind::PressureSwitch { .. } | ComponentKind::VacuumSwitch { .. }
                ) {
                    v.push(port("P", -40.0, 0.0, Gauge));
                }
                v
            }
            ComponentKind::RelayCoil { .. } | ComponentKind::SolenoidCoil => vec![
                port("A1", 0.0, -20.0, Electric),
                port("A2", 0.0, 20.0, Electric),
            ],
            ComponentKind::AnalogSetpoint { .. } | ComponentKind::AnalogPositionSensor { .. } => {
                vec![port("U", 20.0, 0.0, Analog)]
            }
            ComponentKind::AnalogPressureSensor { .. } => {
                vec![port("P", 0.0, 20.0, Gauge), port("U", 20.0, 0.0, Analog)]
            }
            ComponentKind::AnalogFlowSensor { .. } => vec![
                port("1", 0.0, 30.0, Working),
                port("2", 0.0, -30.0, Working),
                port("U", 20.0, 0.0, Analog),
            ],
            ComponentKind::Controller { .. } => vec![
                port("W", -30.0, -10.0, Analog),
                port("X", -30.0, 10.0, Analog),
                port("Y", 30.0, 0.0, Analog),
            ],
            ComponentKind::TwoPointController { .. } => vec![
                port("13", 0.0, -20.0, Electric),
                port("14", 0.0, 20.0, Electric),
                port("W", -40.0, -10.0, Analog),
                port("X", -40.0, 10.0, Analog),
            ],
            ComponentKind::ThreePointController { .. } => vec![
                port("13", 0.0, -20.0, Electric),
                port("14", 0.0, 20.0, Electric),
                port("23", 20.0, -20.0, Electric),
                port("24", 20.0, 20.0, Electric),
                port("W", -40.0, -10.0, Analog),
                port("X", -40.0, 10.0, Analog),
            ],
            ComponentKind::AnalogSum { .. } => vec![
                port("A", -30.0, -10.0, Analog),
                port("B", -30.0, 10.0, Analog),
                port("Y", 30.0, 0.0, Analog),
            ],
            ComponentKind::AnalogScale { .. }
            | ComponentKind::AnalogRateLimiter { .. }
            | ComponentKind::AnalogLag { .. } => {
                vec![port("U", -30.0, 0.0, Analog), port("Y", 30.0, 0.0, Analog)]
            }
            ComponentKind::AnalogComparator {
                normally_closed, ..
            } => {
                let (a, b) = if *normally_closed {
                    ("11", "12")
                } else {
                    ("13", "14")
                };
                vec![
                    port(a, 0.0, -20.0, Electric),
                    port(b, 0.0, 20.0, Electric),
                    port("U", -40.0, 0.0, Analog),
                ]
            }
            ComponentKind::CounterCoil { .. } => vec![
                port("A1", 0.0, -20.0, Electric),
                port("A2", 0.0, 20.0, Electric),
                port("R1", 30.0, -20.0, Electric),
                port("R2", 30.0, 20.0, Electric),
            ],
            ComponentKind::Lamp => vec![
                port("X1", 0.0, -20.0, Electric),
                port("X2", 0.0, 20.0, Electric),
            ],
        }
    }

    /// Check parameters from a file, the UI or an agent. Returns the first bad field.
    pub fn validate(&self) -> Result<(), ModelError> {
        match self {
            ComponentKind::AirSupply {
                pressure_bar,
                flow_l_min,
            } => {
                range("pressure_bar", *pressure_bar, 0.0, 16.0)?;
                range("flow_l_min", *flow_l_min, 1.0, 100_000.0)
            }
            ComponentKind::CheckValve { crack_bar } => range("crack_bar", *crack_bar, 0.0, 10.0),
            ComponentKind::PilotedCheckValve {
                crack_bar,
                pilot_bar,
                ..
            } => {
                range("crack_bar", *crack_bar, 0.0, 10.0)?;
                range("pilot_bar", *pilot_bar, 0.2, 400.0)
            }
            ComponentKind::PressureRegulator { set_bar, .. }
            | ComponentKind::PressureReliefValve { set_bar } => {
                range("set_bar", *set_bar, 0.0, 700.0)
            }
            ComponentKind::TimeDelayValve { opening_pct, .. } => {
                range("opening_pct", *opening_pct, 0.0, 100.0)
            }
            ComponentKind::MultiPositionCylinder {
                bore_mm,
                stroke1_mm,
                stroke2_mm,
                load_kg,
            } => {
                range("bore_mm", *bore_mm, 2.0, 500.0)?;
                range("stroke1_mm", *stroke1_mm, 1.0, 3000.0)?;
                range("stroke2_mm", *stroke2_mm, 1.0, 3000.0)?;
                range("load_kg", *load_kg, 0.0, 10_000.0)
            }
            ComponentKind::FluidicMuscle {
                diameter_mm,
                length_mm,
                load_kg,
            } => {
                range("diameter_mm", *diameter_mm, 5.0, 100.0)?;
                range("length_mm", *length_mm, 20.0, 10_000.0)?;
                range("load_kg", *load_kg, 0.0, 10_000.0)
            }
            ComponentKind::VacuumGenerator { max_vacuum_bar } => {
                range("max_vacuum_bar", *max_vacuum_bar, 0.05, 0.99)
            }
            ComponentKind::SuctionCup {
                diameter_mm,
                load_kg,
            } => {
                range("diameter_mm", *diameter_mm, 2.0, 500.0)?;
                range("load_kg", *load_kg, 0.0, 10_000.0)
            }
            ComponentKind::VacuumSwitch { threshold_bar, .. } => {
                range("threshold_bar", *threshold_bar, 0.01, 0.99)
            }
            ComponentKind::Orifice { diameter_mm, .. } => {
                range("diameter_mm", *diameter_mm, 0.05, 50.0)
            }
            ComponentKind::DoubleFlowControl {
                opening_12_pct,
                opening_21_pct,
            } => {
                range("opening_12_pct", *opening_12_pct, 0.0, 100.0)?;
                range("opening_21_pct", *opening_21_pct, 0.0, 100.0)
            }
            ComponentKind::PressureControlValve { set_bar, .. } => {
                range("set_bar", *set_bar, 0.0, 700.0)
            }
            ComponentKind::ShutOffValve { .. }
            | ComponentKind::Conditioner { .. }
            | ComponentKind::Tank => Ok(()),
            ComponentKind::PowerUnit {
                flow_l_min,
                max_bar,
            } => {
                range("flow_l_min", *flow_l_min, 0.1, 5000.0)?;
                range("max_bar", *max_bar, 1.0, 700.0)
            }
            ComponentKind::HydraulicPump {
                flow_l_min,
                displacement_pct,
                compensator_bar,
                ..
            } => {
                range("flow_l_min", *flow_l_min, 0.1, 5000.0)?;
                range("displacement_pct", *displacement_pct, 0.0, 100.0)?;
                if *compensator_bar != 0.0 {
                    range("compensator_bar", *compensator_bar, 5.0, 700.0)?;
                }
                Ok(())
            }
            ComponentKind::CounterbalanceValve {
                set_bar,
                pilot_ratio,
            } => {
                range("set_bar", *set_bar, 1.0, 700.0)?;
                range("pilot_ratio", *pilot_ratio, 0.5, 20.0)
            }
            ComponentKind::PilotRelief { set_bar } => range("set_bar", *set_bar, 5.0, 700.0),
            ComponentKind::AirOilTank { volume_l } => range("volume_l", *volume_l, 0.01, 1000.0),
            ComponentKind::PressureIntensifier {
                ratio,
                air_bore_mm,
                stroke_mm,
            } => {
                range("ratio", *ratio, 1.5, 50.0)?;
                range("air_bore_mm", *air_bore_mm, 10.0, 500.0)?;
                range("stroke_mm", *stroke_mm, 5.0, 1000.0)
            }
            ComponentKind::Accumulator {
                volume_l,
                precharge_bar,
            } => {
                range("volume_l", *volume_l, 0.01, 1000.0)?;
                range("precharge_bar", *precharge_bar, 1.0, 400.0)
            }
            ComponentKind::FlowControlValve { flow_l_min, .. } => {
                range("flow_l_min", *flow_l_min, 0.01, 5000.0)
            }
            ComponentKind::Manifold { outlets } => range("outlets", f64::from(*outlets), 2.0, 8.0),
            ComponentKind::TwoHandBlock { window_s } => range("window_s", *window_s, 0.05, 10.0),
            ComponentKind::StepperModule { .. } => Ok(()),
            ComponentKind::PneumaticCounter { preset } => {
                range("preset", f64::from(*preset), 1.0, 9999.0)
            }
            ComponentKind::LogicGroup { .. } | ComponentKind::Drain { .. } => Ok(()),
            ComponentKind::StepSequencer { steps } => range(
                "steps",
                f64::from(*steps),
                2.0,
                f64::from(MAX_SEQUENCER_STEPS),
            ),
            ComponentKind::TandemCylinder {
                bore_mm,
                rod_mm,
                stroke_mm,
                load_kg,
                marks,
                options,
            } => {
                cylinder(*bore_mm, *rod_mm, *stroke_mm, *load_kg)?;
                options.validate(*stroke_mm)?;
                validate_marks(marks, *stroke_mm)
            }
            ComponentKind::ValveDrive {
                bore_mm,
                stroke_mm,
                load_kg,
                marks,
                valve,
            } => {
                cylinder(*bore_mm, 1.0, *stroke_mm, *load_kg)?;
                validate_marks(marks, *stroke_mm)?;
                valve.validate()?;
                if matches!(valve.ways, Ways::W52 | Ways::W53) {
                    Ok(())
                } else {
                    Err(ModelError::InvalidValue {
                        field: "valve",
                        reason: "the mounted valve is a 5/2 or 5/3-way valve".into(),
                    })
                }
            }
            ComponentKind::ProportionalValve {
                command_pct,
                flow_l_min,
            } => {
                range("command_pct", *command_pct, -100.0, 100.0)?;
                range("flow_l_min", *flow_l_min, 1.0, 50_000.0)
            }
            ComponentKind::ProportionalRegulator { command_v } => {
                range("command_v", *command_v, 0.0, 10.0)
            }
            ComponentKind::SemiRotaryActuator {
                swing_deg,
                displacement_cm3,
                inertia_kgcm2,
            } => {
                range("swing_deg", *swing_deg, 10.0, 360.0)?;
                range("displacement_cm3", *displacement_cm3, 0.1, 100_000.0)?;
                range("inertia_kgcm2", *inertia_kgcm2, 0.0, 1.0e7)
            }
            ComponentKind::AirMotor {
                displacement_cm3,
                load_nm,
            } => {
                range("displacement_cm3", *displacement_cm3, 0.1, 100_000.0)?;
                range("load_nm", *load_nm, 0.0, 100_000.0)
            }
            ComponentKind::Valve(v) => v.validate(),
            ComponentKind::SingleActingCylinder {
                bore_mm,
                rod_mm,
                stroke_mm,
                load_kg,
                spring_n,
                marks,
                options,
                ..
            } => {
                cylinder(*bore_mm, *rod_mm, *stroke_mm, *load_kg)?;
                validate_marks(marks, *stroke_mm)?;
                options.validate(*stroke_mm)?;
                range("spring_n", *spring_n, 0.0, 10_000.0)
            }
            ComponentKind::DoubleActingCylinder {
                bore_mm,
                rod_mm,
                stroke_mm,
                load_kg,
                marks,
                options,
                ..
            } => {
                cylinder(*bore_mm, *rod_mm, *stroke_mm, *load_kg)?;
                validate_marks(marks, *stroke_mm)?;
                options.validate(*stroke_mm)
            }
            ComponentKind::OneWayFlowControl { opening_pct }
            | ComponentKind::Throttle { opening_pct } => {
                range("opening_pct", *opening_pct, 0.0, 100.0)
            }
            ComponentKind::Reservoir { volume_l } => range("volume_l", *volume_l, 0.001, 10_000.0),
            ComponentKind::Tube {
                length_m,
                inner_diameter_mm,
            } => {
                range("length_m", *length_m, 0.01, 1000.0)?;
                range("inner_diameter_mm", *inner_diameter_mm, 0.1, 100.0)
            }
            ComponentKind::Contact { operation, .. } => operation.validate(),
            ComponentKind::PressureSwitch { threshold_bar, .. } => {
                range("threshold_bar", *threshold_bar, 0.05, 700.0)
            }
            ComponentKind::RelayCoil {
                on_delay_s,
                off_delay_s,
            } => {
                range("on_delay_s", *on_delay_s, 0.0, 3600.0)?;
                range("off_delay_s", *off_delay_s, 0.0, 3600.0)
            }
            ComponentKind::AnalogSetpoint { volts } => {
                range("volts", *volts, -MAX_VOLTS, MAX_VOLTS)
            }
            ComponentKind::AnalogPressureSensor { range_bar } => {
                range("range_bar", *range_bar, 0.1, 700.0)
            }
            ComponentKind::AnalogFlowSensor { range_l_min } => {
                range("range_l_min", *range_l_min, 1.0, 100_000.0)
            }
            ComponentKind::AnalogPositionSensor { cylinder } => {
                if cylinder.chars().count() > MAX_MARK_LABEL {
                    Err(ModelError::InvalidValue {
                        field: "cylinder",
                        reason: "labels are at most 16 characters".into(),
                    })
                } else {
                    Ok(())
                }
            }
            ComponentKind::Controller {
                kp,
                ki,
                kd,
                out_min_v,
                out_max_v,
                setpoint_weight,
                d_filter_s,
            } => {
                range("kp", *kp, 0.0, 1000.0)?;
                range("ki", *ki, 0.0, 1000.0)?;
                range("kd", *kd, 0.0, 100.0)?;
                range("setpoint_weight", *setpoint_weight, 0.0, 1.0)?;
                range("d_filter_s", *d_filter_s, 0.0, 10.0)?;
                range("out_min_v", *out_min_v, -MAX_VOLTS, MAX_VOLTS)?;
                range("out_max_v", *out_max_v, *out_min_v, MAX_VOLTS)
            }
            ComponentKind::TwoPointController { hysteresis_v } => {
                range("hysteresis_v", *hysteresis_v, 0.0, MAX_VOLTS)
            }
            ComponentKind::ThreePointController {
                deadband_v,
                hysteresis_v,
            } => {
                range("deadband_v", *deadband_v, 0.0, MAX_VOLTS)?;
                range("hysteresis_v", *hysteresis_v, 0.0, *deadband_v)
            }
            ComponentKind::AnalogSum {
                gain_a,
                gain_b,
                offset_v,
            } => {
                range("gain_a", *gain_a, -100.0, 100.0)?;
                range("gain_b", *gain_b, -100.0, 100.0)?;
                range("offset_v", *offset_v, -MAX_VOLTS, MAX_VOLTS)
            }
            ComponentKind::AnalogScale {
                gain,
                offset_v,
                min_v,
                max_v,
            } => {
                range("gain", *gain, -100.0, 100.0)?;
                range("offset_v", *offset_v, -MAX_VOLTS, MAX_VOLTS)?;
                range("min_v", *min_v, -MAX_VOLTS, MAX_VOLTS)?;
                range("max_v", *max_v, *min_v, MAX_VOLTS)
            }
            ComponentKind::AnalogRateLimiter { rate_v_s } => {
                range("rate_v_s", *rate_v_s, 0.001, 1000.0)
            }
            ComponentKind::AnalogLag { time_s } => range("time_s", *time_s, 0.0, 3600.0),
            ComponentKind::AnalogComparator { threshold_v, .. } => {
                range("threshold_v", *threshold_v, -MAX_VOLTS, MAX_VOLTS)
            }
            ComponentKind::CounterCoil { preset } => {
                range("preset", f64::from(*preset), 1.0, 9999.0)
            }
            ComponentKind::QuickExhaustValve
            | ComponentKind::Silencer
            | ComponentKind::Plug
            | ComponentKind::FlowMeter
            | ComponentKind::ShuttleValve
            | ComponentKind::TwoPressureValve
            | ComponentKind::PressureGauge
            | ComponentKind::Junction
            | ComponentKind::ElectricSupply
            | ComponentKind::ElectricGround
            | ComponentKind::SolenoidCoil
            | ComponentKind::Lamp => Ok(()),
        }
    }
}

fn range(field: &'static str, v: f64, lo: f64, hi: f64) -> Result<(), ModelError> {
    if v.is_finite() && v >= lo && v <= hi {
        Ok(())
    } else {
        Err(ModelError::InvalidValue {
            field,
            reason: format!("{v} is outside {lo}..={hi}"),
        })
    }
}

fn validate_marks(marks: &[Mark], stroke_mm: f64) -> Result<(), ModelError> {
    if marks.len() > MAX_MARKS {
        return Err(ModelError::InvalidValue {
            field: "marks",
            reason: format!("at most {MAX_MARKS} marks per cylinder"),
        });
    }
    for m in marks {
        if m.label.chars().count() > MAX_MARK_LABEL {
            return Err(ModelError::InvalidValue {
                field: "marks",
                reason: "mark labels are at most 16 characters".into(),
            });
        }
        range("position_mm", m.position_mm, 0.0, stroke_mm)?;
    }
    Ok(())
}

fn cylinder(bore_mm: f64, rod_mm: f64, stroke_mm: f64, load_kg: f64) -> Result<(), ModelError> {
    range("bore_mm", bore_mm, 2.0, 500.0)?;
    if !(rod_mm.is_finite() && rod_mm >= 1.0 && rod_mm <= bore_mm - 1.0) {
        return Err(ModelError::InvalidValue {
            field: "rod_mm",
            reason: format!("{rod_mm} must be at least 1 and smaller than the bore"),
        });
    }
    range("stroke_mm", stroke_mm, 1.0, 3000.0)?;
    range("load_kg", load_kg, 0.0, 10_000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_categories_are_contiguous_and_known() {
        let lib = ComponentKind::library();
        let mut seen: Vec<&str> = Vec::new();
        for e in &lib {
            assert!(LIBRARY_CATEGORIES.contains(&e.category), "{}", e.category);
            if seen.last() != Some(&e.category) {
                assert!(!seen.contains(&e.category), "{} appears twice", e.category);
                seen.push(e.category);
            }
        }
    }

    #[test]
    fn hydraulic_library_is_valid_and_grouped() {
        let lib = ComponentKind::hydraulic_library();
        let mut seen: Vec<&str> = Vec::new();
        for e in &lib {
            assert_eq!(e.kind.validate(), Ok(()), "{}", e.name);
            if seen.last() != Some(&e.category) {
                assert!(!seen.contains(&e.category), "{} twice", e.category);
                seen.push(e.category);
            }
        }
        assert!(
            lib.iter()
                .any(|e| matches!(e.kind, ComponentKind::PowerUnit { .. }))
        );
        assert!(lib.iter().any(|e| e.category == "Electrical"));
        assert!(lib.iter().any(|e| e.category == "Analog"));
    }

    #[test]
    fn control_library_is_the_same_for_both_media() {
        use crate::Medium;
        let air = ComponentKind::control_library(Medium::Pneumatic);
        let oil = ComponentKind::control_library(Medium::Hydraulic);
        let names = |l: &[LibraryEntry]| l.iter().map(|e| e.name).collect::<Vec<_>>();
        assert_eq!(names(&air), names(&oil));
        assert!(air.iter().all(|e| is_control_category(e.category)));
        for e in &oil {
            assert_eq!(e.kind.validate(), Ok(()), "{}", e.name);
        }
        // Each medium's full list holds the control parts once, at the end.
        for medium in [Medium::Pneumatic, Medium::Hydraulic] {
            let full = ComponentKind::library_for(medium);
            let control: Vec<_> = full
                .iter()
                .filter(|e| is_control_category(e.category))
                .map(|e| e.name)
                .collect();
            assert_eq!(control, names(&air));
            let first = full
                .iter()
                .position(|e| is_control_category(e.category))
                .unwrap_or(0);
            assert!(
                full[first..]
                    .iter()
                    .all(|e| is_control_category(e.category))
            );
        }
        // Defaults that read the fluid follow the medium.
        let range = |l: &[LibraryEntry]| {
            l.iter().find_map(|e| match e.kind {
                ComponentKind::AnalogPressureSensor { range_bar } => Some(range_bar),
                _ => None,
            })
        };
        assert_eq!(range(&air), Some(10.0));
        assert_eq!(range(&oil), Some(100.0));
    }

    #[test]
    fn library_defaults_are_valid() {
        for entry in ComponentKind::library() {
            assert_eq!(entry.kind.validate(), Ok(()), "{}", entry.name);
            assert!(!entry.kind.ports().is_empty(), "{}", entry.name);
        }
    }

    #[test]
    fn working_ports_face_up_or_down_and_pilots_sideways() {
        let v = ComponentKind::Valve(ValveSpec::double_pilot(Ways::W52));
        let f: Vec<_> = v.ports().iter().map(|p| p.facing()).collect();
        assert_eq!(f[1], Point::new(0.0, -1.0), "2 faces up");
        assert_eq!(f[2], Point::new(0.0, 1.0), "3 faces down");
        assert_eq!(f[5], Point::new(-1.0, 0.0), "14 faces left");
        let c = ComponentKind::double_acting(100.0);
        assert_eq!(c.ports()[0].facing(), Point::new(0.0, 1.0), "A faces down");
    }

    #[test]
    fn live_fields_name_real_parameters() {
        let all = ComponentKind::library()
            .into_iter()
            .chain(ComponentKind::hydraulic_library())
            .chain(ComponentKind::air_over_oil_library());
        for entry in all {
            let json = serde_json::to_value(&entry.kind).unwrap_or_default();
            for field in entry.kind.live_fields() {
                let mut at = &json;
                for part in field.split('.') {
                    at = at.get(part).unwrap_or(&serde_json::Value::Null);
                }
                assert!(!at.is_null(), "{}: no {field}", entry.name);
            }
        }
    }

    #[test]
    fn hostile_parameters_are_rejected() {
        let mut marks_outside = ComponentKind::double_acting(100.0);
        if let ComponentKind::DoubleActingCylinder { marks, .. } = &mut marks_outside {
            marks.push(Mark {
                label: "a1".into(),
                position_mm: 150.0,
            });
        }
        let bad = [
            ComponentKind::AirSupply {
                pressure_bar: f64::NAN,
                flow_l_min: 1000.0,
            },
            ComponentKind::AirSupply {
                pressure_bar: -1.0,
                flow_l_min: 1000.0,
            },
            ComponentKind::cylinder(20.0, 25.0, 100.0, 1.0),
            ComponentKind::Throttle {
                opening_pct: f64::INFINITY,
            },
            marks_outside,
        ];
        for k in bad {
            assert!(k.validate().is_err(), "{k:?}");
        }
    }
}
