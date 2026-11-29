//! Bench tests for the hydraulic extras and air-over-oil circuits.

use fluidcraft_model::{ComponentId, ComponentKind, ValveSpec, Ways};

use crate::tests::{Bench, gauge, position, run, tandem_valve, time_until};
use crate::{PartView, Simulation};

const PUMP_L_MIN: f64 = 10.0;

fn area(d_mm: f64) -> f64 {
    std::f64::consts::PI * (d_mm / 1000.0).powi(2) / 4.0
}

fn pump_flow(sim: &Simulation, id: ComponentId) -> f64 {
    match sim.view(id) {
        PartView::Flow { l_min } => l_min,
        other => panic!("{other:?}"),
    }
}

/// Speed over the middle half of the stroke, m/s.
fn mid_stroke_speed(sim: &mut Simulation, cyl: ComponentId, stroke_m: f64, out: bool) -> f64 {
    let (from, to) = if out { (0.25, 0.75) } else { (0.75, 0.25) };
    let reached = |s: &Simulation, at: f64| {
        if out {
            position(s, cyl) >= at
        } else {
            position(s, cyl) <= at
        }
    };
    time_until(sim, 10.0, |s| reached(s, from));
    let t = time_until(sim, 10.0, |s| reached(s, to));
    0.5 * stroke_m / t
}

/// Pump (100 bar relief) feeding a pilot-operated relief and a gauge, with the vent port
/// set up by `vent`.
fn pilot_relief_pressure(vent: impl FnOnce(&mut Bench, ComponentId)) -> f64 {
    let mut b = Bench::hydraulic();
    let unit = b.add(ComponentKind::PowerUnit {
        flow_l_min: PUMP_L_MIN,
        max_bar: 100.0,
    });
    let relief = b.add(ComponentKind::PilotRelief { set_bar: 60.0 });
    let g = b.add(ComponentKind::PressureGauge);
    b.connect(unit, 0, relief, 0);
    b.connect(unit, 0, g, 0);
    vent(&mut b, relief);
    let mut sim = b.sim();
    run(&mut sim, 1.5);
    gauge(&sim, g)
}

#[test]
fn pilot_operated_relief_relieves_unloads_and_follows_a_remote_valve() {
    let plugged = pilot_relief_pressure(|_, _| {});
    assert!(plugged > 57.0 && plugged < 72.0, "plugged X: {plugged} bar");
    let vented = pilot_relief_pressure(|b, relief| {
        let tank = b.add(ComponentKind::Tank);
        b.connect(relief, 1, tank, 0);
    });
    assert!(vented < 15.0, "X to tank unloads: {vented} bar");
    let remote = pilot_relief_pressure(|b, relief| {
        let r = b.add(ComponentKind::PressureReliefValve { set_bar: 25.0 });
        b.connect(relief, 1, r, 0);
    });
    assert!(
        remote > 24.0 && remote < 42.0,
        "remote relief at 25 bar: {remote} bar"
    );
}

/// 40/22 cylinder with a load pulling the rod out, lowered through the tandem valve, with
/// or without a counterbalance valve in the rod-side line.
fn lowering_speed(counterbalance: bool) -> (f64, f64) {
    let mut b = Bench::hydraulic();
    let unit = b.add(ComponentKind::PowerUnit {
        flow_l_min: PUMP_L_MIN,
        max_bar: 100.0,
    });
    let v = b.valve(tandem_valve());
    let mut kind = ComponentKind::cylinder(40.0, 22.0, 200.0, 50.0);
    if let ComponentKind::DoubleActingCylinder { options, .. } = &mut kind {
        options.force_n = -5_000.0;
    }
    let c = b.add(kind);
    b.connect(unit, 0, v, 0);
    b.connect(v, 2, unit, 1);
    b.connect(v, 3, c, 0);
    if counterbalance {
        let cb = b.add(ComponentKind::CounterbalanceValve {
            set_bar: 80.0,
            pilot_ratio: 3.0,
        });
        b.connect(c, 1, cb, 0);
        b.connect(cb, 1, v, 1);
        b.connect(cb, 2, v, 3);
    } else {
        b.connect(v, 1, c, 1);
    }
    let mut sim = b.sim();
    // The oil in the rod side compresses a little as it takes the load, then holds.
    run(&mut sim, 0.5);
    let settled = position(&sim, c);
    run(&mut sim, 1.0);
    let held = position(&sim, c) - settled;
    sim.set_pressed(v, true, true);
    (held, mid_stroke_speed(&mut sim, c, 0.2, true))
}

#[test]
fn counterbalance_valve_holds_a_running_load_to_pump_speed() {
    let pump_speed = PUMP_L_MIN / 60_000.0 / area(40.0);
    let (held, controlled) = lowering_speed(true);
    assert!(
        held < 0.002,
        "holds the load in the centre position: {held}"
    );
    assert!(
        (controlled - pump_speed).abs() < 0.15 * pump_speed,
        "{controlled:.3} m/s, pump alone gives {pump_speed:.3}"
    );
    let (_, runaway) = lowering_speed(false);
    assert!(
        runaway > 1.3 * pump_speed,
        "without it the load runs ahead of the pump: {runaway:.3} m/s"
    );
}

/// A pump straight into a 40/22 cylinder's cap side (rod side to the tank).
fn pump_bench(pump: ComponentKind) -> (Simulation, ComponentId, ComponentId) {
    let mut b = Bench::hydraulic();
    let p = b.add(pump);
    let relief = b.add(ComponentKind::PressureReliefValve { set_bar: 80.0 });
    let c = b.add(ComponentKind::cylinder(40.0, 22.0, 200.0, 20.0));
    let tank = b.add(ComponentKind::Tank);
    b.connect(p, 0, c, 0);
    b.connect(p, 0, relief, 0);
    b.connect(c, 1, tank, 0);
    (b.sim(), p, c)
}

#[test]
fn variable_pump_sets_the_speed_and_a_compensator_stops_delivery_at_its_pressure() {
    let full = PUMP_L_MIN / 60_000.0 / area(40.0);
    let mut half = ComponentKind::pump(PUMP_L_MIN, true, 0.0);
    if let ComponentKind::HydraulicPump {
        displacement_pct, ..
    } = &mut half
    {
        *displacement_pct = 50.0;
    }
    let (mut sim, _, c) = pump_bench(half);
    let speed = mid_stroke_speed(&mut sim, c, 0.2, true);
    assert!(
        (speed - 0.5 * full).abs() < 0.1 * full,
        "{speed:.4} m/s at half displacement, full is {full:.4}"
    );

    let (mut sim, p, c) = pump_bench(ComponentKind::pump(PUMP_L_MIN, true, 50.0));
    time_until(&mut sim, 10.0, |s| position(s, c) >= 1.0);
    run(&mut sim, 1.0);
    let held = sim.port_bar(fluidcraft_model::PortRef {
        component: p,
        port: 0,
    });
    assert!(held > 44.0 && held < 51.0, "compensator holds {held} bar");
    assert!(
        pump_flow(&sim, p) < 0.3,
        "and delivers almost nothing: {} l/min",
        pump_flow(&sim, p)
    );
    assert!(sim.leak_l_per_min() < 0.1, "nothing over the relief valve");
}

#[test]
fn regenerative_circuit_extends_at_flow_over_rod_area() {
    let mut b = Bench::hydraulic();
    let unit = b.add(ComponentKind::PowerUnit {
        flow_l_min: PUMP_L_MIN,
        max_bar: 100.0,
    });
    let mut spec = ValveSpec::lever_detent(Ways::W32);
    spec.flow_l_min = 40.0;
    let v = b.valve(spec);
    let c = b.add(ComponentKind::cylinder(40.0, 22.0, 400.0, 20.0));
    b.connect(unit, 0, v, 0);
    b.connect(v, 2, unit, 1);
    b.connect(v, 1, c, 0);
    // The rod side stays on the pressure line: its oil joins the pump's on the way out.
    b.connect(unit, 0, c, 1);
    let mut sim = b.sim();
    run(&mut sim, 0.3);
    assert!(
        position(&sim, c) < 0.01,
        "pressure on the rod side holds it in"
    );
    sim.set_pressed(v, true, true);
    sim.set_pressed(v, true, false);
    let out = mid_stroke_speed(&mut sim, c, 0.4, true);
    let expected = PUMP_L_MIN / 60_000.0 / area(22.0);
    assert!(
        (out - expected).abs() < 0.15 * expected,
        "{out:.3} m/s, expected {expected:.3}"
    );
    sim.set_pressed(v, true, true);
    sim.set_pressed(v, true, false);
    let back = mid_stroke_speed(&mut sim, c, 0.4, false);
    let annulus = PUMP_L_MIN / 60_000.0 / (area(40.0) - area(22.0));
    assert!(
        (back - annulus).abs() < 0.15 * annulus,
        "retracts at {back:.3}, expected {annulus:.3}"
    );
}

#[test]
fn hydraulic_cylinder_cushion_brakes_without_a_pressure_spike() {
    let mut b = Bench::hydraulic();
    let unit = b.add(ComponentKind::PowerUnit {
        flow_l_min: PUMP_L_MIN,
        max_bar: 60.0,
    });
    let v = b.valve(tandem_valve());
    let mut kind = ComponentKind::cylinder(40.0, 22.0, 200.0, 20.0);
    if let ComponentKind::DoubleActingCylinder { options, .. } = &mut kind {
        options.cushion_mm = 20.0;
    }
    let c = b.add(kind);
    let g = b.add(ComponentKind::PressureGauge);
    b.connect(unit, 0, v, 0);
    b.connect(v, 2, unit, 1);
    b.connect(v, 3, c, 0);
    b.connect(v, 1, c, 1);
    b.connect(v, 1, g, 0);
    let mut sim = b.sim();
    sim.set_pressed(v, true, true);
    let mut peak: f64 = 0.0;
    let mut end_speed = f64::INFINITY;
    for _ in 0..1000 {
        sim.advance(0.005);
        peak = peak.max(gauge(&sim, g));
        if let PartView::Cylinder { position, speed } = sim.view(c)
            && position > 0.97
            && position < 1.0
        {
            end_speed = end_speed.min(speed.abs());
        }
    }
    let free = PUMP_L_MIN / 60_000.0 / area(40.0);
    assert_eq!(position(&sim, c), 1.0, "still reaches the end");
    assert!(
        end_speed < 0.6 * free,
        "slows in the cushion: {end_speed:.3}"
    );
    assert!(peak < 250.0, "cushion pressure peak {peak:.0} bar");
}

/// Supply - 5/2 lever valve - two air-oil tanks - hydraulic cylinder, metered on the oil
/// side by a throttle in the rod-side line.
#[test]
fn air_over_oil_drives_a_cylinder_smoothly_with_air_control() {
    let mut b = Bench::new();
    let s = b.supply();
    let v = b.valve(ValveSpec::lever_detent(Ways::W52));
    let tank_a = b.add(ComponentKind::AirOilTank { volume_l: 0.5 });
    let tank_b = b.add(ComponentKind::AirOilTank { volume_l: 0.5 });
    let throttle = b.add(ComponentKind::OneWayFlowControl { opening_pct: 20.0 });
    let c = b.add(ComponentKind::cylinder(32.0, 12.0, 100.0, 2.0));
    b.connect(s, 0, v, 0);
    b.connect(v, 3, tank_a, 0);
    b.connect(v, 1, tank_b, 0);
    b.connect(tank_a, 1, c, 0);
    // Meter-out: free flow into the rod side, throttled out of it.
    b.connect(tank_b, 1, throttle, 0);
    b.connect(throttle, 1, c, 1);
    let mut sim = b.sim();
    assert!(sim.is_oil(c) && sim.is_oil(throttle) && !sim.is_oil(v));
    run(&mut sim, 0.3);
    assert!(position(&sim, c) < 0.01);
    sim.set_pressed(v, true, true);
    sim.set_pressed(v, true, false);
    let out = time_until(&mut sim, 10.0, |s| position(s, c) >= 1.0);
    assert!(out.is_finite() && out > 0.3, "extends, metered: {out} s");
    let level = |sim: &Simulation, id| match sim.view(id) {
        PartView::Level { fill } => fill,
        other => panic!("{other:?}"),
    };
    assert!(
        level(&sim, tank_a) < 0.5 && level(&sim, tank_b) > 0.5,
        "oil moved from tank A to tank B: {} {}",
        level(&sim, tank_a),
        level(&sim, tank_b)
    );
    sim.set_pressed(v, true, true);
    sim.set_pressed(v, true, false);
    let back = time_until(&mut sim, 10.0, |s| position(s, c) <= 0.0);
    assert!(back.is_finite(), "retracts");
    assert!(sim.leak_l_per_min() < 0.5, "{}", sim.leak_l_per_min());
}

#[test]
fn pressure_intensifier_multiplies_the_air_pressure_into_oil() {
    let mut b = Bench::new();
    let s = b.supply();
    let v = b.valve(ValveSpec::push_button(Ways::W32));
    let booster = b.add(ComponentKind::PressureIntensifier {
        ratio: 10.0,
        air_bore_mm: 80.0,
        stroke_mm: 60.0,
    });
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
    let c = b.add(clamp);
    let g = b.add(ComponentKind::PressureGauge);
    b.connect(s, 0, v, 0);
    b.connect(v, 1, booster, 0);
    b.connect(booster, 1, c, 0);
    b.connect(booster, 1, g, 0);
    let mut sim = b.sim();
    assert!(sim.is_oil(c) && !sim.is_oil(v));
    run(&mut sim, 0.3);
    sim.set_pressed(v, true, true);
    run(&mut sim, 2.0);
    assert_eq!(position(&sim, c), 1.0, "the clamp closes");
    let p = gauge(&sim, g);
    // 6 bar x 10, less the return spring.
    assert!(p > 50.0 && p < 62.0, "{p} bar on the oil side");
    sim.set_pressed(v, true, false);
    run(&mut sim, 2.0);
    assert!(gauge(&sim, g) < 5.0, "released: {} bar", gauge(&sim, g));
    assert!(position(&sim, c) < 0.05, "clamp springs back");
}
