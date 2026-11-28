//! The circuit sheet: drawing, selection, moving, wiring, panning and valve operation.

use egui::{Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use fluidcraft_model::{Command, Component, ComponentId, ComponentKind, LineId, Point, PortRef};
use fluidcraft_sim::PartView;

use crate::routing::{distance_to_polyline, port_dir, route};
use crate::symbols::{self, Pen, bounds};
use crate::view::Xf;
use crate::{Drag, FluidApp, Selection, Theme};

/// Pick radius in screen pixels.
const PICK_PX: f32 = 7.0;

#[derive(Clone, Copy, Debug)]
enum Hit {
    Port(PortRef),
    Component(ComponentId),
    Line(LineId),
    Empty,
}

impl FluidApp {
    pub(crate) fn canvas(&mut self, ui: &mut Ui, theme: &Theme) {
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

        if self.sim.is_some() {
            self.simulation_input(ui, &response, &xf, hit);
        } else {
            self.edit_input(ui, &response, &xf, hit);
        }

        painter.rect_filled(rect, 0.0, theme.sheet);
        self.draw_grid(&painter, rect, &xf, theme);
        self.draw_lines(&painter, &xf, theme, hit);
        self.draw_components(&painter, &xf, theme, hit);
        self.draw_overlays(&painter, &xf, theme, hover, hit);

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
        if let Drag::Move { id, to, .. } = self.drag
            && id == c.id
        {
            c.pos = to;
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
        let doc = &self.editor.doc;
        let ca = self.component_at(doc.component(l.a.component)?);
        let cb = self.component_at(doc.component(l.b.component)?);
        Some(route(
            ca.port_position(l.a.port)?,
            port_dir(&ca, l.a.port),
            cb.port_position(l.b.port)?,
            port_dir(&cb, l.b.port),
            &l.waypoints,
        ))
    }

    // ---------------------------------------------------------------- input

    fn edit_input(&mut self, ui: &Ui, response: &egui::Response, xf: &Xf, hit: Hit) {
        let pointer = response.interact_pointer_pos().or(response.hover_pos());
        if let Some(kind) = self.placing.clone() {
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
        if response.drag_started_by(egui::PointerButton::Primary) {
            let start = ui.input(|i| i.pointer.press_origin()).unwrap_or_default();
            match self.hit(xf, start) {
                Hit::Port(p) => self.drag = Drag::Wire { from: p },
                Hit::Component(id) => {
                    self.selection = Selection::Component(id);
                    if let Some(c) = self.editor.doc.component(id) {
                        let grab = xf.to_sheet(start).sub(c.pos);
                        self.drag = Drag::Move {
                            id,
                            grab,
                            to: c.pos,
                        };
                    }
                }
                Hit::Line(_) | Hit::Empty => self.drag = Drag::Pan,
            }
        }
        if let (Drag::Move { grab, to, .. }, Some(p)) = (&mut self.drag, pointer)
            && response.dragged()
        {
            let target = xf.to_sheet(p).sub(*grab).snapped();
            if target.is_valid() {
                *to = target;
            }
        }
        if response.drag_stopped() {
            match std::mem::replace(&mut self.drag, Drag::None) {
                Drag::Move { id, to, .. } => {
                    let moved = self.editor.doc.component(id).is_some_and(|c| c.pos != to);
                    if moved {
                        self.run(Command::MoveComponent { id, pos: to });
                    }
                }
                Drag::Wire { from } => {
                    if let Hit::Port(to) = hit {
                        if to != from {
                            self.run(Command::Connect { a: from, b: to });
                        }
                    } else {
                        self.status = "Drop the line on a port to connect it.".into();
                    }
                }
                Drag::Pan | Drag::None => {}
            }
        }
        if response.clicked() {
            self.selection = match hit {
                Hit::Component(id) => Selection::Component(id),
                Hit::Port(p) => Selection::Component(p.component),
                Hit::Line(id) => Selection::Line(id),
                Hit::Empty => Selection::None,
            };
        }
        if response.double_clicked()
            && let Hit::Component(id) = hit
        {
            self.run(Command::RotateComponent { id });
        }
    }

    fn place(&mut self, kind: ComponentKind, pos: Point, keep_placing: bool) {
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

    fn draw_lines(&self, painter: &egui::Painter, xf: &Xf, theme: &Theme, hit: Hit) {
        for l in &self.editor.doc.lines {
            let Some(pts) = self.line_route(l) else {
                continue;
            };
            let screen: Vec<Pos2> = pts.iter().map(|p| xf.to_screen(*p)).collect();
            let (color, width) = match &self.sim {
                Some(s) => {
                    let bar = s.sim.port_bar(l.a);
                    let w = if bar > 0.05 { 2.4 } else { 1.4 };
                    (theme.pressure(bar), w)
                }
                None => (theme.line_idle, 1.4),
            };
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
            painter.add(egui::Shape::line(
                screen,
                Stroke::new((width * xf.zoom).clamp(1.0, 5.0), color),
            ));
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
                let color = match &self.sim {
                    Some(sim) => theme.pressure(sim.sim.port_bar(p)),
                    None => theme.line_idle,
                };
                painter.circle_filled(s, (2.6 * xf.zoom).clamp(2.0, 6.0), color);
            }
        }
    }

    fn draw_components(&self, painter: &egui::Painter, xf: &Xf, theme: &Theme, hit: Hit) {
        let doc = &self.editor.doc;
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
            let selected = self.selection == Selection::Component(c.id);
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

    fn draw_ports(&self, pen: &Pen, c: &Component, open: &[bool], theme: &Theme) {
        let ports = c.kind.ports();
        for (i, def) in ports.iter().enumerate() {
            let Some(p) = c.port_position(i) else {
                continue;
            };
            let s = pen.origin + vec2(p.x - c.pos.x, p.y - c.pos.y) * pen.zoom;
            let is_open = open.get(i).copied().unwrap_or(true);
            if self.sim.is_none() && c.kind != ComponentKind::Junction {
                let r = (2.2 * pen.zoom).clamp(1.8, 5.0);
                if is_open {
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
                    def.name,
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
        if let Hit::Port(p) = hit
            && let Some(s) = self.port_screen(xf, p)
        {
            painter.circle_stroke(s, PICK_PX, Stroke::new(1.5, theme.hover));
        }
        if let (Drag::Wire { from }, Some(h)) = (&self.drag, hover)
            && let Some(a) = self.port_screen(xf, *from)
        {
            let end = match hit {
                Hit::Port(p) => self.port_screen(xf, p).unwrap_or(h),
                _ => h,
            };
            let corner = pos2(a.x, end.y);
            painter.add(egui::Shape::line(
                vec![a, corner, end],
                Stroke::new(1.5, theme.hover),
            ));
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
