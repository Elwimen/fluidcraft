//! Built-in example circuits (original FluidCraft content), built through the same commands
//! the editor uses so they always match the current port layouts.

use crate::{
    Command, ComponentId, ComponentKind, ContactOperation, Document, Mark, Point, PortRef,
    ValveSpec, Ways, command::Outcome,
};

struct Builder {
    doc: Document,
}

impl Builder {
    fn new(title: &str) -> Self {
        let mut doc = Document::default();
        doc.title = title.into();
        Self { doc }
    }

    fn add(&mut self, kind: ComponentKind, x: f32, y: f32) -> ComponentId {
        match self.doc.apply(Command::AddComponent {
            kind,
            pos: Point::new(x, y),
            rotation: 0,
        }) {
            Ok(Outcome::Component(id)) => id,
            _ => ComponentId(0),
        }
    }

    fn add_rotated(&mut self, kind: ComponentKind, x: f32, y: f32, rotation: u8) -> ComponentId {
        match self.doc.apply(Command::AddComponent {
            kind,
            pos: Point::new(x, y),
            rotation,
        }) {
            Ok(Outcome::Component(id)) => id,
            _ => ComponentId(0),
        }
    }

    fn valve(&mut self, spec: ValveSpec, x: f32, y: f32) -> ComponentId {
        self.add(ComponentKind::Valve(spec), x, y)
    }

    fn label(&mut self, id: ComponentId, label: &str) {
        let _ = self.doc.apply(Command::SetLabel {
            id,
            label: label.into(),
        });
    }

    /// Port `i` of a component, on the sheet.
    fn at(&self, id: ComponentId, i: usize) -> Point {
        self.doc
            .component(id)
            .and_then(|c| c.port_position(i))
            .unwrap_or_default()
    }

    /// A line with explicit bends, to route it round other symbols.
    fn wire_via(&mut self, a: ComponentId, pa: usize, b: ComponentId, pb: usize, via: &[Point]) {
        if let Ok(Outcome::Line(id)) = self.doc.apply(Command::Connect {
            a: PortRef {
                component: a,
                port: pa,
            },
            b: PortRef {
                component: b,
                port: pb,
            },
        }) {
            let _ = self.doc.apply(Command::SetWaypoints {
                id,
                waypoints: via.to_vec(),
            });
        }
    }

    fn wire(&mut self, a: ComponentId, pa: usize, b: ComponentId, pb: usize) {
        let _ = self.doc.apply(Command::Connect {
            a: PortRef {
                component: a,
                port: pa,
            },
            b: PortRef {
                component: b,
                port: pb,
            },
        });
    }
}

fn single_acting() -> Document {
    let mut b = Builder::new("Direct control of a single-acting cylinder");
    let cyl = b.add(ComponentKind::single_acting(50.0), 230.0, 80.0);
    let valve = b.valve(ValveSpec::push_button(Ways::W32), 190.0, 180.0);
    let supply = b.add(ComponentKind::supply(6.0), 200.0, 260.0);
    b.wire(supply, 0, valve, 0);
    b.wire(valve, 1, cyl, 0);
    b.doc
}

fn double_acting_speed() -> Document {
    let mut b = Builder::new("Double-acting cylinder, lever valve, meter-out speed control");
    let cyl = b.add(ComponentKind::cylinder(25.0, 10.0, 100.0, 1.0), 300.0, 80.0);
    let flow_a = b.add(
        ComponentKind::OneWayFlowControl { opening_pct: 25.0 },
        270.0,
        160.0,
    );
    let flow_b = b.add(
        ComponentKind::OneWayFlowControl { opening_pct: 10.0 },
        330.0,
        160.0,
    );
    let valve = b.valve(ValveSpec::lever_detent(Ways::W52), 280.0, 260.0);
    let supply = b.add(ComponentKind::supply(6.0), 300.0, 340.0);
    let gauge = b.add(ComponentKind::PressureGauge, 380.0, 100.0);
    b.wire(supply, 0, valve, 0);
    b.wire(valve, 3, flow_a, 0); // 4 -> flow control A
    b.wire(flow_a, 1, cyl, 0);
    b.wire(valve, 1, flow_b, 0); // 2 -> flow control B
    b.wire(flow_b, 1, cyl, 1);
    b.wire(flow_b, 1, gauge, 0);
    b.doc
}

fn memory_valve() -> Document {
    let mut b = Builder::new("Indirect control: start and stop buttons with a memory valve");
    let cyl = b.add(ComponentKind::double_acting(100.0), 300.0, 60.0);
    let memory = b.valve(ValveSpec::double_pilot(Ways::W52), 290.0, 200.0);
    let start = b.valve(ValveSpec::push_button(Ways::W32), 130.0, 300.0);
    let stop = b.valve(ValveSpec::push_button(Ways::W32), 470.0, 300.0);
    let junction = b.add(ComponentKind::Junction, 310.0, 360.0);
    let supply = b.add(ComponentKind::supply(6.0), 310.0, 420.0);
    b.label(start, "Start");
    b.label(stop, "Stop");
    b.wire(supply, 0, junction, 0);
    b.wire(junction, 0, memory, 0);
    b.wire(junction, 0, start, 0);
    b.wire(junction, 0, stop, 0);
    b.wire(start, 1, memory, 5); // signal 14
    b.wire(stop, 1, memory, 6); // signal 12
    b.wire(memory, 3, cyl, 0); // 4 -> A
    b.wire(memory, 1, cyl, 1); // 2 -> B
    b.doc
}

fn and_or_logic() -> Document {
    let mut b = Builder::new("Two-hand safety start (AND) with an OR override");
    let cyl = b.add(ComponentKind::single_acting(50.0), 330.0, 60.0);
    let or = b.add(ComponentKind::ShuttleValve, 300.0, 140.0);
    let and = b.add(ComponentKind::TwoPressureValve, 200.0, 220.0);
    let left = b.valve(ValveSpec::push_button(Ways::W32), 110.0, 320.0);
    let right = b.valve(ValveSpec::push_button(Ways::W32), 270.0, 320.0);
    let jog = b.valve(ValveSpec::push_button(Ways::W32), 420.0, 320.0);
    let junction = b.add(ComponentKind::Junction, 280.0, 400.0);
    let supply = b.add(ComponentKind::supply(6.0), 280.0, 460.0);
    b.label(left, "Left hand");
    b.label(right, "Right hand");
    b.label(jog, "Setup");
    b.wire(supply, 0, junction, 0);
    for v in [left, right, jog] {
        b.wire(junction, 0, v, 0);
    }
    b.wire(left, 1, and, 0);
    b.wire(right, 1, and, 1);
    b.wire(and, 2, or, 0);
    b.wire(jog, 1, or, 1);
    b.wire(or, 2, cyl, 0);
    b.doc
}

/// Give a cylinder marks `<name>-` (retracted) and `<name>+` (extended).
fn with_end_marks(mut kind: ComponentKind, name: &str) -> ComponentKind {
    if let ComponentKind::DoubleActingCylinder {
        marks, stroke_mm, ..
    }
    | ComponentKind::SingleActingCylinder {
        marks, stroke_mm, ..
    } = &mut kind
    {
        *marks = vec![
            Mark {
                label: format!("{name}-"),
                position_mm: 0.0,
            },
            Mark {
                label: format!("{name}+"),
                position_mm: *stroke_mm,
            },
        ];
    }
    kind
}

/// Continuous back-and-forth: roller valves at both stroke ends switch a memory valve.
fn reciprocation() -> Document {
    let mut b = Builder::new("Automatic reciprocation with roller limit valves");
    let cyl = b.add(
        with_end_marks(ComponentKind::double_acting(100.0), "A1"),
        300.0,
        60.0,
    );
    let speed = b.add(
        ComponentKind::OneWayFlowControl { opening_pct: 15.0 },
        330.0,
        140.0,
    );
    let memory = b.valve(ValveSpec::double_pilot(Ways::W52), 290.0, 240.0);
    let back = b.valve(ValveSpec::roller(Ways::W32, "A1-"), 150.0, 330.0);
    let front = b.valve(ValveSpec::roller(Ways::W32, "A1+"), 480.0, 330.0);
    let start = b.valve(ValveSpec::lever_detent(Ways::W32), 150.0, 430.0);
    let junction = b.add(ComponentKind::Junction, 310.0, 500.0);
    let supply = b.add(ComponentKind::supply(6.0), 310.0, 560.0);
    b.label(back, "S1");
    b.label(front, "S2");
    b.label(start, "Start");
    b.wire(supply, 0, junction, 0);
    b.wire(junction, 0, memory, 0);
    b.wire(junction, 0, start, 0);
    b.wire(junction, 0, front, 0);
    b.wire(start, 1, back, 0);
    b.wire(back, 1, memory, 5); // A1- reached: extend (14)
    b.wire(front, 1, memory, 6); // A1+ reached: retract (12)
    b.wire(memory, 3, cyl, 0); // 4 -> A
    b.wire(memory, 1, speed, 0); // 2 -> flow control
    b.wire(speed, 1, cyl, 1); // -> B, meter-out on extension
    b.doc
}

fn contact(normally_closed: bool, operation: ContactOperation) -> ComponentKind {
    ComponentKind::Contact {
        normally_closed,
        operation,
    }
}

/// Ladder logic: start S1, stop S2, relay K1 holds itself and switches solenoid Y1.
fn electro_start_stop() -> Document {
    let mut b = Builder::new("Electro-pneumatic start / stop with a self-holding relay");
    let k1 = b.add(
        ComponentKind::RelayCoil {
            on_delay_s: 0.0,
            off_delay_s: 0.0,
        },
        60.0,
        260.0,
    );
    let y1 = b.add(ComponentKind::SolenoidCoil, 200.0, 260.0);
    let plus1 = b.add(ComponentKind::ElectricSupply, 60.0, 40.0);
    let plus2 = b.add(ComponentKind::ElectricSupply, 200.0, 40.0);
    let zero1 = b.add(ComponentKind::ElectricGround, 60.0, 330.0);
    let zero2 = b.add(ComponentKind::ElectricGround, 200.0, 330.0);
    let stop = b.add(contact(true, ContactOperation::PushButton), 60.0, 100.0);
    let start = b.add(contact(false, ContactOperation::PushButton), 60.0, 180.0);
    let relay = || ContactOperation::Relay { label: "K1".into() };
    let hold = b.add(contact(false, relay()), 120.0, 180.0);
    let power = b.add(contact(false, relay()), 200.0, 180.0);
    let lamp = b.add(ComponentKind::Lamp, 260.0, 260.0);
    b.label(stop, "S2");
    b.label(start, "S1");
    b.label(hold, "K1");
    b.label(power, "K1");
    // Rung 1: +24 V - S2 - (S1 || K1) - K1 - 0 V
    b.wire(plus1, 0, stop, 0);
    b.wire(stop, 1, start, 0);
    b.wire(stop, 1, hold, 0);
    b.wire(start, 1, k1, 0);
    b.wire(hold, 1, k1, 0);
    b.wire(k1, 1, zero1, 0);
    // Rung 2: +24 V - K1 - (Y1 || H1) - 0 V
    b.wire(plus2, 0, power, 0);
    b.wire(power, 1, y1, 0);
    b.wire(power, 1, lamp, 0);
    b.wire(y1, 1, zero2, 0);
    b.wire(lamp, 1, zero2, 0);
    // Air side
    let cyl = b.add(ComponentKind::double_acting(100.0), 470.0, 120.0);
    let valve = b.valve(ValveSpec::solenoid(Ways::W52, "Y1"), 450.0, 250.0);
    let supply = b.add(ComponentKind::supply(6.0), 470.0, 340.0);
    b.wire(supply, 0, valve, 0);
    b.wire(valve, 3, cyl, 0); // 4 -> A
    b.wire(valve, 1, cyl, 1); // 2 -> B
    b.doc
}

/// Pneumatic time delay: a reservoir fills through a throttle until it pilots the valve.
fn reservoir_delay() -> Document {
    let mut b = Builder::new("Time delay with an air reservoir");
    let cyl = b.add(ComponentKind::single_acting(50.0), 330.0, 60.0);
    let main = b.valve(ValveSpec::pilot(Ways::W32), 290.0, 170.0);
    let tank = b.add(ComponentKind::Reservoir { volume_l: 0.2 }, 160.0, 300.0);
    let gauge = b.add(ComponentKind::PressureGauge, 100.0, 230.0);
    // Turned half round: fill flows 2 -> 1 through the throttle, exhaust 1 -> 2 freely.
    let flow = b.add_rotated(
        ComponentKind::OneWayFlowControl { opening_pct: 8.0 },
        160.0,
        390.0,
        2,
    );
    let lever = b.valve(ValveSpec::lever_detent(Ways::W32), 150.0, 470.0);
    let supply = b.add(ComponentKind::supply(6.0), 160.0, 560.0);
    let supply2 = b.add(ComponentKind::supply(6.0), 300.0, 260.0);
    b.label(lever, "Start");
    b.wire(supply, 0, lever, 0);
    b.wire(lever, 1, flow, 1);
    b.wire(flow, 0, tank, 0);
    b.wire(tank, 1, main, 3); // pilot 12
    b.wire(tank, 1, gauge, 0);
    b.wire(supply2, 0, main, 0);
    b.wire(main, 1, cyl, 0);
    b.doc
}

/// Vacuum: an ejector holds a workpiece on a suction cup; a vacuum switch confirms it.
fn vacuum_gripper() -> Document {
    let mut b = Builder::new("Vacuum gripper with a vacuum switch");
    let ejector = b.add(
        ComponentKind::VacuumGenerator {
            max_vacuum_bar: 0.85,
        },
        200.0,
        80.0,
    );
    let cup = b.add(
        ComponentKind::SuctionCup {
            diameter_mm: 40.0,
            load_kg: 2.0,
        },
        200.0,
        190.0,
    );
    let lever = b.valve(ValveSpec::lever_detent(Ways::W32), 110.0, 300.0);
    let supply = b.add(ComponentKind::supply(6.0), 120.0, 380.0);
    let switch = b.add(
        ComponentKind::VacuumSwitch {
            normally_closed: false,
            threshold_bar: 0.6,
        },
        420.0,
        150.0,
    );
    let plus = b.add(ComponentKind::ElectricSupply, 420.0, 60.0);
    let lamp = b.add(ComponentKind::Lamp, 420.0, 240.0);
    let zero = b.add(ComponentKind::ElectricGround, 420.0, 310.0);
    b.label(lever, "Grip");
    b.wire(supply, 0, lever, 0);
    b.wire(lever, 1, ejector, 0);
    b.wire(ejector, 2, cup, 0);
    b.wire(ejector, 2, switch, 2);
    b.wire(plus, 0, switch, 0);
    b.wire(switch, 1, lamp, 0);
    b.wire(lamp, 1, zero, 0);
    b.doc
}

fn hydraulic_tandem() -> ComponentKind {
    let mut v = ValveSpec::new(
        Ways::W43,
        vec![crate::Actuator::Lever, crate::Actuator::Spring],
        vec![crate::Actuator::Lever, crate::Actuator::Spring],
    );
    v.centre = crate::Centre::Tandem;
    v.flow_l_min = 40.0;
    ComponentKind::Valve(v)
}

/// Hydraulics: power unit, 4/3 tandem-centre lever valve, double-acting cylinder.
fn hydraulic_cylinder() -> Document {
    let mut b = Builder::new("Hydraulic cylinder with a 4/3 tandem-centre valve");
    b.doc.medium = crate::Medium::Hydraulic;
    let cyl = b.add(
        ComponentKind::cylinder(40.0, 22.0, 200.0, 20.0),
        330.0,
        60.0,
    );
    let valve = b.add(hydraulic_tandem(), 300.0, 200.0);
    let unit = b.add(
        ComponentKind::PowerUnit {
            flow_l_min: 10.0,
            max_bar: 60.0,
        },
        310.0,
        330.0,
    );
    let gauge = b.add(ComponentKind::PressureGauge, 200.0, 250.0);
    b.wire(unit, 0, valve, 0); // P
    b.wire(valve, 2, unit, 1); // T
    b.wire(valve, 3, cyl, 0); // A
    b.wire(valve, 1, cyl, 1); // B
    b.wire(unit, 0, gauge, 0);
    b.doc
}

/// Hydraulics: a motor whose speed is held by a pressure-compensated flow control valve.
fn hydraulic_motor() -> Document {
    let mut b = Builder::new("Hydraulic motor with a pressure-compensated flow control");
    b.doc.medium = crate::Medium::Hydraulic;
    let motor = b.add(
        ComponentKind::AirMotor {
            displacement_cm3: 8.0,
            load_nm: 5.0,
        },
        330.0,
        40.0,
    );
    let fc = b.add(
        ComponentKind::FlowControlValve {
            flow_l_min: 4.0,
            bypass: true,
        },
        310.0,
        130.0,
    );
    let valve = b.add(hydraulic_tandem(), 300.0, 250.0);
    let unit = b.add(
        ComponentKind::PowerUnit {
            flow_l_min: 10.0,
            max_bar: 80.0,
        },
        310.0,
        380.0,
    );
    let meter = b.add(ComponentKind::FlowMeter, 390.0, 150.0);
    let gauge = b.add(ComponentKind::PressureGauge, 200.0, 300.0);
    b.wire(unit, 0, valve, 0);
    b.wire(valve, 2, unit, 1);
    b.wire(valve, 3, fc, 0); // A -> flow control
    b.wire(fc, 1, motor, 0);
    b.wire(motor, 1, meter, 1); // return through the meter
    b.wire(meter, 0, valve, 1); // -> B
    b.wire(unit, 0, gauge, 0);
    b.doc
}

/// Every library component on one sheet, by category.
fn overview() -> Document {
    let mut b = Builder::new("Component overview");
    let (mut x, mut y) = (0.0_f32, 0.0_f32);
    let mut category = "";
    for entry in ComponentKind::library() {
        if entry.category != category {
            category = entry.category;
            x = 0.0;
            y += if y == 0.0 { 60.0 } else { 140.0 };
        } else if x >= 900.0 {
            x = 0.0;
            y += 120.0;
        }
        let id = b.add(entry.kind, x + 80.0, y);
        b.label(id, entry.name);
        x += 170.0;
    }
    b.doc
}

/// A hydraulic power unit (10 l/min) at `x`, `y`.
fn power_unit(b: &mut Builder, max_bar: f64, x: f32, y: f32) -> ComponentId {
    b.add(
        ComponentKind::PowerUnit {
            flow_l_min: 10.0,
            max_bar,
        },
        x,
        y,
    )
}

/// Hydraulics: a load that would run away is lowered under control by a counterbalance
/// valve in the rod-side line, opened by the pressure in the cap-side line.
fn counterbalance() -> Document {
    let mut b = Builder::new("Counterbalance valve holding a running load");
    b.doc.medium = crate::Medium::Hydraulic;
    let mut kind = ComponentKind::cylinder(40.0, 22.0, 200.0, 50.0);
    if let ComponentKind::DoubleActingCylinder { options, .. } = &mut kind {
        // The load pulls the rod out (a press ram or a lowered arm).
        options.force_n = -5_000.0;
    }
    let cyl = b.add(kind, 330.0, 40.0);
    let cb = b.add(
        ComponentKind::CounterbalanceValve {
            set_bar: 80.0,
            pilot_ratio: 3.0,
        },
        360.0,
        150.0,
    );
    let valve = b.add(hydraulic_tandem(), 300.0, 240.0);
    let unit = power_unit(&mut b, 100.0, 310.0, 370.0);
    let gauge = b.add(ComponentKind::PressureGauge, 470.0, 110.0);
    b.wire(unit, 0, valve, 0);
    b.wire(valve, 2, unit, 1);
    b.wire(valve, 3, cyl, 0);
    b.wire(cyl, 1, cb, 0);
    b.wire(cb, 1, valve, 1);
    b.wire(cb, 2, cyl, 0);
    b.wire(cyl, 1, gauge, 0);
    b.label(gauge, "Load");
    b.doc
}

/// Hydraulics: regenerative (differential) circuit. The rod side stays on the pressure
/// line; switching the cap side to pressure sends the rod-side oil round to the cap side,
/// so the cylinder extends at pump flow over the rod area.
fn regenerative() -> Document {
    let mut b = Builder::new("Regenerative circuit: fast extension");
    b.doc.medium = crate::Medium::Hydraulic;
    let cyl = b.add(
        ComponentKind::cylinder(40.0, 22.0, 400.0, 20.0),
        330.0,
        60.0,
    );
    let mut spec = ValveSpec::lever_detent(Ways::W32);
    spec.flow_l_min = 40.0;
    let valve = b.valve(spec, 290.0, 200.0);
    let unit = power_unit(&mut b, 100.0, 310.0, 330.0);
    b.wire(unit, 0, valve, 0);
    b.wire(valve, 2, unit, 1);
    b.wire(valve, 1, cyl, 0);
    b.wire(unit, 0, cyl, 1);
    b.doc
}

/// Hydraulics: a pressure-compensated pump holds pressure with the valve closed without
/// dumping oil over a relief valve; a pilot-operated relief guards the line.
fn compensated_pump() -> Document {
    let mut b = Builder::new("Pressure-compensated pump and pilot-operated relief");
    b.doc.medium = crate::Medium::Hydraulic;
    let cyl = b.add(
        ComponentKind::cylinder(40.0, 22.0, 200.0, 20.0),
        330.0,
        60.0,
    );
    let mut v = ValveSpec::new(
        Ways::W43,
        vec![crate::Actuator::Lever, crate::Actuator::Spring],
        vec![crate::Actuator::Lever, crate::Actuator::Spring],
    );
    v.centre = crate::Centre::Closed;
    v.flow_l_min = 40.0;
    let valve = b.valve(v, 300.0, 200.0);
    let pump = b.add(ComponentKind::pump(10.0, true, 50.0), 300.0, 340.0);
    let relief = b.add(ComponentKind::PilotRelief { set_bar: 70.0 }, 200.0, 300.0);
    let tank = b.add(ComponentKind::Tank, 400.0, 340.0);
    let gauge = b.add(ComponentKind::PressureGauge, 200.0, 220.0);
    b.wire(pump, 0, valve, 0);
    b.wire(valve, 2, tank, 0);
    b.wire(valve, 3, cyl, 0);
    b.wire(valve, 1, cyl, 1);
    b.wire(pump, 0, relief, 0);
    b.wire(pump, 0, gauge, 0);
    b.doc
}

/// Air-over-oil: a pneumatic 5/2 valve drives two air-oil tanks; the oil side moves the
/// cylinder at an even, throttled speed that a load barely changes.
fn air_over_oil() -> Document {
    let mut b = Builder::new("Air-over-oil feed: air control, smooth oil drive");
    let p = Point::new;
    let cyl = b.add(
        ComponentKind::cylinder(32.0, 12.0, 100.0, 2.0),
        330.0,
        100.0,
    );
    let flow = b.add(
        ComponentKind::OneWayFlowControl { opening_pct: 20.0 },
        480.0,
        170.0,
    );
    // The tanks stand above the cylinder: oil runs down out of them, air goes in on top.
    let tank_a = b.add(ComponentKind::AirOilTank { volume_l: 0.5 }, 180.0, 40.0);
    let tank_b = b.add(ComponentKind::AirOilTank { volume_l: 0.5 }, 580.0, 40.0);
    let valve = b.valve(ValveSpec::lever_detent(Ways::W52), 320.0, 320.0);
    let supply = b.add(ComponentKind::supply(6.0), 330.0, 410.0);
    b.wire(supply, 0, valve, 0);
    let (v4, v2) = (b.at(valve, 3), b.at(valve, 1));
    b.wire_via(
        valve,
        3,
        tank_a,
        0,
        &[
            p(v4.x, 260.0),
            p(120.0, 260.0),
            p(120.0, -10.0),
            p(180.0, -10.0),
        ],
    );
    b.wire_via(
        valve,
        1,
        tank_b,
        0,
        &[
            p(v2.x, 270.0),
            p(640.0, 270.0),
            p(640.0, -10.0),
            p(580.0, -10.0),
        ],
    );
    let (a, _) = (b.at(cyl, 0), b.at(cyl, 1));
    b.wire_via(tank_a, 1, cyl, 0, &[p(180.0, 150.0), p(a.x, 150.0)]);
    let fc_in = b.at(flow, 0);
    b.wire_via(tank_b, 1, flow, 0, &[p(580.0, 220.0), p(fc_in.x, 220.0)]);
    b.wire(flow, 1, cyl, 1);
    b.label(tank_a, "Z1");
    b.label(tank_b, "Z2");
    b.doc
}

/// Air-over-oil: a pressure intensifier turns 6 bar of air into about 60 bar of oil for a
/// small clamping cylinder.
/// Analog control: a setpoint and a position sensor feed a PID controller, whose output
/// drives a proportional 5/3 valve; the cylinder holds the position the setpoint asks for.
fn closed_loop_position() -> Document {
    let mut b = Builder::new("Closed-loop position control with a PID controller");
    let cyl = b.add(ComponentKind::double_acting(200.0), 420.0, 80.0);
    let valve = b.add(
        ComponentKind::ProportionalValve {
            command_pct: 0.0,
            flow_l_min: 400.0,
        },
        400.0,
        220.0,
    );
    let supply = b.add(ComponentKind::supply(6.0), 420.0, 320.0);
    let w = b.add(ComponentKind::AnalogSetpoint { volts: 5.0 }, 100.0, 150.0);
    let x = b.add(
        ComponentKind::AnalogPositionSensor {
            cylinder: "A1".into(),
        },
        100.0,
        240.0,
    );
    let pid = b.add(
        ComponentKind::Controller {
            kp: 3.0,
            ki: 0.5,
            kd: 0.0,
            out_min_v: -10.0,
            out_max_v: 10.0,
        },
        230.0,
        200.0,
    );
    b.wire(supply, 0, valve, 0);
    b.wire(valve, 3, cyl, 0); // 4 -> A
    b.wire(valve, 1, cyl, 1); // 2 -> B
    b.wire(w, 0, pid, 0); // W
    b.wire(x, 0, pid, 1); // X
    b.wire(pid, 2, valve, 5); // Y -> U
    b.doc
}

fn intensifier_clamp() -> Document {
    let mut b = Builder::new("Pressure intensifier clamping cylinder");
    let mut clamp = ComponentKind::single_acting(10.0);
    if let ComponentKind::SingleActingCylinder {
        bore_mm,
        rod_mm,
        spring_n,
        ..
    } = &mut clamp
    {
        *bore_mm = 25.0;
        *rod_mm = 12.0;
        *spring_n = 100.0;
    }
    let cyl = b.add(clamp, 400.0, 60.0);
    let booster = b.add(
        ComponentKind::PressureIntensifier {
            ratio: 10.0,
            air_bore_mm: 80.0,
            stroke_mm: 60.0,
        },
        320.0,
        170.0,
    );
    let valve = b.valve(ValveSpec::push_button(Ways::W32), 210.0, 270.0);
    let supply = b.add(ComponentKind::supply(6.0), 220.0, 360.0);
    let air_gauge = b.add(ComponentKind::PressureGauge, 140.0, 200.0);
    let oil_gauge = b.add(ComponentKind::PressureGauge, 470.0, 160.0);
    b.wire(supply, 0, valve, 0);
    b.wire(valve, 1, booster, 0);
    b.wire(valve, 1, air_gauge, 0);
    b.wire(booster, 1, cyl, 0);
    b.wire(booster, 1, oil_gauge, 0);
    b.label(air_gauge, "Air");
    b.label(oil_gauge, "Oil");
    b.doc
}

/// All examples, in menu order.
pub fn all() -> Vec<(&'static str, Document)> {
    vec![
        ("Single-acting cylinder", single_acting()),
        ("Speed control", double_acting_speed()),
        ("Memory valve", memory_valve()),
        ("AND / OR logic", and_or_logic()),
        ("Automatic reciprocation", reciprocation()),
        ("Electro-pneumatic start / stop", electro_start_stop()),
        ("Time delay with a reservoir", reservoir_delay()),
        ("Vacuum gripper", vacuum_gripper()),
        ("Hydraulic cylinder", hydraulic_cylinder()),
        ("Hydraulic motor", hydraulic_motor()),
        ("Counterbalance valve", counterbalance()),
        ("Regenerative circuit", regenerative()),
        ("Pressure-compensated pump", compensated_pump()),
        ("Air-over-oil feed", air_over_oil()),
        ("Pressure intensifier", intensifier_clamp()),
        ("Closed-loop position control", closed_loop_position()),
        ("Component overview", overview()),
    ]
}
