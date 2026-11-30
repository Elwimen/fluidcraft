//! The Line tool: click a port, click on the sheet for bends, click another port (or a line,
//! to branch off it) to finish. The kind of line (working, pilot, drain, 24 V wire, analog
//! signal) and its medium (air, oil) are worked out from the ports it joins and shown while
//! drawing; a line that would put air and oil together is shown in the warning colour and
//! refused. Esc or a right click cancels the line being drawn, then leaves the tool.
//!
//! Every line is drawn in its kind's style (`stroke_kind`), on the sheet and on paper.

use egui::{Pos2, Stroke, Ui, vec2};
use fluidcraft_model::{Command, LineKind, Medium, ModelError, Point, PortRef, command::Outcome};

use crate::canvas::Hit;
use crate::view::Xf;
use crate::{FluidApp, Theme};

/// A line being drawn with the tool: where it starts and the bends so far.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LineDraft {
    pub from: Option<PortRef>,
    pub bends: Vec<Point>,
}

/// Most bends one line can be given by hand.
const MAX_BENDS: usize = 32;

/// Stroke `pts` (screen points) in the style of `kind`: working lines and wires solid,
/// pilot lines dashed and a little thinner, drain lines finely dashed, analog signals
/// dash-dot (after ISO 1219-1).
pub(crate) fn stroke_kind(
    painter: &egui::Painter,
    pts: Vec<Pos2>,
    stroke: Stroke,
    kind: LineKind,
    zoom: f32,
) {
    let z = zoom.clamp(0.4, 3.0);
    match kind {
        LineKind::Working | LineKind::Electric => {
            painter.add(egui::Shape::line(pts, stroke));
        }
        LineKind::Pilot => {
            let thin = Stroke::new((stroke.width * 0.8).max(0.8), stroke.color);
            painter.extend(egui::Shape::dashed_line(&pts, thin, 7.0 * z, 4.0 * z));
        }
        LineKind::Drain => {
            let thin = Stroke::new((stroke.width * 0.8).max(0.8), stroke.color);
            painter.extend(egui::Shape::dashed_line(&pts, thin, 2.5 * z, 2.5 * z));
        }
        LineKind::Analog => {
            painter.extend(egui::Shape::dashed_line_with_offset(
                &pts,
                stroke,
                &[8.0 * z, 1.5 * z],
                &[3.0 * z, 3.0 * z],
                0.0,
            ));
        }
    }
}

/// What a finished line would be: its kind and medium, or why it cannot be.
struct Trial {
    kind: LineKind,
    oil: bool,
    refused: Option<ModelError>,
}

impl FluidApp {
    /// The Junction tool: place junctions until Esc; one dropped on a line splits it.
    pub(crate) fn set_junction_tool(&mut self, on: bool) {
        self.junction_tool = on && self.sim.is_none();
        self.line_tool = false;
        self.line_draft = LineDraft::default();
        self.placing = self
            .junction_tool
            .then_some(fluidcraft_model::ComponentKind::Junction);
        self.status = if self.junction_tool {
            "Junction: click the sheet to place one, or a line to split it. Esc ends.".into()
        } else {
            String::new()
        };
    }

    pub(crate) fn set_line_tool(&mut self, on: bool) {
        self.line_tool = on && self.sim.is_none();
        self.line_draft = LineDraft::default();
        self.junction_tool = false;
        self.placing = None;
        self.status = if self.line_tool {
            "Line: click a port to start, click the sheet to bend, click a port or line to \
             finish. Esc ends."
                .into()
        } else {
            String::new()
        };
    }

    /// Try the line from the draft's start to `hit` on a copy of the circuit.
    fn trial(&self, hit: Hit, at: Point) -> Option<Trial> {
        let from = self.line_draft.from?;
        let cmd = match hit {
            Hit::Port(p) if p != from => Command::Connect { a: from, b: p },
            Hit::Line(_) => {
                let (line, at) = self.line_point(at, 6.0, None)?;
                Command::SplitLine {
                    line,
                    at,
                    connect: Some(from),
                }
            }
            _ => return None,
        };
        let mut doc = self.editor.doc.clone();
        match doc.apply(cmd) {
            Ok(out) => {
                let new = match out {
                    Outcome::Line(id) => Some(id),
                    _ => doc.lines.last().map(|l| l.id),
                };
                let kind = new
                    .and_then(|id| doc.line_kinds().get(&id).copied())
                    .unwrap_or(LineKind::Working);
                let oil = doc.media().of_port(from) == Some(Medium::Hydraulic);
                Some(Trial {
                    kind,
                    oil,
                    refused: None,
                })
            }
            Err(e) => Some(Trial {
                kind: LineKind::Working,
                oil: false,
                refused: Some(e),
            }),
        }
    }

    /// Clicks and keys while the Line tool is on.
    pub(crate) fn line_tool_input(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        xf: &Xf,
        hit: Hit,
    ) {
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if escape || response.secondary_clicked() {
            if self.line_draft.from.is_some() {
                self.line_draft = LineDraft::default();
                self.status = "Line cancelled.".into();
            } else {
                self.set_line_tool(false);
            }
            return;
        }
        if !response.clicked_by(egui::PointerButton::Primary) {
            return;
        }
        let Some(p) = response.interact_pointer_pos() else {
            return;
        };
        let sheet = xf.to_sheet(p);
        let Some(from) = self.line_draft.from else {
            if let Hit::Port(start) = hit {
                self.line_draft.from = Some(start);
                self.status = "Click the sheet to bend, a port or a line to finish.".into();
            }
            return;
        };
        match hit {
            Hit::Port(to) if to != from => {
                let bends = std::mem::take(&mut self.line_draft.bends);
                self.line_draft = LineDraft::default();
                self.finish_line(from, to, bends);
            }
            Hit::Line(_) => {
                let tol = 8.0 / xf.zoom.max(0.01);
                if let Some((line, at)) = self.line_point(sheet, tol, None) {
                    self.line_draft = LineDraft::default();
                    self.run(Command::SplitLine {
                        line,
                        at,
                        connect: Some(from),
                    });
                }
            }
            _ => {
                if self.line_draft.bends.len() < MAX_BENDS {
                    self.line_draft.bends.push(sheet.snapped());
                }
            }
        }
    }

    /// Connect `from` to `to` through `bends` as one undo step.
    fn finish_line(&mut self, from: PortRef, to: PortRef, bends: Vec<Point>) {
        let depth = self.editor.undo_depth();
        match self.editor.execute(Command::Connect { a: from, b: to }) {
            Ok(Outcome::Line(id)) => {
                if !bends.is_empty() {
                    let _ = self.editor.execute(Command::SetWaypoints {
                        id,
                        waypoints: bends,
                    });
                    self.editor.squash_since(depth);
                }
                let kind = self
                    .editor
                    .doc
                    .line_kinds()
                    .get(&id)
                    .copied()
                    .unwrap_or(LineKind::Working);
                self.status = format!("Drew a {}.", kind.label());
            }
            Ok(_) => {}
            Err(e) => self.status = format!("Not done: {e}."),
        }
    }

    /// The line being drawn: from its port through the bends to the pointer (or the port or
    /// line under it), in the style and colour it will have.
    pub(crate) fn draw_line_tool(
        &self,
        painter: &egui::Painter,
        xf: &Xf,
        theme: &Theme,
        hover: Option<Pos2>,
        hit: Hit,
    ) {
        let (Some(from), Some(h)) = (self.line_draft.from, hover) else {
            return;
        };
        let Some(start) = self
            .editor
            .doc
            .component(from.component)
            .and_then(|c| c.port_position(from.port))
        else {
            return;
        };
        let sheet = xf.to_sheet(h);
        let end = match hit {
            Hit::Port(p) => self
                .editor
                .doc
                .component(p.component)
                .and_then(|c| c.port_position(p.port))
                .unwrap_or(sheet),
            _ => sheet.snapped(),
        };
        let mut pts = vec![start];
        pts.extend(self.line_draft.bends.iter().copied());
        pts.push(end);
        let route = crate::routing::orthogonal(&pts);
        let screen: Vec<Pos2> = route.iter().map(|p| xf.to_screen(*p)).collect();
        let trial = self.trial(hit, sheet);
        let (color, kind, label) = match &trial {
            Some(Trial {
                refused: Some(ModelError::MixedMedia),
                ..
            }) => (
                theme.warn,
                LineKind::Working,
                "air and oil do not mix here".to_string(),
            ),
            Some(Trial {
                refused: Some(e), ..
            }) => (theme.warn, LineKind::Working, e.to_string()),
            Some(t) => {
                let medium = match t.kind {
                    LineKind::Electric | LineKind::Analog => "",
                    _ if t.oil => " · oil",
                    _ => " · air",
                };
                let color = match t.kind {
                    LineKind::Electric => theme.wire_idle,
                    LineKind::Analog => theme.wire_idle,
                    _ => theme.line_rest(t.oil),
                };
                (color, t.kind, format!("{}{medium}", t.kind.label()))
            }
            None => (
                theme.hover,
                LineKind::Working,
                "click to bend · a port or line to finish".to_string(),
            ),
        };
        stroke_kind(
            painter,
            screen,
            Stroke::new((1.6 * xf.zoom).clamp(1.2, 4.0), color),
            kind,
            xf.zoom,
        );
        for b in &self.line_draft.bends {
            painter.circle_filled(xf.to_screen(*b), 2.5, color);
        }
        painter.text(
            h + vec2(12.0, -12.0),
            egui::Align2::LEFT_BOTTOM,
            label,
            egui::FontId::proportional(11.0),
            if trial.as_ref().is_some_and(|t| t.refused.is_some()) {
                theme.warn
            } else {
                theme.text_dim
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fluidcraft_model::ComponentKind;

    fn add(app: &mut FluidApp, kind: ComponentKind, x: f32) -> fluidcraft_model::ComponentId {
        match app.editor.execute(Command::AddComponent {
            kind,
            pos: Point::new(x, 0.0),
            rotation: 0,
        }) {
            Ok(Outcome::Component(id)) => id,
            other => panic!("{other:?}"),
        }
    }

    fn port(component: fluidcraft_model::ComponentId, port: usize) -> PortRef {
        PortRef { component, port }
    }

    #[test]
    fn a_drawn_line_keeps_its_bends_in_one_undo_step() {
        let mut app = FluidApp::new();
        let supply = add(&mut app, ComponentKind::supply(6.0), 600.0);
        let gauge = add(&mut app, ComponentKind::PressureGauge, 800.0);
        app.set_line_tool(true);
        assert!(app.line_tool);
        let lines = app.editor.doc.lines.len();
        let depth = app.editor.undo_depth();
        let bends = vec![Point::new(600.0, 100.0), Point::new(800.0, 100.0)];
        app.finish_line(port(supply, 0), port(gauge, 0), bends.clone());
        let line = app.editor.doc.lines.last().expect("a new line");
        assert_eq!(app.editor.doc.lines.len(), lines + 1);
        assert_eq!(line.waypoints, bends);
        assert_eq!(app.editor.undo_depth(), depth + 1, "one undo step");
        assert!(app.status.contains("working line"), "{}", app.status);
        app.undo();
        assert_eq!(app.editor.doc.lines.len(), lines);
    }

    #[test]
    fn air_into_oil_is_refused_with_a_reason() {
        let mut app = FluidApp::new();
        let supply = add(&mut app, ComponentKind::supply(6.0), 600.0);
        let pump = add(&mut app, ComponentKind::pump(10.0, false, 0.0), 800.0);
        let lines = app.editor.doc.lines.len();
        app.finish_line(port(supply, 0), port(pump, 0), Vec::new());
        assert_eq!(app.editor.doc.lines.len(), lines, "nothing drawn");
        assert!(app.status.contains("air and oil"), "{}", app.status);
        // Leaving the tool clears what it was drawing.
        app.set_line_tool(true);
        app.line_draft.from = Some(port(supply, 0));
        app.set_line_tool(false);
        assert!(!app.line_tool && app.line_draft.from.is_none());
    }

    #[test]
    fn the_junction_tool_keeps_placing_and_splits_lines() {
        let mut app = FluidApp::new();
        app.refresh_routes();
        app.set_junction_tool(true);
        assert_eq!(app.placing, Some(ComponentKind::Junction));
        let n = app.editor.doc.components.len();
        app.place(ComponentKind::Junction, Point::new(900.0, 900.0), false);
        app.place(ComponentKind::Junction, Point::new(950.0, 900.0), false);
        assert_eq!(app.editor.doc.components.len(), n + 2);
        assert_eq!(
            app.placing,
            Some(ComponentKind::Junction),
            "still placing until Esc"
        );
        // On a line: the line is split through the new junction.
        let line = app.editor.doc.lines.first().cloned().expect("a line");
        let route = app.base_route(&line).expect("its route");
        let mid = Point::new(
            (route[0].x + route[1].x) / 2.0,
            (route[0].y + route[1].y) / 2.0,
        );
        let lines = app.editor.doc.lines.len();
        app.place(ComponentKind::Junction, mid, false);
        assert_eq!(app.editor.doc.lines.len(), lines + 1, "split into two");
        // The Line tool and the Junction tool take turns.
        app.set_line_tool(true);
        assert!(app.line_tool && !app.junction_tool && app.placing.is_none());
        app.set_junction_tool(true);
        assert!(app.junction_tool && !app.line_tool);
    }
}
