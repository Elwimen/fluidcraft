//! Analog control signals (0-10 V, ±10 V for valve commands).
//!
//! Analog terminals are wired like the 24 V circuit and share its net numbering, but a net
//! carries a voltage set by the one source driving it: a setpoint, a sensor or a controller
//! output. Each step the sources are read first (in circuit order), then the controllers,
//! then the consumers take their commands: proportional valves and pressure regulators whose
//! `U` input is wired to a driven net, and analog comparators (in the 24 V circuit). A net
//! nobody drives reads 0 V; with two drivers the later one wins.

use std::collections::HashMap;

use fluidcraft_model::component::MAX_VOLTS;
use fluidcraft_model::{Component, ComponentId, ComponentKind, PortRef};

use crate::parts::Part;
use crate::{Edge, Node, P_ATM, PartView};

/// Kinds of signal source.
enum Source {
    Setpoint(f64),
    /// Gauge pressure at a node, full scale in Pa.
    Pressure {
        node: usize,
        full: f64,
    },
    /// Position of the cylinder part at this index.
    Position {
        part: usize,
    },
    /// Flow through the meter part at this index, full scale in l/min.
    Flow {
        part: usize,
        full: f64,
    },
}

struct Driver {
    id: ComponentId,
    out: Option<usize>,
    source: Source,
    volts: f64,
}

struct Controller {
    id: ComponentId,
    w: Option<usize>,
    x: Option<usize>,
    y: Option<usize>,
    kp: f64,
    ki: f64,
    kd: f64,
    min: f64,
    max: f64,
    integral: f64,
    last_error: Option<f64>,
    out: f64,
}

/// What a consumer does with its input voltage.
#[derive(Clone, Copy)]
enum Use {
    /// Proportional 5/3 valve: ±10 V is ±100 % spool command.
    ValveCommand,
    /// Proportional pressure regulator: 0-10 V is 0-10 bar.
    PressureSetpoint,
}

struct Consumer {
    part: usize,
    net: usize,
    usage: Use,
}

#[derive(Default)]
pub(crate) struct Analog {
    /// Per net (the electrical numbering): its voltage.
    values: Vec<f64>,
    drivers: Vec<Driver>,
    controllers: Vec<Controller>,
    consumers: Vec<Consumer>,
}

impl Analog {
    pub fn is_empty(&self) -> bool {
        self.drivers.is_empty() && self.controllers.is_empty()
    }

    /// Build from the circuit. `net_of` maps a terminal to its net, `node_of` an air port to
    /// its node; `parts` are the simulation's parts in component order.
    pub fn build(
        components: &[Component],
        nets: usize,
        net_of: &HashMap<PortRef, usize>,
        node_of: &dyn Fn(PortRef) -> usize,
        parts: &[(ComponentId, Part)],
    ) -> Self {
        let mut a = Analog {
            values: vec![0.0; nets],
            ..Analog::default()
        };
        let term = |id: ComponentId, port: usize| {
            net_of
                .get(&PortRef {
                    component: id,
                    port,
                })
                .copied()
        };
        let part_of = |id: ComponentId| parts.iter().position(|(cid, _)| *cid == id);
        let mut driver = |id, out, source| {
            a.drivers.push(Driver {
                id,
                out,
                source,
                volts: 0.0,
            });
        };
        for c in components {
            let id = c.id;
            match &c.kind {
                ComponentKind::AnalogSetpoint { volts } => {
                    driver(id, term(id, 0), Source::Setpoint(*volts));
                }
                ComponentKind::AnalogPressureSensor { range_bar } => {
                    let node = node_of(PortRef {
                        component: id,
                        port: 0,
                    });
                    let full = range_bar * 1.0e5;
                    driver(id, term(id, 1), Source::Pressure { node, full });
                }
                ComponentKind::AnalogPositionSensor { cylinder } => {
                    // The cylinder with that label; no such cylinder: the sensor reads 0 V.
                    let target = components
                        .iter()
                        .find(|o| !cylinder.is_empty() && o.label == *cylinder)
                        .and_then(|o| part_of(o.id))
                        .filter(|p| {
                            parts.get(*p).is_some_and(|(_, part)| {
                                matches!(
                                    part,
                                    Part::Cylinder(_)
                                        | Part::Multi(_)
                                        | Part::Tandem(_)
                                        | Part::Drive(_)
                                )
                            })
                        });
                    let source = match target {
                        Some(part) => Source::Position { part },
                        None => Source::Setpoint(0.0),
                    };
                    driver(id, term(id, 0), source);
                }
                ComponentKind::AnalogFlowSensor { range_l_min } => {
                    let source = match part_of(id) {
                        Some(part) => Source::Flow {
                            part,
                            full: *range_l_min,
                        },
                        None => Source::Setpoint(0.0),
                    };
                    driver(id, term(id, 2), source);
                }
                _ => {}
            }
        }
        for c in components {
            if let ComponentKind::Controller {
                kp,
                ki,
                kd,
                out_min_v,
                out_max_v,
            } = &c.kind
            {
                a.controllers.push(Controller {
                    id: c.id,
                    w: term(c.id, 0),
                    x: term(c.id, 1),
                    y: term(c.id, 2),
                    kp: *kp,
                    ki: *ki,
                    kd: *kd,
                    min: *out_min_v,
                    max: out_max_v.max(*out_min_v),
                    integral: 0.0,
                    last_error: None,
                    out: 0.0,
                });
            }
        }
        // Consumers only take over when something drives their input.
        let driven: Vec<usize> = a
            .drivers
            .iter()
            .filter_map(|d| d.out)
            .chain(a.controllers.iter().filter_map(|c| c.y))
            .collect();
        for c in components {
            let (port, usage) = match c.kind {
                ComponentKind::ProportionalValve { .. } => (5, Use::ValveCommand),
                ComponentKind::ProportionalRegulator { .. } => (2, Use::PressureSetpoint),
                _ => continue,
            };
            if let (Some(net), Some(part)) = (term(c.id, port), part_of(c.id))
                && driven.contains(&net)
            {
                a.consumers.push(Consumer { part, net, usage });
            }
        }
        a
    }

    /// The voltage on a net (0 V if nothing drives it).
    pub fn volts(&self, net: usize) -> f64 {
        self.values.get(net).copied().unwrap_or(0.0)
    }

    pub fn values(&self) -> &[f64] {
        &self.values
    }

    /// Read the sources, run the controllers.
    pub fn step(&mut self, dt: f64, nodes: &[Node], edges: &[Edge], parts: &[(ComponentId, Part)]) {
        let view = |p: usize| {
            parts
                .get(p)
                .map_or(PartView::None, |(_, part)| part.view(nodes, edges))
        };
        for d in &mut self.drivers {
            let v = match d.source {
                Source::Setpoint(v) => v,
                Source::Pressure { node, full } => {
                    let gauge = nodes.get(node).map_or(0.0, |n| n.p - P_ATM);
                    10.0 * gauge / full.max(1.0)
                }
                Source::Position { part } => match view(part) {
                    PartView::Cylinder { position, .. } => 10.0 * position,
                    _ => 0.0,
                },
                Source::Flow { part, full } => match view(part) {
                    PartView::Flow { l_min } => 10.0 * l_min / full.max(1e-6),
                    _ => 0.0,
                },
            };
            d.volts = clamp_volts(v);
            if let Some(slot) = d.out.and_then(|n| self.values.get_mut(n)) {
                *slot = d.volts;
            }
        }
        for c in &mut self.controllers {
            let at = |n: Option<usize>| n.and_then(|n| self.values.get(n)).copied().unwrap_or(0.0);
            let e = at(c.w) - at(c.x);
            let derivative = c.last_error.map_or(0.0, |last| (e - last) / dt.max(1e-9));
            c.last_error = Some(e);
            let unclamped = c.kp * e + c.ki * c.integral + c.kd * derivative;
            let out = unclamped.clamp(c.min, c.max);
            // Anti-windup: integrate only while the output is not pushing against a limit
            // in the same direction as the error.
            let saturated = (unclamped > c.max && e > 0.0) || (unclamped < c.min && e < 0.0);
            if !saturated {
                c.integral = (c.integral + e * dt).clamp(-1.0e4, 1.0e4);
            }
            c.out = clamp_volts(out);
            if let Some(slot) = c.y.and_then(|n| self.values.get_mut(n)) {
                *slot = c.out;
            }
        }
    }

    /// Hand the commands to the proportional valves and regulators.
    pub fn drive(&self, parts: &mut [(ComponentId, Part)]) {
        for c in &self.consumers {
            let v = self.volts(c.net);
            if let Some((_, part)) = parts.get_mut(c.part) {
                match c.usage {
                    Use::ValveCommand => part.set_valve_command(v / MAX_VOLTS),
                    Use::PressureSetpoint => part.set_pressure_command(v.clamp(0.0, 10.0) * 1.0e5),
                }
            }
        }
    }

    /// The voltage a source or controller puts out.
    pub fn view(&self, id: ComponentId) -> Option<f64> {
        self.drivers
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.volts)
            .or_else(|| self.controllers.iter().find(|c| c.id == id).map(|c| c.out))
    }

    /// Live settings: setpoint voltage, sensor ranges, controller gains and limits.
    pub fn retune(&mut self, id: ComponentId, kind: &ComponentKind) -> bool {
        if let Some(d) = self.drivers.iter_mut().find(|d| d.id == id) {
            match (&mut d.source, kind) {
                (Source::Setpoint(v), ComponentKind::AnalogSetpoint { volts }) => *v = *volts,
                (
                    Source::Pressure { full, .. },
                    ComponentKind::AnalogPressureSensor { range_bar },
                ) => {
                    *full = range_bar * 1.0e5;
                }
                (Source::Flow { full, .. }, ComponentKind::AnalogFlowSensor { range_l_min }) => {
                    *full = *range_l_min;
                }
                _ => return false,
            }
            return true;
        }
        if let (
            Some(c),
            ComponentKind::Controller {
                kp,
                ki,
                kd,
                out_min_v,
                out_max_v,
            },
        ) = (self.controllers.iter_mut().find(|c| c.id == id), kind)
        {
            c.kp = *kp;
            c.ki = *ki;
            c.kd = *kd;
            c.min = *out_min_v;
            c.max = out_max_v.max(*out_min_v);
            return true;
        }
        false
    }
}

fn clamp_volts(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(-MAX_VOLTS, MAX_VOLTS)
    } else {
        0.0
    }
}
