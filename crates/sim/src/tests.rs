use fluidcraft_model::{
    Actuator, Centre, Command, ComponentId, ComponentKind, Editor, Exhaust, Mark, Point, PortRef,
    ValveSpec, Ways, command::Outcome,
};

use crate::{PartView, Simulation, TraceKind};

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

    fn valve(&mut self, spec: ValveSpec) -> ComponentId {
        self.add(ComponentKind::Valve(spec))
    }

    fn supply(&mut self) -> ComponentId {
        self.add(ComponentKind::AirSupply { pressure_bar: 6.0 })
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

/// Run for any time: `advance` alone stops at `MAX_ADVANCE` per call.
fn run(sim: &mut Simulation, seconds: f64) {
    let mut left = seconds;
    while left > 1e-9 {
        let step = left.min(crate::MAX_ADVANCE);
        sim.advance(step);
        left -= step;
    }
}

fn click(sim: &mut Simulation, id: ComponentId) {
    sim.set_pressed(id, true, true);
    sim.set_pressed(id, true, false);
}

fn with_marks(mut kind: ComponentKind, list: &[(&str, f64)]) -> ComponentKind {
    if let ComponentKind::DoubleActingCylinder { marks, .. }
    | ComponentKind::SingleActingCylinder { marks, .. } = &mut kind
    {
        *marks = list
            .iter()
            .map(|(l, p)| Mark {
                label: (*l).into(),
                position_mm: *p,
            })
            .collect();
    }
    kind
}

#[test]
fn pushbutton_extends_single_acting_cylinder_and_spring_returns_it() {
    let mut b = Bench::new();
    let s = b.supply();
    let v = b.valve(ValveSpec::push_button(Ways::W32));
    let c = b.add(ComponentKind::single_acting(50.0));
    b.connect(s, 0, v, 0);
    b.connect(v, 1, c, 0);
    let mut sim = b.sim();
    sim.advance(0.1);
    assert_eq!(position(&sim, c), 0.0, "stays retracted until pressed");
    sim.set_pressed(v, true, true);
    let t = time_until(&mut sim, 2.0, |s| position(s, c) >= 1.0);
    assert!(t < 0.5, "extends quickly, took {t}");
    sim.set_pressed(v, true, false);
    let t = time_until(&mut sim, 3.0, |s| position(s, c) <= 0.0);
    assert!(t < 2.0, "spring retracts, took {t}");
}

#[test]
fn lever_with_detent_drives_double_acting_cylinder_both_ways() {
    let mut b = Bench::new();
    let s = b.supply();
    let v = b.valve(ValveSpec::lever_detent(Ways::W52));
    let c = b.add(ComponentKind::double_acting(100.0));
    b.connect(s, 0, v, 0);
    b.connect(v, 3, c, 0); // 4 -> A
    b.connect(v, 1, c, 1); // 2 -> B
    let mut sim = b.sim();
    run(&mut sim, 0.3);
    assert_eq!(position(&sim, c), 0.0, "rest position holds it retracted");
    click(&mut sim, v);
    let out = time_until(&mut sim, 3.0, |s| position(s, c) >= 1.0);
    assert!(out < 1.0, "extends, took {out}");
    click(&mut sim, v);
    let back = time_until(&mut sim, 3.0, |s| position(s, c) <= 0.0);
    assert!(back < 1.0, "retracts, took {back}");
}

#[test]
fn flow_control_slows_the_cylinder() {
    let extend_time = |opening: Option<f64>| {
        let mut b = Bench::new();
        let s = b.supply();
        let v = b.valve(ValveSpec::lever_detent(Ways::W52));
        let c = b.add(ComponentKind::double_acting(100.0));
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
        run(&mut sim, 0.3);
        click(&mut sim, v);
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
    let s = b.supply();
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
            let s = b.supply();
            let logic = b.add(kind.clone());
            let g = b.add(ComponentKind::PressureGauge);
            for (i, on) in [inputs.0, inputs.1].into_iter().enumerate() {
                if on {
                    b.connect(s, 0, logic, i);
                } else {
                    // A closed, empty dead-end line: a junction on its own.
                    let j = b.add(ComponentKind::Junction);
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
    let s = b.supply();
    let button = b.valve(ValveSpec::push_button(Ways::W32));
    let memory = b.valve(ValveSpec::double_pilot(Ways::W52));
    let c = b.add(ComponentKind::double_acting(100.0));
    b.connect(s, 0, button, 0);
    b.connect(s, 0, memory, 0);
    b.connect(button, 1, memory, 5); // signal to 14
    b.connect(memory, 3, c, 0);
    b.connect(memory, 1, c, 1);
    let mut sim = b.sim();
    run(&mut sim, 0.2);
    sim.set_pressed(button, true, true);
    sim.advance(0.1);
    sim.set_pressed(button, true, false);
    let t = time_until(&mut sim, 3.0, |s| position(s, c) >= 1.0);
    assert!(t.is_finite(), "extends after a short pulse");
    run(&mut sim, 0.5);
    assert_eq!(position(&sim, c), 1.0, "stays out with the signal gone");
}

/// The classic reciprocating circuit: two roller valves at the stroke ends feed the pilots
/// of a memory valve, and a lever valve with detent switches the cycle on and off.
#[test]
fn roller_valves_make_the_cylinder_reciprocate() {
    let mut b = Bench::new();
    let s = b.supply();
    let start = b.valve(ValveSpec::lever_detent(Ways::W32));
    let at_back = b.valve(ValveSpec::roller(Ways::W32, "A1-"));
    let at_front = b.valve(ValveSpec::roller(Ways::W32, "A1+"));
    let memory = b.valve(ValveSpec::double_pilot(Ways::W52));
    let c = b.add(with_marks(
        ComponentKind::double_acting(100.0),
        &[("A1-", 0.0), ("A1+", 100.0)],
    ));
    b.connect(s, 0, start, 0);
    b.connect(start, 1, at_back, 0);
    b.connect(at_back, 1, memory, 5); // 14: extend
    b.connect(s, 0, at_front, 0);
    b.connect(at_front, 1, memory, 6); // 12: retract
    b.connect(s, 0, memory, 0);
    b.connect(memory, 3, c, 0);
    b.connect(memory, 1, c, 1);
    let mut sim = b.sim();
    run(&mut sim, 0.5);
    assert_eq!(position(&sim, c), 0.0, "nothing moves until started");
    click(&mut sim, start);
    let mut strokes = 0;
    let mut out = false;
    for _ in 0..800 {
        sim.advance(0.005);
        let p = position(&sim, c);
        if !out && p >= 1.0 {
            out = true;
            strokes += 1;
        } else if out && p <= 0.0 {
            out = false;
        }
    }
    assert!(strokes >= 3, "cycles on its own: {strokes} strokes in 4 s");
    click(&mut sim, start);
    run(&mut sim, 2.0);
    let p = position(&sim, c);
    run(&mut sim, 1.0);
    assert_eq!(position(&sim, c), p, "stops cycling when switched off");
}

#[test]
fn closed_centre_stops_the_cylinder_mid_stroke() {
    let mut b = Bench::new();
    let s = b.supply();
    let mut spec = ValveSpec::new(
        Ways::W53,
        vec![Actuator::Lever, Actuator::Spring],
        vec![Actuator::Lever, Actuator::Spring],
    );
    spec.centre = Centre::Closed;
    let v = b.valve(spec);
    let c = b.add(ComponentKind::DoubleActingCylinder {
        bore_mm: 20.0,
        rod_mm: 8.0,
        stroke_mm: 300.0,
        load_kg: 0.5,
        marks: Vec::new(),
    });
    let f = b.add(ComponentKind::OneWayFlowControl { opening_pct: 5.0 });
    b.connect(s, 0, v, 0);
    b.connect(v, 3, c, 0);
    b.connect(v, 1, f, 0);
    b.connect(f, 1, c, 1);
    let mut sim = b.sim();
    run(&mut sim, 0.3);
    sim.set_pressed(v, true, true);
    time_until(&mut sim, 10.0, |s| position(s, c) > 0.3);
    sim.set_pressed(v, true, false);
    run(&mut sim, 0.5);
    let held = position(&sim, c);
    run(&mut sim, 1.0);
    assert!(held > 0.2 && held < 0.95, "stopped part-way: {held}");
    assert!((position(&sim, c) - held).abs() < 0.02, "and holds there");
}

#[test]
fn plugged_exhaust_traps_the_air_and_a_throttled_one_slows_the_return() {
    let retract_time = |fitting: Exhaust| {
        let mut b = Bench::new();
        let s = b.supply();
        let mut spec = ValveSpec::push_button(Ways::W32);
        spec.exhausts = vec![fitting];
        let v = b.valve(spec);
        let c = b.add(ComponentKind::single_acting(50.0));
        b.connect(s, 0, v, 0);
        b.connect(v, 1, c, 0);
        let mut sim = b.sim();
        sim.set_pressed(v, true, true);
        time_until(&mut sim, 2.0, |s| position(s, c) >= 1.0);
        sim.set_pressed(v, true, false);
        time_until(&mut sim, 5.0, |s| position(s, c) <= 0.0)
    };
    let plain = retract_time(Exhaust::Plain);
    // Exhausting through port 3 is normal operation, not a leak.
    {
        let mut b = Bench::new();
        let s = b.supply();
        let v = b.valve(ValveSpec::push_button(Ways::W32));
        let c = b.add(ComponentKind::single_acting(50.0));
        b.connect(s, 0, v, 0);
        b.connect(v, 1, c, 0);
        let mut sim = b.sim();
        sim.set_pressed(v, true, true);
        run(&mut sim, 0.5);
        sim.set_pressed(v, true, false);
        sim.advance(0.02);
        assert!(sim.leak_l_per_min() < 0.1, "{}", sim.leak_l_per_min());
    }
    let silencer = retract_time(Exhaust::Silencer);
    let damped = retract_time(Exhaust::Throttled { opening_pct: 5.0 });
    let plugged = retract_time(Exhaust::Plugged);
    assert!(plain.is_finite() && silencer.is_finite() && damped.is_finite());
    assert!(silencer >= plain, "silencer {silencer} vs plain {plain}");
    assert!(damped > 3.0 * plain, "damped {damped} vs plain {plain}");
    assert!(plugged.is_infinite(), "nothing leaves a plugged exhaust");
}

#[test]
fn history_records_cylinders_and_valves() {
    let mut b = Bench::new();
    let s = b.supply();
    let v = b.valve(ValveSpec::push_button(Ways::W32));
    let c = b.add(ComponentKind::single_acting(50.0));
    b.connect(s, 0, v, 0);
    b.connect(v, 1, c, 0);
    let mut sim = b.sim();
    sim.set_pressed(v, true, true);
    sim.advance(0.1);
    sim.advance(0.1);
    sim.advance(0.1);
    let h = sim.history();
    assert!(h.times.len() > 50, "{} samples", h.times.len());
    assert_eq!(h.traces.len(), 2);
    for t in &h.traces {
        assert_eq!(t.values.len(), h.times.len());
    }
    let cyl = h
        .traces
        .iter()
        .find(|t| t.kind == TraceKind::Cylinder)
        .unwrap();
    assert_eq!(cyl.id, c);
    assert_eq!(cyl.values.first().copied(), Some(0.0));
    assert_eq!(cyl.values.last().copied(), Some(1.0));
}

#[test]
fn open_supply_vents_and_hostile_time_steps_are_ignored() {
    let mut b = Bench::new();
    let _ = b.supply();
    let c = b.add(ComponentKind::double_acting(100.0));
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
fn throttle_and_exhaust_fittings_retune_live() {
    let mut b = Bench::new();
    let s = b.supply();
    let v = b.valve(ValveSpec::lever_detent(Ways::W52));
    let c = b.add(ComponentKind::double_acting(100.0));
    let f = b.add(ComponentKind::OneWayFlowControl { opening_pct: 100.0 });
    b.connect(s, 0, v, 0);
    b.connect(v, 3, c, 0);
    b.connect(v, 1, f, 0);
    b.connect(f, 1, c, 1);
    let mut sim = b.sim();
    run(&mut sim, 0.3);
    // Nearly close the flow control while the simulation runs: the stroke slows down.
    assert!(sim.retune(f, &ComponentKind::OneWayFlowControl { opening_pct: 3.0 }));
    click(&mut sim, v);
    let slow = time_until(&mut sim, 20.0, |s| position(s, c) >= 1.0);
    assert!(sim.retune(f, &ComponentKind::OneWayFlowControl { opening_pct: 100.0 }));
    click(&mut sim, v);
    time_until(&mut sim, 5.0, |s| position(s, c) <= 0.0);
    click(&mut sim, v);
    let fast = time_until(&mut sim, 20.0, |s| position(s, c) >= 1.0);
    assert!(slow > 3.0 * fast, "slow {slow} fast {fast}");
    // Plug valve exhaust 3 live: the B side can no longer vent, so it cannot extend again.
    click(&mut sim, v);
    time_until(&mut sim, 5.0, |s| position(s, c) <= 0.0);
    let mut plugged = ValveSpec::lever_detent(Ways::W52);
    plugged.exhausts = vec![Exhaust::Plugged, Exhaust::Plain];
    assert!(sim.retune(v, &ComponentKind::Valve(plugged)));
    click(&mut sim, v);
    run(&mut sim, 2.0);
    // The trapped air is compressed by the larger piston face until the forces balance
    // (about 8 bar abs, a quarter of the stroke) and then holds the piston there.
    let held = position(&sim, c);
    run(&mut sim, 1.0);
    assert!(held > 0.05 && held < 0.5, "stops part-way: {held}");
    assert!((position(&sim, c) - held).abs() < 0.01, "and stays");
    // Wrong kind or invalid values are refused.
    assert!(!sim.retune(f, &ComponentKind::AirSupply { pressure_bar: 6.0 }));
    assert!(!sim.retune(
        f,
        &ComponentKind::Throttle {
            opening_pct: f64::NAN
        }
    ));
}

#[test]
fn supply_pressure_changes_live_and_valves_can_be_set_while_paused() {
    let mut b = Bench::new();
    let s = b.supply();
    let g = b.add(ComponentKind::PressureGauge);
    let v = b.valve(ValveSpec::double_pilot(Ways::W52));
    let c = b.add(ComponentKind::double_acting(100.0));
    b.connect(s, 0, g, 0);
    b.connect(s, 0, v, 0);
    b.connect(v, 3, c, 0);
    b.connect(v, 1, c, 1);
    let mut sim = b.sim();
    run(&mut sim, 0.3);
    assert!(sim.retune(s, &ComponentKind::AirSupply { pressure_bar: 3.0 }));
    run(&mut sim, 0.3);
    assert!((gauge(&sim, g) - 3.0).abs() < 0.05, "{}", gauge(&sim, g));
    // No pilot signals: the memory valve stays wherever it is put.
    sim.set_valve_position(v, 1.0);
    assert_eq!(
        sim.view(v),
        PartView::Valve {
            spool: 1.0,
            three_position: false
        }
    );
    let t = time_until(&mut sim, 3.0, |s| position(s, c) >= 1.0);
    assert!(t.is_finite(), "extends after being switched by hand");
    sim.set_valve_position(v, f64::NAN);
    sim.set_valve_position(v, -5.0);
    assert_eq!(
        sim.view(v),
        PartView::Valve {
            spool: 0.0,
            three_position: false
        }
    );
}

fn energized(sim: &Simulation, id: ComponentId) -> bool {
    match sim.view(id) {
        PartView::Energized { on } => on,
        other => panic!("{other:?}"),
    }
}

fn relay_contact(label: &str, normally_closed: bool) -> ComponentKind {
    ComponentKind::Contact {
        normally_closed,
        operation: fluidcraft_model::ContactOperation::Relay {
            label: label.into(),
        },
    }
}

fn pushbutton(normally_closed: bool) -> ComponentKind {
    ComponentKind::Contact {
        normally_closed,
        operation: fluidcraft_model::ContactOperation::PushButton,
    }
}

/// Start/stop with a self-holding relay: S1 (NO) starts, S2 (NC) stops, K1 holds itself and
/// switches the solenoid Y1 of a 5/2 valve.
#[test]
fn self_holding_relay_drives_a_solenoid_valve() {
    let mut b = Bench::new();
    let plus = b.add(ComponentKind::ElectricSupply);
    let zero = b.add(ComponentKind::ElectricGround);
    let stop = b.add(pushbutton(true));
    let start = b.add(pushbutton(false));
    let hold = b.add(relay_contact("K1", false));
    let k1 = b.add(ComponentKind::RelayCoil {
        on_delay_s: 0.0,
        off_delay_s: 0.0,
    });
    let power = b.add(relay_contact("K1", false));
    let y1 = b.add(ComponentKind::SolenoidCoil);
    let lamp = b.add(ComponentKind::Lamp);
    // Rung 1: +24 - S2 - (S1 || K1) - K1 coil - 0 V
    b.connect(plus, 0, stop, 0);
    b.connect(stop, 1, start, 0);
    b.connect(stop, 1, hold, 0);
    b.connect(start, 1, k1, 0);
    b.connect(hold, 1, k1, 0);
    b.connect(k1, 1, zero, 0);
    // Rung 2: +24 - K1 - Y1 - 0 V, with a lamp in parallel
    b.connect(plus, 0, power, 0);
    b.connect(power, 1, y1, 0);
    b.connect(y1, 1, zero, 0);
    b.connect(power, 1, lamp, 0);
    b.connect(lamp, 1, zero, 0);
    // Air side
    let s = b.supply();
    let v = b.valve(ValveSpec::solenoid(Ways::W52, "Y1"));
    let c = b.add(ComponentKind::double_acting(100.0));
    b.connect(s, 0, v, 0);
    b.connect(v, 3, c, 0);
    b.connect(v, 1, c, 1);
    assert_eq!(b.ed.doc.component(k1).unwrap().label, "K1");
    assert_eq!(b.ed.doc.component(y1).unwrap().label, "Y1");

    let mut sim = b.sim();
    run(&mut sim, 0.2);
    assert!(!energized(&sim, k1) && !energized(&sim, lamp));
    sim.set_pressed(start, true, true);
    sim.advance(0.05);
    sim.set_pressed(start, true, false);
    sim.advance(0.05);
    assert!(
        energized(&sim, k1),
        "K1 holds itself after the button is released"
    );
    assert!(energized(&sim, lamp) && energized(&sim, y1));
    assert_eq!(
        sim.terminal_live(PortRef {
            component: y1,
            port: 0
        }),
        Some(true)
    );
    let t = time_until(&mut sim, 3.0, |s| position(s, c) >= 1.0);
    assert!(
        t.is_finite(),
        "Y1 switches the valve and the cylinder extends"
    );
    sim.set_pressed(stop, true, true);
    sim.advance(0.05);
    sim.set_pressed(stop, true, false);
    assert!(!energized(&sim, k1), "stop breaks the hold");
    let t = time_until(&mut sim, 3.0, |s| position(s, c) <= 0.0);
    assert!(t.is_finite(), "spring return retracts it");
    assert!(!sim.short_circuit());
}

#[test]
fn timer_relay_switches_after_its_delay() {
    let mut b = Bench::new();
    let plus = b.add(ComponentKind::ElectricSupply);
    let zero = b.add(ComponentKind::ElectricGround);
    let switch = b.add(ComponentKind::Contact {
        normally_closed: false,
        operation: fluidcraft_model::ContactOperation::Latching,
    });
    let k1 = b.add(ComponentKind::RelayCoil {
        on_delay_s: 1.0,
        off_delay_s: 0.5,
    });
    let contact = b.add(relay_contact("K1", false));
    let lamp = b.add(ComponentKind::Lamp);
    b.connect(plus, 0, switch, 0);
    b.connect(switch, 1, k1, 0);
    b.connect(k1, 1, zero, 0);
    b.connect(plus, 0, contact, 0);
    b.connect(contact, 1, lamp, 0);
    b.connect(lamp, 1, zero, 0);
    let mut sim = b.sim();
    click(&mut sim, switch);
    run(&mut sim, 0.9);
    assert!(
        energized(&sim, k1) && !energized(&sim, lamp),
        "not before 1 s"
    );
    run(&mut sim, 0.2);
    assert!(energized(&sim, lamp), "on after 1 s");
    click(&mut sim, switch);
    run(&mut sim, 0.4);
    assert!(energized(&sim, lamp), "off delay keeps it on");
    run(&mut sim, 0.2);
    assert!(!energized(&sim, lamp));
}

#[test]
fn pressure_switch_and_limit_switch_feed_the_control_circuit() {
    let mut b = Bench::new();
    let plus = b.add(ComponentKind::ElectricSupply);
    let zero = b.add(ComponentKind::ElectricGround);
    let ps = b.add(ComponentKind::PressureSwitch {
        normally_closed: false,
        threshold_bar: 3.0,
    });
    let limit = b.add(ComponentKind::Contact {
        normally_closed: false,
        operation: fluidcraft_model::ContactOperation::Limit { mark: "A1+".into() },
    });
    let h1 = b.add(ComponentKind::Lamp);
    let h2 = b.add(ComponentKind::Lamp);
    b.connect(plus, 0, ps, 0);
    b.connect(ps, 1, h1, 0);
    b.connect(h1, 1, zero, 0);
    b.connect(plus, 0, limit, 0);
    b.connect(limit, 1, h2, 0);
    b.connect(h2, 1, zero, 0);
    let s = b.supply();
    let v = b.valve(ValveSpec::push_button(Ways::W32));
    let c = b.add(with_marks(
        ComponentKind::single_acting(50.0),
        &[("A1+", 50.0)],
    ));
    b.connect(s, 0, v, 0);
    b.connect(v, 1, c, 0);
    b.connect(v, 1, ps, 2);
    let mut sim = b.sim();
    run(&mut sim, 0.2);
    assert!(!energized(&sim, h1) && !energized(&sim, h2));
    sim.set_pressed(v, true, true);
    time_until(&mut sim, 2.0, |s| position(s, c) >= 1.0);
    run(&mut sim, 0.2);
    assert!(energized(&sim, h1), "pressure above 3 bar");
    assert!(energized(&sim, h2), "rod at A1+");
    sim.set_pressed(v, true, false);
    run(&mut sim, 1.5);
    assert!(!energized(&sim, h1) && !energized(&sim, h2));
}

#[test]
fn a_short_circuit_switches_everything_off() {
    let mut b = Bench::new();
    let plus = b.add(ComponentKind::ElectricSupply);
    let zero = b.add(ComponentKind::ElectricGround);
    let lamp = b.add(ComponentKind::Lamp);
    let button = b.add(pushbutton(false));
    b.connect(plus, 0, lamp, 0);
    b.connect(lamp, 1, zero, 0);
    b.connect(plus, 0, button, 0);
    b.connect(button, 1, zero, 0);
    let mut sim = b.sim();
    sim.advance(0.01);
    assert!(energized(&sim, lamp) && !sim.short_circuit());
    sim.set_pressed(button, true, true);
    sim.advance(0.01);
    assert!(sim.short_circuit());
    assert!(!energized(&sim, lamp));
}

#[test]
fn a_reservoir_behind_a_throttle_delays_the_pressure_rise() {
    let rise_time = |with_tank: bool| {
        let mut b = Bench::new();
        let s = b.supply();
        let t = b.add(ComponentKind::Throttle { opening_pct: 10.0 });
        let g = b.add(ComponentKind::PressureGauge);
        b.connect(s, 0, t, 0);
        if !with_tank {
            b.connect(t, 1, g, 0);
        }
        if with_tank {
            // Air goes through the tank; a second port left open would vent it.
            let r = b.add(ComponentKind::Reservoir { volume_l: 0.4 });
            b.connect(t, 1, r, 0);
            b.connect(r, 1, g, 0);
        }
        let mut sim = b.sim();
        time_until(&mut sim, 30.0, |s| gauge(s, g) >= 3.0)
    };
    let bare = rise_time(false);
    let tank = rise_time(true);
    assert!(bare < 0.2, "{bare}");
    assert!(tank > 0.5 && tank.is_finite(), "{tank}");
}

#[test]
fn a_long_thin_tube_delays_and_smooths_a_signal() {
    let rise_time = |length_m: f64| {
        let mut b = Bench::new();
        let s = b.supply();
        let tube = b.add(ComponentKind::Tube {
            length_m,
            inner_diameter_mm: 1.0,
        });
        let g = b.add(ComponentKind::PressureGauge);
        b.connect(s, 0, tube, 0);
        b.connect(tube, 1, g, 0);
        let mut sim = b.sim();
        time_until(&mut sim, 30.0, |s| gauge(s, g) >= 5.0)
    };
    let short = rise_time(0.5);
    let long = rise_time(20.0);
    assert!(short.is_finite() && long.is_finite(), "{short} {long}");
    assert!(long > 5.0 * short, "short {short} s, long {long} s");
}
