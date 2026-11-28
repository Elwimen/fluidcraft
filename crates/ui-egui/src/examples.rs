//! Built-in example circuits (original FluidCraft content), built through the same commands
//! the editor uses so they always match the current port layouts.

use fluidcraft_model::{
    Actuation, Command, ComponentId, ComponentKind, Document, Point, PortRef, command::Outcome,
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
    let cyl = b.add(
        ComponentKind::SingleActingCylinder {
            bore_mm: 20.0,
            rod_mm: 8.0,
            stroke_mm: 50.0,
            load_kg: 0.5,
            spring_n: 15.0,
        },
        230.0,
        80.0,
    );
    let valve = b.add(
        ComponentKind::Valve32 {
            actuation: Actuation::PushButton,
            normally_open: false,
        },
        190.0,
        180.0,
    );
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
    let valve = b.add(
        ComponentKind::Valve52 {
            actuation: Actuation::Toggle,
        },
        280.0,
        260.0,
    );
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
    let cyl = b.add(
        ComponentKind::DoubleActingCylinder {
            bore_mm: 20.0,
            rod_mm: 8.0,
            stroke_mm: 100.0,
            load_kg: 0.5,
        },
        300.0,
        60.0,
    );
    let memory = b.add(
        ComponentKind::Valve52 {
            actuation: Actuation::DoublePilot,
        },
        290.0,
        200.0,
    );
    let push = ComponentKind::Valve32 {
        actuation: Actuation::PushButton,
        normally_open: false,
    };
    let start = b.add(push.clone(), 130.0, 300.0);
    let stop = b.add(push, 430.0, 300.0);
    let junction = b.add(ComponentKind::Junction, 310.0, 360.0);
    let supply = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 }, 310.0, 420.0);
    if let Some(c) = b.doc.components.iter_mut().find(|c| c.id == start) {
        c.label = "Start".into();
    }
    if let Some(c) = b.doc.components.iter_mut().find(|c| c.id == stop) {
        c.label = "Stop".into();
    }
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
    let cyl = b.add(
        ComponentKind::SingleActingCylinder {
            bore_mm: 20.0,
            rod_mm: 8.0,
            stroke_mm: 50.0,
            load_kg: 0.5,
            spring_n: 15.0,
        },
        330.0,
        60.0,
    );
    let or = b.add(ComponentKind::ShuttleValve, 300.0, 140.0);
    let and = b.add(ComponentKind::TwoPressureValve, 200.0, 220.0);
    let push = ComponentKind::Valve32 {
        actuation: Actuation::PushButton,
        normally_open: false,
    };
    let left = b.add(push.clone(), 110.0, 320.0);
    let right = b.add(push.clone(), 270.0, 320.0);
    let jog = b.add(push, 420.0, 320.0);
    let junction = b.add(ComponentKind::Junction, 280.0, 400.0);
    let supply = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 }, 280.0, 460.0);
    for (id, name) in [(left, "Left hand"), (right, "Right hand"), (jog, "Setup")] {
        if let Some(c) = b.doc.components.iter_mut().find(|c| c.id == id) {
            c.label = name.into();
        }
    }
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

/// All examples, in menu order.
pub fn all() -> Vec<(&'static str, Document)> {
    vec![
        ("Single-acting cylinder", single_acting()),
        ("Speed control", double_acting_speed()),
        ("Memory valve", memory_valve()),
        ("AND / OR logic", and_or_logic()),
    ]
}
