//! What kind of line each line is, after ISO 1219-1: working lines are solid, pilot (control)
//! lines dashed, drain (leak) lines finely dashed; 24 V wires and analog signal wires have
//! their own styles. Nothing is stored: the kind follows from the ports a line joins.
//!
//! - A line touching a 24 V terminal is a wire, an analog terminal an analog signal.
//! - A line touching a pilot port is a pilot line. Logic valves (shuttle, two-pressure, the
//!   3-fold groups) are the exception: their inputs carry the flow on to the output.
//! - A line in a network that only feeds pilots (one other port at most, the rest pilot
//!   ports) is a pilot line too: a valve output driving two pilots through a junction is
//!   dashed all the way.
//! - A line touching a leak port (named `L`) is a drain line.
//! - Everything else is a working line.

use std::collections::HashMap;

use crate::{ComponentKind, Document, LineId, PortRef, PortRole};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineKind {
    Working,
    Pilot,
    Drain,
    Electric,
    Analog,
}

impl LineKind {
    pub fn label(self) -> &'static str {
        match self {
            LineKind::Working => "working line",
            LineKind::Pilot => "pilot line",
            LineKind::Drain => "drain line",
            LineKind::Electric => "24 V wire",
            LineKind::Analog => "analog signal",
        }
    }
}

/// What a port is, for the line kinds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Junction,
    Pilot,
    Drain,
    Electric,
    Analog,
    Other,
}

fn end_of(doc: &Document, p: PortRef) -> End {
    let Some(c) = doc.component(p.component) else {
        return End::Other;
    };
    let Some(def) = c.kind.ports().get(p.port).copied() else {
        return End::Other;
    };
    match def.role {
        PortRole::Junction => End::Junction,
        PortRole::Electric => End::Electric,
        PortRole::Analog => End::Analog,
        PortRole::Pilot => {
            if matches!(
                c.kind,
                ComponentKind::ShuttleValve
                    | ComponentKind::TwoPressureValve
                    | ComponentKind::LogicGroup { .. }
            ) {
                End::Other
            } else {
                End::Pilot
            }
        }
        _ if def.name == "L" => End::Drain,
        _ => End::Other,
    }
}

impl Document {
    /// The kind of every line.
    pub fn line_kinds(&self) -> HashMap<LineId, LineKind> {
        // Networks: line ends joined through shared ports (junctions are one port).
        let mut index: HashMap<PortRef, usize> = HashMap::new();
        let mut ports: Vec<PortRef> = Vec::new();
        for l in &self.lines {
            for p in [l.a, l.b] {
                index.entry(p).or_insert_with(|| {
                    ports.push(p);
                    ports.len() - 1
                });
            }
        }
        let mut parent: Vec<usize> = (0..ports.len()).collect();
        fn root(parent: &mut [usize], mut i: usize) -> usize {
            for _ in 0..parent.len() {
                let p = parent.get(i).copied().unwrap_or(i);
                if p == i {
                    break;
                }
                i = p;
            }
            i
        }
        for l in &self.lines {
            if let (Some(&a), Some(&b)) = (index.get(&l.a), index.get(&l.b)) {
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                if let Some(slot) = parent.get_mut(ra) {
                    *slot = rb;
                }
            }
        }
        // Per network: how many ports are pilots, and how many are anything else.
        let mut census: HashMap<usize, (usize, usize)> = HashMap::new();
        for (i, p) in ports.iter().enumerate() {
            let r = root(&mut parent, i);
            let entry = census.entry(r).or_default();
            match end_of(self, *p) {
                End::Pilot => entry.0 += 1,
                End::Junction => {}
                _ => entry.1 += 1,
            }
        }
        let mut out = HashMap::new();
        for l in &self.lines {
            let (a, b) = (end_of(self, l.a), end_of(self, l.b));
            let kind = if a == End::Electric || b == End::Electric {
                LineKind::Electric
            } else if a == End::Analog || b == End::Analog {
                LineKind::Analog
            } else if a == End::Pilot || b == End::Pilot {
                LineKind::Pilot
            } else if a == End::Drain || b == End::Drain {
                LineKind::Drain
            } else {
                let r = index.get(&l.a).map(|i| root(&mut parent, *i));
                match r.and_then(|r| census.get(&r)) {
                    Some((pilots, others)) if *pilots > 0 && *others <= 1 => LineKind::Pilot,
                    _ => LineKind::Working,
                }
            };
            out.insert(l.id, kind);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, Editor, Point, ValveSpec, Ways, command::Outcome};

    fn add(ed: &mut Editor, kind: ComponentKind) -> crate::ComponentId {
        match ed.execute(Command::AddComponent {
            kind,
            pos: Point::new(0.0, 0.0),
            rotation: 0,
        }) {
            Ok(Outcome::Component(id)) => id,
            other => panic!("{other:?}"),
        }
    }

    fn wire(
        ed: &mut Editor,
        a: crate::ComponentId,
        pa: usize,
        b: crate::ComponentId,
        pb: usize,
    ) -> LineId {
        match ed.execute(Command::Connect {
            a: PortRef {
                component: a,
                port: pa,
            },
            b: PortRef {
                component: b,
                port: pb,
            },
        }) {
            Ok(Outcome::Line(id)) => id,
            other => panic!("{other:?}"),
        }
    }

    fn pilot_port(ed: &Editor, id: crate::ComponentId) -> usize {
        ed.doc
            .component(id)
            .and_then(|c| {
                c.kind
                    .ports()
                    .iter()
                    .position(|d| d.role == PortRole::Pilot)
            })
            .expect("a pilot port")
    }

    #[test]
    fn kinds_follow_the_ports() {
        let mut ed = Editor::default();
        ed.doc.components.clear();
        ed.doc.lines.clear();
        let supply = add(&mut ed, ComponentKind::supply(6.0));
        let signal = add(
            &mut ed,
            ComponentKind::Valve(ValveSpec::push_button(Ways::W32)),
        );
        let main = add(&mut ed, ComponentKind::Valve(ValveSpec::pilot(Ways::W52)));
        let cyl = add(&mut ed, ComponentKind::double_acting(100.0));
        let feed = wire(&mut ed, supply, 0, signal, 0);
        let pp = pilot_port(&ed, main);
        let pilot = wire(&mut ed, signal, 1, main, pp);
        let work = wire(&mut ed, main, 3, cyl, 0);
        let plus = add(&mut ed, ComponentKind::ElectricSupply);
        let lamp = add(&mut ed, ComponentKind::Lamp);
        let wire24 = wire(&mut ed, plus, 0, lamp, 0);
        let k = ed.doc.line_kinds();
        assert_eq!(k.get(&feed), Some(&LineKind::Working));
        assert_eq!(k.get(&pilot), Some(&LineKind::Pilot));
        assert_eq!(k.get(&work), Some(&LineKind::Working));
        assert_eq!(k.get(&wire24), Some(&LineKind::Electric));
    }

    #[test]
    fn a_line_feeding_only_pilots_through_a_junction_is_a_pilot_line() {
        let mut ed = Editor::default();
        ed.doc.components.clear();
        ed.doc.lines.clear();
        let signal = add(
            &mut ed,
            ComponentKind::Valve(ValveSpec::push_button(Ways::W32)),
        );
        let v1 = add(&mut ed, ComponentKind::Valve(ValveSpec::pilot(Ways::W32)));
        let v2 = add(&mut ed, ComponentKind::Valve(ValveSpec::pilot(Ways::W32)));
        let j = add(&mut ed, ComponentKind::Junction);
        let trunk = wire(&mut ed, signal, 1, j, 0);
        let pp = pilot_port(&ed, v1);
        let b1 = wire(&mut ed, j, 0, v1, pp);
        let pp = pilot_port(&ed, v2);
        let b2 = wire(&mut ed, j, 0, v2, pp);
        let k = ed.doc.line_kinds();
        for l in [trunk, b1, b2] {
            assert_eq!(k.get(&l), Some(&LineKind::Pilot), "{l:?}");
        }
        // Once the junction also feeds a cylinder, the trunk is a working line.
        let cyl = add(&mut ed, ComponentKind::single_acting(50.0));
        let to_cyl = wire(&mut ed, j, 0, cyl, 0);
        let k = ed.doc.line_kinds();
        assert_eq!(k.get(&trunk), Some(&LineKind::Working));
        assert_eq!(k.get(&to_cyl), Some(&LineKind::Working));
        assert_eq!(
            k.get(&b1),
            Some(&LineKind::Pilot),
            "the branch stays a pilot line"
        );
    }

    #[test]
    fn logic_valve_inputs_carry_working_lines() {
        let mut ed = Editor::default();
        ed.doc.components.clear();
        ed.doc.lines.clear();
        let a = add(
            &mut ed,
            ComponentKind::Valve(ValveSpec::push_button(Ways::W32)),
        );
        let or = add(&mut ed, ComponentKind::ShuttleValve);
        let cyl = add(&mut ed, ComponentKind::single_acting(50.0));
        let input = wire(&mut ed, a, 1, or, 0);
        let out = wire(&mut ed, or, 2, cyl, 0);
        let k = ed.doc.line_kinds();
        assert_eq!(k.get(&input), Some(&LineKind::Working));
        assert_eq!(k.get(&out), Some(&LineKind::Working));
    }
}
