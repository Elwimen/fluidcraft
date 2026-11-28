//! Built-in example circuits (original FluidCraft content), built through the same commands
//! the editor uses so they always match the current port layouts.

use fluidcraft_model::{
    Command, ComponentId, ComponentKind, Document, Mark, Point, PortRef, ValveSpec, Ways,
    command::Outcome,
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

    fn valve(&mut self, spec: ValveSpec, x: f32, y: f32) -> ComponentId {
        self.add(ComponentKind::Valve(spec), x, y)
    }

    fn label(&mut self, id: ComponentId, label: &str) {
        let _ = self.doc.apply(Command::SetLabel {
            id,
            label: label.into(),
        });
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
    let supply = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 }, 200.0, 260.0);
    b.wire(supply, 0, valve, 0);
    b.wire(valve, 1, cyl, 0);
    b.doc
}

fn double_acting_speed() -> Document {
    let mut b = Builder::new("Double-acting cylinder, lever valve, meter-out speed control");
    let cyl = b.add(
        ComponentKind::DoubleActingCylinder {
            bore_mm: 25.0,
            rod_mm: 10.0,
            stroke_mm: 100.0,
            load_kg: 1.0,
            marks: Vec::new(),
        },
        300.0,
        80.0,
    );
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
    let supply = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 }, 300.0, 340.0);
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
    let supply = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 }, 310.0, 420.0);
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
    let supply = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 }, 280.0, 460.0);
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

/// Continuous back-and-forth: roller valves at both stroke ends switch a memory valve.
fn reciprocation() -> Document {
    let mut b = Builder::new("Automatic reciprocation with roller limit valves");
    let cyl = b.add(
        ComponentKind::DoubleActingCylinder {
            bore_mm: 20.0,
            rod_mm: 8.0,
            stroke_mm: 100.0,
            load_kg: 0.5,
            marks: vec![
                Mark {
                    label: "A1-".into(),
                    position_mm: 0.0,
                },
                Mark {
                    label: "A1+".into(),
                    position_mm: 100.0,
                },
            ],
        },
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
    let supply = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 }, 310.0, 560.0);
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

/// All examples, in menu order.
pub fn all() -> Vec<(&'static str, Document)> {
    vec![
        ("Single-acting cylinder", single_acting()),
        ("Speed control", double_acting_speed()),
        ("Memory valve", memory_valve()),
        ("AND / OR logic", and_or_logic()),
        ("Automatic reciprocation", reciprocation()),
    ]
}
