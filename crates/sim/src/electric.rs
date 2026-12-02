//! The 24 V DC control circuit.
//!
//! Contacts are ideal switches and loads (relay coils, valve solenoids, lamps) are energized
//! when one terminal is connected to +24 V and the other to 0 V through closed contacts.
//! Loads do not conduct, so two loads in series stay off. A network connected to both rails
//! through closed contacts is a short circuit: everything is switched off and the short is
//! reported. Relay contacts follow their coil after a short pick-up time plus any on / off
//! delay, which also breaks the logical loop of self-holding circuits. A counter counts the
//! rising edges of its count coil and switches its contacts (by label, like a relay's) once
//! the count reaches its preset; its reset coil clears the count and blocks counting.

use std::collections::HashMap;

use fluidcraft_model::{ComponentId, ComponentKind, ContactOperation, PortRef};

use crate::parts::Labels;
use crate::{Node, P_ATM};

/// Relay pick-up and drop-out time, s.
const RELAY_TIME: f64 = 0.005;
/// Pressure switch hysteresis below the threshold, Pa.
const SWITCH_HYSTERESIS: f64 = 0.2e5;
/// Analog comparator hysteresis below the threshold, V.
const ANALOG_HYSTERESIS: f64 = 0.1;

/// A two-point controller's (on, off) error thresholds: centred on W.
fn two_point_band(hysteresis_v: f64) -> (f64, f64) {
    let h = hysteresis_v.max(0.0) / 2.0;
    (h, -h)
}

/// A three-point controller's (on, off) error thresholds for each contact: on at the dead
/// band's edge, off `hysteresis_v` inside it.
fn three_point_band(deadband_v: f64, hysteresis_v: f64) -> (f64, f64) {
    let db = deadband_v.max(0.0);
    (db, db - hysteresis_v.clamp(0.0, db))
}

enum Operation {
    Manual {
        latching: bool,
    },
    Relay(usize),
    Limit(usize),
    /// The voltage on an analog net above `threshold`, V.
    Analog {
        net: Option<usize>,
        threshold: f64,
    },
    /// Two- and three-point controllers: with e = sign·(W − X), operated once e rises above
    /// `on` and released once it falls below `off` (`off` ≤ `on`: the hysteresis).
    Band {
        w: Option<usize>,
        x: Option<usize>,
        sign: f64,
        on: f64,
        off: f64,
    },
    /// Pressure (or, with `vacuum`, vacuum below atmosphere) above `threshold`, Pa.
    Pressure {
        node: usize,
        threshold: f64,
        vacuum: bool,
    },
}

struct Contact {
    id: ComponentId,
    nets: [Option<usize>; 2],
    normally_closed: bool,
    operation: Operation,
    pressed: bool,
    latched: bool,
    /// Actuated (operated), before applying NC/NO.
    actuated: bool,
}

enum LoadKind {
    Relay(usize),
    /// A counter's count coil (A1/A2) or reset coil (R1/R2), by index into `counters`.
    Count(usize),
    Reset(usize),
    Solenoid(usize),
    Lamp,
}

struct Load {
    id: ComponentId,
    nets: [Option<usize>; 2],
    kind: LoadKind,
    energized: bool,
}

struct Relay {
    label: usize,
    on_delay: f64,
    off_delay: f64,
    timer: f64,
    energized: bool,
    closed: bool,
}

struct Counter {
    label: usize,
    preset: u32,
    count: u32,
    /// Count coil energized in the previous step (for edge detection).
    was_on: bool,
    count_on: bool,
    reset_on: bool,
}

/// What the UI shows for an electrical component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElectricView {
    /// A contact: is it conducting.
    Contact { closed: bool },
    /// A three-point controller's two contacts.
    ThreePoint { raise: bool, lower: bool },
    /// A coil or lamp: is it energized.
    Load { energized: bool },
    /// A counter: its count and preset.
    Count { count: u32, preset: u32 },
}

#[derive(Default)]
pub(crate) struct Electric {
    nets: usize,
    sources: Vec<usize>,
    grounds: Vec<usize>,
    contacts: Vec<Contact>,
    loads: Vec<Load>,
    /// One per relay coil component, indexed like the `LoadKind::Relay` payload.
    relays: Vec<Relay>,
    counters: Vec<Counter>,
    /// Per relay label: is any relay with that label switched.
    relay_closed: Vec<bool>,
    /// Per net: connected to +24 V.
    live: Vec<bool>,
    short: bool,
}

impl Electric {
    pub fn is_empty(&self) -> bool {
        self.contacts.is_empty() && self.loads.is_empty()
    }

    pub fn short_circuit(&self) -> bool {
        self.short
    }

    pub fn net_live(&self, net: usize) -> bool {
        self.live.get(net).copied().unwrap_or(false)
    }

    /// Build from the circuit. `net_of` maps an electrical terminal to its net, if wired;
    /// `node_of` maps an air port to its pneumatic node (pressure switches).
    pub fn build(
        components: &[(ComponentId, &ComponentKind, String)],
        nets: usize,
        net_of: &HashMap<PortRef, usize>,
        node_of: &dyn Fn(PortRef) -> usize,
        labels: &mut Labels,
    ) -> Self {
        let mut e = Electric {
            nets,
            ..Electric::default()
        };
        let term = |id: ComponentId, port: usize| {
            net_of
                .get(&PortRef {
                    component: id,
                    port,
                })
                .copied()
        };
        for (id, kind, label) in components {
            let id = *id;
            let nets = [term(id, 0), term(id, 1)];
            match kind {
                ComponentKind::ElectricSupply => e.sources.extend(nets[0]),
                ComponentKind::ElectricGround => e.grounds.extend(nets[0]),
                ComponentKind::Contact {
                    normally_closed,
                    operation,
                } => {
                    let operation = match operation {
                        ContactOperation::PushButton => Operation::Manual { latching: false },
                        ContactOperation::Latching => Operation::Manual { latching: true },
                        ContactOperation::Relay { label } => {
                            Operation::Relay(labels.relays.id(label))
                        }
                        ContactOperation::Limit { mark }
                        | ContactOperation::Proximity { mark, .. } => {
                            Operation::Limit(labels.marks.id(mark))
                        }
                    };
                    e.contacts.push(Contact {
                        id,
                        nets,
                        normally_closed: *normally_closed,
                        operation,
                        pressed: false,
                        latched: false,
                        actuated: false,
                    });
                }
                ComponentKind::VacuumSwitch {
                    normally_closed,
                    threshold_bar,
                } => e.contacts.push(Contact {
                    id,
                    nets,
                    normally_closed: *normally_closed,
                    operation: Operation::Pressure {
                        node: node_of(PortRef {
                            component: id,
                            port: 2,
                        }),
                        threshold: threshold_bar * 1.0e5,
                        vacuum: true,
                    },
                    pressed: false,
                    latched: false,
                    actuated: false,
                }),
                ComponentKind::PressureSwitch {
                    normally_closed,
                    threshold_bar,
                } => e.contacts.push(Contact {
                    id,
                    nets,
                    normally_closed: *normally_closed,
                    operation: Operation::Pressure {
                        node: node_of(PortRef {
                            component: id,
                            port: 2,
                        }),
                        threshold: threshold_bar * 1.0e5,
                        vacuum: false,
                    },
                    pressed: false,
                    latched: false,
                    actuated: false,
                }),
                ComponentKind::AnalogComparator {
                    normally_closed,
                    threshold_v,
                } => e.contacts.push(Contact {
                    id,
                    nets,
                    normally_closed: *normally_closed,
                    operation: Operation::Analog {
                        net: term(id, 2),
                        threshold: *threshold_v,
                    },
                    pressed: false,
                    latched: false,
                    actuated: false,
                }),
                ComponentKind::TwoPointController { hysteresis_v } => {
                    let (on, off) = two_point_band(*hysteresis_v);
                    e.contacts.push(Contact {
                        id,
                        nets,
                        normally_closed: false,
                        operation: Operation::Band {
                            w: term(id, 2),
                            x: term(id, 3),
                            sign: 1.0,
                            on,
                            off,
                        },
                        pressed: false,
                        latched: false,
                        actuated: false,
                    });
                }
                ComponentKind::ThreePointController {
                    deadband_v,
                    hysteresis_v,
                } => {
                    let (on, off) = three_point_band(*deadband_v, *hysteresis_v);
                    // 13-14 raises (X below W), 23-24 lowers (X above W).
                    for (contact_nets, sign) in [(nets, 1.0), ([term(id, 2), term(id, 3)], -1.0)] {
                        e.contacts.push(Contact {
                            id,
                            nets: contact_nets,
                            normally_closed: false,
                            operation: Operation::Band {
                                w: term(id, 4),
                                x: term(id, 5),
                                sign,
                                on,
                                off,
                            },
                            pressed: false,
                            latched: false,
                            actuated: false,
                        });
                    }
                }
                ComponentKind::RelayCoil {
                    on_delay_s,
                    off_delay_s,
                } => {
                    e.relays.push(Relay {
                        label: labels.relays.id(label),
                        on_delay: on_delay_s.max(0.0),
                        off_delay: off_delay_s.max(0.0),
                        timer: 0.0,
                        energized: false,
                        closed: false,
                    });
                    e.loads.push(Load {
                        id,
                        nets,
                        kind: LoadKind::Relay(e.relays.len() - 1),
                        energized: false,
                    });
                }
                ComponentKind::CounterCoil { preset } => {
                    let index = e.counters.len();
                    e.counters.push(Counter {
                        label: labels.relays.id(label),
                        preset: (*preset).max(1),
                        count: 0,
                        was_on: false,
                        count_on: false,
                        reset_on: false,
                    });
                    e.loads.push(Load {
                        id,
                        nets,
                        kind: LoadKind::Count(index),
                        energized: false,
                    });
                    e.loads.push(Load {
                        id,
                        nets: [term(id, 2), term(id, 3)],
                        kind: LoadKind::Reset(index),
                        energized: false,
                    });
                }
                ComponentKind::SolenoidCoil => e.loads.push(Load {
                    id,
                    nets,
                    kind: LoadKind::Solenoid(labels.coils.id(label)),
                    energized: false,
                }),
                ComponentKind::Lamp => e.loads.push(Load {
                    id,
                    nets,
                    kind: LoadKind::Lamp,
                    energized: false,
                }),
                _ => {}
            }
        }
        e.live = vec![false; nets];
        e
    }

    /// Size the label tables once every label is known.
    pub fn finish(&mut self, labels: &Labels) {
        self.relay_closed = vec![false; labels.relays.len()];
    }

    pub fn view(&self, id: ComponentId) -> Option<ElectricView> {
        let mut own = self.contacts.iter().filter(|c| c.id == id);
        if let (Some(a), Some(b)) = (own.next(), own.next()) {
            return Some(ElectricView::ThreePoint {
                raise: a.actuated != a.normally_closed,
                lower: b.actuated != b.normally_closed,
            });
        }
        if let Some(c) = self.contacts.iter().find(|c| c.id == id) {
            return Some(ElectricView::Contact {
                closed: c.actuated != c.normally_closed,
            });
        }
        let load = self.loads.iter().find(|l| l.id == id)?;
        if let LoadKind::Count(i) = load.kind
            && let Some(c) = self.counters.get(i)
        {
            return Some(ElectricView::Count {
                count: c.count,
                preset: c.preset,
            });
        }
        Some(ElectricView::Load {
            energized: load.energized,
        })
    }

    pub fn is_manual(&self, id: ComponentId) -> bool {
        self.contacts
            .iter()
            .any(|c| c.id == id && matches!(c.operation, Operation::Manual { .. }))
    }

    pub fn set_pressed(&mut self, id: ComponentId, pressed: bool) {
        for c in self.contacts.iter_mut().filter(|c| c.id == id) {
            if let Operation::Manual { latching } = c.operation {
                if latching && pressed && !c.pressed {
                    c.latched = !c.latched;
                }
                c.pressed = pressed;
            }
        }
    }

    /// Change live settings (pressure switch threshold, relay delays).
    pub fn retune(&mut self, id: ComponentId, kind: &ComponentKind) -> bool {
        match kind {
            ComponentKind::AnalogComparator { threshold_v, .. } => {
                let mut found = false;
                for c in self.contacts.iter_mut().filter(|c| c.id == id) {
                    if let Operation::Analog { threshold, .. } = &mut c.operation {
                        *threshold = *threshold_v;
                        found = true;
                    }
                }
                found
            }
            ComponentKind::TwoPointController { .. }
            | ComponentKind::ThreePointController { .. } => {
                let (new_on, new_off) = match kind {
                    ComponentKind::TwoPointController { hysteresis_v } => {
                        two_point_band(*hysteresis_v)
                    }
                    ComponentKind::ThreePointController {
                        deadband_v,
                        hysteresis_v,
                    } => three_point_band(*deadband_v, *hysteresis_v),
                    _ => return false,
                };
                let mut found = false;
                for c in self.contacts.iter_mut().filter(|c| c.id == id) {
                    if let Operation::Band { on, off, .. } = &mut c.operation {
                        *on = new_on;
                        *off = new_off;
                        found = true;
                    }
                }
                found
            }
            ComponentKind::PressureSwitch { threshold_bar, .. }
            | ComponentKind::VacuumSwitch { threshold_bar, .. } => {
                let mut found = false;
                for c in self.contacts.iter_mut().filter(|c| c.id == id) {
                    if let Operation::Pressure { threshold, .. } = &mut c.operation {
                        *threshold = threshold_bar * 1.0e5;
                        found = true;
                    }
                }
                found
            }
            ComponentKind::RelayCoil {
                on_delay_s,
                off_delay_s,
            } => {
                let Some(LoadKind::Relay(r)) =
                    self.loads.iter().find(|l| l.id == id).map(|l| &l.kind)
                else {
                    return false;
                };
                if let Some(relay) = self.relays.get_mut(*r) {
                    relay.on_delay = on_delay_s.max(0.0);
                    relay.off_delay = off_delay_s.max(0.0);
                }
                true
            }
            ComponentKind::CounterCoil { preset } => {
                let Some(LoadKind::Count(i)) =
                    self.loads.iter().find(|l| l.id == id).map(|l| &l.kind)
                else {
                    return false;
                };
                if let Some(c) = self.counters.get_mut(*i) {
                    c.preset = (*preset).max(1);
                }
                true
            }
            _ => false,
        }
    }

    /// One time step: operate contacts, find live networks, energize loads, run relays and
    /// write the valve solenoid states into `coils`.
    pub fn step(
        &mut self,
        dt: f64,
        nodes: &[Node],
        marks: &[bool],
        analog: &[f64],
        coils: &mut [bool],
    ) {
        // 1. Contacts.
        for c in &mut self.contacts {
            c.actuated = match &c.operation {
                Operation::Manual { .. } => c.pressed || c.latched,
                Operation::Relay(l) => self.relay_closed.get(*l).copied().unwrap_or(false),
                Operation::Limit(m) => marks.get(*m).copied().unwrap_or(false),
                Operation::Analog { net, threshold } => {
                    let v = net.and_then(|n| analog.get(n)).copied().unwrap_or(0.0);
                    if c.actuated {
                        v > threshold - ANALOG_HYSTERESIS
                    } else {
                        v > *threshold
                    }
                }
                Operation::Band {
                    w,
                    x,
                    sign,
                    on,
                    off,
                } => {
                    let at =
                        |n: &Option<usize>| n.and_then(|n| analog.get(n)).copied().unwrap_or(0.0);
                    let e = sign * (at(w) - at(x));
                    if c.actuated { e > *off } else { e > *on }
                }
                Operation::Pressure {
                    node,
                    threshold,
                    vacuum,
                } => {
                    let gauge = nodes.get(*node).map_or(0.0, |n| n.p - P_ATM);
                    let p = if *vacuum { -gauge } else { gauge };
                    if c.actuated {
                        p > threshold - SWITCH_HYSTERESIS
                    } else {
                        p > *threshold
                    }
                }
            };
        }
        // 2. Networks joined by closed contacts.
        let mut parent: Vec<usize> = (0..self.nets).collect();
        for c in &self.contacts {
            if c.actuated != c.normally_closed
                && let [Some(a), Some(b)] = c.nets
            {
                let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
                if let Some(slot) = parent.get_mut(ra) {
                    *slot = rb;
                }
            }
        }
        let mut src = vec![false; self.nets];
        let mut gnd = vec![false; self.nets];
        for n in &self.sources {
            let r = find(&mut parent, *n);
            if let Some(s) = src.get_mut(r) {
                *s = true;
            }
        }
        for n in &self.grounds {
            let r = find(&mut parent, *n);
            if let Some(g) = gnd.get_mut(r) {
                *g = true;
            }
        }
        self.short = src.iter().zip(&gnd).any(|(s, g)| *s && *g);
        let roots: Vec<usize> = (0..self.nets).map(|n| find(&mut parent, n)).collect();
        let at = |v: &[bool], net: usize| {
            roots
                .get(net)
                .and_then(|r| v.get(*r))
                .copied()
                .unwrap_or(false)
        };
        for (net, live) in self.live.iter_mut().enumerate() {
            *live = !self.short && at(&src, net);
        }
        // 3. Loads.
        coils.iter_mut().for_each(|c| *c = false);
        for l in &mut self.loads {
            l.energized = !self.short
                && match l.nets {
                    [Some(a), Some(b)] => {
                        (at(&src, a) && at(&gnd, b)) || (at(&gnd, a) && at(&src, b))
                    }
                    _ => false,
                };
            match l.kind {
                LoadKind::Relay(r) => {
                    if let Some(relay) = self.relays.get_mut(r) {
                        relay.energized = l.energized;
                    }
                }
                LoadKind::Solenoid(label) => {
                    if l.energized
                        && let Some(c) = coils.get_mut(label)
                    {
                        *c = true;
                    }
                }
                LoadKind::Count(i) => {
                    if let Some(c) = self.counters.get_mut(i) {
                        c.count_on = l.energized;
                    }
                }
                LoadKind::Reset(i) => {
                    if let Some(c) = self.counters.get_mut(i) {
                        c.reset_on = l.energized;
                    }
                }
                LoadKind::Lamp => {}
            }
        }
        self.switch_relays_and_counters(dt);
    }

    /// Relays follow their coils (pick-up / drop-out time and delays); counters count and
    /// switch at their preset.
    fn switch_relays_and_counters(&mut self, dt: f64) {
        // 4. Relays, with pick-up / drop-out time and delays.
        self.relay_closed.iter_mut().for_each(|r| *r = false);
        for r in &mut self.relays {
            if r.energized != r.closed {
                r.timer += dt;
                let wait = RELAY_TIME + if r.energized { r.on_delay } else { r.off_delay };
                if r.timer >= wait {
                    r.closed = r.energized;
                    r.timer = 0.0;
                }
            } else {
                r.timer = 0.0;
            }
            if r.closed
                && let Some(c) = self.relay_closed.get_mut(r.label)
            {
                *c = true;
            }
        }
        // 5. Counters: count rising edges up to the preset; reset wins.
        for c in &mut self.counters {
            if c.reset_on {
                c.count = 0;
            } else if c.count_on && !c.was_on {
                c.count = c.count.saturating_add(1).min(c.preset);
            }
            c.was_on = c.count_on;
            if c.count >= c.preset
                && let Some(r) = self.relay_closed.get_mut(c.label)
            {
                *r = true;
            }
        }
    }
}

fn find(parent: &mut [usize], i: usize) -> usize {
    crate::find(parent, i)
}
