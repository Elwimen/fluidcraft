//! State diagram: every recorded component state over time, one row per component, each
//! scaled to its own unit: cylinder positions (the displacement-step diagram), valve
//! positions, pressures, vacuum, flows, speeds, counts and switching states.

use egui::{Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use fluidcraft_model::ComponentId;
use fluidcraft_sim::{History, Trace, TraceKind};

use serde::{Deserialize, Serialize};

use crate::{FileAction, FluidApp, Theme};

/// Where the state diagram is: docked under the sheet, floating over it, or a window of its
/// own (with the main window's decoration).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagramPlace {
    #[default]
    Bottom,
    Floating,
    Window,
}

impl DiagramPlace {
    pub const ALL: [DiagramPlace; 3] = [
        DiagramPlace::Bottom,
        DiagramPlace::Floating,
        DiagramPlace::Window,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DiagramPlace::Bottom => "Bottom",
            DiagramPlace::Floating => "Floating",
            DiagramPlace::Window => "Window",
        }
    }

    /// What its button says it does.
    pub fn tip(self) -> &'static str {
        match self {
            DiagramPlace::Bottom => "Dock under the sheet",
            DiagramPlace::Floating => "Float over the sheet",
            DiagramPlace::Window => "Detach into a window of its own",
        }
    }

    /// The command id of the View menu item and ribbon button.
    pub fn action(self) -> &'static str {
        match self {
            DiagramPlace::Bottom => "diagram_bottom",
            DiagramPlace::Floating => "diagram_floating",
            DiagramPlace::Window => "diagram_window",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            DiagramPlace::Bottom => "dock_bottom",
            DiagramPlace::Floating => "dock_float",
            DiagramPlace::Window => "dock_window",
        }
    }

    pub fn from_action(action: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.action() == action)
    }
}

/// The state diagram's window when detached.
const DIAGRAM_WINDOW: crate::tool_window::ToolWindow = crate::tool_window::ToolWindow {
    key: "fluidcraft_state_diagram",
    title: "State diagram",
    size: [900.0, 360.0],
    min_size: [420.0, 200.0],
};

const ROW_HEIGHT: f32 = 44.0;
/// Range a row can be dragged to, and the height of its drag handle.
const MIN_ROW: f32 = 24.0;
const MAX_ROW: f32 = 400.0;
const HANDLE: f32 = 6.0;
const LABEL_WIDTH: f32 = 110.0;

/// A tick spacing that leaves at least `min_px` between ticks.
fn tick_step(window: f32, width: f32, min_px: f32) -> f32 {
    for step in [0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 60.0] {
        if width * step / window.max(1e-3) >= min_px {
            return step;
        }
    }
    60.0
}

/// Rows shown when nobody has chosen: everything but valve spools, which are many and
/// mostly mirror the cylinders.
fn shown_by_default(kind: TraceKind) -> bool {
    !matches!(kind, TraceKind::Valve { .. })
}

/// Value range and labelled levels of a row.
fn scale(trace: &Trace) -> (f32, f32, Vec<(f32, String)>) {
    let fixed = |lo: f32, hi: f32, levels: &[(f32, &str)]| {
        (
            lo,
            hi,
            levels.iter().map(|(v, t)| (*v, (*t).to_string())).collect(),
        )
    };
    match trace.kind {
        TraceKind::Cylinder => fixed(0.0, 1.0, &[(0.0, "0"), (1.0, "1")]),
        TraceKind::Valve {
            three_position: false,
        } => fixed(0.0, 1.0, &[(0.0, "b"), (1.0, "a")]),
        TraceKind::Valve {
            three_position: true,
        } => fixed(-1.0, 1.0, &[(-1.0, "b"), (0.0, "0"), (1.0, "a")]),
        TraceKind::Binary => fixed(0.0, 1.0, &[(0.0, "off"), (1.0, "on")]),
        TraceKind::Voltage => fixed(-10.0, 10.0, &[(-10.0, "-10"), (0.0, "0"), (10.0, "10")]),
        TraceKind::Pressure
        | TraceKind::Vacuum
        | TraceKind::Flow
        | TraceKind::Speed
        | TraceKind::Count => {
            // From zero to a rounded maximum of everything recorded in this run.
            let max = trace.values.iter().fold(0.0_f32, |m, v| m.max(*v));
            let min = trace.values.iter().fold(0.0_f32, |m, v| m.min(*v));
            let nice = |x: f32| {
                let x = x.max(1e-3);
                let p = 10f32.powf(x.log10().floor());
                [1.0, 2.0, 5.0, 10.0]
                    .iter()
                    .map(|m| m * p)
                    .find(|m| *m >= x)
                    .unwrap_or(10.0 * p)
            };
            let floor = if trace.kind == TraceKind::Count {
                1.0
            } else {
                0.1
            };
            let hi = nice(max.max(floor));
            let lo = if min < 0.0 { -nice(-min) } else { 0.0 };
            let unit = trace.kind.unit();
            let fmt = |v: f32| {
                if unit.is_empty() {
                    format!("{v}")
                } else {
                    format!("{v} {unit}")
                }
            };
            (lo, hi, vec![(lo, fmt(lo)), (hi, fmt(hi))])
        }
    }
}

impl FluidApp {
    pub(crate) fn row_visible(&self, trace: &Trace) -> bool {
        self.diagram_rows
            .get(&trace.id)
            .copied()
            .unwrap_or_else(|| shown_by_default(trace.kind))
    }

    pub(crate) fn component_name(&self, id: ComponentId) -> String {
        self.editor
            .doc
            .component(id)
            .map(|c| {
                if c.label.is_empty() {
                    c.kind.display_name().to_string()
                } else {
                    c.label.clone()
                }
            })
            .unwrap_or_default()
    }

    fn history(&self) -> Option<&History> {
        match (&self.sim, &self.last_history) {
            (Some(s), _) => Some(s.sim.history()),
            (None, Some(h)) => Some(h),
            (None, None) => None,
        }
    }

    /// Put the state diagram somewhere (and show it).
    pub(crate) fn set_diagram_place(&mut self, place: DiagramPlace) {
        self.diagram_place = place;
        self.show_diagram = true;
    }

    /// The state diagram when it is not docked: floating over the sheet, or in its own
    /// window. Closing either docks it again.
    pub(crate) fn diagram_elsewhere(&mut self, ctx: &egui::Context, theme: &Theme) {
        if !self.show_diagram
            || self.diagram_place == DiagramPlace::Bottom
            || (self.sim.is_none() && self.last_history.is_none())
        {
            return;
        }
        let open = match self.diagram_place {
            DiagramPlace::Floating => {
                let mut open = true;
                solidcraft_ui_kit::Container::new(ctx, solidcraft_ui_kit::Surface::Panel)
                    .window("State diagram")
                    .id(egui::Id::unique("fluidcraft_floating_diagram"))
                    .default_pos([80.0, ctx.content_rect().bottom() - 360.0])
                    .default_size([760.0, 280.0])
                    .resizable(true)
                    .collapsible(true)
                    .open(&mut open)
                    .show(ctx, |ui| self.diagram(ui, theme));
                open
            }
            DiagramPlace::Window => {
                let integrated = self.integrated_titlebar;
                DIAGRAM_WINDOW.show(ctx, integrated, |ui| self.diagram(ui, theme))
            }
            DiagramPlace::Bottom => true,
        };
        if !open {
            self.diagram_place = DiagramPlace::Bottom;
        }
    }

    pub(crate) fn diagram(&mut self, ui: &mut Ui, theme: &Theme) {
        let mut window = self.diagram_window;
        let mut changes: Vec<(ComponentId, bool)> = Vec::new();
        let mut export = false;
        let mut reset_heights = false;
        let Some(history) = self.history() else {
            return;
        };
        let mut place = None;
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("State diagram").strong());
            ui.separator();
            ui.label("Window");
            ui.add(
                egui::Slider::new(&mut window, 1.0..=60.0)
                    .logarithmic(true)
                    .suffix(" s"),
            );
            ui.menu_button("Show rows", |ui| {
                if ui.button("All").clicked() {
                    changes.extend(history.traces.iter().map(|t| (t.id, true)));
                }
                if ui.button("None").clicked() {
                    changes.extend(history.traces.iter().map(|t| (t.id, false)));
                }
                if ui
                    .button("Reset heights")
                    .on_hover_text("Every row back to its normal height")
                    .clicked()
                {
                    reset_heights = true;
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .max_height(300.0)
                    .show(ui, |ui| {
                        for t in &history.traces {
                            let mut on = self.row_visible(t);
                            if ui.checkbox(&mut on, self.component_name(t.id)).changed() {
                                changes.push((t.id, on));
                            }
                        }
                    });
            });
            if ui
                .button("Export CSV…")
                .on_hover_text("Save all recorded values as a table")
                .clicked()
            {
                export = true;
            }
            if self.sim.is_none() {
                ui.label(egui::RichText::new("(last run)").weak());
            }
            // Where it is, at the right end: the other places as buttons.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for p in DiagramPlace::ALL.into_iter().rev() {
                    if p != self.diagram_place
                        && crate::widgets::icon_button(ui, p.icon(), "")
                            .on_hover_text(p.tip())
                            .clicked()
                    {
                        place = Some(p);
                    }
                }
            });
        });
        let csv = export.then(|| history.to_csv(|t| self.component_name(t.id)));
        self.diagram_window = window;
        if let Some(p) = place {
            self.diagram_place = p;
        }
        if reset_heights {
            self.diagram_heights.clear();
        }
        for (id, on) in changes {
            self.diagram_rows.insert(id, on);
        }
        if let Some(text) = csv {
            let base = self
                .doc_name
                .as_deref()
                .unwrap_or("circuit")
                .trim_end_matches(".json")
                .trim_end_matches(".fluidcraft")
                .to_string();
            self.pending_action = Some(FileAction::Export {
                file_name: format!("{base}-states.csv"),
                text,
            });
        }
        let Some(history) = self.history() else {
            return;
        };
        let resized = egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| self.diagram_rows(ui, theme, history))
            .inner;
        for (id, height) in resized {
            match height {
                Some(h) => {
                    self.diagram_heights.insert(id, h.clamp(MIN_ROW, MAX_ROW));
                }
                None => {
                    self.diagram_heights.remove(&id);
                }
            }
        }
    }

    /// A row's height: dragged to, or the normal one.
    fn row_height(&self, id: ComponentId) -> f32 {
        self.diagram_heights
            .get(&id)
            .copied()
            .unwrap_or(ROW_HEIGHT)
            .clamp(MIN_ROW, MAX_ROW)
    }

    /// Draw the rows; returns the rows resized this frame (`None`: back to normal).
    fn diagram_rows(
        &self,
        ui: &mut Ui,
        theme: &Theme,
        history: &History,
    ) -> Vec<(ComponentId, Option<f32>)> {
        let mut resized = Vec::new();
        let window = self.diagram_window.max(0.1);
        let t_last = history.times.last().copied().unwrap_or(0.0);
        let t_end = t_last.max(window);
        let t_start = t_end - window;
        let traces: Vec<&Trace> = history
            .traces
            .iter()
            .filter(|t| self.row_visible(t))
            .collect();
        if traces.is_empty() {
            ui.label(egui::RichText::new("Nothing to show: pick rows in the Show menu.").weak());
            return resized;
        }
        let width = ui.available_width();
        let plot_w = (width - LABEL_WIDTH - 8.0).max(40.0);
        let step = tick_step(window, plot_w, 70.0);
        let x_of = |rect: Rect, t: f32| rect.left() + (t - t_start) / window * rect.width();
        for trace in traces {
            let height = self.row_height(trace.id);
            let (row, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
            // The row's bottom edge: drag to resize, double-click for the normal height.
            let edge = Rect::from_min_max(
                pos2(row.left(), row.bottom() - HANDLE / 2.0),
                pos2(row.right(), row.bottom() + HANDLE / 2.0),
            );
            let handle = ui.interact(
                edge,
                ui.make_persistent_id(("diagram_row_edge", trace.id)),
                Sense::click_and_drag(),
            );
            if handle.hovered() || handle.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
                ui.painter().line_segment(
                    [
                        pos2(row.left() + LABEL_WIDTH, row.bottom()),
                        pos2(row.right() - 8.0, row.bottom()),
                    ],
                    Stroke::new(2.0, theme.selected),
                );
            }
            if handle.double_clicked() {
                resized.push((trace.id, None));
            } else if handle.dragged() {
                let dy = handle.drag_delta().y;
                if dy != 0.0 {
                    resized.push((trace.id, Some(height + dy)));
                }
            }
            let painter = ui.painter_at(row);
            painter.text(
                pos2(row.left() + 4.0, row.center().y),
                egui::Align2::LEFT_CENTER,
                self.component_name(trace.id),
                egui::FontId::proportional(12.0),
                theme.text,
            );
            let plot = Rect::from_min_max(
                pos2(row.left() + LABEL_WIDTH, row.top() + 6.0),
                pos2(row.right() - 8.0, row.bottom() - 6.0),
            );
            painter.rect_filled(plot, 2.0, theme.sheet);
            let (lo, hi, levels) = scale(trace);
            let y_of = |v: f32| plot.bottom() - (v - lo) / (hi - lo).max(1e-6) * plot.height();
            for (v, text) in &levels {
                let y = y_of(*v);
                painter.line_segment(
                    [pos2(plot.left(), y), pos2(plot.right(), y)],
                    Stroke::new(1.0, theme.grid),
                );
                painter.text(
                    pos2(plot.left() - 4.0, y),
                    egui::Align2::RIGHT_CENTER,
                    text,
                    egui::FontId::proportional(9.0),
                    theme.text_dim,
                );
            }
            let mut t = (t_start / step).ceil() * step;
            let mut guard = 0;
            while t <= t_end && guard < 200 {
                let x = x_of(plot, t);
                painter.line_segment(
                    [pos2(x, plot.top()), pos2(x, plot.bottom())],
                    Stroke::new(1.0, theme.grid),
                );
                t += step;
                guard += 1;
            }
            let color = match trace.kind {
                TraceKind::Cylinder | TraceKind::Pressure | TraceKind::Flow => theme.line_live,
                TraceKind::Valve { .. } => theme.symbol_dim,
                TraceKind::Vacuum => theme.line_vacuum,
                TraceKind::Binary => theme.wire_live,
                TraceKind::Speed | TraceKind::Count | TraceKind::Voltage => theme.selected,
            };
            // Switching states and counts are steps, not slopes.
            let stepped = matches!(trace.kind, TraceKind::Binary | TraceKind::Count);
            let points = series(history, &trace.values, t_start, t_end, plot.width());
            let mut pts: Vec<Pos2> = Vec::with_capacity(points.len() * 2);
            for (t, v) in points {
                let p = pos2(x_of(plot, t), y_of(v.clamp(lo, hi)));
                if stepped && let Some(prev) = pts.last().copied() {
                    pts.push(pos2(p.x, prev.y));
                }
                pts.push(p);
            }
            if pts.len() >= 2 {
                painter.add(Shape::line(pts, Stroke::new(2.0, color)));
            }
        }
        // Time axis under the rows.
        let (axis, _) = ui.allocate_exact_size(vec2(width, 16.0), Sense::hover());
        let plot = Rect::from_min_max(
            pos2(axis.left() + LABEL_WIDTH, axis.top()),
            pos2(axis.right() - 8.0, axis.bottom()),
        );
        let painter = ui.painter_at(axis);
        let mut t = (t_start / step).ceil() * step;
        let mut guard = 0;
        while t <= t_end && guard < 200 {
            painter.text(
                pos2(x_of(plot, t), plot.top() + 1.0),
                egui::Align2::CENTER_TOP,
                format!("{t:.1} s"),
                egui::FontId::proportional(9.5),
                theme.text_dim,
            );
            t += step;
            guard += 1;
        }
        resized
    }
}

/// Samples inside the time window, thinned to about two per pixel.
fn series(history: &History, values: &[f32], t0: f32, t1: f32, width: f32) -> Vec<(f32, f32)> {
    let first = history.times.partition_point(|t| *t < t0);
    let last = history.times.partition_point(|t| *t <= t1);
    let n = last.saturating_sub(first);
    let stride = (n as f32 / (width * 2.0).max(1.0)).ceil().max(1.0) as usize;
    let mut out: Vec<(f32, f32)> = (first..last)
        .step_by(stride)
        .filter_map(|i| Some((*history.times.get(i)?, *values.get(i)?)))
        .collect();
    // Always end on the newest sample so the trace reaches "now".
    if let (Some(t), Some(v)) = (
        last.checked_sub(1).and_then(|i| history.times.get(i)),
        last.checked_sub(1).and_then(|i| values.get(i)),
    ) && out.last().is_none_or(|(lt, _)| lt != t)
    {
        out.push((*t, *v));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_keep_their_dragged_height_within_bounds() {
        let mut app = crate::FluidApp::new();
        let id = ComponentId(7);
        assert_eq!(app.row_height(id), ROW_HEIGHT, "normal height");
        app.diagram_heights.insert(id, 120.0);
        assert_eq!(app.row_height(id), 120.0);
        app.diagram_heights.insert(id, 5000.0);
        assert_eq!(app.row_height(id), MAX_ROW, "no taller than the maximum");
        app.diagram_heights.insert(id, -3.0);
        assert_eq!(app.row_height(id), MIN_ROW, "no shorter than the minimum");
        app.diagram_heights.clear();
        assert_eq!(app.row_height(id), ROW_HEIGHT, "reset");
    }

    #[test]
    fn thinning_keeps_the_window_and_the_newest_sample() {
        let history = History {
            times: (0..10_000).map(|i| i as f32 * 0.005).collect(),
            traces: Vec::new(),
        };
        let values: Vec<f32> = (0..10_000).map(|i| (i % 2) as f32).collect();
        let s = series(&history, &values, 10.0, 20.0, 100.0);
        assert!(s.len() <= 260, "{}", s.len());
        assert!(s.first().is_some_and(|(t, _)| *t >= 10.0));
        let newest = s.last().map_or(0.0, |(t, _)| *t);
        assert!(
            newest > 19.9 && newest <= 20.0,
            "ends at the window's end: {newest}"
        );
        assert!(series(&history, &[], 0.0, 1.0, 100.0).is_empty());
        assert!(tick_step(10.0, 0.0, 70.0) > 0.0);
    }

    #[test]
    fn measured_rows_scale_to_a_round_maximum() {
        let trace = Trace {
            id: ComponentId(1),
            kind: TraceKind::Pressure,
            values: vec![0.0, 3.2, 5.9],
        };
        let (lo, hi, levels) = scale(&trace);
        assert_eq!((lo, hi), (0.0, 10.0));
        assert_eq!(levels.last().map(|l| l.1.as_str()), Some("10 bar"));
        let binary = Trace {
            id: ComponentId(2),
            kind: TraceKind::Binary,
            values: vec![],
        };
        assert_eq!(scale(&binary).1, 1.0);
        assert!(!shown_by_default(TraceKind::Valve {
            three_position: false
        }));
    }

    #[test]
    fn diagram_places_round_trip_and_choosing_one_shows_it() {
        for p in DiagramPlace::ALL {
            assert_eq!(DiagramPlace::from_action(p.action()), Some(p));
        }
        assert_eq!(DiagramPlace::from_action("properties_left"), None);
        let mut app = crate::FluidApp::new();
        app.show_diagram = false;
        app.set_diagram_place(DiagramPlace::Window);
        assert!(app.show_diagram && app.diagram_place == DiagramPlace::Window);
        // Kept with the preferences.
        let mut again = crate::FluidApp::new();
        again.apply_preferences(&app.preferences());
        assert_eq!(again.diagram_place, DiagramPlace::Window);
    }
}
