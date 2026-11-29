//! Hydraulic pumps, hydraulic pressure valves and the air-over-oil converters.

use fluidcraft_model::ComponentKind;
use fluidcraft_sim::PartView;

use super::{Pen, check, position, set_spring, tank_mark};

pub(super) fn draw(pen: &Pen, kind: &ComponentKind, view: PartView) {
    match kind {
        ComponentKind::HydraulicPump {
            flow_l_min,
            variable,
            compensator_bar,
            ..
        } => pump(pen, *flow_l_min, *variable, *compensator_bar),
        ComponentKind::CounterbalanceValve { set_bar, .. } => counterbalance(pen, *set_bar),
        ComponentKind::PilotRelief { set_bar } => pilot_relief(pen, *set_bar),
        ComponentKind::AirOilTank { volume_l } => {
            let fill = match view {
                PartView::Level { fill } => fill as f32,
                _ => 0.5,
            };
            air_oil_tank(pen, *volume_l, fill);
        }
        ComponentKind::PressureIntensifier { ratio, .. } => {
            intensifier(pen, *ratio, position(view));
        }
        _ => {}
    }
}

/// Pump: circle with a filled triangle at the outlet; a slanted arrow when variable; a
/// pressure pilot against a spring when compensated.
fn pump(pen: &Pen, flow_l_min: f64, variable: bool, compensator_bar: f64) {
    pen.circle((0.0, 0.0), 10.0);
    pen.triangle((0.0, -10.0), (-5.0, -3.0), (5.0, -3.0), true);
    pen.line((0.0, -10.0), (0.0, -20.0));
    pen.line((0.0, 10.0), (0.0, 16.0));
    pen.polyline(&[(-6.0, 14.0), (-6.0, 20.0), (6.0, 20.0), (6.0, 14.0)]);
    if variable || compensator_bar > 0.0 {
        pen.flow((-12.0, 10.0), (12.0, -10.0));
    }
    if compensator_bar > 0.0 {
        // Outlet pressure acts against the compensator spring.
        pen.dashed((0.0, -15.0), (16.0, -15.0));
        pen.dashed((16.0, -15.0), (16.0, -6.0));
        pen.line((10.0, -2.0), (16.0, -2.0));
        set_spring(pen, 16.0, -2.0, 10.0);
    }
    if pen.captions {
        let x = if compensator_bar > 0.0 { 24.0 } else { 13.0 };
        pen.text(
            (x, 0.0),
            &format!("{flow_l_min} l/min"),
            7.0,
            egui::Align2::LEFT_CENTER,
            pen.color,
        );
        if compensator_bar > 0.0 {
            pen.text(
                (x, 9.0),
                &format!("{compensator_bar} bar"),
                7.0,
                egui::Align2::LEFT_CENTER,
                pen.color,
            );
        }
    }
}

fn caption(pen: &Pen, at: (f32, f32), text: &str) {
    if pen.captions {
        pen.text(at, text, 7.0, egui::Align2::LEFT_CENTER, pen.color);
    }
}

/// Counterbalance valve: a normally closed pressure valve 1 → 2 (downwards, from the
/// cylinder) piloted from its inlet and from port X, with a check valve for free flow
/// 2 → 1.
fn counterbalance(pen: &Pen, set_bar: f64) {
    pen.line((0.0, -30.0), (0.0, -10.0));
    pen.line((0.0, 10.0), (0.0, 30.0));
    pen.rect((-10.0, -10.0), (10.0, 10.0));
    pen.flow((4.0, -10.0), (4.0, 10.0));
    // Inlet pilot and external pilot X.
    pen.dashed((0.0, -20.0), (-16.0, -20.0));
    pen.dashed((-16.0, -20.0), (-16.0, -6.0));
    pen.dashed((-16.0, -6.0), (-10.0, -6.0));
    pen.dashed((-30.0, 0.0), (-10.0, 0.0));
    set_spring(pen, 14.0, 8.0, -8.0);
    pen.line((10.0, 0.0), (11.0, 0.0));
    // Bypass check valve: free flow upwards, 2 → 1.
    pen.polyline(&[(0.0, 22.0), (26.0, 22.0), (26.0, -22.0), (0.0, -22.0)]);
    check(pen, 26.0, 0.0);
    caption(pen, (30.0, 14.0), &format!("{set_bar:.0} bar"));
}

/// Pilot-operated relief valve: relief valve into the tank with a vent port X.
fn pilot_relief(pen: &Pen, set_bar: f64) {
    pen.line((0.0, 30.0), (0.0, 10.0));
    pen.rect((-10.0, -10.0), (10.0, 10.0));
    pen.flow((4.0, 10.0), (4.0, -6.0));
    pen.line((4.0, -6.0), (10.0, -6.0));
    pen.line((10.0, -6.0), (18.0, -6.0));
    pen.line((18.0, -6.0), (18.0, 2.0));
    tank_mark(pen, 18.0, 2.0);
    pen.dashed((0.0, 20.0), (-14.0, 20.0));
    pen.dashed((-14.0, 20.0), (-14.0, 6.0));
    pen.dashed((-14.0, 6.0), (-10.0, 6.0));
    // Vent port X into the pilot stage.
    pen.dashed((-30.0, 0.0), (-10.0, 0.0));
    pen.dashed_rect((-6.0, -18.0), (6.0, -12.0));
    set_spring(pen, 0.0, -10.0, -22.0);
    caption(pen, (12.0, -18.0), &format!("{set_bar:.0} bar"));
}

/// Air-oil tank: a vessel with air above (port 1) and oil below (port 2), hatched up to
/// its fill level.
fn air_oil_tank(pen: &Pen, volume_l: f64, fill: f32) {
    pen.line((0.0, -30.0), (0.0, -20.0));
    pen.line((0.0, 20.0), (0.0, 30.0));
    pen.rect((-12.0, -20.0), (12.0, 20.0));
    let level = 20.0 - 40.0 * fill.clamp(0.0, 1.0);
    pen.line((-12.0, level), (12.0, level));
    let mut y = level + 3.0;
    while y < 20.0 {
        pen.thin_line((-10.0, y), (10.0, y));
        y += 3.0;
    }
    caption(pen, (14.0, -14.0), &format!("{volume_l} l"));
}

/// Pressure intensifier: a large air cylinder (port 1) whose rod is the plunger of a small
/// oil cylinder (port 2); spring return, vented spring chamber.
fn intensifier(pen: &Pen, ratio: f64, pos: f32) {
    // Air cylinder and oil cylinder, one body.
    pen.rect((-40.0, -12.0), (0.0, 12.0));
    pen.rect((0.0, -5.0), (44.0, 5.0));
    let x = -37.0 + 30.0 * pos.clamp(0.0, 1.0);
    pen.line((x, -11.0), (x, 11.0));
    pen.line((x + 1.5, -11.0), (x + 1.5, 11.0));
    // Plunger: reaches into the oil cylinder as the piston moves.
    pen.rect((x + 1.5, -2.0), (x + 40.0, 2.0));
    // Return spring in the vented chamber.
    let mut pts = vec![(x + 2.0, 0.0)];
    let n = 6;
    for i in 0..n {
        let t = (i as f32 + 0.5) / n as f32;
        let px = x + 2.0 + (-2.0 - x - 2.0) * t;
        pts.push((px, if i % 2 == 0 { -8.0 } else { 8.0 }));
    }
    pts.push((-2.0, 0.0));
    pen.polyline(&pts);
    pen.line((-4.0, -12.0), (-4.0, -16.0));
    // Ports in the end caps.
    pen.line((-50.0, 0.0), (-40.0, 0.0));
    pen.line((44.0, 0.0), (54.0, 0.0));
    caption(pen, (4.0, -12.0), &format!("1 : {ratio:.0}"));
}
