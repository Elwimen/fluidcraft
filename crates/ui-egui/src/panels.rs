//! Library palette (left) and properties / measurements (right).

use egui::{Sense, Ui, vec2};
use fluidcraft_model::component::MAX_MARKS;
use fluidcraft_model::valve::MAX_ACTUATORS_PER_SIDE;
use fluidcraft_model::{
    Actuator, Centre, Command, ComponentId, ComponentKind, Exhaust, Mark, ValveSpec, Ways,
};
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
            if let Selection::Component(id) = self.selection {
                self.live_settings(ui, id);
                ui.separator();
            }
            self.measurements(ui);
            return;
        }
        ui.heading("Properties");
        ui.add_space(4.0);
        match self.selection.clone() {
            Selection::Component(id) => self.component_properties(ui, id),
            Selection::Many(ids) => {
                ui.label(
                    egui::RichText::new(format!("{} components selected", ids.len())).strong(),
                );
                ui.label(
                    egui::RichText::new("Drag one of them to move them all.")
                        .small()
                        .weak(),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Copy").clicked()
                        && let Some(text) = self.copy_selection()
                    {
                        ui.ctx().copy_text(text);
                    }
                    if ui.button("Duplicate").clicked() {
                        self.duplicate_selection();
                    }
                    if ui.button("⟳ Rotate").clicked() {
                        self.rotate_selection();
                    }
                    if ui.button("🗑 Delete").clicked() {
                        self.delete_selection();
                    }
                });
            }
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
                let bent = self
                    .editor
                    .doc
                    .lines
                    .iter()
                    .any(|l| l.id == id && !l.waypoints.is_empty());
                ui.label(
                    egui::RichText::new("Drag a segment of the line to move it.")
                        .small()
                        .weak(),
                );
                if bent && ui.button("Reset route").clicked() {
                    self.run(Command::SetWaypoints {
                        id,
                        waypoints: Vec::new(),
                    });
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
                    "Drag on the empty sheet to select several; Shift-click adds or removes.",
                    "Ctrl+C, Ctrl+V and Ctrl+D copy, paste and duplicate.",
                    "Drag a line segment to move it.",
                    "Scroll to zoom; drag with the middle or right button to pan.",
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
        let marks: Vec<String> = self
            .editor
            .doc
            .components
            .iter()
            .filter_map(|c| c.kind.cylinder_marks())
            .flat_map(|(_, m)| m.iter().map(|m| m.label.clone()))
            .filter(|l| !l.is_empty())
            .collect();
        let cx = EditContext {
            label: &c.label,
            marks: &marks,
        };
        let changed = egui::ScrollArea::vertical()
            .show(ui, |ui| edit_kind(ui, &mut kind, &cx))
            .inner;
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

    /// Settings of the selected component that apply to the running simulation at once.
    fn live_settings(&mut self, ui: &mut Ui, id: ComponentId) {
        let Some(c) = self.editor.doc.component(id).cloned() else {
            return;
        };
        let name = if c.label.is_empty() {
            c.kind.display_name().to_string()
        } else {
            format!("{} {}", c.label, c.kind.display_name())
        };
        ui.heading("Live settings");
        ui.label(egui::RichText::new(name).strong());
        let mut kind = c.kind.clone();
        if edit_live(ui, &mut kind) && kind != c.kind {
            let applied = self.sim.as_mut().is_some_and(|s| s.sim.retune(id, &kind));
            if applied {
                // Keep the circuit in step with the simulation, as one undo step per drag.
                if let Err(e) = self
                    .editor
                    .execute_merged(Command::SetKind { id, kind }, merge_key(id, 2))
                {
                    self.status = format!("Not changed: {e}.");
                }
            } else {
                self.status = "That setting needs the simulation stopped.".into();
            }
        }
        if ui.input(|i| i.pointer.any_released()) {
            self.editor.end_merge();
        }
        if self.sim.as_ref().is_some_and(|s| s.paused) && matches!(c.kind, ComponentKind::Valve(_))
        {
            ui.label(
                egui::RichText::new("Paused: click a box of the valve to switch to it.")
                    .small()
                    .weak(),
            );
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
                        PartView::Valve {
                            spool,
                            three_position,
                        } => {
                            ui.label(name);
                            let state = if spool > 0.5 {
                                "position a"
                            } else if three_position && spool < -0.5 {
                                "position b"
                            } else if three_position {
                                "centre"
                            } else {
                                "position b (rest)"
                            };
                            ui.label(state);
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

/// What the parameter editor needs to know about the rest of the circuit.
struct EditContext<'a> {
    /// Label of the component being edited (default prefix for new marks).
    label: &'a str,
    /// Every mark label defined on any cylinder, for roller pickers.
    marks: &'a [String],
}

fn slider_pct(ui: &mut Ui, v: &mut f64, text: &str) -> bool {
    ui.add(egui::Slider::new(v, 0.0..=100.0).text(text))
        .changed()
}

/// Actuators on one side of a valve: one row each, plus an add menu.
fn actuator_list(ui: &mut Ui, side: &str, list: &mut Vec<Actuator>, marks: &[String]) -> bool {
    let mut changed = false;
    ui.label(egui::RichText::new(side).strong());
    let mut remove = None;
    for (i, a) in list.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt((side, i))
                .selected_text(a.label())
                .width(120.0)
                .show_ui(ui, |ui| {
                    for choice in Actuator::choices() {
                        let same = std::mem::discriminant(&choice) == std::mem::discriminant(a);
                        if ui.selectable_label(same, choice.label()).clicked() && !same {
                            *a = choice;
                            changed = true;
                        }
                    }
                });
            if let Actuator::Roller { mark } = a {
                let r = ui.add(
                    egui::TextEdit::singleline(mark)
                        .desired_width(56.0)
                        .hint_text("mark"),
                );
                changed |= r.changed();
                if !marks.is_empty() {
                    ui.menu_button("…", |ui| {
                        for m in marks {
                            if ui.button(m).clicked() {
                                *mark = m.clone();
                                changed = true;
                                ui.close();
                            }
                        }
                    })
                    .response
                    .on_hover_text("Pick a cylinder mark");
                }
            }
            if ui.small_button("x").on_hover_text("Remove").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        list.remove(i);
        changed = true;
    }
    if list.len() < MAX_ACTUATORS_PER_SIDE {
        ui.menu_button("+ Add actuator", |ui| {
            for choice in Actuator::choices() {
                let duplicate_pilot = choice == Actuator::Pilot && list.contains(&Actuator::Pilot);
                if ui
                    .add_enabled(!duplicate_pilot, egui::Button::new(choice.label()))
                    .clicked()
                {
                    list.push(choice);
                    changed = true;
                    ui.close();
                }
            }
        });
    }
    changed
}

fn valve_editor(ui: &mut Ui, v: &mut ValveSpec, cx: &EditContext) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("Type");
        egui::ComboBox::from_id_salt("ways")
            .selected_text(v.ways.label())
            .show_ui(ui, |ui| {
                for w in Ways::ALL {
                    changed |= ui.selectable_value(&mut v.ways, w, w.label()).changed();
                }
            });
    });
    if v.ways.has_normally_open() {
        changed |= ui.checkbox(&mut v.normally_open, "Normally open").changed();
    }
    if v.ways == Ways::W53 {
        ui.horizontal(|ui| {
            ui.label("Centre");
            egui::ComboBox::from_id_salt("centre")
                .selected_text(v.centre.label())
                .show_ui(ui, |ui| {
                    for c in Centre::ALL {
                        changed |= ui.selectable_value(&mut v.centre, c, c.label()).changed();
                    }
                });
        });
    }
    ui.add_space(4.0);
    changed |= actuator_list(ui, "Left side (switches to a)", &mut v.left, cx.marks);
    ui.add_space(4.0);
    changed |= actuator_list(ui, "Right side (switches to b)", &mut v.right, cx.marks);
    ui.add_space(4.0);
    changed |= ui
        .checkbox(&mut v.detent, "Detent")
        .on_hover_text("Manual actuators latch: each click moves the valve and it stays there.")
        .changed();
    changed |= exhaust_editor(ui, v);
    changed
}

/// Fittings of the valve's open exhaust ports; also adjustable while simulating.
fn exhaust_editor(ui: &mut Ui, v: &mut ValveSpec) -> bool {
    let mut changed = false;
    let n = v.exhaust_port_count();
    if n == 0 {
        return false;
    }
    ui.add_space(4.0);
    ui.label(egui::RichText::new("Open exhaust ports").strong())
        .on_hover_text("Applies while no line is attached to the port.");
    v.exhausts.resize(n, Exhaust::Plain);
    let names: Vec<&str> = v
        .ports()
        .iter()
        .filter(|p| p.role == fluidcraft_model::PortRole::Exhaust)
        .map(|p| p.name)
        .collect();
    for (i, e) in v.exhausts.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            ui.label(format!("Port {}", names.get(i).copied().unwrap_or("?")));
            egui::ComboBox::from_id_salt(("exhaust", i))
                .selected_text(e.label())
                .show_ui(ui, |ui| {
                    for choice in Exhaust::choices() {
                        let same = std::mem::discriminant(&choice) == std::mem::discriminant(e);
                        if ui.selectable_label(same, choice.label()).clicked() && !same {
                            *e = choice;
                            changed = true;
                        }
                    }
                });
        });
        if let Exhaust::Throttled { opening_pct } = e {
            changed |= slider_pct(ui, opening_pct, "Damping opening %");
        }
    }
    // Keep files tidy: all-plain fittings are stored as nothing.
    if v.exhausts.iter().all(|e| *e == Exhaust::Plain) {
        v.exhausts.clear();
    }
    changed
}

/// The settings that can change while the simulation runs. Returns true if any changed.
fn edit_live(ui: &mut Ui, kind: &mut ComponentKind) -> bool {
    match kind {
        ComponentKind::AirSupply { pressure_bar } => {
            number(ui, "Pressure", pressure_bar, 0.0..=16.0, " bar")
        }
        ComponentKind::Throttle { opening_pct }
        | ComponentKind::OneWayFlowControl { opening_pct } => {
            slider_pct(ui, opening_pct, "Opening %")
        }
        ComponentKind::Valve(v) => {
            let changed = exhaust_editor(ui, v);
            if v.exhaust_port_count() == 0 {
                ui.label(egui::RichText::new("Nothing to adjust while simulating.").weak());
            }
            changed
        }
        ComponentKind::SingleActingCylinder {
            load_kg, spring_n, ..
        } => {
            let mut c = number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg");
            c |= number(ui, "Spring (retracted)", spring_n, 0.0..=10_000.0, " N");
            c
        }
        ComponentKind::DoubleActingCylinder { load_kg, .. } => {
            number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg")
        }
        ComponentKind::CheckValve
        | ComponentKind::ShuttleValve
        | ComponentKind::TwoPressureValve
        | ComponentKind::PressureGauge
        | ComponentKind::Junction => {
            ui.label(egui::RichText::new("Nothing to adjust while simulating.").weak());
            false
        }
    }
}

fn marks_editor(ui: &mut Ui, marks: &mut Vec<Mark>, stroke_mm: f64, cx: &EditContext) -> bool {
    let mut changed = false;
    ui.add_space(4.0);
    ui.label(egui::RichText::new("Marks").strong())
        .on_hover_text("Roller valves with the same label switch while the rod is at the mark.");
    let mut remove = None;
    for (i, m) in marks.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            changed |= ui
                .add(egui::TextEdit::singleline(&mut m.label).desired_width(56.0))
                .changed();
            changed |= ui
                .add(
                    egui::DragValue::new(&mut m.position_mm)
                        .range(0.0..=stroke_mm)
                        .speed(0.5)
                        .suffix(" mm"),
                )
                .changed();
            if ui.small_button("x").clicked() {
                remove = Some(i);
            }
        });
    }
    if let Some(i) = remove {
        marks.remove(i);
        changed = true;
    }
    ui.horizontal(|ui| {
        if marks.len() < MAX_MARKS && ui.button("+ Mark").clicked() {
            marks.push(Mark {
                label: format!("{}{}", cx.label, marks.len() + 1),
                position_mm: stroke_mm / 2.0,
            });
            changed = true;
        }
        if marks.len() + 2 <= MAX_MARKS
            && ui
                .button("+ End marks")
                .on_hover_text("Marks at both stroke ends, named after the cylinder")
                .clicked()
        {
            marks.push(Mark {
                label: format!("{}-", cx.label),
                position_mm: 0.0,
            });
            marks.push(Mark {
                label: format!("{}+", cx.label),
                position_mm: stroke_mm,
            });
            changed = true;
        }
    });
    for m in marks.iter_mut() {
        if m.label.chars().count() > fluidcraft_model::valve::MAX_MARK_LABEL {
            m.label = m
                .label
                .chars()
                .take(fluidcraft_model::valve::MAX_MARK_LABEL)
                .collect();
        }
        m.position_mm = m.position_mm.clamp(0.0, stroke_mm);
    }
    changed
}

/// Parameter editor for one component kind. Returns true if anything changed.
fn edit_kind(ui: &mut Ui, kind: &mut ComponentKind, cx: &EditContext) -> bool {
    match kind {
        ComponentKind::AirSupply { pressure_bar } => {
            number(ui, "Pressure", pressure_bar, 0.0..=16.0, " bar")
        }
        ComponentKind::Valve(v) => valve_editor(ui, v, cx),
        ComponentKind::SingleActingCylinder {
            bore_mm,
            rod_mm,
            stroke_mm,
            load_kg,
            spring_n,
            marks,
        } => {
            let mut c = number(ui, "Bore", bore_mm, 2.0..=500.0, " mm");
            let max_rod = (*bore_mm - 1.0).max(1.0);
            c |= number(ui, "Rod", rod_mm, 1.0..=max_rod, " mm");
            c |= number(ui, "Stroke", stroke_mm, 1.0..=3000.0, " mm");
            c |= number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg");
            c |= number(ui, "Spring (retracted)", spring_n, 0.0..=10_000.0, " N");
            c |= marks_editor(ui, marks, *stroke_mm, cx);
            c
        }
        ComponentKind::DoubleActingCylinder {
            bore_mm,
            rod_mm,
            stroke_mm,
            load_kg,
            marks,
        } => {
            let mut c = number(ui, "Bore", bore_mm, 2.0..=500.0, " mm");
            let max_rod = (*bore_mm - 1.0).max(1.0);
            c |= number(ui, "Rod", rod_mm, 1.0..=max_rod, " mm");
            c |= number(ui, "Stroke", stroke_mm, 1.0..=3000.0, " mm");
            c |= number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg");
            c |= marks_editor(ui, marks, *stroke_mm, cx);
            c
        }
        ComponentKind::OneWayFlowControl { opening_pct } => {
            let c = slider_pct(ui, opening_pct, "Opening %");
            ui.label(
                egui::RichText::new(
                    "Throttles flow 2 → 1; flow 1 → 2 passes the check valve freely.",
                )
                .small()
                .weak(),
            );
            c
        }
        ComponentKind::Throttle { opening_pct } => slider_pct(ui, opening_pct, "Opening %"),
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
