use fluidcraft_model::{
    Actuator, Centre, Command, ComponentId, ComponentKind, Editor, Exhaust, Mark, Point, PortRef,
    ValveSpec, Ways, command::Outcome,
};

use crate::{PartView, Simulation, TraceKind};

pub(crate) struct Bench {
    pub(crate) ed: Editor,
}

impl Bench {
    pub(crate) fn new() -> Self {
        Self {
            ed: Editor::default(),
        }
    }

    pub(crate) fn hydraulic() -> Self {
        Self {
            ed: Editor::new(fluidcraft_model::Document::new(
                fluidcraft_model::Medium::Hydraulic,
            )),
        }
    }

    pub(crate) fn add(&mut self, kind: ComponentKind) -> ComponentId {
        match self.ed.execute(Command::AddComponent {
            kind,
            pos: Point::new(0.0, 0.0),
            rotation: 0,
        }) {
            Ok(Outcome::Component(id)) => id,
            other => panic!("{other:?}"),
        }
    }

    pub(crate) fn valve(&mut self, spec: ValveSpec) -> ComponentId {
        self.add(ComponentKind::Valve(spec))
    }

    pub(crate) fn supply(&mut self) -> ComponentId {
        self.add(ComponentKind::supply(6.0))
    }

    pub(crate) fn connect(&mut self, a: ComponentId, pa: usize, b: ComponentId, pb: usize) {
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

    pub(crate) fn sim(&self) -> Simulation {
        Simulation::new(&self.ed.doc)
    }
}

pub(crate) fn position(sim: &Simulation, id: ComponentId) -> f64 {
    match sim.view(id) {
        PartView::Cylinder { position, .. } => position,
        other => panic!("{other:?}"),
    }
}

pub(crate) fn gauge(sim: &Simulation, id: ComponentId) -> f64 {
    match sim.view(id) {
        PartView::Gauge { bar } => bar,
        other => panic!("{other:?}"),
    }
}

/// Run until `done` or `limit` seconds; return the time taken.
pub(crate) fn time_until(
    sim: &mut Simulation,
    limit: f64,
    done: impl Fn(&Simulation) -> bool,
) -> f64 {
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
pub(crate) fn run(sim: &mut Simulation, seconds: f64) {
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
    let c = b.add(ComponentKind::cylinder(20.0, 8.0, 300.0, 0.5));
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
    assert!(!sim.retune(f, &ComponentKind::supply(6.0)));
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
    assert!(sim.retune(s, &ComponentKind::supply(3.0)));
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

fn flow(sim: &Simulation, id: ComponentId) -> f64 {
    match sim.view(id) {
        PartView::Flow { l_min } => l_min,
        other => panic!("{other:?}"),
    }
}

#[test]
fn regulator_holds_its_set_pressure_and_relieves_above_it() {
    let mut b = Bench::new();
    let s = b.supply();
    let r = b.add(ComponentKind::PressureRegulator {
        set_bar: 3.0,
        service_unit: false,
        relieving: true,
    });
    let g = b.add(ComponentKind::PressureGauge);
    b.connect(s, 0, r, 0);
    b.connect(r, 1, g, 0);
    let mut sim = b.sim();
    run(&mut sim, 0.5);
    assert!((gauge(&sim, g) - 3.0).abs() < 0.25, "{}", gauge(&sim, g));
    // Turn it down while running: the outlet vents down to the new setting.
    assert!(sim.retune(
        r,
        &ComponentKind::PressureRegulator {
            set_bar: 1.5,
            service_unit: false,
            relieving: true
        }
    ));
    run(&mut sim, 1.0);
    assert!((gauge(&sim, g) - 1.5).abs() < 0.3, "{}", gauge(&sim, g));
}

#[test]
fn relief_valve_caps_the_pressure() {
    let mut b = Bench::new();
    let s = b.supply();
    let relief = b.add(ComponentKind::PressureReliefValve { set_bar: 4.0 });
    let throttle = b.add(ComponentKind::Throttle { opening_pct: 20.0 });
    let g = b.add(ComponentKind::PressureGauge);
    b.connect(s, 0, throttle, 0);
    b.connect(throttle, 1, g, 0);
    b.connect(throttle, 1, relief, 0);
    let mut sim = b.sim();
    run(&mut sim, 1.0);
    let p = gauge(&sim, g);
    assert!(p > 3.8 && p < 4.6, "{p}");
    assert!(sim.leak_l_per_min() < 0.1, "relief venting is not a leak");
}

#[test]
fn time_delay_valve_switches_later_with_a_smaller_opening() {
    let switch_time = |opening_pct: f64| {
        let mut b = Bench::new();
        let s = b.supply();
        let delay = b.add(ComponentKind::TimeDelayValve {
            normally_open: false,
            opening_pct,
        });
        let g = b.add(ComponentKind::PressureGauge);
        b.connect(s, 0, delay, 0);
        b.connect(s, 0, delay, 3); // signal at 12
        b.connect(delay, 1, g, 0);
        let mut sim = b.sim();
        time_until(&mut sim, 60.0, |s| gauge(s, g) > 3.0)
    };
    let fast = switch_time(100.0);
    let slow = switch_time(10.0);
    assert!(fast > 0.1 && fast.is_finite(), "{fast}");
    assert!(
        slow > 5.0 * fast && slow.is_finite(),
        "fast {fast} slow {slow}"
    );
}

#[test]
fn quick_exhaust_valve_speeds_up_the_return() {
    let retract = |quick: bool| {
        let mut b = Bench::new();
        let s = b.supply();
        let v = b.valve(ValveSpec::push_button(Ways::W32));
        let c = b.add(ComponentKind::single_acting(50.0));
        let t = b.add(ComponentKind::Throttle { opening_pct: 15.0 });
        b.connect(s, 0, v, 0);
        b.connect(v, 1, t, 0);
        if quick {
            let q = b.add(ComponentKind::QuickExhaustValve);
            b.connect(t, 1, q, 0);
            b.connect(q, 1, c, 0);
        } else {
            b.connect(t, 1, c, 0);
        }
        let mut sim = b.sim();
        sim.set_pressed(v, true, true);
        time_until(&mut sim, 5.0, |s| position(s, c) >= 1.0);
        run(&mut sim, 0.5);
        sim.set_pressed(v, true, false);
        time_until(&mut sim, 10.0, |s| position(s, c) <= 0.0)
    };
    let slow = retract(false);
    let quick = retract(true);
    assert!(slow.is_finite() && quick.is_finite(), "{slow} {quick}");
    assert!(quick * 1.5 < slow, "quick {quick} s vs {slow} s");
}

#[test]
fn piloted_check_valve_holds_the_cylinder_until_piloted() {
    let mut b = Bench::new();
    let s = b.supply();
    let v = b.valve(ValveSpec::push_button(Ways::W32));
    let pilot = b.valve(ValveSpec::push_button(Ways::W32));
    let check = b.add(ComponentKind::PilotedCheckValve {
        crack_bar: 0.1,
        pilot_bar: 1.8,
        pilot_closes: false,
    });
    let c = b.add(ComponentKind::single_acting(50.0));
    b.connect(s, 0, v, 0);
    b.connect(v, 1, check, 0);
    b.connect(check, 1, c, 0);
    b.connect(s, 0, pilot, 0);
    b.connect(pilot, 1, check, 2);
    let mut sim = b.sim();
    sim.set_pressed(v, true, true);
    time_until(&mut sim, 3.0, |s| position(s, c) >= 1.0);
    sim.set_pressed(v, true, false);
    run(&mut sim, 1.0);
    assert_eq!(position(&sim, c), 1.0, "the check valve traps the air");
    sim.set_pressed(pilot, true, true);
    let t = time_until(&mut sim, 3.0, |s| position(s, c) <= 0.0);
    assert!(t.is_finite(), "the pilot opens it and the spring retracts");
}

/// Speed just before the piston reaches the end, and the time to get there.
fn impact(cushion_mm: f64, force_n: f64) -> (f64, f64) {
    let mut b = Bench::new();
    let s = b.supply();
    let v = b.valve(ValveSpec::lever_detent(Ways::W52));
    let mut kind = ComponentKind::cylinder(20.0, 8.0, 100.0, 2.0);
    if let ComponentKind::DoubleActingCylinder { options, .. } = &mut kind {
        options.cushion_mm = cushion_mm;
        options.cushion_pct = 5.0;
        options.force_n = force_n;
    }
    let c = b.add(kind);
    b.connect(s, 0, v, 0);
    b.connect(v, 3, c, 0);
    b.connect(v, 1, c, 1);
    let mut sim = b.sim();
    run(&mut sim, 0.3);
    click(&mut sim, v);
    let start = sim.time();
    let mut last = 0.0;
    for _ in 0..50_000 {
        sim.advance(0.0002);
        if let PartView::Cylinder { position, speed } = sim.view(c) {
            if position >= 1.0 {
                break;
            }
            last = speed;
        }
    }
    (last, sim.time() - start)
}

#[test]
fn cushioning_softens_the_impact_and_force_slows_extension() {
    let (plain_speed, plain_time) = impact(0.0, 0.0);
    let (cushioned_speed, _) = impact(30.0, 0.0);
    assert!(plain_speed > 1.0, "{plain_speed}");
    assert!(
        cushioned_speed < 0.3 * plain_speed,
        "impact: plain {plain_speed} m/s, cushioned {cushioned_speed} m/s"
    );
    let (_, loaded_time) = impact(0.0, 120.0);
    assert!(
        loaded_time > 1.2 * plain_time,
        "plain {plain_time} s, 120 N against {loaded_time} s"
    );
}

#[test]
fn through_rod_cylinder_has_equal_force_both_ways() {
    let mut b = Bench::new();
    let s = b.supply();
    let v = b.valve(ValveSpec::lever_detent(Ways::W52));
    let mut kind = ComponentKind::cylinder(20.0, 8.0, 100.0, 0.5);
    if let ComponentKind::DoubleActingCylinder { through_rod, .. } = &mut kind {
        *through_rod = true;
    }
    let c = b.add(kind);
    b.connect(s, 0, v, 0);
    b.connect(v, 3, c, 0);
    b.connect(v, 1, c, 1);
    let mut sim = b.sim();
    run(&mut sim, 0.3);
    click(&mut sim, v);
    let out = time_until(&mut sim, 5.0, |s| position(s, c) >= 1.0);
    click(&mut sim, v);
    let back = time_until(&mut sim, 5.0, |s| position(s, c) <= 0.0);
    assert!(out.is_finite() && back.is_finite());
    assert!(
        (out - back).abs() < 0.25 * out.max(back),
        "out {out} back {back}"
    );
}

#[test]
fn semi_rotary_actuator_swings_and_air_motor_turns() {
    let mut b = Bench::new();
    let s = b.supply();
    let v = b.valve(ValveSpec::lever_detent(Ways::W52));
    let swing = b.add(ComponentKind::SemiRotaryActuator {
        swing_deg: 180.0,
        displacement_cm3: 20.0,
        inertia_kgcm2: 5.0,
    });
    let motor_valve = b.valve(ValveSpec::push_button(Ways::W32));
    let motor = b.add(ComponentKind::AirMotor {
        displacement_cm3: 10.0,
        load_nm: 0.1,
    });
    let meter = b.add(ComponentKind::FlowMeter);
    b.connect(s, 0, v, 0);
    b.connect(v, 3, swing, 0);
    b.connect(v, 1, swing, 1);
    b.connect(s, 0, motor_valve, 0);
    b.connect(motor_valve, 1, meter, 0);
    b.connect(meter, 1, motor, 0);
    let mut sim = b.sim();
    run(&mut sim, 0.3);
    click(&mut sim, v);
    let t = time_until(&mut sim, 5.0, |s| position(s, swing) >= 1.0);
    assert!(t.is_finite(), "swings to the end");
    sim.set_pressed(motor_valve, true, true);
    run(&mut sim, 1.0);
    let PartView::Motor { rpm, .. } = sim.view(motor) else {
        panic!()
    };
    assert!(rpm > 100.0, "{rpm} rpm");
    assert!(flow(&sim, meter) > 10.0, "{} l/min", flow(&sim, meter));
    sim.set_pressed(motor_valve, true, false);
    run(&mut sim, 3.0);
    let PartView::Motor { rpm, .. } = sim.view(motor) else {
        panic!()
    };
    assert!(rpm.abs() < 1.0, "stops: {rpm}");
}

#[test]
fn a_small_compressor_slows_the_cylinder() {
    let extend = |flow_l_min: f64| {
        let mut b = Bench::new();
        let s = b.add(ComponentKind::AirSupply {
            pressure_bar: 6.0,
            flow_l_min,
        });
        let v = b.valve(ValveSpec::lever_detent(Ways::W52));
        let c = b.add(ComponentKind::cylinder(50.0, 20.0, 200.0, 1.0));
        b.connect(s, 0, v, 0);
        b.connect(v, 3, c, 0);
        b.connect(v, 1, c, 1);
        let mut sim = b.sim();
        run(&mut sim, 1.0);
        click(&mut sim, v);
        time_until(&mut sim, 30.0, |s| position(s, c) >= 1.0)
    };
    let big = extend(2000.0);
    let small = extend(10.0);
    assert!(small > 2.0 * big, "{big} {small}");
}

#[test]
fn crossing_lines_do_not_connect() {
    // Two independent circuits drawn on top of each other share no air: only line ends
    // on ports or junctions join.
    let mut b = Bench::new();
    let s = b.supply();
    let g1 = b.add(ComponentKind::PressureGauge);
    let g2 = b.add(ComponentKind::PressureGauge);
    let j = b.add(ComponentKind::Junction);
    b.connect(s, 0, g1, 0);
    b.connect(j, 0, g2, 0);
    let mut sim = b.sim();
    run(&mut sim, 0.2);
    assert!(gauge(&sim, g1) > 5.0);
    assert!(gauge(&sim, g2).abs() < 0.01);
}

#[test]
fn ejector_and_suction_cup_hold_a_part_and_the_vacuum_switch_sees_it() {
    let mut b = Bench::new();
    let s = b.supply();
    let v = b.valve(ValveSpec::push_button(Ways::W32));
    let ejector = b.add(ComponentKind::VacuumGenerator {
        max_vacuum_bar: 0.85,
    });
    let cup = b.add(ComponentKind::SuctionCup {
        diameter_mm: 30.0,
        load_kg: 1.0,
    });
    let plus = b.add(ComponentKind::ElectricSupply);
    let zero = b.add(ComponentKind::ElectricGround);
    let switch = b.add(ComponentKind::VacuumSwitch {
        normally_closed: false,
        threshold_bar: 0.5,
    });
    let lamp = b.add(ComponentKind::Lamp);
    b.connect(s, 0, v, 0);
    b.connect(v, 1, ejector, 0);
    b.connect(ejector, 2, cup, 0);
    b.connect(ejector, 2, switch, 2);
    b.connect(plus, 0, switch, 0);
    b.connect(switch, 1, lamp, 0);
    b.connect(lamp, 1, zero, 0);
    let cup_view = |sim: &Simulation| match sim.view(cup) {
        PartView::Cup {
            vacuum_bar,
            part,
            holding,
        } => (vacuum_bar, part, holding),
        other => panic!("{other:?}"),
    };
    let mut sim = b.sim();
    sim.set_pressed(v, true, true);
    run(&mut sim, 0.5);
    let (open_vacuum, part, _) = cup_view(&sim);
    assert!(
        !part && open_vacuum < 0.3,
        "an open cup leaks: {open_vacuum}"
    );
    // Put a workpiece on the cup.
    click(&mut sim, cup);
    run(&mut sim, 0.5);
    let (vacuum, part, holding) = cup_view(&sim);
    assert!(part && holding, "{vacuum} bar");
    assert!(vacuum > 0.6, "{vacuum}");
    assert!(energized(&sim, lamp), "vacuum switch");
    assert!(sim.leak_l_per_min() < 0.5, "exhaust air is not a leak");
    // Supply off: the vacuum breaks down and the part drops.
    sim.set_pressed(v, true, false);
    run(&mut sim, 1.0);
    let (vacuum, _, holding) = cup_view(&sim);
    assert!(!holding && vacuum < 0.2, "{vacuum}");
}

#[test]
fn spring_extended_cylinder_retracts_on_air() {
    let mut b = Bench::new();
    let s = b.supply();
    let v = b.valve(ValveSpec::push_button(Ways::W32));
    let mut kind = ComponentKind::single_acting(50.0);
    if let ComponentKind::SingleActingCylinder { spring_extends, .. } = &mut kind {
        *spring_extends = true;
    }
    let c = b.add(kind);
    b.connect(s, 0, v, 0);
    b.connect(v, 1, c, 0);
    let mut sim = b.sim();
    run(&mut sim, 0.2);
    assert_eq!(position(&sim, c), 1.0, "rests extended");
    sim.set_pressed(v, true, true);
    assert!(time_until(&mut sim, 2.0, |s| position(s, c) <= 0.0).is_finite());
    sim.set_pressed(v, true, false);
    assert!(time_until(&mut sim, 3.0, |s| position(s, c) >= 1.0).is_finite());
}

#[test]
fn multi_position_cylinder_reaches_four_positions() {
    let mut b = Bench::new();
    let s = b.supply();
    let v1 = b.valve(ValveSpec::lever_detent(Ways::W52));
    let v2 = b.valve(ValveSpec::lever_detent(Ways::W52));
    let c = b.add(ComponentKind::MultiPositionCylinder {
        bore_mm: 20.0,
        stroke1_mm: 50.0,
        stroke2_mm: 100.0,
        load_kg: 0.5,
    });
    for (v, a, bb) in [(v1, 0, 1), (v2, 2, 3)] {
        b.connect(s, 0, v, 0);
        b.connect(v, 3, c, a);
        b.connect(v, 1, c, bb);
    }
    let mut sim = b.sim();
    run(&mut sim, 0.5);
    assert!(position(&sim, c) < 0.01);
    click(&mut sim, v1);
    run(&mut sim, 1.0);
    assert!(
        (position(&sim, c) - 1.0 / 3.0).abs() < 0.02,
        "{}",
        position(&sim, c)
    );
    click(&mut sim, v2);
    run(&mut sim, 1.0);
    assert!(position(&sim, c) > 0.99);
    click(&mut sim, v1);
    run(&mut sim, 1.0);
    assert!(
        (position(&sim, c) - 2.0 / 3.0).abs() < 0.02,
        "{}",
        position(&sim, c)
    );
}

#[test]
fn rodless_cylinder_is_equally_fast_both_ways() {
    let mut b = Bench::new();
    let s = b.supply();
    let v = b.valve(ValveSpec::lever_detent(Ways::W52));
    let mut kind = ComponentKind::cylinder(25.0, 10.0, 200.0, 1.0);
    if let ComponentKind::DoubleActingCylinder { rodless, .. } = &mut kind {
        *rodless = true;
    }
    let c = b.add(kind);
    b.connect(s, 0, v, 0);
    b.connect(v, 3, c, 0);
    b.connect(v, 1, c, 1);
    let mut sim = b.sim();
    run(&mut sim, 0.3);
    click(&mut sim, v);
    let out = time_until(&mut sim, 5.0, |s| position(s, c) >= 1.0);
    click(&mut sim, v);
    let back = time_until(&mut sim, 5.0, |s| position(s, c) <= 0.0);
    assert!(
        (out - back).abs() < 0.25 * out.max(back),
        "out {out} back {back}"
    );
}

#[test]
fn fluidic_muscle_contracts_less_under_a_heavier_load() {
    let contraction = |load_kg: f64| {
        let mut b = Bench::new();
        let s = b.supply();
        let v = b.valve(ValveSpec::push_button(Ways::W32));
        let m = b.add(ComponentKind::FluidicMuscle {
            diameter_mm: 20.0,
            length_mm: 200.0,
            load_kg,
        });
        b.connect(s, 0, v, 0);
        b.connect(v, 1, m, 0);
        let mut sim = b.sim();
        sim.set_pressed(v, true, true);
        run(&mut sim, 2.0);
        position(&sim, m)
    };
    let light = contraction(5.0);
    let heavy = contraction(100.0);
    assert!(light > 0.8, "{light}");
    assert!(
        heavy < light - 0.2 && heavy > 0.0,
        "light {light} heavy {heavy}"
    );
}

#[test]
fn orifice_shut_off_and_double_flow_control_restrict_as_set() {
    let rise = |kind: ComponentKind, toggle: bool| {
        let mut b = Bench::new();
        let s = b.supply();
        let r = b.add(kind);
        let g = b.add(ComponentKind::PressureGauge);
        let tank = b.add(ComponentKind::Reservoir { volume_l: 0.1 });
        b.connect(s, 0, r, 0);
        b.connect(r, 1, tank, 0);
        b.connect(tank, 1, g, 0);
        let mut sim = b.sim();
        if toggle {
            click(&mut sim, r);
        }
        time_until(&mut sim, 10.0, |s| gauge(s, g) >= 3.0)
    };
    let wide = rise(
        ComponentKind::Orifice {
            diameter_mm: 3.0,
            nozzle: false,
        },
        false,
    );
    let narrow = rise(
        ComponentKind::Orifice {
            diameter_mm: 0.5,
            nozzle: false,
        },
        false,
    );
    assert!(narrow > 5.0 * wide, "{wide} {narrow}");
    let closed = rise(ComponentKind::ShutOffValve { open: false }, false);
    let opened = rise(ComponentKind::ShutOffValve { open: false }, true);
    assert!(
        closed.is_infinite() && opened.is_finite(),
        "{closed} {opened}"
    );
    let forward_slow = rise(
        ComponentKind::DoubleFlowControl {
            opening_12_pct: 5.0,
            opening_21_pct: 100.0,
        },
        false,
    );
    let forward_fast = rise(
        ComponentKind::DoubleFlowControl {
            opening_12_pct: 100.0,
            opening_21_pct: 5.0,
        },
        false,
    );
    assert!(
        forward_slow > 4.0 * forward_fast,
        "{forward_slow} {forward_fast}"
    );
}

#[test]
fn pilot_to_close_check_valve_stops_the_flow() {
    let mut b = Bench::new();
    let s = b.supply();
    let pilot = b.valve(ValveSpec::push_button(Ways::W32));
    let check = b.add(ComponentKind::PilotedCheckValve {
        crack_bar: 0.1,
        pilot_bar: 1.8,
        pilot_closes: true,
    });
    let tank = b.add(ComponentKind::Reservoir { volume_l: 1.0 });
    let g = b.add(ComponentKind::PressureGauge);
    b.connect(s, 0, pilot, 0);
    b.connect(pilot, 1, check, 2);
    b.connect(s, 0, check, 0);
    b.connect(check, 1, tank, 0);
    b.connect(tank, 1, g, 0);
    let mut sim = b.sim();
    sim.set_pressed(pilot, true, true);
    run(&mut sim, 0.5);
    assert!(
        gauge(&sim, g) < 0.05,
        "closed by the pilot: {}",
        gauge(&sim, g)
    );
    sim.set_pressed(pilot, true, false);
    run(&mut sim, 3.0);
    assert!(gauge(&sim, g) > 3.0, "{}", gauge(&sim, g));
}

#[test]
fn non_relieving_regulator_and_pressure_control_valves() {
    // A non-relieving regulator does not vent an outlet pushed above its setting.
    let outlet_after_turn_down = |relieving: bool| {
        let mut b = Bench::new();
        let s = b.supply();
        let r = b.add(ComponentKind::PressureRegulator {
            set_bar: 4.0,
            service_unit: false,
            relieving,
        });
        let tank = b.add(ComponentKind::Reservoir { volume_l: 0.2 });
        let g = b.add(ComponentKind::PressureGauge);
        b.connect(s, 0, r, 0);
        b.connect(r, 1, tank, 0);
        b.connect(tank, 1, g, 0);
        let mut sim = b.sim();
        run(&mut sim, 2.0);
        sim.retune(
            r,
            &ComponentKind::PressureRegulator {
                set_bar: 2.0,
                service_unit: false,
                relieving,
            },
        );
        run(&mut sim, 2.0);
        gauge(&sim, g)
    };
    assert!(outlet_after_turn_down(true) < 2.4);
    assert!(outlet_after_turn_down(false) > 3.7);
    // Opening pressure-control valve: nothing passes until the inlet exceeds the setting.
    let downstream = |supply_bar: f64| {
        let mut b = Bench::new();
        let s = b.add(ComponentKind::supply(supply_bar));
        let pcv = b.add(ComponentKind::PressureControlValve {
            set_bar: 4.0,
            opening: true,
        });
        let tank = b.add(ComponentKind::Reservoir { volume_l: 0.1 });
        let g = b.add(ComponentKind::PressureGauge);
        b.connect(s, 0, pcv, 0);
        b.connect(pcv, 1, tank, 0);
        b.connect(tank, 1, g, 0);
        let mut sim = b.sim();
        run(&mut sim, 2.0);
        gauge(&sim, g)
    };
    assert!(downstream(3.0) < 0.05);
    assert!(downstream(6.0) > 1.0);
}

#[test]
fn two_hand_block_needs_both_hands_at_once() {
    let fired = |delay: f64| {
        let mut b = Bench::new();
        let s = b.supply();
        let left = b.valve(ValveSpec::push_button(Ways::W32));
        let right = b.valve(ValveSpec::push_button(Ways::W32));
        let block = b.add(ComponentKind::TwoHandBlock { window_s: 0.5 });
        let g = b.add(ComponentKind::PressureGauge);
        b.connect(s, 0, left, 0);
        b.connect(s, 0, right, 0);
        b.connect(s, 0, block, 0);
        b.connect(left, 1, block, 1);
        b.connect(right, 1, block, 2);
        b.connect(block, 3, g, 0);
        let mut sim = b.sim();
        sim.set_pressed(left, true, true);
        run(&mut sim, delay);
        sim.set_pressed(right, true, true);
        run(&mut sim, 0.5);
        let on = gauge(&sim, g) > 3.0;
        sim.set_pressed(left, true, false);
        run(&mut sim, 0.5);
        (on, gauge(&sim, g) > 3.0)
    };
    assert_eq!(
        fired(0.1),
        (true, false),
        "together: on, and off when one hand lets go"
    );
    assert!(!fired(1.5).0, "one hand after the other is refused");
}

/// A three-step ring of stepper modules: step 1 extends, step 2 retracts, step 3 waits
/// for the rod to be back and starts the next cycle. Each step is set by the previous
/// step's output plus its condition, and reset by the next step's output.
#[test]
fn stepper_modules_run_a_cylinder_back_and_forth() {
    let mut b = Bench::new();
    let s = b.supply();
    let steps = [
        b.add(ComponentKind::StepperModule { start: false }),
        b.add(ComponentKind::StepperModule { start: false }),
        b.add(ComponentKind::StepperModule { start: true }),
    ];
    let back1 = b.valve(ValveSpec::roller(Ways::W32, "A1-"));
    let front = b.valve(ValveSpec::roller(Ways::W32, "A1+"));
    let back2 = b.valve(ValveSpec::roller(Ways::W32, "A1-"));
    let memory = b.valve(ValveSpec::double_pilot(Ways::W52));
    let c = b.add(with_marks(
        ComponentKind::double_acting(100.0),
        &[("A1-", 0.0), ("A1+", 100.0)],
    ));
    // Stepper ports: P 0, Yn 1, Zn 2, X 3, A 4.
    for (i, st) in steps.iter().enumerate() {
        let prev = steps[(i + 2) % 3];
        let next = steps[(i + 1) % 3];
        b.connect(s, 0, *st, 0);
        b.connect(prev, 4, *st, 1);
        b.connect(next, 4, *st, 2);
    }
    for (roller, st) in [(back1, steps[0]), (front, steps[1]), (back2, steps[2])] {
        b.connect(s, 0, roller, 0);
        b.connect(roller, 1, st, 3);
    }
    b.connect(steps[0], 4, memory, 5); // step 1: extend
    b.connect(steps[1], 4, memory, 6); // step 2: retract
    b.connect(s, 0, memory, 0);
    b.connect(memory, 3, c, 0);
    b.connect(memory, 1, c, 1);
    let mut sim = b.sim();
    let (mut strokes, mut out) = (0, false);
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
    assert!(strokes >= 3, "{strokes} strokes in 4 s");
}

#[test]
fn counter_switches_at_its_preset_and_resets() {
    let mut b = Bench::new();
    let s = b.supply();
    let pulse = b.valve(ValveSpec::push_button(Ways::W32));
    let reset = b.valve(ValveSpec::push_button(Ways::W32));
    let counter = b.add(ComponentKind::PneumaticCounter { preset: 3 });
    let g = b.add(ComponentKind::PressureGauge);
    b.connect(s, 0, pulse, 0);
    b.connect(s, 0, reset, 0);
    b.connect(s, 0, counter, 0);
    b.connect(pulse, 1, counter, 1);
    b.connect(reset, 1, counter, 2);
    b.connect(counter, 3, g, 0);
    let mut sim = b.sim();
    for i in 1..=3 {
        sim.set_pressed(pulse, true, true);
        run(&mut sim, 0.2);
        sim.set_pressed(pulse, true, false);
        run(&mut sim, 0.2);
        assert_eq!(
            sim.view(counter),
            PartView::Count {
                count: i,
                preset: 3
            }
        );
        assert_eq!(gauge(&sim, g) > 3.0, i >= 3, "after pulse {i}");
    }
    sim.set_pressed(reset, true, true);
    run(&mut sim, 0.3);
    assert_eq!(
        sim.view(counter),
        PartView::Count {
            count: 0,
            preset: 3
        }
    );
    assert!(gauge(&sim, g) < 0.5);
}

#[test]
fn proportional_valve_speed_follows_its_command() {
    let extend = |pct: f64| {
        let mut b = Bench::new();
        let s = b.supply();
        let v = b.add(ComponentKind::ProportionalValve {
            command_pct: pct,
            flow_l_min: 200.0,
        });
        let c = b.add(ComponentKind::cylinder(32.0, 12.0, 200.0, 1.0));
        b.connect(s, 0, v, 0);
        b.connect(v, 3, c, 0);
        b.connect(v, 1, c, 1);
        let mut sim = b.sim();
        time_until(&mut sim, 20.0, |s| position(s, c) >= 1.0)
    };
    let full = extend(100.0);
    let quarter = extend(25.0);
    assert!(full.is_finite() && quarter > 2.0 * full, "{full} {quarter}");
    assert!(extend(0.0).is_infinite(), "closed in the middle");
}

#[test]
fn history_records_pressures_and_switching_states_and_exports_csv() {
    let mut b = Bench::new();
    let s = b.supply();
    let g = b.add(ComponentKind::PressureGauge);
    let plus = b.add(ComponentKind::ElectricSupply);
    let zero = b.add(ComponentKind::ElectricGround);
    let button = b.add(ComponentKind::Contact {
        normally_closed: false,
        operation: fluidcraft_model::ContactOperation::PushButton,
    });
    let lamp = b.add(ComponentKind::Lamp);
    b.connect(s, 0, g, 0);
    b.connect(plus, 0, button, 0);
    b.connect(button, 1, lamp, 0);
    b.connect(lamp, 1, zero, 0);
    let mut sim = b.sim();
    run(&mut sim, 0.1);
    sim.set_pressed(button, true, true);
    run(&mut sim, 0.1);
    let h = sim.history();
    let kinds: Vec<TraceKind> = h.traces.iter().map(|t| t.kind).collect();
    assert!(kinds.contains(&TraceKind::Pressure));
    assert!(kinds.contains(&TraceKind::Binary));
    let lamp_trace = h.traces.iter().find(|t| t.id == lamp).unwrap();
    assert_eq!(lamp_trace.values.first().copied(), Some(0.0));
    assert_eq!(lamp_trace.values.last().copied(), Some(1.0));
    let csv = h.to_csv(|t| format!("c{}", t.id.0));
    let header = csv.lines().next().unwrap();
    assert!(header.starts_with("time_s,"));
    assert!(header.contains("[bar]"));
    assert_eq!(csv.lines().count(), h.times.len() + 1);
}

pub(crate) fn tandem_valve() -> ValveSpec {
    let mut v = ValveSpec::new(
        Ways::W43,
        vec![Actuator::Lever, Actuator::Spring],
        vec![Actuator::Lever, Actuator::Spring],
    );
    v.centre = Centre::Tandem;
    v.flow_l_min = 40.0;
    v
}

/// Power unit (10 l/min, 60 bar) - 4/3 tandem lever valve - cylinder 40/22 x 200 mm.
/// Returns the bench and (unit, valve, cylinder, gauge on P).
fn hydraulic_bench(load_force: f64) -> (Bench, [ComponentId; 4]) {
    let mut b = Bench::hydraulic();
    let unit = b.add(ComponentKind::PowerUnit {
        flow_l_min: 10.0,
        max_bar: 60.0,
    });
    let v = b.valve(tandem_valve());
    let mut kind = ComponentKind::cylinder(40.0, 22.0, 200.0, 20.0);
    if let ComponentKind::DoubleActingCylinder { options, .. } = &mut kind {
        options.force_n = load_force;
    }
    let c = b.add(kind);
    let g = b.add(ComponentKind::PressureGauge);
    b.connect(unit, 0, v, 0); // P
    b.connect(v, 2, unit, 1); // T
    b.connect(v, 3, c, 0); // A
    b.connect(v, 1, c, 1); // B
    b.connect(unit, 0, g, 0);
    (b, [unit, v, c, g])
}

#[test]
fn hydraulic_cylinder_speed_is_pump_flow_over_piston_area() {
    let (b, [_, v, c, _]) = hydraulic_bench(0.0);
    let mut sim = b.sim();
    assert!(sim.is_hydraulic());
    run(&mut sim, 0.3);
    sim.set_pressed(v, true, true);
    time_until(&mut sim, 5.0, |s| position(s, c) >= 0.25);
    let t0 = sim.time();
    let t = time_until(&mut sim, 5.0, |s| position(s, c) >= 0.75);
    let speed = 0.1 / t;
    let expected = 10.0 / 60_000.0 / (std::f64::consts::PI * 0.04 * 0.04 / 4.0);
    assert!(
        (speed - expected).abs() < 0.1 * expected,
        "{speed:.4} m/s, expected {expected:.4} (from t = {t0:.2})"
    );
    assert!(sim.leak_l_per_min() < 0.1, "{}", sim.leak_l_per_min());
}

#[test]
fn hydraulic_relief_holds_the_stall_pressure_and_tandem_centre_unloads() {
    let (b, [_, v, c, g]) = hydraulic_bench(0.0);
    let mut sim = b.sim();
    sim.set_pressed(v, true, true);
    time_until(&mut sim, 5.0, |s| position(s, c) >= 1.0);
    run(&mut sim, 0.5);
    let stall = gauge(&sim, g);
    assert!(stall > 55.0 && stall < 75.0, "stall {stall} bar");
    sim.set_pressed(v, true, false);
    run(&mut sim, 0.5);
    let idle = gauge(&sim, g);
    assert!(idle < 8.0, "tandem centre: pump idles at {idle} bar");
    assert_eq!(position(&sim, c), 1.0, "and the cylinder holds");
}

#[test]
fn pressure_compensated_flow_control_keeps_the_speed_under_load() {
    let speed = |load: f64| {
        let (mut b, [unit, v, c, _]) = hydraulic_bench(load);
        // Meter-in: the flow control sits between the valve's A and the cylinder.
        b.ed.doc
            .lines
            .retain(|l| !(l.touches(c) && (l.a.port == 0 || l.b.port == 0) && (l.touches(v))));
        let fc = b.add(ComponentKind::FlowControlValve {
            flow_l_min: 4.0,
            bypass: true,
        });
        b.connect(v, 3, fc, 0);
        b.connect(fc, 1, c, 0);
        let _ = unit;
        let mut sim = b.sim();
        sim.set_pressed(v, true, true);
        time_until(&mut sim, 10.0, |s| position(s, c) >= 0.25);
        let t = time_until(&mut sim, 10.0, |s| position(s, c) >= 0.75);
        0.1 / t
    };
    let expected = 4.0 / 60_000.0 / (std::f64::consts::PI * 0.04 * 0.04 / 4.0);
    let light = speed(0.0);
    let heavy = speed(5_000.0);
    assert!(
        (light - expected).abs() < 0.15 * expected,
        "{light} vs {expected}"
    );
    assert!(
        (heavy - light).abs() < 0.15 * light,
        "light {light} heavy {heavy}"
    );
}

#[test]
fn hydraulic_motor_turns_at_flow_over_displacement() {
    let mut b = Bench::hydraulic();
    let unit = b.add(ComponentKind::PowerUnit {
        flow_l_min: 10.0,
        max_bar: 100.0,
    });
    let m = b.add(ComponentKind::AirMotor {
        displacement_cm3: 8.0,
        load_nm: 2.0,
    });
    b.connect(unit, 0, m, 0);
    b.connect(m, 1, unit, 1);
    let mut sim = b.sim();
    run(&mut sim, 1.0);
    let PartView::Motor { rpm, .. } = sim.view(m) else {
        panic!()
    };
    assert!(
        rpm > 1000.0 && rpm < 1300.0,
        "{rpm} rpm (10 l/min / 8 cm³ = 1250)"
    );
}

#[test]
fn hydraulic_motor_under_load_keeps_its_volumetric_efficiency() {
    let mut b = Bench::hydraulic();
    let unit = b.add(ComponentKind::PowerUnit {
        flow_l_min: 10.0,
        max_bar: 100.0,
    });
    // 6 Nm on 8 cm³/rev takes about 50 bar.
    let m = b.add(ComponentKind::AirMotor {
        displacement_cm3: 8.0,
        load_nm: 6.0,
    });
    b.connect(unit, 0, m, 0);
    b.connect(m, 1, unit, 1);
    let mut sim = b.sim();
    run(&mut sim, 1.5);
    let PartView::Motor { rpm, .. } = sim.view(m) else {
        panic!()
    };
    assert!(rpm > 1170.0 && rpm < 1270.0, "{rpm} rpm, expected ~1250");
}

#[test]
fn accumulator_keeps_the_pressure_up_after_the_pump_stops() {
    let hold = |with_accumulator: bool| {
        let mut b = Bench::hydraulic();
        let unit = b.add(ComponentKind::PowerUnit {
            flow_l_min: 10.0,
            max_bar: 60.0,
        });
        let check = b.add(ComponentKind::check_valve());
        let g = b.add(ComponentKind::PressureGauge);
        let leak = b.add(ComponentKind::Orifice {
            diameter_mm: 0.3,
            nozzle: false,
        });
        let tank = b.add(ComponentKind::Tank);
        b.connect(unit, 0, check, 0);
        b.connect(check, 1, g, 0);
        b.connect(check, 1, leak, 0);
        b.connect(leak, 1, tank, 0);
        if with_accumulator {
            let acc = b.add(ComponentKind::Accumulator {
                volume_l: 0.7,
                precharge_bar: 20.0,
            });
            b.connect(check, 1, acc, 0);
        }
        let mut sim = b.sim();
        run(&mut sim, 6.0);
        let charged = gauge(&sim, g);
        sim.retune(
            unit,
            &ComponentKind::PowerUnit {
                flow_l_min: 0.1,
                max_bar: 60.0,
            },
        );
        let t = time_until(&mut sim, 30.0, |s| gauge(s, g) < 10.0);
        (charged, t)
    };
    let (charged_bare, bare) = hold(false);
    let (charged_acc, with_acc) = hold(true);
    assert!(
        charged_bare > 50.0 && charged_acc > 40.0,
        "{charged_bare} {charged_acc}"
    );
    assert!(bare < 0.5, "without: {bare} s");
    assert!(
        with_acc > 10.0 * bare.max(0.01),
        "with accumulator: {with_acc} s"
    );
}

#[test]
fn a_pump_without_relief_stays_finite() {
    let mut b = Bench::hydraulic();
    let pump = b.add(ComponentKind::pump(20.0, false, 0.0));
    let g = b.add(ComponentKind::PressureGauge);
    b.connect(pump, 0, g, 0);
    let mut sim = b.sim();
    run(&mut sim, 2.0);
    let p = gauge(&sim, g);
    assert!(p.is_finite() && p > 100.0 && p <= 1000.0, "{p}");
}

#[test]
fn electric_counter_switches_at_its_preset_and_resets() {
    let mut b = Bench::new();
    let plus = b.add(ComponentKind::ElectricSupply);
    let zero = b.add(ComponentKind::ElectricGround);
    let pulse = b.add(pushbutton(false));
    let reset = b.add(pushbutton(false));
    let counter = b.add(ComponentKind::CounterCoil { preset: 3 });
    let contact = b.add(relay_contact("K1", false));
    let lamp = b.add(ComponentKind::Lamp);
    assert_eq!(b.ed.doc.component(counter).unwrap().label, "K1");
    b.connect(plus, 0, pulse, 0);
    b.connect(pulse, 1, counter, 0);
    b.connect(counter, 1, zero, 0);
    b.connect(plus, 0, reset, 0);
    b.connect(reset, 1, counter, 2);
    b.connect(counter, 3, zero, 0);
    b.connect(plus, 0, contact, 0);
    b.connect(contact, 1, lamp, 0);
    b.connect(lamp, 1, zero, 0);
    let mut sim = b.sim();
    let tap = |sim: &mut Simulation, id| {
        sim.set_pressed(id, true, true);
        run(sim, 0.02);
        sim.set_pressed(id, true, false);
    };
    let count = |sim: &Simulation| match sim.view(counter) {
        PartView::Count { count, .. } => count,
        _ => u32::MAX,
    };
    for n in 1..=2 {
        tap(&mut sim, pulse);
        run(&mut sim, 0.05);
        assert_eq!(count(&sim), n);
        assert!(!energized(&sim, lamp), "not before the preset");
    }
    // Holding the button is one pulse, not many.
    sim.set_pressed(pulse, true, true);
    run(&mut sim, 0.2);
    sim.set_pressed(pulse, true, false);
    run(&mut sim, 0.05);
    assert_eq!(count(&sim), 3);
    assert!(energized(&sim, lamp), "its contact closes at the preset");
    tap(&mut sim, pulse);
    run(&mut sim, 0.05);
    assert_eq!(count(&sim), 3, "stays at the preset");
    // Reset blocks counting while held.
    sim.set_pressed(reset, true, true);
    run(&mut sim, 0.05);
    tap(&mut sim, pulse);
    run(&mut sim, 0.05);
    assert_eq!(count(&sim), 0);
    sim.set_pressed(reset, true, false);
    run(&mut sim, 0.05);
    assert!(!energized(&sim, lamp));
}

#[test]
fn proximity_sensor_switches_at_its_mark() {
    let mut b = Bench::new();
    let plus = b.add(ComponentKind::ElectricSupply);
    let zero = b.add(ComponentKind::ElectricGround);
    let sensor = b.add(ComponentKind::Contact {
        normally_closed: false,
        operation: fluidcraft_model::ContactOperation::Proximity {
            sensor: fluidcraft_model::ProximitySensor::Magnetic,
            mark: "B2".into(),
        },
    });
    assert!(b.ed.doc.component(sensor).unwrap().label.starts_with('B'));
    let lamp = b.add(ComponentKind::Lamp);
    b.connect(plus, 0, sensor, 0);
    b.connect(sensor, 1, lamp, 0);
    b.connect(lamp, 1, zero, 0);
    let s = b.supply();
    let v = b.valve(ValveSpec::push_button(Ways::W32));
    let c = b.add(with_marks(
        ComponentKind::single_acting(50.0),
        &[("B2", 50.0)],
    ));
    b.connect(s, 0, v, 0);
    b.connect(v, 1, c, 0);
    let mut sim = b.sim();
    run(&mut sim, 0.2);
    assert!(!energized(&sim, lamp));
    sim.set_pressed(v, true, true);
    let t = time_until(&mut sim, 2.0, |s| position(s, c) >= 1.0);
    assert!(t.is_finite());
    run(&mut sim, 0.01);
    assert!(energized(&sim, lamp), "the piston is at B2");
    sim.set_pressed(v, true, false);
    time_until(&mut sim, 3.0, |s| position(s, c) <= 0.0);
    assert!(!energized(&sim, lamp));
}

/// Three push-button 3/2 valves feeding a three-input logic group, a gauge on its output.
fn logic_group_bench(and: bool) -> (Simulation, [ComponentId; 3], ComponentId) {
    let mut b = Bench::new();
    let s = b.supply();
    let group = b.add(ComponentKind::LogicGroup { and });
    let meter = b.add(ComponentKind::PressureGauge);
    let mut valves = [ComponentId(0); 3];
    for (i, v) in valves.iter_mut().enumerate() {
        *v = b.valve(ValveSpec::push_button(Ways::W32));
        b.connect(s, 0, *v, 0);
        b.connect(*v, 1, group, i);
    }
    b.connect(group, 3, meter, 0);
    (b.sim(), valves, meter)
}

#[test]
fn three_fold_or_group_passes_any_input() {
    let (mut sim, valves, meter) = logic_group_bench(false);
    run(&mut sim, 0.2);
    assert!(gauge(&sim, meter) < 0.5);
    sim.set_pressed(valves[2], true, true);
    run(&mut sim, 0.5);
    assert!(gauge(&sim, meter) > 5.0, "input 3 alone is enough");
}

#[test]
fn three_fold_and_group_needs_all_inputs() {
    let (mut sim, valves, meter) = logic_group_bench(true);
    sim.set_pressed(valves[0], true, true);
    sim.set_pressed(valves[1], true, true);
    run(&mut sim, 0.5);
    assert!(gauge(&sim, meter) < 0.5, "two of three are not enough");
    sim.set_pressed(valves[2], true, true);
    run(&mut sim, 0.5);
    assert!(gauge(&sim, meter) > 5.0);
}

#[test]
fn step_sequencer_runs_its_steps_on_acknowledgements() {
    let mut b = Bench::new();
    let s = b.supply();
    let seq = b.add(ComponentKind::StepSequencer { steps: 2 });
    let start = b.valve(ValveSpec::push_button(Ways::W32));
    let ack1 = b.valve(ValveSpec::push_button(Ways::W32));
    let ack2 = b.valve(ValveSpec::push_button(Ways::W32));
    let (g1, g2) = (
        b.add(ComponentKind::PressureGauge),
        b.add(ComponentKind::PressureGauge),
    );
    b.connect(s, 0, seq, 0);
    for v in [start, ack1, ack2] {
        b.connect(s, 0, v, 0);
    }
    // Ports: P, St, L, A1, X1, A2, X2.
    b.connect(start, 1, seq, 1);
    b.connect(seq, 3, g1, 0);
    b.connect(ack1, 1, seq, 4);
    b.connect(seq, 5, g2, 0);
    b.connect(ack2, 1, seq, 6);
    let mut sim = b.sim();
    let step = |sim: &Simulation| match sim.view(seq) {
        PartView::Count { count, .. } => count,
        _ => u32::MAX,
    };
    run(&mut sim, 0.2);
    assert_eq!(step(&sim), 0, "waits for a start");
    let pulse = |sim: &mut Simulation, v| {
        sim.set_pressed(v, true, true);
        run(sim, 0.3);
        sim.set_pressed(v, true, false);
        run(sim, 0.3);
    };
    pulse(&mut sim, start);
    assert_eq!(step(&sim), 1);
    assert!(gauge(&sim, g1) > 4.0 && gauge(&sim, g2) < 0.5, "A1 on");
    pulse(&mut sim, ack1);
    assert_eq!(step(&sim), 2);
    assert!(
        gauge(&sim, g1) < 0.5 && gauge(&sim, g2) > 4.0,
        "A2 on, A1 vented"
    );
    pulse(&mut sim, ack2);
    assert_eq!(step(&sim), 0, "done, waiting again");
    assert!(gauge(&sim, g2) < 0.5);
}

/// Does a two-piston cylinder extend against a 550 N force, with one or both pistons fed?
/// One 32 mm piston manages about 480 N at 6 bar, two about twice that.
fn tandem_lifts(both: bool) -> bool {
    let mut b = Bench::new();
    let s = b.supply();
    let v = b.valve(ValveSpec::push_button(Ways::W52));
    let c = b.add(ComponentKind::TandemCylinder {
        bore_mm: 32.0,
        rod_mm: 12.0,
        stroke_mm: 100.0,
        load_kg: 1.0,
        marks: Vec::new(),
        options: fluidcraft_model::CylinderOptions {
            force_n: 550.0,
            ..Default::default()
        },
    });
    // Valve 4 -> A1 (and A2), 2 -> B1 (and B2).
    b.connect(s, 0, v, 0);
    b.connect(v, 3, c, 0);
    b.connect(v, 1, c, 1);
    if both {
        b.connect(v, 3, c, 2);
        b.connect(v, 1, c, 3);
    }
    let mut sim = b.sim();
    run(&mut sim, 0.2);
    sim.set_pressed(v, true, true);
    time_until(&mut sim, 3.0, |s| position(s, c) >= 1.0).is_finite()
}

#[test]
fn two_piston_cylinder_pushes_about_twice_as_hard() {
    assert!(!tandem_lifts(false), "one piston stalls against 550 N");
    assert!(tandem_lifts(true), "both pistons push it out");
}

#[test]
fn rodless_drive_follows_its_mounted_valve() {
    let mut b = Bench::new();
    let s = b.supply();
    let drive = b.add(ComponentKind::ValveDrive {
        bore_mm: 25.0,
        stroke_mm: 200.0,
        load_kg: 1.0,
        marks: vec![Mark {
            label: "a1".into(),
            position_mm: 200.0,
        }],
        valve: ValveSpec::push_button(Ways::W52),
    });
    assert_eq!(
        b.ed.doc.component(drive).unwrap().kind.ports().len(),
        3,
        "1, 3 and 5 outside"
    );
    b.connect(s, 0, drive, 0);
    let mut sim = b.sim();
    run(&mut sim, 0.3);
    assert!(position(&sim, drive) <= 0.01, "rests retracted");
    assert!(sim.is_manual(drive));
    sim.set_pressed(drive, true, true);
    let t = time_until(&mut sim, 5.0, |s| position(s, drive) >= 1.0);
    assert!(t.is_finite(), "the mounted valve extends it");
    sim.set_pressed(drive, true, false);
    let t = time_until(&mut sim, 5.0, |s| position(s, drive) <= 0.0);
    assert!(t.is_finite(), "and the spring return retracts it");
}

/// Setpoint W1 and position sensor B1 into a PID controller, whose output drives a
/// proportional 5/3 valve feeding cylinder A1.
fn position_loop(kp: f64, ki: f64) -> (Simulation, Bench, ComponentId, ComponentId) {
    let mut b = Bench::new();
    let s = b.supply();
    let valve = b.add(ComponentKind::ProportionalValve {
        command_pct: 0.0,
        flow_l_min: 400.0,
    });
    let cyl = b.add(ComponentKind::double_acting(200.0));
    assert_eq!(b.ed.doc.component(cyl).unwrap().label, "A1");
    let w = b.add(ComponentKind::AnalogSetpoint { volts: 5.0 });
    let sensor = b.add(ComponentKind::AnalogPositionSensor {
        cylinder: "A1".into(),
    });
    let pid = b.add(ComponentKind::Controller {
        kp,
        ki,
        kd: 0.0,
        out_min_v: -10.0,
        setpoint_weight: 1.0,
        d_filter_s: 0.0,
        out_max_v: 10.0,
    });
    b.connect(s, 0, valve, 0);
    b.connect(valve, 3, cyl, 0); // 4 -> A
    b.connect(valve, 1, cyl, 1); // 2 -> B
    b.connect(w, 0, pid, 0); // W
    b.connect(sensor, 0, pid, 1); // X
    b.connect(pid, 2, valve, 5); // Y -> U
    let sim = b.sim();
    (sim, b, cyl, w)
}

#[test]
fn closed_loop_holds_a_cylinder_at_its_setpoint() {
    let (mut sim, b, cyl, w) = position_loop(3.0, 0.5);
    run(&mut sim, 4.0);
    let at = position(&sim, cyl);
    assert!((at - 0.5).abs() < 0.05, "settles near 50 % ({at:.3})");
    // A new setpoint while running: 8 V.
    let mut kind = b.ed.doc.component(w).unwrap().kind.clone();
    if let ComponentKind::AnalogSetpoint { volts } = &mut kind {
        *volts = 8.0;
    }
    assert!(sim.retune(w, &kind));
    run(&mut sim, 4.0);
    let at = position(&sim, cyl);
    assert!((at - 0.8).abs() < 0.05, "follows to 80 % ({at:.3})");
    match sim.view(w) {
        PartView::Signal { volts } => assert!((volts - 8.0).abs() < 1e-9),
        other => panic!("{other:?}"),
    }
}

#[test]
fn analog_setpoint_drives_a_proportional_regulator() {
    let mut b = Bench::new();
    let s = b.supply();
    let reg = b.add(ComponentKind::ProportionalRegulator { command_v: 1.0 });
    let meter = b.add(ComponentKind::PressureGauge);
    let w = b.add(ComponentKind::AnalogSetpoint { volts: 3.0 });
    b.connect(s, 0, reg, 0);
    b.connect(reg, 1, meter, 0);
    b.connect(w, 0, reg, 2);
    let mut sim = b.sim();
    run(&mut sim, 1.0);
    let p = gauge(&sim, meter);
    assert!(
        (p - 3.0).abs() < 0.3,
        "3 V sets 3 bar, not its own 1 bar ({p:.2})"
    );
}

#[test]
fn analog_comparator_switches_a_lamp_from_a_pressure_sensor() {
    let mut b = Bench::new();
    let plus = b.add(ComponentKind::ElectricSupply);
    let zero = b.add(ComponentKind::ElectricGround);
    let cmp = b.add(ComponentKind::AnalogComparator {
        normally_closed: false,
        threshold_v: 5.0,
    });
    let lamp = b.add(ComponentKind::Lamp);
    b.connect(plus, 0, cmp, 0);
    b.connect(cmp, 1, lamp, 0);
    b.connect(lamp, 1, zero, 0);
    let s = b.supply();
    let v = b.valve(ValveSpec::push_button(Ways::W32));
    let sensor = b.add(ComponentKind::AnalogPressureSensor { range_bar: 10.0 });
    b.connect(s, 0, v, 0);
    b.connect(v, 1, sensor, 0);
    b.connect(sensor, 1, cmp, 2);
    let mut sim = b.sim();
    run(&mut sim, 0.3);
    assert!(!energized(&sim, lamp));
    sim.set_pressed(v, true, true);
    run(&mut sim, 0.5);
    match sim.view(sensor) {
        PartView::Signal { volts } => assert!(volts > 5.5, "6 bar reads about 6 V ({volts})"),
        other => panic!("{other:?}"),
    }
    assert!(energized(&sim, lamp), "above 5 V the contact closes");
}

#[test]
fn analog_pressure_sensor_reads_oil_and_switches_a_lamp() {
    // The control parts are shared by both media: the same sensor and comparator work on
    // an oil network.
    let mut b = Bench::hydraulic();
    let plus = b.add(ComponentKind::ElectricSupply);
    let zero = b.add(ComponentKind::ElectricGround);
    let cmp = b.add(ComponentKind::AnalogComparator {
        normally_closed: false,
        threshold_v: 5.0,
    });
    let lamp = b.add(ComponentKind::Lamp);
    b.connect(plus, 0, cmp, 0);
    b.connect(cmp, 1, lamp, 0);
    b.connect(lamp, 1, zero, 0);
    let unit = b.add(ComponentKind::PowerUnit {
        flow_l_min: 10.0,
        max_bar: 60.0,
    });
    let sensor = b.add(ComponentKind::AnalogPressureSensor { range_bar: 100.0 });
    b.connect(unit, 0, sensor, 0);
    b.connect(sensor, 1, cmp, 2);
    let mut sim = b.sim();
    run(&mut sim, 1.0);
    match sim.view(sensor) {
        PartView::Signal { volts } => {
            assert!(
                volts > 5.5 && volts < 6.5,
                "60 bar of 100 reads 6 V ({volts})"
            )
        }
        other => panic!("{other:?}"),
    }
    assert!(energized(&sim, lamp), "above 5 V the contact closes");
}

#[test]
fn analog_signals_do_not_join_air_or_24_v() {
    let mut b = Bench::new();
    let plus = b.add(ComponentKind::ElectricSupply);
    let w = b.add(ComponentKind::AnalogSetpoint { volts: 1.0 });
    let s = b.supply();
    for (a, pa) in [(plus, 0), (s, 0)] {
        let r = b.ed.execute(Command::Connect {
            a: PortRef {
                component: w,
                port: 0,
            },
            b: PortRef {
                component: a,
                port: pa,
            },
        });
        assert!(
            matches!(r, Err(fluidcraft_model::ModelError::MixedDomains)),
            "{r:?}"
        );
    }
}

#[test]
fn the_closed_loop_example_settles_at_half_stroke() {
    let (_, doc) = fluidcraft_model::examples::all()
        .into_iter()
        .find(|(name, _)| name.starts_with("Closed-loop"))
        .expect("the example");
    let cyl = doc
        .components
        .iter()
        .find(|c| c.label == "A1")
        .map(|c| c.id)
        .expect("A1");
    let mut sim = Simulation::new(&doc);
    run(&mut sim, 4.0);
    let at = position(&sim, cyl);
    assert!((at - 0.5).abs() < 0.05, "{at:.3}");
}

#[test]
fn relay_autotune_tunes_the_closed_loop_and_it_holds_a_new_setpoint() {
    use crate::{Autotune, TuningRule};
    let (_, doc) = fluidcraft_model::examples::all()
        .into_iter()
        .find(|(name, _)| name.starts_with("Closed-loop"))
        .expect("the example");
    let find = |label: &str, kind: fn(&ComponentKind) -> bool| {
        doc.components
            .iter()
            .find(|c| (label.is_empty() || c.label == label) && kind(&c.kind))
            .map(|c| c.id)
            .expect("component")
    };
    let cyl = find("A1", |_| true);
    let pid = find("", |k| matches!(k, ComponentKind::Controller { .. }));
    let w = find("", |k| matches!(k, ComponentKind::AnalogSetpoint { .. }));
    let mut sim = Simulation::new(&doc);
    run(&mut sim, 3.0);
    assert!(sim.start_autotune(pid, TuningRule::SomeOvershoot));
    assert!(matches!(
        sim.autotune(pid),
        Some(Autotune::Running { cycles: 0 })
    ));
    let mut ended = Vec::new();
    for _ in 0..600 {
        run(&mut sim, 0.1);
        ended = sim.take_autotunes();
        if !ended.is_empty() {
            break;
        }
    }
    let [(id, Autotune::Done { kp, ki, kd, ku, tu })] = ended.as_slice() else {
        panic!("{ended:?}");
    };
    assert_eq!(*id, pid);
    assert!(*ku > 0.0 && *tu > 0.01 && *tu < 10.0, "Ku {ku}, Tu {tu}");
    assert!(*kp > 0.0 && *ki > 0.0 && *kd > 0.0, "{kp} {ki} {kd}");
    assert!(
        sim.take_autotunes().is_empty(),
        "each outcome is handed out once"
    );
    assert!(matches!(sim.autotune(pid), Some(Autotune::Done { .. })));
    // With the tuned gains the loop follows a new setpoint.
    assert!(sim.retune(w, &ComponentKind::AnalogSetpoint { volts: 3.0 }));
    run(&mut sim, 5.0);
    let at = position(&sim, cyl);
    assert!((at - 0.3).abs() < 0.05, "{at:.3}");
}

#[test]
fn relay_autotune_reports_a_loop_that_does_not_respond() {
    use crate::{Autotune, TuningRule};
    // X is a fixed voltage: the relay switches once and nothing ever answers.
    let mut b = Bench::new();
    let w = b.add(ComponentKind::AnalogSetpoint { volts: 5.0 });
    let x = b.add(ComponentKind::AnalogSetpoint { volts: 3.0 });
    let pid = b.add(ComponentKind::Controller {
        kp: 1.0,
        ki: 0.0,
        kd: 0.0,
        out_min_v: 0.0,
        setpoint_weight: 1.0,
        d_filter_s: 0.0,
        out_max_v: 10.0,
    });
    let cmp = b.add(ComponentKind::AnalogComparator {
        normally_closed: false,
        threshold_v: 5.0,
    });
    b.connect(w, 0, pid, 0);
    b.connect(x, 0, pid, 1);
    b.connect(pid, 2, cmp, 2);
    let lone = b.add(ComponentKind::Controller {
        kp: 1.0,
        ki: 0.0,
        kd: 0.0,
        out_min_v: 0.0,
        setpoint_weight: 1.0,
        d_filter_s: 0.0,
        out_max_v: 10.0,
    });
    let mut sim = b.sim();
    assert!(
        !sim.start_autotune(lone, TuningRule::default()),
        "X and Y unwired"
    );
    assert!(sim.start_autotune(pid, TuningRule::default()));
    run(&mut sim, 125.0);
    let ended = sim.take_autotunes();
    assert!(
        matches!(ended.as_slice(), [(id, Autotune::Failed(_))] if *id == pid),
        "{ended:?}"
    );
}

#[test]
fn tuning_rules_follow_their_tables() {
    use crate::TuningRule;
    let (kp, ki, kd) = TuningRule::ZieglerNichols.gains(10.0, 2.0);
    assert!((kp - 6.0).abs() < 1e-9 && (ki - 6.0).abs() < 1e-9 && (kd - 1.5).abs() < 1e-9);
    let (kp, ki, kd) = TuningRule::TyreusLuyben.gains(2.2, 1.0);
    assert!((kp - 1.0).abs() < 1e-9 && (ki - 1.0 / 2.2).abs() < 1e-9);
    assert!((kd - 1.0 / 6.3).abs() < 1e-9);
    for r in TuningRule::ALL {
        assert_eq!(TuningRule::from_id(r.id()), Some(r));
        let (kp, ki, kd) = r.gains(1e9, 1e-9);
        assert!(
            kp <= 1000.0 && ki <= 1000.0 && kd <= 100.0,
            "clamped to valid gains"
        );
    }
}

fn volts(sim: &Simulation, id: ComponentId) -> f64 {
    match sim.view(id) {
        PartView::Signal { volts } => volts,
        other => panic!("{other:?}"),
    }
}

#[test]
fn two_point_controller_switches_with_hysteresis() {
    let mut b = Bench::new();
    let plus = b.add(ComponentKind::ElectricSupply);
    let zero = b.add(ComponentKind::ElectricGround);
    let ctl = b.add(ComponentKind::TwoPointController { hysteresis_v: 0.5 });
    let lamp = b.add(ComponentKind::Lamp);
    let w = b.add(ComponentKind::AnalogSetpoint { volts: 5.0 });
    let x = b.add(ComponentKind::AnalogSetpoint { volts: 4.9 });
    b.connect(plus, 0, ctl, 0);
    b.connect(ctl, 1, lamp, 0);
    b.connect(lamp, 1, zero, 0);
    b.connect(w, 0, ctl, 2);
    b.connect(x, 0, ctl, 3);
    let mut sim = b.sim();
    let at = |sim: &mut Simulation, v: f64| {
        assert!(sim.retune(x, &ComponentKind::AnalogSetpoint { volts: v }));
        run(sim, 0.01);
        energized(sim, lamp)
    };
    assert!(!at(&mut sim, 4.9), "inside the band: stays off");
    assert!(at(&mut sim, 4.7), "0.3 V low: on");
    assert!(at(&mut sim, 5.1), "inside the band: stays on");
    assert!(!at(&mut sim, 5.3), "0.3 V high: off");
    // Live: a wider band.
    assert!(sim.retune(
        ctl,
        &ComponentKind::TwoPointController { hysteresis_v: 1.0 }
    ));
    assert!(!at(&mut sim, 4.7), "0.3 V low is inside the wider band");
}

#[test]
fn three_point_controller_raises_holds_and_lowers() {
    let mut b = Bench::new();
    let plus = b.add(ComponentKind::ElectricSupply);
    let zero = b.add(ComponentKind::ElectricGround);
    let ctl = b.add(ComponentKind::ThreePointController {
        deadband_v: 0.3,
        hysteresis_v: 0.1,
    });
    let raise = b.add(ComponentKind::Lamp);
    let lower = b.add(ComponentKind::Lamp);
    let w = b.add(ComponentKind::AnalogSetpoint { volts: 5.0 });
    let x = b.add(ComponentKind::AnalogSetpoint { volts: 5.0 });
    b.connect(plus, 0, ctl, 0);
    b.connect(ctl, 1, raise, 0);
    b.connect(raise, 1, zero, 0);
    b.connect(plus, 0, ctl, 2);
    b.connect(ctl, 3, lower, 0);
    b.connect(lower, 1, zero, 0);
    b.connect(w, 0, ctl, 4);
    b.connect(x, 0, ctl, 5);
    let mut sim = b.sim();
    let at = |sim: &mut Simulation, v: f64| {
        assert!(sim.retune(x, &ComponentKind::AnalogSetpoint { volts: v }));
        run(sim, 0.01);
        (energized(sim, raise), energized(sim, lower))
    };
    assert_eq!(at(&mut sim, 5.0), (false, false), "on target: hold");
    assert_eq!(at(&mut sim, 4.6), (true, false), "0.4 V low: raise");
    assert_eq!(
        at(&mut sim, 4.75),
        (true, false),
        "still outside the hysteresis"
    );
    assert_eq!(at(&mut sim, 4.85), (false, false), "inside: hold");
    assert_eq!(at(&mut sim, 5.4), (false, true), "0.4 V high: lower");
    assert_eq!(at(&mut sim, 5.0), (false, false));
}

#[test]
fn function_blocks_sum_scale_ramp_and_lag() {
    let mut b = Bench::new();
    let a = b.add(ComponentKind::AnalogSetpoint { volts: 2.0 });
    let bb = b.add(ComponentKind::AnalogSetpoint { volts: 1.0 });
    let sum = b.add(ComponentKind::AnalogSum {
        gain_a: 1.0,
        gain_b: -1.0,
        offset_v: 0.5,
    });
    let scale = b.add(ComponentKind::AnalogScale {
        gain: 4.0,
        offset_v: 0.0,
        min_v: -10.0,
        max_v: 5.0,
    });
    let ramp = b.add(ComponentKind::AnalogRateLimiter { rate_v_s: 2.0 });
    let lag = b.add(ComponentKind::AnalogLag { time_s: 0.5 });
    b.connect(a, 0, sum, 0);
    b.connect(bb, 0, sum, 1);
    b.connect(sum, 2, scale, 0);
    b.connect(scale, 1, ramp, 0);
    b.connect(sum, 2, lag, 0);
    let mut sim = b.sim();
    run(&mut sim, 0.5);
    assert!((volts(&sim, sum) - 1.5).abs() < 1e-9, "2 - 1 + 0.5");
    assert!(
        (volts(&sim, scale) - 5.0).abs() < 1e-9,
        "4 x 1.5 = 6, limited to 5"
    );
    let lagged = volts(&sim, lag);
    let expect = 1.5 * (1.0 - (-1.0f64).exp());
    assert!(
        (lagged - expect).abs() < 0.01,
        "one time constant: {lagged:.3}"
    );
    assert!((volts(&sim, ramp) - 1.0).abs() < 0.01, "2 V/s for 0.5 s");
    run(&mut sim, 2.0);
    assert!((volts(&sim, ramp) - 5.0).abs() < 1e-6, "reached its input");
    assert!(sim.retune(
        scale,
        &ComponentKind::AnalogScale {
            gain: 2.0,
            offset_v: 0.0,
            min_v: -10.0,
            max_v: 10.0,
        }
    ));
    run(&mut sim, 0.01);
    assert!((volts(&sim, scale) - 3.0).abs() < 1e-9, "live gain");
    assert!(
        !sim.retune(scale, &ComponentKind::AnalogLag { time_s: 1.0 }),
        "kind stays"
    );
}

#[test]
fn pid_derivative_ignores_setpoint_steps_and_weights_the_setpoint() {
    let mut b = Bench::new();
    let w = b.add(ComponentKind::AnalogSetpoint { volts: 0.0 });
    let x = b.add(ComponentKind::AnalogSetpoint { volts: 0.0 });
    let pid = b.add(ComponentKind::Controller {
        kp: 0.0,
        ki: 0.0,
        kd: 1.0,
        out_min_v: -10.0,
        out_max_v: 10.0,
        setpoint_weight: 1.0,
        d_filter_s: 0.0,
    });
    let pw = b.add(ComponentKind::Controller {
        kp: 1.0,
        ki: 0.0,
        kd: 0.0,
        out_min_v: -10.0,
        out_max_v: 10.0,
        setpoint_weight: 0.5,
        d_filter_s: 0.0,
    });
    let lamp_in = b.add(ComponentKind::AnalogComparator {
        normally_closed: false,
        threshold_v: 0.0,
    });
    b.connect(w, 0, pid, 0);
    b.connect(x, 0, pid, 1);
    b.connect(pid, 2, lamp_in, 2);
    b.connect(w, 0, pw, 0);
    b.connect(x, 0, pw, 1);
    let mut sim = b.sim();
    run(&mut sim, 0.01);
    assert!(sim.retune(w, &ComponentKind::AnalogSetpoint { volts: 4.0 }));
    sim.advance(crate::DT);
    assert_eq!(volts(&sim, pid), 0.0, "no derivative kick from W");
    assert!(
        (volts(&sim, pw) - 2.0).abs() < 1e-9,
        "Kp (b W - X) = 0.5 x 4"
    );
    // A measurement step does move the derivative term (against it).
    assert!(sim.retune(x, &ComponentKind::AnalogSetpoint { volts: 1.0 }));
    sim.advance(crate::DT);
    assert!(volts(&sim, pid) < -1.0, "{}", volts(&sim, pid));
}

fn example(name: &str) -> fluidcraft_model::Document {
    fluidcraft_model::examples::all()
        .into_iter()
        .find(|(n, _)| n.starts_with(name))
        .map(|(_, d)| d)
        .expect("the example")
}

#[test]
fn two_point_example_keeps_the_reservoir_between_its_limits() {
    let doc = example("Two-point pressure");
    let sensor = doc
        .components
        .iter()
        .find(|c| matches!(c.kind, ComponentKind::AnalogPressureSensor { .. }))
        .map(|c| c.id)
        .expect("sensor");
    let mut sim = Simulation::new(&doc);
    run(&mut sim, 8.0);
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for _ in 0..1200 {
        run(&mut sim, 0.01);
        let v = volts(&sim, sensor);
        lo = lo.min(v);
        hi = hi.max(v);
    }
    assert!(lo > 3.2 && lo < 3.8, "refills near 3.5 bar: {lo:.2}");
    assert!(hi > 4.2 && hi < 4.9, "stops near 4.5 bar: {hi:.2}");
}

#[test]
fn three_point_example_follows_the_ramp_and_holds_in_the_dead_band() {
    let doc = example("Three-point position");
    let cyl = doc
        .components
        .iter()
        .find(|c| c.label == "A1")
        .map(|c| c.id)
        .expect("A1");
    let ctl = doc
        .components
        .iter()
        .find(|c| matches!(c.kind, ComponentKind::ThreePointController { .. }))
        .map(|c| c.id)
        .expect("controller");
    let mut sim = Simulation::new(&doc);
    run(&mut sim, 1.0);
    let early = position(&sim, cyl);
    assert!(early < 0.3, "the ramp holds it back: {early:.3}");
    run(&mut sim, 5.0);
    let at = position(&sim, cyl);
    assert!((at - 0.5).abs() < 0.05, "{at:.3}");
    assert!(
        matches!(
            sim.view(ctl),
            PartView::ThreePoint {
                raise: false,
                lower: false
            }
        ),
        "holding: {:?}",
        sim.view(ctl)
    );
}

fn find_kind(doc: &fluidcraft_model::Document, f: fn(&ComponentKind) -> bool) -> ComponentId {
    doc.components
        .iter()
        .find(|c| f(&c.kind))
        .map(|c| c.id)
        .expect("component")
}

#[test]
fn accumulator_charging_example_cycles_between_its_limits() {
    let doc = example("Accumulator charging");
    let sensor = find_kind(&doc, |k| {
        matches!(k, ComponentKind::AnalogPressureSensor { .. })
    });
    let mut sim = Simulation::new(&doc);
    run(&mut sim, 10.0);
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for _ in 0..1000 {
        run(&mut sim, 0.01);
        let v = volts(&sim, sensor);
        lo = lo.min(v);
        hi = hi.max(v);
    }
    assert!(lo > 3.5 && lo < 4.5, "recharges near 40 bar: {lo:.2}");
    assert!(hi > 5.5 && hi < 6.6, "unloads near 60 bar: {hi:.2}");
}

#[test]
fn pid_ramp_example_follows_the_ramp_and_settles() {
    let doc = example("PID with setpoint ramp");
    let cyl = find_kind(&doc, |k| {
        matches!(k, ComponentKind::DoubleActingCylinder { .. })
    });
    let mut sim = Simulation::new(&doc);
    run(&mut sim, 3.0);
    let mid = position(&sim, cyl);
    assert!((mid - 0.3).abs() < 0.08, "on the ramp at 3 s: {mid:.3}");
    run(&mut sim, 9.0);
    let end = position(&sim, cyl);
    assert!((end - 0.8).abs() < 0.04, "settled: {end:.3}");
}

#[test]
fn soft_pressure_example_rises_like_a_first_order_lag() {
    let doc = example("Soft pressure build-up");
    let gauge = find_kind(&doc, |k| matches!(k, ComponentKind::PressureGauge));
    let mut sim = Simulation::new(&doc);
    run(&mut sim, 0.5);
    let early = super::tests::gauge(&sim, gauge);
    run(&mut sim, 5.5);
    let end = super::tests::gauge(&sim, gauge);
    assert!(
        (end - 5.0).abs() < 0.4,
        "reaches the setpoint: {end:.2} bar"
    );
    assert!(early < 0.6 * end, "no jolt: {early:.2} bar after 0.5 s");
}
