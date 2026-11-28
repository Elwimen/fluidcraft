use fluidcraft_model::{
    Actuation, Command, ComponentId, ComponentKind, Editor, Point, PortRef, command::Outcome,
};

use crate::{PartView, Simulation};

struct Bench {
    ed: Editor,
}

impl Bench {
    fn new() -> Self {
        Self {
            ed: Editor::default(),
        }
    }

    fn add(&mut self, kind: ComponentKind) -> ComponentId {
        match self.ed.execute(Command::AddComponent {
            kind,
            pos: Point::new(0.0, 0.0),
            rotation: 0,
        }) {
            Ok(Outcome::Component(id)) => id,
            other => panic!("{other:?}"),
        }
    }

    fn connect(&mut self, a: ComponentId, pa: usize, b: ComponentId, pb: usize) {
        self.ed
            .execute(Command::Connect {
                a: PortRef {
                    component: a,
                    port: pa,
                },
                b: PortRef {
                    component: b,
                    port: pb,
                },
            })
            .unwrap();
    }

    fn sim(&self) -> Simulation {
        Simulation::new(&self.ed.doc)
    }
}

fn position(sim: &Simulation, id: ComponentId) -> f64 {
    match sim.view(id) {
        PartView::Cylinder { position, .. } => position,
        other => panic!("{other:?}"),
    }
}

fn gauge(sim: &Simulation, id: ComponentId) -> f64 {
    match sim.view(id) {
        PartView::Gauge { bar } => bar,
        other => panic!("{other:?}"),
    }
}

/// Run until `done` or `limit` seconds; return the time taken.
fn time_until(sim: &mut Simulation, limit: f64, done: impl Fn(&Simulation) -> bool) -> f64 {
    let start = sim.time();
    while sim.time() - start < limit {
        sim.advance(0.005);
        if done(sim) {
            return sim.time() - start;
        }
    }
    f64::INFINITY
}

fn single_acting() -> ComponentKind {
    ComponentKind::SingleActingCylinder {
        bore_mm: 20.0,
        rod_mm: 8.0,
        stroke_mm: 50.0,
        load_kg: 0.5,
        spring_n: 15.0,
    }
}

fn double_acting() -> ComponentKind {
    ComponentKind::DoubleActingCylinder {
        bore_mm: 20.0,
        rod_mm: 8.0,
        stroke_mm: 100.0,
        load_kg: 0.5,
    }
}

#[test]
fn pushbutton_extends_single_acting_cylinder_and_spring_returns_it() {
    let mut b = Bench::new();
    let s = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 });
    let v = b.add(ComponentKind::Valve32 {
        actuation: Actuation::PushButton,
        normally_open: false,
    });
    let c = b.add(single_acting());
    b.connect(s, 0, v, 0);
    b.connect(v, 1, c, 0);
    let mut sim = b.sim();
    sim.advance(0.1);
    assert_eq!(position(&sim, c), 0.0, "stays retracted until pressed");
    sim.set_pressed(v, true);
    let t = time_until(&mut sim, 2.0, |s| position(s, c) >= 1.0);
    assert!(t < 0.5, "extends quickly, took {t}");
    sim.set_pressed(v, false);
    let t = time_until(&mut sim, 3.0, |s| position(s, c) <= 0.0);
    assert!(t < 2.0, "spring retracts, took {t}");
}

#[test]
fn lever_valve_drives_double_acting_cylinder_both_ways() {
    let mut b = Bench::new();
    let s = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 });
    let v = b.add(ComponentKind::Valve52 {
        actuation: Actuation::Toggle,
    });
    let c = b.add(double_acting());
    b.connect(s, 0, v, 0);
    b.connect(v, 3, c, 0); // 4 -> A
    b.connect(v, 1, c, 1); // 2 -> B
    let mut sim = b.sim();
    sim.advance(0.3);
    assert_eq!(position(&sim, c), 0.0, "rest position holds it retracted");
    sim.set_pressed(v, true);
    sim.set_pressed(v, false);
    let out = time_until(&mut sim, 3.0, |s| position(s, c) >= 1.0);
    assert!(out < 1.0, "extends, took {out}");
    sim.set_pressed(v, true);
    sim.set_pressed(v, false);
    let back = time_until(&mut sim, 3.0, |s| position(s, c) <= 0.0);
    assert!(back < 1.0, "retracts, took {back}");
}

#[test]
fn flow_control_slows_the_cylinder() {
    let extend_time = |opening: Option<f64>| {
        let mut b = Bench::new();
        let s = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 });
        let v = b.add(ComponentKind::Valve52 {
            actuation: Actuation::Toggle,
        });
        let c = b.add(double_acting());
        b.connect(s, 0, v, 0);
        b.connect(v, 3, c, 0);
        match opening {
            // Meter-out: exhaust from B passes the throttle (2 -> 1), free flow 1 -> 2.
            Some(pct) => {
                let f = b.add(ComponentKind::OneWayFlowControl { opening_pct: pct });
                b.connect(v, 1, f, 0);
                b.connect(f, 1, c, 1);
            }
            None => b.connect(v, 1, c, 1),
        }
        let mut sim = b.sim();
        sim.advance(0.3);
        sim.set_pressed(v, true);
        time_until(&mut sim, 20.0, |s| position(s, c) >= 1.0)
    };
    let free = extend_time(None);
    let throttled = extend_time(Some(5.0));
    assert!(
        free.is_finite() && throttled.is_finite(),
        "{free} {throttled}"
    );
    assert!(
        throttled > 3.0 * free,
        "free {free} s, throttled {throttled} s"
    );
}

#[test]
fn gauge_on_a_closed_line_reads_supply_pressure() {
    let mut b = Bench::new();
    let s = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 });
    let g = b.add(ComponentKind::PressureGauge);
    b.connect(s, 0, g, 0);
    let mut sim = b.sim();
    sim.advance(0.1);
    assert!((gauge(&sim, g) - 6.0).abs() < 0.01, "{}", gauge(&sim, g));
    assert!(sim.leak_l_per_min() < 0.1);
}

#[test]
fn two_pressure_valve_needs_both_inputs_and_shuttle_needs_either() {
    for (kind, expect) in [
        (ComponentKind::TwoPressureValve, [false, false, true]),
        (ComponentKind::ShuttleValve, [true, true, true]),
    ] {
        for (case, inputs) in [(true, false), (false, true), (true, true)]
            .into_iter()
            .enumerate()
        {
            let mut b = Bench::new();
            let s = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 });
            let logic = b.add(kind.clone());
            let g = b.add(ComponentKind::PressureGauge);
            let blank = |b: &mut Bench| {
                // A closed, empty dead-end line: a junction on its own.
                b.add(ComponentKind::Junction)
            };
            for (i, on) in [inputs.0, inputs.1].into_iter().enumerate() {
                if on {
                    b.connect(s, 0, logic, i);
                } else {
                    let j = blank(&mut b);
                    b.connect(j, 0, logic, i);
                }
            }
            b.connect(logic, 2, g, 0);
            let mut sim = b.sim();
            sim.advance(0.1);
            let high = gauge(&sim, g) > 3.0;
            assert_eq!(high, expect[case], "{kind:?} inputs {inputs:?}");
        }
    }
}

#[test]
fn double_pilot_valve_remembers_its_position() {
    let mut b = Bench::new();
    let s = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 });
    let button = b.add(ComponentKind::Valve32 {
        actuation: Actuation::PushButton,
        normally_open: false,
    });
    let memory = b.add(ComponentKind::Valve52 {
        actuation: Actuation::DoublePilot,
    });
    let c = b.add(double_acting());
    b.connect(s, 0, button, 0);
    b.connect(s, 0, memory, 0);
    b.connect(button, 1, memory, 5); // signal to 14
    b.connect(memory, 3, c, 0);
    b.connect(memory, 1, c, 1);
    let mut sim = b.sim();
    sim.advance(0.2);
    sim.set_pressed(button, true);
    sim.advance(0.1);
    sim.set_pressed(button, false);
    let t = time_until(&mut sim, 3.0, |s| position(s, c) >= 1.0);
    assert!(t.is_finite(), "extends after a short pulse");
    sim.advance(0.5);
    assert_eq!(position(&sim, c), 1.0, "stays out with the signal gone");
}

#[test]
fn open_supply_vents_and_hostile_time_steps_are_ignored() {
    let mut b = Bench::new();
    let s = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 });
    let c = b.add(double_acting());
    let _ = s;
    let mut sim = b.sim();
    for dt in [f64::NAN, -1.0, f64::INFINITY, 0.0, 1e9] {
        sim.advance(dt);
    }
    assert!(sim.leak_l_per_min() > 1.0, "an open supply blows off");
    assert_eq!(position(&sim, c), 0.0);
    let empty = Simulation::new(&fluidcraft_model::Document::default());
    assert_eq!(empty.view(ComponentId(1)), PartView::None);
}

#[test]
#[ignore = "prints timings for manual inspection"]
fn print_timings() {
    let mut b = Bench::new();
    let s = b.add(ComponentKind::AirSupply { pressure_bar: 6.0 });
    let v = b.add(ComponentKind::Valve52 {
        actuation: Actuation::Toggle,
    });
    let c = b.add(double_acting());
    b.connect(s, 0, v, 0);
    b.connect(v, 3, c, 0);
    b.connect(v, 1, c, 1);
    let mut sim = b.sim();
    sim.advance(0.3);
    sim.set_pressed(v, true);
    for _ in 0..40 {
        sim.advance(0.01);
        let a = sim.port_bar(PortRef {
            component: c,
            port: 0,
        });
        let bb = sim.port_bar(PortRef {
            component: c,
            port: 1,
        });
        println!(
            "t={:.3} x={:.3} pA={a:.2} pB={bb:.2} {:?}",
            sim.time(),
            position(&sim, c),
            sim.view(c)
        );
    }
}
