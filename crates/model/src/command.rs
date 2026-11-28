//! Every edit to a circuit is a [`Command`]. The UI, files and (later) the CLI and MCP server
//! all go through [`Editor::execute`], which validates the command and records undo history.

use serde::{Deserialize, Serialize};

use crate::document::{MAX_COMPONENTS, MAX_LINES, MAX_WAYPOINTS, truncate_label};
use crate::{
    Component, ComponentId, ComponentKind, Document, Line, LineId, ModelError, Point, PortRef,
};

pub const MAX_HISTORY: usize = 200;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    AddComponent {
        kind: ComponentKind,
        pos: Point,
        #[serde(default)]
        rotation: u8,
    },
    RemoveComponent {
        id: ComponentId,
    },
    MoveComponent {
        id: ComponentId,
        pos: Point,
    },
    RotateComponent {
        id: ComponentId,
    },
    SetKind {
        id: ComponentId,
        kind: ComponentKind,
    },
    SetLabel {
        id: ComponentId,
        label: String,
    },
    Connect {
        a: PortRef,
        b: PortRef,
    },
    RemoveLine {
        id: LineId,
    },
    SetWaypoints {
        id: LineId,
        waypoints: Vec<Point>,
    },
}

/// What a successful command created, if anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Component(ComponentId),
    Line(LineId),
}

impl Document {
    /// Apply one command in place. On error the document is unchanged.
    pub fn apply(&mut self, cmd: Command) -> Result<Outcome, ModelError> {
        match cmd {
            Command::AddComponent {
                kind,
                pos,
                rotation,
            } => {
                kind.validate()?;
                check_pos(pos)?;
                if self.components.len() >= MAX_COMPONENTS {
                    return Err(ModelError::TooLarge("components"));
                }
                let id = ComponentId(self.fresh_id());
                let label = self.auto_label(&kind);
                self.components.push(Component {
                    id,
                    kind,
                    pos,
                    rotation: rotation % 4,
                    label,
                });
                Ok(Outcome::Component(id))
            }
            Command::RemoveComponent { id } => {
                let before = self.components.len();
                self.components.retain(|c| c.id != id);
                if self.components.len() == before {
                    return Err(ModelError::NoComponent(id.0));
                }
                self.lines.retain(|l| !l.touches(id));
                Ok(Outcome::Done)
            }
            Command::MoveComponent { id, pos } => {
                check_pos(pos)?;
                self.component_mut(id)?.pos = pos;
                Ok(Outcome::Done)
            }
            Command::RotateComponent { id } => {
                let c = self.component_mut(id)?;
                c.rotation = (c.rotation + 1) % 4;
                Ok(Outcome::Done)
            }
            Command::SetKind { id, kind } => {
                kind.validate()?;
                let new_ports = kind.ports();
                let c = self.component_mut(id)?;
                let old_ports = c.kind.ports();
                c.kind = kind;
                // A new way type or actuator set can remove or renumber ports: keep a line only
                // where its port still exists under the same name.
                let same = |port: usize| match (old_ports.get(port), new_ports.get(port)) {
                    (Some(a), Some(b)) => a.name == b.name,
                    _ => false,
                };
                self.lines.retain(|l| {
                    (l.a.component != id || same(l.a.port))
                        && (l.b.component != id || same(l.b.port))
                });
                Ok(Outcome::Done)
            }
            Command::SetLabel { id, mut label } => {
                truncate_label(&mut label);
                self.component_mut(id)?.label = label;
                Ok(Outcome::Done)
            }
            Command::Connect { a, b } => {
                self.check_port(a)?;
                self.check_port(b)?;
                if a == b {
                    return Err(ModelError::SelfConnection);
                }
                if self.lines.iter().any(|l| l.joins(a, b)) {
                    return Err(ModelError::DuplicateLine);
                }
                if self.lines.len() >= MAX_LINES {
                    return Err(ModelError::TooLarge("lines"));
                }
                let id = LineId(self.fresh_id());
                self.lines.push(Line {
                    id,
                    a,
                    b,
                    waypoints: Vec::new(),
                });
                Ok(Outcome::Line(id))
            }
            Command::RemoveLine { id } => {
                let before = self.lines.len();
                self.lines.retain(|l| l.id != id);
                if self.lines.len() == before {
                    return Err(ModelError::NoLine(id.0));
                }
                Ok(Outcome::Done)
            }
            Command::SetWaypoints { id, waypoints } => {
                if waypoints.len() > MAX_WAYPOINTS || !waypoints.iter().all(|p| p.is_valid()) {
                    return Err(ModelError::InvalidValue {
                        field: "waypoints",
                        reason: "too many or not finite".into(),
                    });
                }
                let line = self
                    .lines
                    .iter_mut()
                    .find(|l| l.id == id)
                    .ok_or(ModelError::NoLine(id.0))?;
                line.waypoints = waypoints;
                Ok(Outcome::Done)
            }
        }
    }
}

fn check_pos(pos: Point) -> Result<(), ModelError> {
    if pos.is_valid() {
        Ok(())
    } else {
        Err(ModelError::InvalidValue {
            field: "pos",
            reason: "not a finite on-sheet position".into(),
        })
    }
}

/// A document plus undo/redo history.
#[derive(Default)]
pub struct Editor {
    pub doc: Document,
    undo: Vec<Document>,
    redo: Vec<Document>,
    /// Bumped on every change so views and the simulator can tell the circuit changed.
    pub revision: u64,
    /// Key of the last [`Editor::execute_merged`] call; repeated keys share one undo step.
    merge_key: Option<u64>,
}

impl Editor {
    pub fn new(doc: Document) -> Self {
        Self {
            doc,
            ..Self::default()
        }
    }

    pub fn execute(&mut self, cmd: Command) -> Result<Outcome, ModelError> {
        self.merge_key = None;
        let snapshot = self.doc.clone();
        let out = self.doc.apply(cmd)?;
        self.push_undo(snapshot);
        Ok(out)
    }

    /// Like [`Editor::execute`], but consecutive calls with the same `key` (for example one
    /// slider drag) collapse into a single undo step.
    pub fn execute_merged(&mut self, cmd: Command, key: u64) -> Result<Outcome, ModelError> {
        if self.merge_key == Some(key) && self.can_undo() {
            let out = self.doc.apply(cmd)?;
            self.redo.clear();
            self.revision = self.revision.wrapping_add(1);
            return Ok(out);
        }
        let out = self.execute(cmd)?;
        self.merge_key = Some(key);
        Ok(out)
    }

    /// End the current merge group so the next merged edit starts a new undo step.
    pub fn end_merge(&mut self) {
        self.merge_key = None;
    }

    /// Run several commands as one undo step. Stops at the first error and rolls back.
    pub fn execute_all(&mut self, cmds: Vec<Command>) -> Result<Vec<Outcome>, ModelError> {
        self.merge_key = None;
        let snapshot = self.doc.clone();
        let mut outs = Vec::with_capacity(cmds.len());
        for cmd in cmds {
            match self.doc.apply(cmd) {
                Ok(o) => outs.push(o),
                Err(e) => {
                    self.doc = snapshot;
                    return Err(e);
                }
            }
        }
        self.push_undo(snapshot);
        Ok(outs)
    }

    fn push_undo(&mut self, snapshot: Document) {
        self.undo.push(snapshot);
        if self.undo.len() > MAX_HISTORY {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> Result<(), ModelError> {
        self.merge_key = None;
        let prev = self.undo.pop().ok_or(ModelError::NothingToUndo)?;
        self.redo.push(std::mem::replace(&mut self.doc, prev));
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    pub fn redo(&mut self) -> Result<(), ModelError> {
        let next = self.redo.pop().ok_or(ModelError::NothingToRedo)?;
        self.undo.push(std::mem::replace(&mut self.doc, next));
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    /// Replace the whole document (open file, new circuit). Clears history.
    pub fn replace(&mut self, doc: Document) {
        self.merge_key = None;
        self.doc = doc;
        self.undo.clear();
        self.redo.clear();
        self.revision = self.revision.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ValveSpec, Ways};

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

    #[test]
    fn connect_undo_redo() {
        let mut ed = Editor::default();
        let s = add(&mut ed, ComponentKind::AirSupply { pressure_bar: 6.0 });
        let v = add(
            &mut ed,
            ComponentKind::Valve(ValveSpec::push_button(Ways::W32)),
        );
        let a = PortRef {
            component: s,
            port: 0,
        };
        let b = PortRef {
            component: v,
            port: 0,
        };
        ed.execute(Command::Connect { a, b }).unwrap();
        assert_eq!(
            ed.execute(Command::Connect { a: b, b: a }),
            Err(ModelError::DuplicateLine)
        );
        assert_eq!(ed.doc.lines.len(), 1);
        ed.undo().unwrap();
        assert!(ed.doc.lines.is_empty());
        ed.redo().unwrap();
        assert_eq!(ed.doc.lines.len(), 1);
        ed.execute(Command::RemoveComponent { id: s }).unwrap();
        assert!(ed.doc.lines.is_empty(), "lines go with their component");
    }

    #[test]
    fn changing_actuation_drops_lines_to_removed_pilot_ports() {
        let mut ed = Editor::default();
        let v = add(
            &mut ed,
            ComponentKind::Valve(ValveSpec::double_pilot(Ways::W52)),
        );
        let j = add(&mut ed, ComponentKind::Junction);
        ed.execute(Command::Connect {
            a: PortRef {
                component: v,
                port: 6,
            },
            b: PortRef {
                component: j,
                port: 0,
            },
        })
        .unwrap();
        ed.execute(Command::SetKind {
            id: v,
            kind: ComponentKind::Valve(ValveSpec::lever_detent(Ways::W52)),
        })
        .unwrap();
        assert!(ed.doc.lines.is_empty(), "pilot 12 is gone");
        // Changing the way type renumbers ports: a line on port 4 must not end up elsewhere.
        ed.execute(Command::Connect {
            a: PortRef {
                component: v,
                port: 3,
            },
            b: PortRef {
                component: j,
                port: 0,
            },
        })
        .unwrap();
        ed.execute(Command::SetKind {
            id: v,
            kind: ComponentKind::Valve(ValveSpec::pilot(Ways::W32)),
        })
        .unwrap();
        assert!(
            ed.doc.lines.is_empty(),
            "port 4 became pilot 12, so the line goes"
        );
    }

    #[test]
    fn hostile_commands_never_panic_and_leave_the_document_alone() {
        let mut ed = Editor::default();
        let v = add(&mut ed, ComponentKind::Junction);
        let before = ed.doc.clone();
        let bad = vec![
            Command::MoveComponent {
                id: v,
                pos: Point::new(f32::NAN, 0.0),
            },
            Command::MoveComponent {
                id: ComponentId(999),
                pos: Point::new(0.0, 0.0),
            },
            Command::Connect {
                a: PortRef {
                    component: v,
                    port: 0,
                },
                b: PortRef {
                    component: v,
                    port: 0,
                },
            },
            Command::Connect {
                a: PortRef {
                    component: v,
                    port: 5,
                },
                b: PortRef {
                    component: v,
                    port: 0,
                },
            },
            Command::RemoveLine { id: LineId(42) },
            Command::SetWaypoints {
                id: LineId(42),
                waypoints: vec![],
            },
            Command::AddComponent {
                kind: ComponentKind::AirSupply { pressure_bar: 1e9 },
                pos: Point::new(0.0, 0.0),
                rotation: 200,
            },
        ];
        for cmd in bad {
            assert!(ed.execute(cmd.clone()).is_err(), "{cmd:?}");
            assert_eq!(ed.doc, before);
        }
    }

    #[test]
    fn merged_edits_are_one_undo_step() {
        let mut ed = Editor::default();
        let s = add(&mut ed, ComponentKind::AirSupply { pressure_bar: 6.0 });
        for bar in [5.0, 4.0, 3.0] {
            ed.execute_merged(
                Command::SetKind {
                    id: s,
                    kind: ComponentKind::AirSupply { pressure_bar: bar },
                },
                7,
            )
            .unwrap();
        }
        ed.undo().unwrap();
        assert_eq!(
            ed.doc.components[0].kind,
            ComponentKind::AirSupply { pressure_bar: 6.0 }
        );
    }

    #[test]
    fn commands_round_trip_through_json() {
        let cmd = Command::AddComponent {
            kind: ComponentKind::Valve(ValveSpec::pilot(Ways::W32)),
            pos: Point::new(10.0, 20.0),
            rotation: 1,
        };
        let text = serde_json::to_string(&cmd).unwrap();
        assert!(text.contains("\"command\":\"add_component\""));
        assert_eq!(serde_json::from_str::<Command>(&text).unwrap(), cmd);
    }
}
