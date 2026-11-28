//! Displacement-step diagram: cylinder positions (and optionally valve positions) over time,
//! one row per component, drawn live from the simulation's history.

use egui::{Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use fluidcraft_sim::{History, TraceKind};

use crate::{FluidApp, Theme};

const ROW_HEIGHT: f32 = 44.0;
const LABEL_WIDTH: f32 = 96.0;

/// A tick spacing that leaves at least `min_px` between ticks.
fn tick_step(window: f32, width: f32, min_px: f32) -> f32 {
    for step in [0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0, 30.0, 60.0] {
        if width * step / window.max(1e-3) >= min_px {
            return step;
        }
    }
    60.0
}

impl FluidApp {
    pub(crate) fn diagram(&mut self, ui: &mut Ui, theme: &Theme) {
        let (mut window, mut valves) = (self.diagram_window, self.diagram_valves);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Displacement-step diagram").strong());
            ui.separator();
            ui.label("Window");
            ui.add(
                egui::Slider::new(&mut window, 1.0..=60.0)
                    .logarithmic(true)
                    .suffix(" s"),
            );
            ui.checkbox(&mut valves, "Valves");
            if self.sim.is_none() {
                ui.label(egui::RichText::new("(last run)").weak());
            }
        });
        self.diagram_window = window;
        self.diagram_valves = valves;
        let history = match (&self.sim, &self.last_history) {
            (Some(s), _) => s.sim.history(),
            (None, Some(h)) => h,
            (None, None) => return,
        };
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| self.diagram_rows(ui, theme, history));
    }

    fn diagram_rows(&self, ui: &mut Ui, theme: &Theme, history: &History) {
        let window = self.diagram_window.max(0.1);
        let t_last = history.times.last().copied().unwrap_or(0.0);
        let t_end = t_last.max(window);
        let t_start = t_end - window;
        let traces: Vec<_> = history
            .traces
            .iter()
            .filter(|t| self.diagram_valves || t.kind == TraceKind::Cylinder)
            .collect();
        if traces.is_empty() {
            ui.label(egui::RichText::new("No cylinders in this circuit.").weak());
            return;
        }
        let width = ui.available_width();
        let plot_w = (width - LABEL_WIDTH - 8.0).max(40.0);
        let step = tick_step(window, plot_w, 70.0);
        let x_of = |rect: Rect, t: f32| rect.left() + (t - t_start) / window * rect.width();
        for trace in traces {
            let (row, _) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::hover());
            let painter = ui.painter_at(row);
            let name = self
                .editor
                .doc
                .component(trace.id)
                .map(|c| {
                    if c.label.is_empty() {
                        c.kind.display_name().to_string()
                    } else {
                        c.label.clone()
                    }
                })
                .unwrap_or_default();
            painter.text(
                pos2(row.left() + 4.0, row.center().y),
                egui::Align2::LEFT_CENTER,
                name,
                egui::FontId::proportional(12.0),
                theme.text,
            );
            let plot = Rect::from_min_max(
                pos2(row.left() + LABEL_WIDTH, row.top() + 6.0),
                pos2(row.right() - 8.0, row.bottom() - 6.0),
            );
            painter.rect_filled(plot, 2.0, theme.sheet);
            let (lo, hi, levels): (f32, f32, &[(f32, &str)]) = match trace.kind {
                TraceKind::Cylinder => (0.0, 1.0, &[(0.0, "0"), (1.0, "1")]),
                TraceKind::Valve {
                    three_position: false,
                } => (0.0, 1.0, &[(0.0, "b"), (1.0, "a")]),
                TraceKind::Valve {
                    three_position: true,
                } => (-1.0, 1.0, &[(-1.0, "b"), (0.0, "0"), (1.0, "a")]),
            };
            let y_of = |v: f32| plot.bottom() - (v - lo) / (hi - lo) * plot.height();
            for (v, text) in levels {
                let y = y_of(*v);
                painter.line_segment(
                    [pos2(plot.left(), y), pos2(plot.right(), y)],
                    Stroke::new(1.0, theme.grid),
                );
                painter.text(
                    pos2(plot.left() - 4.0, y),
                    egui::Align2::RIGHT_CENTER,
                    *text,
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
                TraceKind::Cylinder => theme.line_live,
                TraceKind::Valve { .. } => theme.symbol_dim,
            };
            let points = series(history, &trace.values, t_start, t_end, plot.width());
            let pts: Vec<Pos2> = points
                .into_iter()
                .map(|(t, v)| pos2(x_of(plot, t), y_of(v.clamp(lo, hi))))
                .collect();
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
}
