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
    /// Add a group of components and the lines between them in one step (paste, duplicate).
    Paste {
        clip: Clip,
    },
    /// Put a new junction at `at` on a line, splitting the line through it, and optionally
    /// connect `connect` to that junction (a line dropped onto another line).
    SplitLine {
        line: LineId,
        at: Point,
        #[serde(default)]
        connect: Option<PortRef>,
    },
    /// Split a line through an existing junction (a junction dragged onto a line).
    InsertIntoLine {
        line: LineId,
        junction: ComponentId,
    },
}

/// Components and lines copied from a circuit. Lines refer to components by their index in
/// `components`, so a clip is independent of the ids in any document.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub components: Vec<ClipComponent>,
    #[serde(default)]
    pub lines: Vec<ClipLine>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipComponent {
    pub kind: ComponentKind,
    pub pos: Point,
    #[serde(default)]
    pub rotation: u8,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClipLine {
    pub a: (usize, usize),
    pub b: (usize, usize),
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waypoints: Vec<Point>,
}

/// Marker key of clipboard text, so pasting arbitrary text is ignored.
pub const CLIP_TAG: &str = "fluidcraft_clip";

impl Clip {
    /// Copy the given components and every line whose both ends are among them.
    pub fn from_selection(doc: &Document, ids: &[ComponentId]) -> Self {
        let comps: Vec<&Component> = ids.iter().filter_map(|id| doc.component(*id)).collect();
        let index = |id: ComponentId| comps.iter().position(|c| c.id == id);
        let lines = doc
            .lines
            .iter()
            .filter_map(|l| {
                Some(ClipLine {
                    a: (index(l.a.component)?, l.a.port),
                    b: (index(l.b.component)?, l.b.port),
                    waypoints: l.waypoints.clone(),
                })
            })
            .collect();
        Clip {
            components: comps
                .iter()
                .map(|c| ClipComponent {
                    kind: c.kind.clone(),
                    pos: c.pos,
                    rotation: c.rotation,
                })
                .collect(),
            lines,
        }
    }

    /// Clipboard text: `{"fluidcraft_clip": 1, ...}`.
    pub fn to_text(&self) -> String {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        if let Some(o) = v.as_object_mut() {
            o.insert(CLIP_TAG.into(), serde_json::json!(1));
        }
        v.to_string()
    }

    /// Parse clipboard text; `None` unless it is a FluidCraft clip.
    pub fn from_text(text: &str) -> Option<Self> {
        if text.len() > crate::document::MAX_FILE_BYTES {
            return None;
        }
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        v.get(CLIP_TAG)?;
        serde_json::from_value(v).ok()
    }

    /// Move every position by `d`.
    pub fn offset(&mut self, d: Point) {
        for c in &mut self.components {
            c.pos = c.pos.add(d);
        }
        for l in &mut self.lines {
            for w in &mut l.waypoints {
                *w = w.add(d);
            }
        }
    }

    /// Top-left corner of the component origins.
    pub fn min_corner(&self) -> Option<Point> {
        self.components
            .iter()
            .map(|c| c.pos)
            .reduce(|a, b| Point::new(a.x.min(b.x), a.y.min(b.y)))
    }
}

/// What a successful command created, if anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Component(ComponentId),
    Line(LineId),
    Pasted(Vec<ComponentId>),
}

impl Document {
    /// Apply one command in place. On error the document is unchanged.
    ///
    /// Commands that join networks (a line, a split, a junction dropped onto a line, a paste)
    /// are refused when they would put air and oil in one network: only converters (air-oil
    /// tank, pressure intensifier) and air-piloted valves join the two (see [`crate::Media`]).
    /// A circuit that already mixes them stays as it is and is not made worse.
    pub fn apply(&mut self, cmd: Command) -> Result<Outcome, ModelError> {
        let joins = matches!(
            cmd,
            Command::Connect { .. }
                | Command::SplitLine { .. }
                | Command::InsertIntoLine { .. }
                | Command::Paste { .. }
        );
        if !joins {
            return self.apply_unchecked(cmd);
        }
        let before: std::collections::HashSet<ComponentId> =
            self.media().conflicts.into_iter().collect();
        let snapshot = self.clone();
        let out = self.apply_unchecked(cmd)?;
        if self.media().conflicts.iter().any(|c| !before.contains(c)) {
            *self = snapshot;
            return Err(ModelError::MixedMedia);
        }
        Ok(out)
    }

    fn apply_unchecked(&mut self, cmd: Command) -> Result<Outcome, ModelError> {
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
                self.check_domains(a, b)?;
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
            Command::Paste { clip } => self.paste(clip),
            Command::SplitLine { line, at, connect } => {
                check_pos(at)?;
                self.atomically(|doc| {
                    let Outcome::Component(j) = doc.apply(Command::AddComponent {
                        kind: ComponentKind::Junction,
                        pos: at,
                        rotation: 0,
                    })?
                    else {
                        return Err(ModelError::Parse("split".into()));
                    };
                    doc.split_through(line, j)?;
                    if let Some(from) = connect {
                        doc.apply(Command::Connect {
                            a: from,
                            b: PortRef {
                                component: j,
                                port: 0,
                            },
                        })?;
                    }
                    Ok(Outcome::Component(j))
                })
            }
            Command::InsertIntoLine { line, junction } => self.atomically(|doc| {
                doc.split_through(line, junction)?;
                Ok(Outcome::Done)
            }),
        }
    }
}

impl Document {
    /// Run `f`; on error put the document back as it was.
    fn atomically(
        &mut self,
        f: impl FnOnce(&mut Document) -> Result<Outcome, ModelError>,
    ) -> Result<Outcome, ModelError> {
        let before = self.clone();
        let result = f(self);
        if result.is_err() {
            *self = before;
        }
        result
    }

    /// Replace line `id` (a–b) by a–junction and junction–b.
    fn split_through(&mut self, id: LineId, junction: ComponentId) -> Result<(), ModelError> {
        let j = self
            .component(junction)
            .ok_or(ModelError::NoComponent(junction.0))?;
        if j.kind != ComponentKind::Junction {
            return Err(ModelError::InvalidValue {
                field: "junction",
                reason: "only a junction can be put into a line".into(),
            });
        }
        let line = self
            .lines
            .iter()
            .find(|l| l.id == id)
            .cloned()
            .ok_or(ModelError::NoLine(id.0))?;
        if line.touches(junction) {
            return Err(ModelError::SelfConnection);
        }
        self.apply(Command::RemoveLine { id })?;
        let jp = PortRef {
            component: junction,
            port: 0,
        };
        self.apply(Command::Connect { a: line.a, b: jp })?;
        self.apply(Command::Connect { a: jp, b: line.b })?;
        Ok(())
    }

    /// Add a clip atomically: on any error the document is left unchanged.
    fn paste(&mut self, clip: Clip) -> Result<Outcome, ModelError> {
        if self.components.len().saturating_add(clip.components.len()) > MAX_COMPONENTS {
            return Err(ModelError::TooLarge("components"));
        }
        if self.lines.len().saturating_add(clip.lines.len()) > MAX_LINES {
            return Err(ModelError::TooLarge("lines"));
        }
        let before = self.clone();
        let result = (|| {
            let mut ids = Vec::with_capacity(clip.components.len());
            for c in clip.components {
                match self.apply(Command::AddComponent {
                    kind: c.kind,
                    pos: c.pos,
                    rotation: c.rotation,
                })? {
                    Outcome::Component(id) => ids.push(id),
                    _ => return Err(ModelError::Parse("paste".into())),
                }
            }
            for l in clip.lines {
                let end = |(i, port): (usize, usize)| -> Result<PortRef, ModelError> {
                    let component = *ids.get(i).ok_or(ModelError::InvalidValue {
                        field: "lines",
                        reason: format!("no component {i} in the clip"),
                    })?;
                    Ok(PortRef { component, port })
                };
                let (a, b) = (end(l.a)?, end(l.b)?);
                if let Outcome::Line(id) = self.apply(Command::Connect { a, b })?
                    && !l.waypoints.is_empty()
                {
                    self.apply(Command::SetWaypoints {
                        id,
                        waypoints: l.waypoints,
                    })?;
                }
            }
            Ok(Outcome::Pasted(ids))
        })();
        if result.is_err() {
            *self = before;
        }
        result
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

    /// How many steps can be undone: a mark for [`Editor::squash_since`].
    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    /// Collapse every step done since the history was `depth` deep into one undo step (an
    /// agent's message). Does nothing when fewer steps were added, or when the history was
    /// cleared or trimmed in the meantime (the mark no longer means the same place).
    pub fn squash_since(&mut self, depth: usize) -> bool {
        if self.undo.len() <= depth + 1 {
            return false;
        }
        self.undo.truncate(depth + 1);
        self.merge_key = None;
        true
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

    #[test]
    fn steps_since_a_mark_squash_into_one_undo() {
        let mut ed = Editor::default();
        add(&mut ed, ComponentKind::PressureGauge);
        let mark = ed.undo_depth();
        for _ in 0..3 {
            add(&mut ed, ComponentKind::PressureGauge);
        }
        assert!(ed.squash_since(mark));
        assert_eq!(ed.doc.components.len(), 4);
        assert!(ed.undo().is_ok());
        assert_eq!(
            ed.doc.components.len(),
            1,
            "one undo takes back the whole message"
        );
        assert!(!ed.squash_since(5), "nothing to squash past the end");
    }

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
        let s = add(&mut ed, ComponentKind::supply(6.0));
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
                kind: ComponentKind::AirSupply {
                    pressure_bar: 1e9,
                    flow_l_min: 1000.0,
                },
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
        let s = add(&mut ed, ComponentKind::supply(6.0));
        for bar in [5.0, 4.0, 3.0] {
            ed.execute_merged(
                Command::SetKind {
                    id: s,
                    kind: ComponentKind::supply(bar),
                },
                7,
            )
            .unwrap();
        }
        ed.undo().unwrap();
        assert_eq!(ed.doc.components[0].kind, ComponentKind::supply(6.0));
    }

    #[test]
    fn copy_and_paste_keeps_lines_and_is_one_undo_step() {
        let mut ed = Editor::default();
        let s = add(&mut ed, ComponentKind::supply(6.0));
        let v = add(
            &mut ed,
            ComponentKind::Valve(ValveSpec::push_button(Ways::W32)),
        );
        let lonely = add(&mut ed, ComponentKind::Junction);
        ed.execute(Command::Connect {
            a: PortRef {
                component: s,
                port: 0,
            },
            b: PortRef {
                component: v,
                port: 0,
            },
        })
        .unwrap();
        ed.execute(Command::Connect {
            a: PortRef {
                component: v,
                port: 1,
            },
            b: PortRef {
                component: lonely,
                port: 0,
            },
        })
        .unwrap();
        let mut clip = Clip::from_selection(&ed.doc, &[s, v]);
        assert_eq!(clip.lines.len(), 1, "only lines inside the selection");
        clip.offset(Point::new(20.0, 20.0));
        let text = clip.to_text();
        let back = Clip::from_text(&text).unwrap();
        assert_eq!(back, clip);
        assert!(
            Clip::from_text("{\"components\":[]}").is_none(),
            "needs the tag"
        );
        assert!(Clip::from_text("hello").is_none());
        let out = ed.execute(Command::Paste { clip: back }).unwrap();
        let Outcome::Pasted(ids) = out else { panic!() };
        assert_eq!(ids.len(), 2);
        assert_eq!(ed.doc.components.len(), 5);
        assert_eq!(ed.doc.lines.len(), 3);
        ed.undo().unwrap();
        assert_eq!(ed.doc.components.len(), 3);
        // A clip with a line to a missing component changes nothing.
        let bad = Clip {
            components: vec![],
            lines: vec![ClipLine {
                a: (0, 0),
                b: (1, 0),
                waypoints: vec![],
            }],
        };
        let before = ed.doc.clone();
        assert!(ed.execute(Command::Paste { clip: bad }).is_err());
        assert_eq!(ed.doc, before);
    }

    #[test]
    fn air_and_electricity_never_share_a_line_network() {
        let mut ed = Editor::default();
        let supply = add(&mut ed, ComponentKind::supply(6.0));
        let plus = add(&mut ed, ComponentKind::ElectricSupply);
        let j = add(&mut ed, ComponentKind::Junction);
        let lamp = add(&mut ed, ComponentKind::Lamp);
        let p = |component, port| PortRef { component, port };
        assert_eq!(
            ed.execute(Command::Connect {
                a: p(supply, 0),
                b: p(plus, 0)
            }),
            Err(ModelError::MixedDomains)
        );
        ed.execute(Command::Connect {
            a: p(plus, 0),
            b: p(j, 0),
        })
        .unwrap();
        assert_eq!(
            ed.execute(Command::Connect {
                a: p(j, 0),
                b: p(supply, 0)
            }),
            Err(ModelError::MixedDomains),
            "not through a junction either"
        );
        ed.execute(Command::Connect {
            a: p(j, 0),
            b: p(lamp, 0),
        })
        .unwrap();
        let text = ed.doc.to_json().unwrap();
        assert!(Document::from_json(&text).is_ok());
        // A hand-edited file that mixes them is refused.
        let mut bad = ed.doc.clone();
        bad.lines.push(Line {
            id: LineId(999),
            a: p(supply, 0),
            b: p(j, 0),
            waypoints: Vec::new(),
        });
        let text = serde_json::to_string(&bad).unwrap();
        assert_eq!(Document::from_json(&text), Err(ModelError::MixedDomains));
    }

    #[test]
    fn splitting_a_line_with_a_junction_connects_the_branch() {
        let mut ed = Editor::default();
        let s = add(&mut ed, ComponentKind::supply(6.0));
        let g1 = add(&mut ed, ComponentKind::PressureGauge);
        let g2 = add(&mut ed, ComponentKind::PressureGauge);
        let p = |component, port| PortRef { component, port };
        let Outcome::Line(line) = ed
            .execute(Command::Connect {
                a: p(s, 0),
                b: p(g1, 0),
            })
            .unwrap()
        else {
            panic!()
        };
        let out = ed
            .execute(Command::SplitLine {
                line,
                at: Point::new(50.0, 50.0),
                connect: Some(p(g2, 0)),
            })
            .unwrap();
        let Outcome::Component(j) = out else { panic!() };
        assert_eq!(ed.doc.lines.len(), 3, "a-j, j-b and the branch");
        assert!(ed.doc.lines.iter().all(|l| l.touches(j)));
        ed.undo().unwrap();
        assert_eq!(ed.doc.lines.len(), 1, "one undo step");
        // An existing junction dropped onto the line.
        let j2 = add(&mut ed, ComponentKind::Junction);
        ed.execute(Command::InsertIntoLine { line, junction: j2 })
            .unwrap();
        assert_eq!(ed.doc.lines.len(), 2);
        // Not a junction, or an electrical branch on an air line: nothing changes.
        let plus = add(&mut ed, ComponentKind::ElectricSupply);
        let air = ed.doc.lines[0].id;
        let before = ed.doc.clone();
        assert!(
            ed.execute(Command::InsertIntoLine {
                line: air,
                junction: g2
            })
            .is_err()
        );
        assert_eq!(
            ed.execute(Command::SplitLine {
                line: air,
                at: Point::new(0.0, 0.0),
                connect: Some(p(plus, 0))
            }),
            Err(ModelError::MixedDomains)
        );
        assert_eq!(ed.doc, before);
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
