//! Selection sets and clipboard operations: select all, delete, rotate, copy, cut, paste and
//! duplicate. Every change goes through commands, so each is one undo step.

use fluidcraft_model::command::Outcome;
use fluidcraft_model::{Clip, Command, ComponentId, Point};

use crate::{FluidApp, Selection};

/// Offset of a duplicate, and of a paste when the pointer is not over the sheet.
const PASTE_OFFSET: Point = Point::new(40.0, 40.0);

impl Selection {
    /// A selection holding exactly these components.
    pub fn of(mut ids: Vec<ComponentId>) -> Self {
        ids.sort();
        ids.dedup();
        match ids.len() {
            0 => Selection::None,
            1 => ids
                .first()
                .copied()
                .map_or(Selection::None, Selection::Component),
            _ => Selection::Many(ids),
        }
    }
}

impl FluidApp {
    pub(crate) fn selected_components(&self) -> Vec<ComponentId> {
        match &self.selection {
            Selection::Component(id) => vec![*id],
            Selection::Many(ids) => ids.clone(),
            Selection::None | Selection::Line(_) => Vec::new(),
        }
    }

    pub(crate) fn is_selected(&self, id: ComponentId) -> bool {
        match &self.selection {
            Selection::Component(s) => *s == id,
            Selection::Many(ids) => ids.contains(&id),
            Selection::None | Selection::Line(_) => false,
        }
    }

    /// Shift-click: add a component to the selection or take it out.
    pub(crate) fn toggle_selected(&mut self, id: ComponentId) {
        let mut ids = self.selected_components();
        if let Some(i) = ids.iter().position(|x| *x == id) {
            ids.remove(i);
        } else {
            ids.push(id);
        }
        self.selection = Selection::of(ids);
    }

    /// Route the selected lines again (a selected line, or every line touching a selected
    /// component), or every line when nothing is selected, and store the new routes. The
    /// one place the router replaces a route that exists. One undo step.
    pub(crate) fn tidy_now(&mut self) {
        let comps = self.selected_components();
        let mut doc = self.editor.doc.clone();
        let todo: Vec<fluidcraft_model::LineId> = doc
            .lines
            .iter()
            .filter(|l| match &self.selection {
                Selection::None => true,
                Selection::Line(id) => *id == l.id,
                _ => comps.contains(&l.a.component) || comps.contains(&l.b.component),
            })
            .map(|l| l.id)
            .collect();
        if todo.is_empty() {
            self.status = "No lines to tidy.".into();
            return;
        }
        // The others stay as they are now and count as occupied.
        let fixed = self
            .routes
            .iter()
            .filter(|(id, _)| !todo.contains(id))
            .map(|(id, (_, pts))| (*id, pts.clone()))
            .collect();
        for l in doc.lines.iter_mut().filter(|l| todo.contains(&l.id)) {
            l.waypoints.clear();
        }
        let routes = crate::autoroute::route_lines(&doc, &fixed, &todo);
        let cmds: Vec<Command> = routes
            .iter()
            .map(|(id, pts)| Command::SetWaypoints {
                id: *id,
                waypoints: crate::routing::as_waypoints(pts),
            })
            .collect();
        let n = cmds.len();
        if self.run_all(cmds).is_some() {
            self.status = format!("Re-routed {n} line{}.", if n == 1 { "" } else { "s" });
        }
    }

    pub(crate) fn select_all(&mut self) {
        self.selection = Selection::of(self.editor.doc.components.iter().map(|c| c.id).collect());
    }

    pub(crate) fn run_all(&mut self, cmds: Vec<Command>) -> Option<Vec<Outcome>> {
        if self.sim.is_some() {
            self.status = "Stop the simulation to edit the circuit.".into();
            return None;
        }
        match self.editor.execute_all(cmds) {
            Ok(out) => Some(out),
            Err(e) => {
                self.status = format!("Not done: {e}.");
                None
            }
        }
    }

    pub(crate) fn delete_selection(&mut self) {
        let cmds = match &self.selection {
            Selection::Line(id) => vec![Command::RemoveLine { id: *id }],
            _ => self
                .selected_components()
                .into_iter()
                .map(|id| Command::RemoveComponent { id })
                .collect(),
        };
        if cmds.is_empty() {
            return;
        }
        if self.run_all(cmds).is_some() {
            self.selection = Selection::None;
        }
    }

    pub(crate) fn rotate_selection(&mut self) {
        let cmds: Vec<Command> = self
            .selected_components()
            .into_iter()
            .map(|id| Command::RotateComponent { id })
            .collect();
        if !cmds.is_empty() {
            self.run_all(cmds);
        }
    }

    /// Copy the selection to the internal clipboard; returns its clipboard text.
    pub(crate) fn copy_selection(&mut self) -> Option<String> {
        let ids = self.selected_components();
        if ids.is_empty() {
            return None;
        }
        let clip = Clip::from_selection(&self.editor.doc, &ids);
        let text = clip.to_text();
        self.status = format!("Copied {} component(s).", clip.components.len());
        self.clipboard = Some(clip);
        Some(text)
    }

    /// Paste a clip: at the pointer if it is over the sheet, otherwise offset from where it
    /// was copied. The pasted components become the selection.
    pub(crate) fn paste(&mut self, mut clip: Clip, at_pointer: bool) {
        if clip.components.is_empty() {
            return;
        }
        let shift = match (at_pointer, self.pointer_sheet, clip.min_corner()) {
            (true, Some(p), Some(corner)) => p.snapped().sub(corner).snapped(),
            _ => PASTE_OFFSET,
        };
        clip.offset(shift);
        if let Some(out) = self.run_all(vec![Command::Paste { clip }])
            && let Some(Outcome::Pasted(ids)) = out.into_iter().next()
        {
            self.status = format!("Pasted {} component(s).", ids.len());
            self.selection = Selection::of(ids);
        }
    }

    pub(crate) fn duplicate_selection(&mut self) {
        if self.copy_selection().is_some()
            && let Some(clip) = self.clipboard.clone()
        {
            self.paste(clip, false);
        }
    }
}
