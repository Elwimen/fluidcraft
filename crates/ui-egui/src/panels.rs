//! Library palette (left) and properties / measurements (right).

use egui::{Sense, Ui, vec2};
use fluidcraft_model::{Actuation, Command, ComponentId, ComponentKind};
use fluidcraft_sim::PartView;

use crate::{FluidApp, Selection, Theme, symbols};

impl FluidApp {
    pub(crate) fn library(&mut self, ui: &mut Ui, theme: &Theme) {
        ui.heading("Library");
        ui.label(
            egui::RichText::new("Click or drag onto the sheet. Shift keeps placing.")
                .small()
                .weak(),
        );
        ui.add_space(4.0);
        let editing = self.sim.is_none();
        egui::ScrollArea::vertical().show(ui, |ui| {
            let mut category = "";
            for entry in ComponentKind::library() {
                if entry.category != category {
                    category = entry.category;
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(category).strong());
                }
                let active = self.placing.as_ref() == Some(&entry.kind);
                let (rect, response) = ui
                    .allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click_and_drag());
                let painter = ui.painter_at(rect);
                if active || response.hovered() {
                    let fill = if active {
                        theme.selected.gamma_multiply(0.25)
                    } else {
                        ui.visuals().widgets.hovered.weak_bg_fill
                    };
                    painter.rect_filled(rect, 4.0, fill);
                }
                let icon = egui::Rect::from_min_size(rect.min, vec2(72.0, rect.height()));
                let color = if editing {
                    theme.symbol
                } else {
                    theme.symbol_dim
                };
                symbols::preview(&painter, icon, &entry.kind, color);
                painter.text(
                    icon.right_center() + vec2(6.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    entry.name,
                    egui::FontId::proportional(12.5),
                    if editing { theme.text } else { theme.text_dim },
                );
                if editing && (response.clicked() || response.drag_started()) {
                    self.placing = if active && response.clicked() {
                        None
                    } else {
                        Some(entry.kind.clone())
                    };
                    self.selection = Selection::None;
                }
            }
        });
    }

    pub(crate) fn properties(&mut self, ui: &mut Ui) {
        if self.sim.is_some() {
            self.measurements(ui);
            return;
        }
        ui.heading("Properties");
        ui.add_space(4.0);
        match self.selection {
            Selection::Component(id) => self.component_properties(ui, id),
            Selection::Line(id) => {
                ui.label("Tubing line");
                if let Some(l) = self.editor.doc.lines.iter().find(|l| l.id == id) {
                    let name = |p: fluidcraft_model::PortRef| {
                        let c = self.editor.doc.component(p.component);
                        let label = c.map(|c| {
                            if c.label.is_empty() {
                                c.kind.display_name().to_string()
                            } else {
                                c.label.clone()
                            }
                        });
                        let port = c
                            .and_then(|c| c.kind.ports().get(p.port).map(|d| d.name))
                            .unwrap_or("");
                        format!("{} port {}", label.unwrap_or_default(), port)
                    };
                    ui.label(format!("From {}", name(l.a)));
                    ui.label(format!("To {}", name(l.b)));
                }
                if ui.button("Delete line").clicked() {
                    self.delete_selection();
                }
            }
            Selection::None => {
                let doc = &self.editor.doc;
                ui.label(format!(
                    "{} components, {} lines",
                    doc.components.len(),
                    doc.lines.len()
                ));
                ui.add_space(8.0);
                ui.label(egui::RichText::new("How to").strong());
                for tip in [
                    "Drag from one port to another to lay a line.",
                    "Drag a component to move it; R or double-click rotates it.",
                    "Scroll to zoom, drag the empty sheet to pan.",
                    "Ports without a line are open to atmosphere (red ring).",
                    "F5 starts the simulation; click pushbuttons and levers to operate valves.",
                ] {
                    ui.label(format!("• {tip}"));
                }
            }
        }
    }

    fn component_properties(&mut self, ui: &mut Ui, id: ComponentId) {
        let Some(c) = self.editor.doc.component(id).cloned() else {
            self.selection = Selection::None;
            return;
        };
        ui.label(egui::RichText::new(c.kind.display_name()).strong());
        let mut label = c.label.clone();
        ui.horizontal(|ui| {
            ui.label("Label");
            if ui.text_edit_singleline(&mut label).changed() {
                let _ = self.editor.execute_merged(
                    Command::SetLabel {
                        id,
                        label: label.clone(),
                    },
                    merge_key(id, 0),
                );
            }
        });
        if ui.button("⟳ Rotate 90°").clicked() {
            self.run(Command::RotateComponent { id });
        }
        ui.separator();
        let mut kind = c.kind.clone();
        let changed = edit_kind(ui, &mut kind);
        if changed
            && kind != c.kind
            && let Err(e) = self
                .editor
                .execute_merged(Command::SetKind { id, kind }, merge_key(id, 1))
        {
            self.status = format!("Not changed: {e}.");
        }
        if ui.input(|i| i.pointer.any_released()) {
            self.editor.end_merge();
        }
        ui.add_space(8.0);
        if ui.button("🗑 Delete component").clicked() {
            self.delete_selection();
        }
    }

    fn measurements(&mut self, ui: &mut Ui) {
        ui.heading("Measurements");
        let Some(s) = &self.sim else { return };
        ui.label(format!("Time {:.3} s", s.sim.time()));
        ui.add_space(6.0);
        egui::Grid::new("measurements")
            .striped(true)
            .show(ui, |ui| {
                for c in &self.editor.doc.components {
                    let name = if c.label.is_empty() {
                        c.kind.display_name().to_string()
                    } else {
                        c.label.clone()
                    };
                    match s.sim.view(c.id) {
                        PartView::Cylinder { position, speed } => {
                            ui.label(name);
                            ui.label(format!("{:>5.1} %  {:+.2} m/s", position * 100.0, speed));
                            ui.end_row();
                        }
                        PartView::Gauge { bar } => {
                            ui.label(name);
                            ui.label(format!("{bar:.2} bar"));
                            ui.end_row();
                        }
                        PartView::Valve { spool } => {
                            ui.label(name);
                            ui.label(if spool > 0.5 { "switched" } else { "rest" });
                            ui.end_row();
                        }
                        PartView::Logic { .. } | PartView::None => {}
                    }
                }
            });
    }
}

fn merge_key(id: ComponentId, field: u64) -> u64 {
    id.0.wrapping_mul(16).wrapping_add(field)
}

fn number(
    ui: &mut Ui,
    label: &str,
    v: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    suffix: &str,
) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(
            egui::DragValue::new(v)
                .range(range)
                .speed(0.1)
                .suffix(suffix),
        )
        .changed()
    })
    .inner
}

fn actuation(ui: &mut Ui, a: &mut Actuation, allowed: &[Actuation]) -> bool {
    let mut changed = false;
    egui::ComboBox::from_id_salt("actuation")
        .selected_text(a.label())
        .width(200.0)
        .show_ui(ui, |ui| {
            for opt in allowed {
                changed |= ui.selectable_value(a, *opt, opt.label()).changed();
            }
        });
    changed
}

/// Parameter editor for one component kind. Returns true if anything changed.
fn edit_kind(ui: &mut Ui, kind: &mut ComponentKind) -> bool {
    match kind {
        ComponentKind::AirSupply { pressure_bar } => {
            number(ui, "Pressure", pressure_bar, 0.0..=16.0, " bar")
        }
        ComponentKind::Valve32 {
            actuation: a,
            normally_open,
        } => {
            let mut c = actuation(
                ui,
                a,
                &[Actuation::PushButton, Actuation::Toggle, Actuation::Pilot],
            );
            c |= ui.checkbox(normally_open, "Normally open").changed();
            c
        }
        ComponentKind::Valve52 { actuation: a } => actuation(ui, a, &Actuation::ALL),
        ComponentKind::SingleActingCylinder {
            bore_mm,
            rod_mm,
            stroke_mm,
            load_kg,
            spring_n,
        } => {
            let mut c = number(ui, "Bore", bore_mm, 2.0..=500.0, " mm");
            let max_rod = (*bore_mm - 1.0).max(1.0);
            c |= number(ui, "Rod", rod_mm, 1.0..=max_rod, " mm");
            c |= number(ui, "Stroke", stroke_mm, 1.0..=3000.0, " mm");
            c |= number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg");
            c |= number(ui, "Spring (retracted)", spring_n, 0.0..=10_000.0, " N");
            c
        }
        ComponentKind::DoubleActingCylinder {
            bore_mm,
            rod_mm,
            stroke_mm,
            load_kg,
        } => {
            let mut c = number(ui, "Bore", bore_mm, 2.0..=500.0, " mm");
            let max_rod = (*bore_mm - 1.0).max(1.0);
            c |= number(ui, "Rod", rod_mm, 1.0..=max_rod, " mm");
            c |= number(ui, "Stroke", stroke_mm, 1.0..=3000.0, " mm");
            c |= number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg");
            c
        }
        ComponentKind::OneWayFlowControl { opening_pct } => {
            let c = ui
                .add(egui::Slider::new(opening_pct, 0.0..=100.0).text("Opening %"))
                .changed();
            ui.label(
                egui::RichText::new(
                    "Throttles flow 2 → 1; flow 1 → 2 passes the check valve freely.",
                )
                .small()
                .weak(),
            );
            c
        }
        ComponentKind::Throttle { opening_pct } => ui
            .add(egui::Slider::new(opening_pct, 0.0..=100.0).text("Opening %"))
            .changed(),
        ComponentKind::CheckValve => {
            ui.label("Passes flow from port 1 to port 2 only.");
            false
        }
        ComponentKind::ShuttleValve => {
            ui.label("Output 2 gets the higher of the two inputs (OR).");
            false
        }
        ComponentKind::TwoPressureValve => {
            ui.label("Output 2 gets the lower of the two inputs (AND).");
            false
        }
        ComponentKind::PressureGauge => {
            ui.label("Shows the pressure at its port while simulating.");
            false
        }
        ComponentKind::Junction => {
            ui.label("Joins any number of lines.");
            false
        }
    }
}
