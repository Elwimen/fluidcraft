//! Which medium (air or oil) every fluid port carries.
//!
//! A circuit may hold air and oil networks side by side, joined only by converters (air-oil
//! tank, pressure intensifier). Ports joined by lines, and the fluid ports of one component,
//! carry the same medium; such a group is an island. An island is oil when it holds an oil
//! part (pump, tank …) or the oil side of a converter, air when it holds an air part
//! (supply, silencer …), and otherwise follows the document's medium.

use std::collections::HashMap;

use crate::{ComponentId, Document, Domain, Medium, PortRef};

/// The medium of every fluid port of a document.
#[derive(Clone, Debug, Default)]
pub struct Media {
    port: HashMap<PortRef, Medium>,
    component: HashMap<ComponentId, Medium>,
    /// Components in islands that hold both air parts and oil parts (treated as oil).
    pub conflicts: Vec<ComponentId>,
}

impl Media {
    pub fn of_port(&self, p: PortRef) -> Option<Medium> {
        self.port.get(&p).copied()
    }

    /// The medium of a component's first fluid port; `None` for electrical parts.
    /// Converters report their oil side here; ask per port for the air side.
    pub fn of_component(&self, id: ComponentId) -> Option<Medium> {
        self.component.get(&id).copied()
    }

    pub fn is_oil(&self, id: ComponentId) -> bool {
        self.of_component(id) == Some(Medium::Hydraulic)
    }

    /// The circuit has both air and oil networks.
    pub fn is_mixed(&self) -> bool {
        let mut seen = self.port.values();
        match seen.next() {
            Some(first) => seen.any(|m| m != first),
            None => false,
        }
    }
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    for _ in 0..parent.len() {
        let Some(&p) = parent.get(i) else { return i };
        if p == i {
            return i;
        }
        let gp = parent.get(p).copied().unwrap_or(p);
        if let Some(slot) = parent.get_mut(i) {
            *slot = gp;
        }
        i = gp;
    }
    i
}

fn union(parent: &mut [usize], a: usize, b: usize) {
    let (ra, rb) = (find(parent, a), find(parent, b));
    if ra != rb
        && let Some(slot) = parent.get_mut(ra)
    {
        *slot = rb;
    }
}

impl Document {
    /// Work out the medium of every fluid port.
    pub fn media(&self) -> Media {
        let mut index: HashMap<PortRef, usize> = HashMap::new();
        let mut all: Vec<(PortRef, Option<Medium>, Option<Medium>)> = Vec::new();
        for c in &self.components {
            let native = c.kind.native_medium();
            for (i, def) in c.kind.ports().iter().enumerate() {
                if matches!(def.role.domain(), Domain::Electric | Domain::Analog) {
                    continue;
                }
                let p = PortRef {
                    component: c.id,
                    port: i,
                };
                index.insert(p, all.len());
                all.push((p, c.kind.port_medium(i), native));
            }
        }
        let mut parent: Vec<usize> = (0..all.len()).collect();
        for l in &self.lines {
            if let (Some(&a), Some(&b)) = (index.get(&l.a), index.get(&l.b)) {
                union(&mut parent, a, b);
            }
        }
        // A component's fluid ports share its medium, except across a converter.
        for c in &self.components {
            let mut first: [Option<usize>; 2] = [None, None];
            for i in 0..c.kind.ports().len() {
                let Some(&k) = index.get(&PortRef {
                    component: c.id,
                    port: i,
                }) else {
                    continue;
                };
                let side = usize::from(c.kind.port_medium(i) == Some(Medium::Hydraulic));
                match first.get(side).copied().flatten() {
                    Some(f) => union(&mut parent, f, k),
                    None => {
                        if let Some(slot) = first.get_mut(side) {
                            *slot = Some(k);
                        }
                    }
                }
            }
        }
        // Votes per island: (air, oil).
        let mut votes: HashMap<usize, (bool, bool)> = HashMap::new();
        for (k, (_, port_medium, native)) in all.iter().enumerate() {
            let root = find(&mut parent, k);
            let v = votes.entry(root).or_default();
            match port_medium.or(*native) {
                Some(Medium::Pneumatic) => v.0 = true,
                Some(Medium::Hydraulic) => v.1 = true,
                None => {}
            }
        }
        let mut media = Media::default();
        for (k, (p, _, _)) in all.iter().enumerate() {
            let root = find(&mut parent, k);
            let (air, oil) = votes.get(&root).copied().unwrap_or_default();
            let m = if oil {
                Medium::Hydraulic
            } else if air {
                Medium::Pneumatic
            } else {
                self.medium
            };
            if air && oil && !media.conflicts.contains(&p.component) {
                media.conflicts.push(p.component);
            }
            media.port.insert(*p, m);
            let converter = self
                .component(p.component)
                .is_some_and(|c| c.kind.is_converter());
            if !converter || m == Medium::Hydraulic {
                media.component.entry(p.component).or_insert(m);
            }
        }
        media
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, ComponentKind, Editor, Point, ValveSpec, Ways, command::Outcome};

    fn add(ed: &mut Editor, kind: ComponentKind) -> ComponentId {
        match ed.execute(Command::AddComponent {
            kind,
            pos: Point::new(0.0, 0.0),
            rotation: 0,
        }) {
            Ok(Outcome::Component(id)) => id,
            other => panic!("{other:?}"),
        }
    }

    fn wire(ed: &mut Editor, a: ComponentId, pa: usize, b: ComponentId, pb: usize) {
        ed.execute(Command::Connect {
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

    #[test]
    fn air_over_oil_splits_at_the_converter() {
        let mut ed = Editor::default();
        let supply = add(&mut ed, ComponentKind::supply(6.0));
        let valve = add(
            &mut ed,
            ComponentKind::Valve(ValveSpec::push_button(Ways::W32)),
        );
        let tank = add(&mut ed, ComponentKind::AirOilTank { volume_l: 0.5 });
        let throttle = add(&mut ed, ComponentKind::Throttle { opening_pct: 30.0 });
        let cyl = add(&mut ed, ComponentKind::single_acting(100.0));
        wire(&mut ed, supply, 0, valve, 0);
        wire(&mut ed, valve, 1, tank, 0);
        wire(&mut ed, tank, 1, throttle, 0);
        wire(&mut ed, throttle, 1, cyl, 0);
        let m = ed.doc.media();
        assert_eq!(m.of_component(valve), Some(Medium::Pneumatic));
        assert_eq!(m.of_component(throttle), Some(Medium::Hydraulic));
        assert_eq!(m.of_component(cyl), Some(Medium::Hydraulic));
        assert_eq!(
            m.of_port(PortRef {
                component: tank,
                port: 0
            }),
            Some(Medium::Pneumatic)
        );
        assert!(m.is_mixed());
        assert!(m.conflicts.is_empty());
    }

    #[test]
    fn islands_without_a_supply_follow_the_document() {
        let mut ed = Editor::new(Document::new(Medium::Hydraulic));
        let valve = add(
            &mut ed,
            ComponentKind::Valve(ValveSpec::push_button(Ways::W32)),
        );
        let gauge = add(&mut ed, ComponentKind::PressureGauge);
        let lamp = add(&mut ed, ComponentKind::Lamp);
        wire(&mut ed, valve, 1, gauge, 0);
        let m = ed.doc.media();
        assert!(m.is_oil(valve) && m.is_oil(gauge));
        assert_eq!(m.of_component(lamp), None);
        assert!(!m.is_mixed());
    }

    #[test]
    fn air_wired_into_oil_is_a_conflict() {
        let mut ed = Editor::default();
        let supply = add(&mut ed, ComponentKind::supply(6.0));
        let pump = add(&mut ed, ComponentKind::pump(10.0, false, 0.0));
        wire(&mut ed, supply, 0, pump, 0);
        let m = ed.doc.media();
        assert!(m.conflicts.contains(&supply) && m.conflicts.contains(&pump));
        assert!(m.is_oil(supply), "oil wins");
    }
}
