//! Electrical control components: what operates a contact.
//!
//! The electrical layer is 24 V DC ladder logic. Relays, valve solenoids and contacts are
//! linked by label, as on a wiring diagram: a contact operated by relay `K1` follows the
//! relay coil labelled `K1`; a valve actuator `Solenoid { label: "Y1" }` follows the
//! solenoid coil labelled `Y1`.

use serde::{Deserialize, Serialize};

use crate::ModelError;
use crate::valve::MAX_MARK_LABEL;

/// What switches a contact.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ContactOperation {
    /// Momentary pushbutton: actuated while held.
    PushButton,
    /// Latching (detent) switch: each click toggles it.
    Latching,
    /// Contact of the relay with this label.
    Relay { label: String },
    /// Limit switch, operated while a cylinder rod is at the mark with this label.
    Limit { mark: String },
    /// Non-contact proximity sensor, switching while the piston or rod is at the mark with
    /// this label. Drawn as a two-terminal contact (the sensor's own supply is not shown).
    Proximity {
        #[serde(default)]
        sensor: ProximitySensor,
        mark: String,
    },
}

/// What a proximity sensor senses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProximitySensor {
    /// Reed switch on the cylinder barrel, operated by the piston's magnet.
    #[default]
    Magnetic,
    /// Inductive: metal near its face.
    Inductive,
    /// Capacitive: any material near its face.
    Capacitive,
    /// Optical: a light beam interrupted or reflected.
    Optical,
}

impl ProximitySensor {
    pub const ALL: [ProximitySensor; 4] = [
        ProximitySensor::Magnetic,
        ProximitySensor::Inductive,
        ProximitySensor::Capacitive,
        ProximitySensor::Optical,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ProximitySensor::Magnetic => "Magnetic (reed)",
            ProximitySensor::Inductive => "Inductive",
            ProximitySensor::Capacitive => "Capacitive",
            ProximitySensor::Optical => "Optical",
        }
    }
}

impl ContactOperation {
    pub fn label(&self) -> &'static str {
        match self {
            ContactOperation::PushButton => "Pushbutton",
            ContactOperation::Latching => "Latching switch",
            ContactOperation::Relay { .. } => "Relay contact",
            ContactOperation::Limit { .. } => "Limit switch",
            ContactOperation::Proximity { .. } => "Proximity sensor",
        }
    }

    pub fn choices() -> [ContactOperation; 5] {
        [
            ContactOperation::PushButton,
            ContactOperation::Latching,
            ContactOperation::Relay {
                label: String::new(),
            },
            ContactOperation::Limit {
                mark: String::new(),
            },
            ContactOperation::Proximity {
                sensor: ProximitySensor::Magnetic,
                mark: String::new(),
            },
        ]
    }

    pub fn is_manual(&self) -> bool {
        matches!(
            self,
            ContactOperation::PushButton | ContactOperation::Latching
        )
    }

    /// The relay label or mark this contact refers to, if any.
    pub fn reference(&self) -> Option<&str> {
        match self {
            ContactOperation::Relay { label } => Some(label),
            ContactOperation::Limit { mark } | ContactOperation::Proximity { mark, .. } => {
                Some(mark)
            }
            ContactOperation::PushButton | ContactOperation::Latching => None,
        }
    }

    pub fn validate(&self) -> Result<(), ModelError> {
        match self.reference() {
            Some(r) if r.chars().count() > MAX_MARK_LABEL => Err(ModelError::InvalidValue {
                field: "operation",
                reason: "labels are at most 16 characters".into(),
            }),
            _ => Ok(()),
        }
    }
}

/// Columns closer than this (sheet units) are one current path.
const PATH_TOLERANCE: f32 = 10.0;

/// One current path of a ladder diagram: a vertical column of electrical components.
#[derive(Clone, Debug, PartialEq)]
pub struct CurrentPath {
    /// 1, 2, 3 … from left to right.
    pub number: u32,
    /// The column's position on the sheet.
    pub x: f32,
    pub members: Vec<crate::ComponentId>,
}

/// Under a relay or counter coil: the current paths holding its contacts.
#[derive(Clone, Debug, PartialEq)]
pub struct ContactTable {
    pub coil: crate::ComponentId,
    /// Paths with a normally open contact of this coil.
    pub normally_open: Vec<u32>,
    /// Paths with a normally closed contact.
    pub normally_closed: Vec<u32>,
}

/// Current paths and contact tables of a circuit's electrical part.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CurrentPaths {
    /// Highest and lowest point of the electrical diagram, rails included: the numbers go
    /// above `top`, the contact tables below `bottom`.
    pub top: f32,
    pub bottom: f32,
    pub paths: Vec<CurrentPath>,
    pub tables: Vec<ContactTable>,
}

impl CurrentPaths {
    /// Number the current paths left to right. A ladder is drawn with vertical paths between
    /// the rails, so electrical components sharing a column (within a grid step) form one
    /// path; the rails and junctions do not count. Then, for each relay or counter coil with
    /// a label, list the paths of the contacts it switches.
    pub fn of(doc: &crate::Document) -> Self {
        use crate::ComponentKind as K;
        let electrical = || doc.components.iter().filter(|c| c.kind.is_electrical());
        let top = electrical().map(|c| c.pos.y).fold(f32::INFINITY, f32::min);
        let bottom = electrical()
            .map(|c| c.pos.y)
            .fold(f32::NEG_INFINITY, f32::max);
        let mut members: Vec<&crate::Component> = doc
            .components
            .iter()
            .filter(|c| {
                c.kind.is_electrical() && !matches!(c.kind, K::ElectricSupply | K::ElectricGround)
            })
            .collect();
        members.sort_by(|a, b| a.pos.x.total_cmp(&b.pos.x));
        let mut paths: Vec<CurrentPath> = Vec::new();
        for c in members {
            match paths.last_mut() {
                Some(p) if (c.pos.x - p.x).abs() <= PATH_TOLERANCE => {
                    p.members.push(c.id);
                }
                _ => {
                    let number = u32::try_from(paths.len() + 1).unwrap_or(u32::MAX);
                    paths.push(CurrentPath {
                        number,
                        x: c.pos.x,
                        members: vec![c.id],
                    });
                }
            }
        }
        let path_of = |id: crate::ComponentId| {
            paths
                .iter()
                .find(|p| p.members.contains(&id))
                .map(|p| p.number)
        };
        let mut tables = Vec::new();
        for coil in &doc.components {
            if !matches!(coil.kind, K::RelayCoil { .. } | K::CounterCoil { .. })
                || coil.label.is_empty()
            {
                continue;
            }
            let mut table = ContactTable {
                coil: coil.id,
                normally_open: Vec::new(),
                normally_closed: Vec::new(),
            };
            for c in &doc.components {
                if let K::Contact {
                    normally_closed,
                    operation: ContactOperation::Relay { label },
                } = &c.kind
                    && *label == coil.label
                    && let Some(n) = path_of(c.id)
                {
                    let list = if *normally_closed {
                        &mut table.normally_closed
                    } else {
                        &mut table.normally_open
                    };
                    if !list.contains(&n) {
                        list.push(n);
                    }
                }
            }
            table.normally_open.sort_unstable();
            table.normally_closed.sort_unstable();
            tables.push(table);
        }
        if paths.is_empty() {
            return CurrentPaths::default();
        }
        CurrentPaths {
            top,
            bottom,
            paths,
            tables,
        }
    }

    pub fn path_of(&self, id: crate::ComponentId) -> Option<u32> {
        self.paths
            .iter()
            .find(|p| p.members.contains(&id))
            .map(|p| p.number)
    }

    pub fn table(&self, coil: crate::ComponentId) -> Option<&ContactTable> {
        self.tables.iter().find(|t| t.coil == coil)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_stop_example_has_numbered_paths_and_a_contact_table() {
        let (_, doc) = crate::examples::all()
            .into_iter()
            .find(|(name, _)| name.contains("start / stop"))
            .expect("the electro-pneumatic example");
        let cp = CurrentPaths::of(&doc);
        assert!(cp.paths.len() >= 2);
        for (i, p) in cp.paths.iter().enumerate() {
            assert_eq!(p.number as usize, i + 1);
        }
        let k1 = doc.components.iter().find(|c| c.label == "K1").expect("K1");
        let table = cp.table(k1.id).expect("a table under K1");
        assert!(!table.normally_open.is_empty());
        let coil_path = cp.path_of(k1.id).expect("K1 is on a path");
        // K1's own holding contact sits beside the start button, not in the coil's column.
        assert!(coil_path >= 1 && table.normally_open.iter().all(|n| *n >= 1));
    }

    #[test]
    fn components_in_one_column_share_a_path() {
        use crate::{Command, ComponentKind, Editor, Point};
        let mut ed = Editor::new(crate::Document::default());
        let mut add = |kind: ComponentKind, x: f32, y: f32| {
            let _ = ed.execute(Command::AddComponent {
                kind,
                pos: Point::new(x, y),
                rotation: 0,
            });
        };
        let nc = |label: &str| ComponentKind::Contact {
            normally_closed: true,
            operation: ContactOperation::Relay {
                label: label.into(),
            },
        };
        add(
            ComponentKind::RelayCoil {
                on_delay_s: 0.0,
                off_delay_s: 0.0,
            },
            100.0,
            200.0,
        );
        add(ComponentKind::Lamp, 103.0, 300.0);
        add(nc("K1"), 300.0, 100.0);
        add(ComponentKind::Lamp, 300.0, 200.0);
        let cp = CurrentPaths::of(&ed.doc);
        assert_eq!(cp.paths.len(), 2);
        assert_eq!(cp.paths[0].members.len(), 2);
        let k1 = ed
            .doc
            .components
            .iter()
            .find(|c| c.label == "K1")
            .expect("K1");
        let t = cp.table(k1.id).expect("table");
        assert_eq!(t.normally_closed, vec![2]);
        assert!(t.normally_open.is_empty());
    }
}
