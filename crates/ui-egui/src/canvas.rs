//! The circuit sheet: drawing, selection, moving, wiring, panning and valve operation.

use egui::{Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use fluidcraft_model::{Command, Component, ComponentId, ComponentKind, LineId, Point, PortRef};
use fluidcraft_sim::PartView;

use crate::routing::{
    distance_to_polyline, drag_segment, nearest_segment, port_dir, route, stretch,
};
use crate::symbols::{self, Pen, bounds};
use crate::view::Xf;
use crate::{Drag, FluidApp, Selection, Theme};

/// Port name as printed: hydraulic valves use P, T, A, B instead of 1, 3, 4, 2.
pub(crate) fn port_label(
    kind: &ComponentKind,
    name: &'static str,
    hydraulic: bool,
) -> &'static str {
    if !(hydraulic && matches!(kind, ComponentKind::Valve(_))) {
        return name;
    }
    match name {
        "1" => "P",
        "2" => "B",
        "3" => "T",
        "4" => "A",
        other => other,
    }
}

/// Pick radius in screen pixels.
const PICK_PX: f32 = 7.0;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Hit {
    Port(PortRef),
    Component(ComponentId),
    Line(LineId),
    Empty,
}

impl FluidApp {
    /// Re-route the automatic lines when the sheet's geometry changed.
    /// Route the lines without waypoints whose ends changed (or that are new), keeping every
    /// other route as it is. A line that appeared through an edit has its route stored at
    /// once, in the same undo step, so it stays exactly as drawn. Lines of a file just
    /// opened are only shown, not stored (opening does not change the circuit).
    pub(crate) fn refresh_routes(&mut self) {
        let doc = &self.editor.doc;
        let key = crate::autoroute::geometry_key(doc);
        if self.routes_key == Some(key) {
            return;
        }
        self.routes_key = Some(key);
        let mut keys = std::collections::HashMap::new();
        for l in doc.lines.iter().filter(|l| l.waypoints.is_empty()) {
            if let Some(k) = crate::autoroute::line_key(doc, l) {
                keys.insert(l.id, k);
            }
        }
        self.routes
            .retain(|id, (k, _)| keys.get(id).is_some_and(|now| now == k));
        let todo: Vec<LineId> = keys
            .keys()
            .filter(|id| !self.routes.contains_key(id))
            .copied()
            .collect();
        if todo.is_empty() {
            return;
        }
        let fixed = self
            .routes
            .iter()
            .map(|(id, (_, pts))| (*id, pts.clone()))
            .collect();
        let found = crate::autoroute::route_lines(doc, &fixed, &todo);
        let edited = self.editor.undo_depth() > 0 && self.sim.is_none();
        let mut store = Vec::new();
        for (id, pts) in found {
            if edited {
                store.push(Command::SetWaypoints {
                    id,
                    waypoints: crate::routing::as_waypoints(&pts),
                });
            }
            if let Some(k) = keys.get(&id) {
                self.routes.insert(id, (*k, pts));
            }
        }
        if !store.is_empty() {
            let depth = self.editor.undo_depth();
            if self.editor.execute_all(store).is_ok() && depth > 0 {
                // Part of the edit that made the line.
                self.editor.squash_since(depth - 1);
            }
        }
    }

    pub(crate) fn canvas(&mut self, ui: &mut Ui, theme: &Theme) {
        self.refresh_routes();
        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = response.rect;
        if self.fit_pending {
            self.fit(rect);
            self.fit_pending = false;
        }
        self.zoom_and_pan_input(ui, &response, rect);
        let xf = Xf::new(rect.min, self.view);
        let hover = response.hover_pos();
        let hit = hover.map_or(Hit::Empty, |p| self.hit(&xf, p));
        if let Some(h) = hover {
            self.pointer_sheet = Some(xf.to_sheet(h));
        }

        if self.sim.is_some() {
            self.simulation_input(ui, &response, &xf, hit);
        } else {
            self.edit_input(ui, &response, &xf, hit);
        }

        painter.rect_filled(rect, 0.0, theme.sheet);
        self.draw_grid(&painter, rect, &xf, theme);
        self.draw_lines(&painter, &xf, theme, hit);
        self.draw_components(&painter, &xf, theme, hit);
        if self.show_current_paths {
            self.draw_current_paths(&painter, &xf, theme);
        }
        self.draw_overlays(&painter, &xf, theme, hover, hit);
        if self.line_tool {
            self.draw_line_tool(&painter, &xf, theme, hover, hit);
            if response.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            }
        }

        if self.editor.doc.components.is_empty() && self.placing.is_none() {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Empty circuit. Pick a component in the library, then click here to place it.",
                egui::FontId::proportional(15.0),
                theme.text_dim,
            );
        }
    }

    fn fit(&mut self, rect: Rect) {
        let mut min = Point::new(f32::INFINITY, f32::INFINITY);
        let mut max = Point::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for c in &self.editor.doc.components {
            let (bmin, bmax) = bounds(&c.kind);
            for corner in [
                bmin,
                bmax,
                Point::new(bmin.x, bmax.y),
                Point::new(bmax.x, bmin.y),
            ] {
                let p = c.pos.add(corner.rotated(c.rotation));
                min = Point::new(min.x.min(p.x), min.y.min(p.y));
                max = Point::new(max.x.max(p.x), max.y.max(p.y));
            }
        }
        // Bent lines can run outside the symbols.
        for p in self.editor.doc.lines.iter().flat_map(|l| &l.waypoints) {
            min = Point::new(min.x.min(p.x), min.y.min(p.y));
            max = Point::new(max.x.max(p.x), max.y.max(p.y));
        }
        if min.x.is_finite() && max.x.is_finite() {
            self.view.fit(min, max, rect.size());
        } else {
            self.view = crate::view::View::default();
        }
    }

    fn zoom_and_pan_input(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) {
        if let Some(p) = response.hover_pos() {
            let (scroll, pinch) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let factor = pinch * (scroll / 400.0).exp();
            if (factor - 1.0).abs() > 1e-4 {
                self.view.zoom_about(rect.min, p, factor);
            }
        }
        if response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Secondary)
            || matches!(self.drag, Drag::Pan) && response.dragged()
        {
            self.view.pan += response.drag_delta();
        }
        if response.drag_stopped() && matches!(self.drag, Drag::Pan) {
            self.drag = Drag::None;
        }
    }

    // ---------------------------------------------------------------- hit testing

    fn component_at(&self, c: &Component) -> Component {
        let mut c = c.clone();
        if let Drag::Move { ids, delta, .. } = &self.drag
            && ids.contains(&c.id)
        {
            c.pos = c.pos.add(*delta);
        }
        c
    }

    fn port_screen(&self, xf: &Xf, p: PortRef) -> Option<Pos2> {
        let c = self.editor.doc.component(p.component)?;
        Some(xf.to_screen(self.component_at(c).port_position(p.port)?))
    }

    fn hit(&self, xf: &Xf, screen: Pos2) -> Hit {
        let doc = &self.editor.doc;
        if self.sim.is_none() {
            for c in doc.components.iter().rev() {
                let c = self.component_at(c);
                for i in 0..c.port_count() {
                    if let Some(p) = c.port_position(i)
                        && xf.to_screen(p).distance(screen) <= PICK_PX
                    {
                        return Hit::Port(PortRef {
                            component: c.id,
                            port: i,
                        });
                    }
                }
            }
        }
        let sheet = xf.to_sheet(screen);
        for c in doc.components.iter().rev() {
            let c = self.component_at(c);
            let local = sheet.sub(c.pos).rotated((4 - c.rotation % 4) % 4);
            let (min, max) = bounds(&c.kind);
            if local.x >= min.x && local.x <= max.x && local.y >= min.y && local.y <= max.y {
                return Hit::Component(c.id);
            }
        }
        let tol = PICK_PX / xf.zoom.max(0.01);
        for l in doc.lines.iter().rev() {
            if let Some(pts) = self.line_route(l)
                && distance_to_polyline(sheet, &pts) <= tol
            {
                return Hit::Line(l.id);
            }
        }
        Hit::Empty
    }

    fn line_route(&self, l: &fluidcraft_model::Line) -> Option<Vec<Point>> {
        match &self.drag {
            Drag::Segment {
                line,
                index,
                route: r,
                to,
            } if *line == l.id => {
                let doc = &self.editor.doc;
                let ca = doc.component(l.a.component)?;
                let cb = doc.component(l.b.component)?;
                Some(route(
                    ca.port_position(l.a.port)?,
                    port_dir(ca, l.a.port),
                    cb.port_position(l.b.port)?,
                    port_dir(cb, l.b.port),
                    &drag_segment(r, *index, *to),
                ))
            }
            // A line to a component being dragged stretches with it.
            Drag::Move { ids, delta, .. } => {
                let base = self.base_route(l)?;
                let (ma, mb) = (ids.contains(&l.a.component), ids.contains(&l.b.component));
                if !ma && !mb {
                    return Some(base);
                }
                let doc = &self.editor.doc;
                let zero = Point::default();
                Some(stretch(
                    &base,
                    if ma { *delta } else { zero },
                    if mb { *delta } else { zero },
                    port_dir(doc.component(l.a.component)?, l.a.port),
                    port_dir(doc.component(l.b.component)?, l.b.port),
                ))
            }
            _ => self.base_route(l),
        }
    }

    /// A line as it stands in the circuit: its hand route, or the router's.
    pub(crate) fn base_route(&self, l: &fluidcraft_model::Line) -> Option<Vec<Point>> {
        if l.waypoints.is_empty()
            && let Some((_, pts)) = self.routes.get(&l.id)
        {
            return Some(pts.clone());
        }
        let doc = &self.editor.doc;
        let ca = doc.component(l.a.component)?;
        let cb = doc.component(l.b.component)?;
        Some(route(
            ca.port_position(l.a.port)?,
            port_dir(ca, l.a.port),
            cb.port_position(l.b.port)?,
            port_dir(cb, l.b.port),
            &l.waypoints,
        ))
    }

    /// The lines touching components `ids`, stretched to follow them as they move by
    /// `delta` and stored that way: a move never re-routes a line.
    pub(crate) fn moved_line_commands(&self, ids: &[ComponentId], delta: Point) -> Vec<Command> {
        let doc = &self.editor.doc;
        let zero = Point::default();
        doc.lines
            .iter()
            .filter_map(|l| {
                let (ma, mb) = (ids.contains(&l.a.component), ids.contains(&l.b.component));
                if !ma && !mb {
                    return None;
                }
                let base = self.base_route(l)?;
                let pts = stretch(
                    &base,
                    if ma { delta } else { zero },
                    if mb { delta } else { zero },
                    port_dir(doc.component(l.a.component)?, l.a.port),
                    port_dir(doc.component(l.b.component)?, l.b.port),
                );
                Some(Command::SetWaypoints {
                    id: l.id,
                    waypoints: crate::routing::as_waypoints(&pts),
                })
            })
            .collect()
    }

    /// Components whose symbol centre lies inside the screen rectangle `r`.
    fn components_in(&self, xf: &Xf, r: Rect) -> Vec<ComponentId> {
        self.editor
            .doc
            .components
            .iter()
            .filter(|c| {
                let (min, max) = bounds(&c.kind);
                let centre = Point::new((min.x + max.x) / 2.0, (min.y + max.y) / 2.0);
                r.contains(xf.to_screen(c.pos.add(centre.rotated(c.rotation))))
            })
            .map(|c| c.id)
            .collect()
    }

    fn finish_drag(&mut self, xf: &Xf, hit: Hit) {
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::Move { ids, delta, .. } => {
                if delta == Point::default() {
                    return;
                }
                let doc = &self.editor.doc;
                let mut cmds: Vec<Command> = ids
                    .iter()
                    .filter_map(|id| doc.component(*id))
                    .map(|c| Command::MoveComponent {
                        id: c.id,
                        pos: c.pos.add(delta),
                    })
                    .collect();
                cmds.extend(self.moved_line_commands(&ids, delta));
                // A lone junction dropped onto a line joins it.
                if let [id] = ids.as_slice()
                    && doc
                        .component(*id)
                        .is_some_and(|c| c.kind == ComponentKind::Junction)
                    && let Some(pos) = doc.component(*id).map(|c| c.pos.add(delta))
                    && let Some((line, _)) = self.line_point(pos, 3.0, Some(*id))
                {
                    cmds.push(Command::InsertIntoLine {
                        line,
                        junction: *id,
                    });
                }
                self.run_all(cmds);
            }
            Drag::Wire { from } => match hit {
                Hit::Port(to) => {
                    if to != from {
                        self.run(Command::Connect { a: from, b: to });
                    }
                }
                Hit::Line(_) => {
                    // Dropped on a line: branch off it through a new junction.
                    let tol = 8.0 / xf.zoom.max(0.01);
                    if let Some((line, at)) = self
                        .pointer_sheet
                        .and_then(|p| self.line_point(p, tol, None))
                    {
                        self.run(Command::SplitLine {
                            line,
                            at,
                            connect: Some(from),
                        });
                    }
                }
                _ => self.status = "Drop the line on a port or on another line.".into(),
            },
            Drag::Box { start, now, add } => {
                let mut ids = self.components_in(xf, Rect::from_two_pos(start, now));
                if add {
                    ids.extend(self.selected_components());
                }
                self.selection = Selection::of(ids);
            }
            Drag::Segment {
                line,
                index,
                route,
                to,
            } => {
                // Stored even when the drag straightened it: it stays the user's route.
                let doc = &self.editor.doc;
                let full = doc.lines.iter().find(|l| l.id == line).and_then(|l| {
                    let ca = doc.component(l.a.component)?;
                    let cb = doc.component(l.b.component)?;
                    Some(crate::routing::route(
                        ca.port_position(l.a.port)?,
                        port_dir(ca, l.a.port),
                        cb.port_position(l.b.port)?,
                        port_dir(cb, l.b.port),
                        &drag_segment(&route, index, to),
                    ))
                });
                let waypoints = full
                    .map(|r| crate::routing::as_waypoints(&r))
                    .unwrap_or_else(|| drag_segment(&route, index, to));
                self.run(Command::SetWaypoints {
                    id: line,
                    waypoints,
                });
                self.selection = Selection::Line(line);
            }
            Drag::Pan | Drag::None => {}
        }
    }

    // ---------------------------------------------------------------- input

    fn edit_input(&mut self, ui: &Ui, response: &egui::Response, xf: &Xf, hit: Hit) {
        let pointer = response.interact_pointer_pos().or(response.hover_pos());
        if let Some(kind) = self.placing.clone() {
            // Placing a part ends the Line tool; a part from the library ends the Junction tool.
            if kind != ComponentKind::Junction {
                self.junction_tool = false;
            }
            self.line_tool = false;
            self.line_draft = crate::line_tool::LineDraft::default();
            // Works for click-to-place and for a drag that started in the library.
            let (released, latest) =
                ui.input(|i| (i.pointer.primary_released(), i.pointer.latest_pos()));
            if released
                && let Some(p) = latest
                    .filter(|p| response.rect.contains(*p))
                    .or(pointer.filter(|_| response.hovered()))
            {
                let shift = ui.input(|i| i.modifiers.shift);
                self.place(kind, xf.to_sheet(p).snapped(), shift);
            }
            return;
        }
        if self.line_tool {
            self.line_tool_input(ui, response, xf, hit);
            return;
        }
        let shift = ui.input(|i| i.modifiers.shift);
        if response.drag_started_by(egui::PointerButton::Primary) {
            let start = ui.input(|i| i.pointer.press_origin()).unwrap_or_default();
            let alt = ui.input(|i| i.modifiers.alt);
            let mut hit = self.hit(xf, start);
            // A junction is all port: dragging it moves it; Alt-drag draws a line from it.
            if let Hit::Port(p) = hit
                && !alt
                && self
                    .editor
                    .doc
                    .component(p.component)
                    .is_some_and(|c| c.kind == ComponentKind::Junction)
            {
                hit = Hit::Component(p.component);
            }
            match hit {
                Hit::Port(p) => self.drag = Drag::Wire { from: p },
                Hit::Component(id) => {
                    // Dragging part of a selection moves all of it.
                    if !self.is_selected(id) {
                        self.selection = Selection::Component(id);
                    }
                    self.drag = Drag::Move {
                        ids: self.selected_components(),
                        start: xf.to_sheet(start),
                        delta: Point::default(),
                    };
                }
                Hit::Line(line) => {
                    let sheet = xf.to_sheet(start);
                    let found = self
                        .editor
                        .doc
                        .lines
                        .iter()
                        .find(|l| l.id == line)
                        .and_then(|l| self.line_route(l))
                        .and_then(|r| nearest_segment(sheet, &r).map(|i| (r, i)));
                    if let Some((route, index)) = found {
                        self.selection = Selection::Line(line);
                        self.drag = Drag::Segment {
                            line,
                            index,
                            route,
                            to: sheet.snapped(),
                        };
                    }
                }
                Hit::Empty => {
                    self.drag = Drag::Box {
                        start,
                        now: start,
                        add: shift,
                    }
                }
            }
        }
        if response.dragged()
            && let Some(p) = pointer
        {
            let sheet = xf.to_sheet(p);
            match &mut self.drag {
                Drag::Move { start, delta, .. } => {
                    let d = sheet.sub(*start).snapped();
                    if d.is_valid() {
                        *delta = d;
                    }
                }
                Drag::Box { now, .. } => *now = p,
                Drag::Segment { to, .. } => {
                    if sheet.is_valid() {
                        *to = sheet.snapped();
                    }
                }
                Drag::Wire { .. } | Drag::Pan | Drag::None => {}
            }
        }
        if response.drag_stopped() {
            self.finish_drag(xf, hit);
        }
        if response.clicked() {
            match hit {
                Hit::Component(id) if shift => self.toggle_selected(id),
                Hit::Component(id) => self.selection = Selection::Component(id),
                Hit::Port(p) => self.selection = Selection::Component(p.component),
                Hit::Line(id) => self.selection = Selection::Line(id),
                Hit::Empty if shift => {}
                Hit::Empty => self.selection = Selection::None,
            }
        }
        if response.double_clicked()
            && let Hit::Component(id) = hit
        {
            self.run(Command::RotateComponent { id });
        }
    }

    pub(crate) fn place(&mut self, kind: ComponentKind, pos: Point, keep_placing: bool) {
        // The Junction tool keeps placing until Esc.
        let keep_placing = keep_placing || self.junction_tool;
        // A junction dropped on a line splits the line through it.
        if kind == ComponentKind::Junction
            && let Some((line, at)) = self.line_point(pos, 6.0, None)
        {
            match self.editor.execute(Command::SplitLine {
                line,
                at,
                connect: None,
            }) {
                Ok(fluidcraft_model::command::Outcome::Component(id)) => {
                    self.selection = Selection::Component(id);
                }
                Ok(_) => {}
                Err(e) => self.status = format!("Not placed: {e}."),
            }
            if !keep_placing {
                self.placing = None;
            }
            return;
        }
        match self.editor.execute(Command::AddComponent {
            kind,
            pos,
            rotation: 0,
        }) {
            Ok(fluidcraft_model::command::Outcome::Component(id)) => {
                self.selection = Selection::Component(id);
            }
            Ok(_) => {}
            Err(e) => self.status = format!("Not placed: {e}."),
        }
        if !keep_placing {
            self.placing = None;
        }
    }

    /// Which side of a valve the pointer is on: true for the left (box a) side. A valve with
    /// manual actuators on one side only is operated from anywhere on it.
    fn pressed_side(&self, xf: &Xf, id: ComponentId, screen: Pos2) -> bool {
        let Some(s) = &self.sim else { return true };
        match s.sim.manual_sides(id) {
            (true, false) => return true,
            (false, true) => return false,
            _ => {}
        }
        let Some(c) = self.editor.doc.component(id) else {
            return true;
        };
        let local = xf
            .to_sheet(screen)
            .sub(c.pos)
            .rotated((4 - c.rotation % 4) % 4);
        let mid = match &c.kind {
            ComponentKind::Valve(v) => {
                let lay = v.layout();
                (lay.left_edge + lay.right_edge) / 2.0
            }
            _ => 0.0,
        };
        local.x < mid
    }

    /// The valve position whose box is under `screen`, as a spool value (1 = a, 0 = rest
    /// or centre, -1 = b of a 3-position valve). Off the boxes, the next position in turn.
    fn valve_position_at(&self, xf: &Xf, id: ComponentId, screen: Pos2) -> Option<f64> {
        let c = self.editor.doc.component(id)?;
        let ComponentKind::Valve(spec) = &c.kind else {
            return None;
        };
        let three = spec.ways.positions() == 3;
        let spool = match self.sim.as_ref().map(|s| s.sim.view(id)) {
            Some(PartView::Valve { spool, .. }) => spool,
            _ => 0.0,
        };
        let position_of_box = |k: usize| match (three, k) {
            (_, 0) => 1.0,
            (true, 1) => 0.0,
            (true, _) => -1.0,
            (false, _) => 0.0,
        };
        let w = spec.ways.box_width();
        let local = xf
            .to_sheet(screen)
            .sub(c.pos)
            .rotated((4 - c.rotation % 4) % 4);
        let boxes = spec.ways.positions();
        let over = (0..boxes).find(|k| {
            let x0 = -w + w * *k as f32 + w * spool as f32;
            local.x >= x0 && local.x <= x0 + w && local.y.abs() <= 15.0
        });
        Some(match over {
            Some(k) => position_of_box(k),
            None => {
                // Cycle a → (centre →) b → a.
                let order: &[f64] = if three {
                    &[1.0, 0.0, -1.0]
                } else {
                    &[1.0, 0.0]
                };
                let now = order
                    .iter()
                    .position(|p| (p - spool).abs() < 0.5)
                    .unwrap_or(0);
                order.get((now + 1) % order.len()).copied().unwrap_or(0.0)
            }
        })
    }

    fn simulation_input(&mut self, ui: &Ui, response: &egui::Response, xf: &Xf, hit: Hit) {
        let (pressed, released, at) = ui.input(|i| {
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_released(),
                i.pointer.interact_pos(),
            )
        });
        let paused = self.sim.as_ref().is_some_and(|s| s.paused);
        let manual = |app: &Self, id| app.sim.as_ref().is_some_and(|s| s.sim.is_manual(id));
        let is_valve = |app: &Self, id| {
            app.editor
                .doc
                .component(id)
                .is_some_and(|c| matches!(c.kind, ComponentKind::Valve(_)))
        };
        if pressed && response.hovered() {
            if let Hit::Component(id) = hit {
                // Clicking a component selects it, so its live settings show in Properties.
                self.selection = Selection::Component(id);
            } else {
                self.selection = Selection::None;
            }
            if let (Hit::Component(id), Some(at)) = (hit, at) {
                if paused && is_valve(self, id) {
                    if let Some(position) = self.valve_position_at(xf, id, at)
                        && let Some(s) = &mut self.sim
                    {
                        s.sim.set_valve_position(id, position);
                    }
                    return;
                }
                if !paused && manual(self, id) {
                    let left = self.pressed_side(xf, id, at);
                    if let Some(s) = &mut self.sim {
                        s.sim.set_pressed(id, left, true);
                    }
                    self.pressed = Some((id, left));
                    return;
                }
            }
            self.drag = Drag::Pan;
        }
        if released
            && let Some((id, left)) = self.pressed.take()
            && let Some(s) = &mut self.sim
        {
            s.sim.set_pressed(id, left, false);
        }
        if let Hit::Component(id) = hit
            && ((paused && is_valve(self, id)) || (!paused && manual(self, id)))
        {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }

    // ---------------------------------------------------------------- drawing

    fn draw_grid(&self, painter: &egui::Painter, rect: Rect, xf: &Xf, theme: &Theme) {
        let mut step = fluidcraft_model::geom::GRID * xf.zoom;
        while step < 8.0 {
            step *= 2.0;
        }
        let start = xf.to_sheet(rect.min);
        let end = xf.to_sheet(rect.max);
        let g = step / xf.zoom;
        let x0 = (start.x / g).floor() * g;
        let y0 = (start.y / g).floor() * g;
        let r = (0.9 * xf.zoom).clamp(0.6, 1.4);
        let mut y = y0;
        let mut rows = 0;
        while y <= end.y && rows < 600 {
            let mut x = x0;
            let mut cols = 0;
            while x <= end.x && cols < 600 {
                painter.circle_filled(xf.to_screen(Point::new(x, y)), r, theme.grid);
                x += g;
                cols += 1;
            }
            y += g;
            rows += 1;
        }
    }

    /// Colour and width of a line: air lines by pressure, wires red while at +24 V.
    /// Colour and width of a line: air lines blue-grey, oil lines amber-brown and a little
    /// heavier, both shading towards their pressure colour while simulating; wires red at
    /// +24 V. `oil` is the line's medium while editing (the simulation knows it itself).
    fn line_style(&self, a: PortRef, b: PortRef, oil: bool, theme: &Theme) -> (egui::Color32, f32) {
        let electric = [a, b].iter().any(|p| {
            self.editor.doc.component(p.component).is_some_and(|c| {
                c.kind.ports().get(p.port).is_some_and(|d| {
                    matches!(
                        d.role,
                        fluidcraft_model::PortRole::Electric | fluidcraft_model::PortRole::Analog
                    )
                })
            })
        });
        match &self.sim {
            Some(s) => match s.sim.terminal_live(a).or(s.sim.terminal_live(b)) {
                Some(true) => (theme.wire_live, 1.8),
                Some(false) => (theme.wire_idle, 1.2),
                None => {
                    let bar = s.sim.port_bar(a);
                    if s.sim.port_is_oil(a) {
                        (
                            theme.oil_pressure(bar, 100.0),
                            if bar.abs() > 0.5 { 2.8 } else { 1.8 },
                        )
                    } else {
                        (
                            theme.pressure(bar, 6.0),
                            if bar.abs() > 0.05 { 2.4 } else { 1.4 },
                        )
                    }
                }
            },
            None if electric => (theme.wire_idle, 1.2),
            None if oil => (theme.line_oil, 1.8),
            None => (theme.line_idle, 1.4),
        }
    }

    /// The line under sheet point `p` (within `tol`), and the point on it nearest to `p`,
    /// snapped to the grid along the segment.
    pub(crate) fn line_point(
        &self,
        p: Point,
        tol: f32,
        skip: Option<ComponentId>,
    ) -> Option<(LineId, Point)> {
        let mut best: Option<(f32, LineId, Point)> = None;
        for l in &self.editor.doc.lines {
            if skip.is_some_and(|c| l.touches(c)) {
                continue;
            }
            let Some(pts) = self.line_route(l) else {
                continue;
            };
            for w in pts.windows(2) {
                let [a, b] = w else { continue };
                let on = if a.y == b.y {
                    let x = p.snapped().x.clamp(a.x.min(b.x), a.x.max(b.x));
                    Point::new(x, a.y)
                } else {
                    let y = p.snapped().y.clamp(a.y.min(b.y), a.y.max(b.y));
                    Point::new(a.x, y)
                };
                let d = on.distance(p);
                if d <= tol && best.is_none_or(|(bd, _, _)| d < bd) {
                    best = Some((d, l.id, on));
                }
            }
        }
        best.map(|(_, id, at)| (id, at))
    }

    pub(crate) fn draw_lines(&self, painter: &egui::Painter, xf: &Xf, theme: &Theme, hit: Hit) {
        // Air or oil per port, for the lines' colours while editing.
        let media = self.editor.doc.media();
        let oil = |p: PortRef| media.of_port(p) == Some(fluidcraft_model::Medium::Hydraulic);
        // Working, pilot, drain line, wire or signal: each in its ISO 1219 style.
        let kinds = self.editor.doc.line_kinds();
        for l in &self.editor.doc.lines {
            let Some(pts) = self.line_route(l) else {
                continue;
            };
            let screen: Vec<Pos2> = pts.iter().map(|p| xf.to_screen(*p)).collect();
            let (color, width) = self.line_style(l.a, l.b, oil(l.a) || oil(l.b), theme);
            let selected = self.selection == Selection::Line(l.id);
            let hovered = matches!(hit, Hit::Line(id) if id == l.id) && self.sim.is_none();
            if selected || hovered {
                let c = if selected {
                    theme.selected
                } else {
                    theme.hover
                };
                painter.add(egui::Shape::line(
                    screen.clone(),
                    Stroke::new((width + 3.0) * xf.zoom.min(2.0), c.gamma_multiply(0.45)),
                ));
            }
            crate::line_tool::stroke_kind(
                painter,
                screen,
                Stroke::new((width * xf.zoom).clamp(1.0, 5.0), color),
                kinds
                    .get(&l.id)
                    .copied()
                    .unwrap_or(fluidcraft_model::LineKind::Working),
                xf.zoom,
            );
        }
        // Branch points: ports with three or more line ends get a dot.
        let mut ends: std::collections::HashMap<PortRef, usize> = std::collections::HashMap::new();
        for l in &self.editor.doc.lines {
            *ends.entry(l.a).or_default() += 1;
            *ends.entry(l.b).or_default() += 1;
        }
        for (p, n) in ends {
            if n >= 2
                && let Some(s) = self.port_screen(xf, p)
            {
                let (color, _) = self.line_style(p, p, oil(p), theme);
                painter.circle_filled(s, (2.6 * xf.zoom).clamp(2.0, 6.0), color);
            }
        }
    }

    pub(crate) fn draw_components(
        &self,
        painter: &egui::Painter,
        xf: &Xf,
        theme: &Theme,
        hit: Hit,
    ) {
        let doc = &self.editor.doc;
        // Air or oil per component: the running simulation's view, or worked out afresh.
        let worked_out;
        let media = match &self.sim {
            Some(s) => s.sim.media(),
            None => {
                worked_out = doc.media();
                &worked_out
            }
        };
        let mut connected: std::collections::HashSet<PortRef> = std::collections::HashSet::new();
        for l in &doc.lines {
            connected.insert(l.a);
            connected.insert(l.b);
        }
        for c in &doc.components {
            let c = self.component_at(c);
            let view = self
                .sim
                .as_ref()
                .map_or(PartView::None, |s| s.sim.view(c.id));
            let selected = self.is_selected(c.id);
            let hovered = matches!(hit, Hit::Component(id) if id == c.id);
            let paused = self.sim.as_ref().is_some_and(|s| s.paused);
            let operable = self.sim.as_ref().is_some_and(|s| {
                if paused {
                    matches!(c.kind, ComponentKind::Valve(_))
                } else {
                    s.sim.is_manual(c.id)
                }
            });
            let color = if selected {
                theme.selected
            } else if hovered && (self.sim.is_none() || operable) {
                theme.hover
            } else {
                theme.symbol
            };
            let pen = Pen {
                painter,
                origin: xf.to_screen(c.pos),
                rotation: c.rotation,
                zoom: xf.zoom,
                color,
                captions: true,
                hydraulic: media.is_oil(c.id),
                energized: theme.energized,
                lamp_on: theme.lamp_on,
            };
            let open: Vec<bool> = (0..c.port_count())
                .map(|i| {
                    !connected.contains(&PortRef {
                        component: c.id,
                        port: i,
                    })
                })
                .collect();
            symbols::draw(&pen, &c.kind, view, &open);
            self.draw_ports(&pen, &c, &open, theme);
            if !c.label.is_empty() {
                let (min, _) = bounds(&c.kind);
                let at = c.pos.add(Point::new(min.x, min.y).rotated(c.rotation));
                let at = Point::new(at.x.min(c.pos.x + min.x), at.y);
                painter.text(
                    xf.to_screen(at) + vec2(0.0, -2.0),
                    egui::Align2::LEFT_BOTTOM,
                    &c.label,
                    egui::FontId::proportional((9.0 * xf.zoom).clamp(7.0, 22.0)),
                    theme.text_dim,
                );
            }
        }
    }

    /// Ladder diagram annotations: current-path numbers above the diagram and, below it,
    /// a table under each relay or counter coil of the paths holding its NO and NC contacts.
    pub(crate) fn draw_current_paths(&self, painter: &egui::Painter, xf: &Xf, theme: &Theme) {
        let cp = fluidcraft_model::electric::CurrentPaths::of(&self.editor.doc);
        if cp.paths.is_empty() {
            return;
        }
        let font = egui::FontId::proportional((8.0 * xf.zoom).clamp(6.5, 20.0));
        let small = egui::FontId::proportional((7.0 * xf.zoom).clamp(6.0, 18.0));
        let stroke = Stroke::new((0.8 * xf.zoom).clamp(0.6, 2.0), theme.text_dim);
        for p in &cp.paths {
            painter.text(
                xf.to_screen(Point::new(p.x, cp.top - 22.0)),
                egui::Align2::CENTER_BOTTOM,
                p.number.to_string(),
                font.clone(),
                theme.text_dim,
            );
        }
        for t in &cp.tables {
            let Some(x) = cp
                .path_of(t.coil)
                .and_then(|n| cp.paths.iter().find(|p| p.number == n).map(|p| p.x))
            else {
                continue;
            };
            let top = cp.bottom + 18.0;
            let rows = t.normally_open.len().max(t.normally_closed.len()).max(1);
            let row = 9.0;
            let bottom = top + 10.0 + rows as f32 * row;
            let at = |dx: f32, y: f32| xf.to_screen(Point::new(x + dx, y));
            // Header: a small NO and NC contact, a rule under them, a divider between.
            painter.line_segment([at(-14.0, top + 10.0), at(14.0, top + 10.0)], stroke);
            painter.line_segment([at(0.0, top), at(0.0, bottom)], stroke);
            painter.line_segment([at(-7.0, top + 1.0), at(-7.0, top + 3.5)], stroke);
            painter.line_segment([at(-7.0, top + 6.5), at(-7.0, top + 9.0)], stroke);
            painter.line_segment([at(-7.0, top + 6.5), at(-10.0, top + 3.0)], stroke);
            painter.line_segment([at(7.0, top + 1.0), at(7.0, top + 3.5)], stroke);
            painter.line_segment([at(7.0, top + 3.5), at(9.0, top + 3.5)], stroke);
            painter.line_segment([at(7.0, top + 6.5), at(7.0, top + 9.0)], stroke);
            painter.line_segment([at(7.0, top + 6.5), at(9.0, top + 3.5)], stroke);
            for (dx, list) in [(-7.0, &t.normally_open), (7.0, &t.normally_closed)] {
                for (i, n) in list.iter().enumerate() {
                    painter.text(
                        at(dx, top + 11.0 + i as f32 * row),
                        egui::Align2::CENTER_TOP,
                        n.to_string(),
                        small.clone(),
                        theme.text_dim,
                    );
                }
            }
        }
    }

    fn draw_ports(&self, pen: &Pen, c: &Component, open: &[bool], theme: &Theme) {
        let ports = c.kind.ports();
        for (i, def) in ports.iter().enumerate() {
            let Some(p) = c.port_position(i) else {
                continue;
            };
            let s = pen.origin + vec2(p.x - c.pos.x, p.y - c.pos.y) * pen.zoom;
            let is_open = open.get(i).copied().unwrap_or(true);
            if self.sim.is_none() && !self.printing && c.kind != ComponentKind::Junction {
                let r = (2.2 * pen.zoom).clamp(1.8, 5.0);
                if is_open && c.kind.closed_when_unconnected(i) {
                    // A plugged pilot port: closed, not open to atmosphere.
                    pen.painter.rect_filled(
                        egui::Rect::from_center_size(s, egui::vec2(r * 1.4, r * 1.4)),
                        0.0,
                        theme.port,
                    );
                } else if is_open {
                    pen.painter
                        .circle_stroke(s, r, Stroke::new(1.0, theme.port_open));
                } else {
                    pen.painter.circle_filled(s, r * 0.7, theme.port);
                }
            }
            if self.show_port_numbers && !def.name.is_empty() && pen.zoom >= 0.9 {
                let dir = def.facing().rotated(c.rotation);
                let off = if dir.y.abs() >= dir.x.abs() {
                    vec2(3.0, if dir.y > 0.0 { 1.0 } else { -9.0 })
                } else {
                    vec2(if dir.x > 0.0 { 1.0 } else { -10.0 }, -10.0)
                };
                pen.painter.text(
                    s + off * pen.zoom.min(2.0),
                    egui::Align2::LEFT_TOP,
                    port_label(&c.kind, def.name, pen.hydraulic),
                    egui::FontId::proportional((6.5 * pen.zoom).clamp(7.0, 16.0)),
                    theme.text_dim,
                );
            }
        }
    }

    fn draw_overlays(
        &self,
        painter: &egui::Painter,
        xf: &Xf,
        theme: &Theme,
        hover: Option<Pos2>,
        hit: Hit,
    ) {
        if let Drag::Box { start, now, .. } = &self.drag {
            let r = Rect::from_two_pos(*start, *now);
            painter.rect_filled(r, 0.0, theme.selected.gamma_multiply(0.12));
            painter.rect_stroke(
                r,
                0.0,
                Stroke::new(1.0, theme.selected),
                egui::StrokeKind::Inside,
            );
        }
        if let Hit::Port(p) = hit
            && let Some(s) = self.port_screen(xf, p)
        {
            painter.circle_stroke(s, PICK_PX, Stroke::new(1.5, theme.hover));
        }
        if let (Drag::Wire { from }, Some(h)) = (&self.drag, hover)
            && let Some(a) = self.port_screen(xf, *from)
        {
            let tol = 8.0 / xf.zoom.max(0.01);
            let end = match hit {
                Hit::Port(p) => self.port_screen(xf, p).unwrap_or(h),
                Hit::Line(_) => match self.line_point(xf.to_sheet(h), tol, None) {
                    Some((_, at)) => {
                        // Where the new junction will go.
                        let s = xf.to_screen(at);
                        painter.circle_filled(s, 4.0, theme.hover);
                        s
                    }
                    None => h,
                },
                _ => h,
            };
            // Would this line put air and oil together? Try it on a copy of the circuit.
            let trial = match hit {
                Hit::Port(p) if p != *from => Some(Command::Connect { a: *from, b: p }),
                Hit::Line(_) => self
                    .line_point(xf.to_sheet(h), tol, None)
                    .map(|(line, at)| Command::SplitLine {
                        line,
                        at,
                        connect: Some(*from),
                    }),
                _ => None,
            };
            let mixes = trial.is_some_and(|cmd| {
                matches!(
                    self.editor.doc.clone().apply(cmd),
                    Err(fluidcraft_model::ModelError::MixedMedia)
                )
            });
            let color = if mixes { theme.warn } else { theme.hover };
            let corner = pos2(a.x, end.y);
            painter.add(egui::Shape::line(
                vec![a, corner, end],
                Stroke::new(1.5, color),
            ));
            if mixes {
                painter.text(
                    end + vec2(10.0, -10.0),
                    egui::Align2::LEFT_BOTTOM,
                    "air and oil do not mix here",
                    egui::FontId::proportional(11.0),
                    theme.warn,
                );
            }
        }
        if let (Some(kind), Some(h)) = (&self.placing, hover) {
            let pos = xf.to_sheet(h).snapped();
            let pen = Pen {
                painter,
                origin: xf.to_screen(pos),
                rotation: 0,
                zoom: xf.zoom,
                color: theme.ghost,
                captions: false,
                hydraulic: self.library_medium == fluidcraft_model::Medium::Hydraulic,
                energized: theme.energized,
                lamp_on: theme.lamp_on,
            };
            let open: Vec<bool> = kind.ports().iter().map(|_| true).collect();
            symbols::draw(&pen, kind, PartView::None, &open);
        }
        if let Some(s) = &self.sim {
            for c in &self.editor.doc.components {
                if let PartView::Cylinder { position, speed } = s.sim.view(c.id) {
                    // Under the rod, right of the body: clear of labels and marks above it.
                    let at = c.pos.add(Point::new(48.0, 5.0).rotated(c.rotation));
                    painter.text(
                        xf.to_screen(at),
                        egui::Align2::LEFT_TOP,
                        format!("{:.0} %  {:+.2} m/s", position * 100.0, speed),
                        egui::FontId::monospace((7.5 * xf.zoom).clamp(8.0, 16.0)),
                        theme.text_dim,
                    );
                }
            }
        }
    }
}
