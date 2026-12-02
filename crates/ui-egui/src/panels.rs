//! Library palette (left) and properties / measurements (right).

use egui::{Sense, Ui, vec2};
use fluidcraft_model::component::MAX_MARKS;
use fluidcraft_model::valve::MAX_ACTUATORS_PER_SIDE;
use fluidcraft_model::{
    Actuator, Centre, Command, ComponentId, ComponentKind, ContactOperation, Exhaust, Mark,
    ValveSpec, Ways,
};
use fluidcraft_sim::PartView;

use crate::{FluidApp, Selection, Theme, symbols};

/// How to use the editor: in the properties panel when nothing is selected, and under Help.
pub(crate) const TIPS: [&str; 8] = [
    "Drag from one port to another to lay a line (Alt-drag from a junction).",
    "Drag a component or junction to move it; R or double-click rotates it.",
    "Drag on the empty sheet to select several; Shift-click adds or removes.",
    "Ctrl+C, Ctrl+V and Ctrl+D copy, paste and duplicate.",
    "Drag a line segment to move it.",
    "Scroll to zoom; drag with the middle or right button to pan.",
    "Ports without a line are open (a red ring): air vents, oil drains to the tank.",
    "F5 starts the simulation; click pushbuttons and levers to operate valves.",
];

/// Most collapsed library categories kept, and the longest key accepted (from preferences).
pub(crate) const MAX_COLLAPSED: usize = 128;
pub(crate) const MAX_CATEGORY_KEY: usize = 96;

/// Longest library search text kept.
const MAX_QUERY: usize = 64;

/// Whether a library entry matches a search: every word of `query` appears (ignoring case)
/// in its name, its category or its component's name. An empty query matches everything.
pub(crate) fn library_matches(entry: &fluidcraft_model::LibraryEntry, query: &str) -> bool {
    let haystack = format!(
        "{} {} {}",
        entry.name,
        entry.category,
        entry.kind.display_name()
    )
    .to_lowercase();
    query
        .split_whitespace()
        .all(|word| haystack.contains(&word.to_lowercase()))
}

/// The library's tabs, in order: the two media, then the shared control parts.
pub(crate) const LIBRARY_TABS: [&str; 3] = ["Pneumatic", "Hydraulic", "Electrical"];

/// The parts a library tab lists: the medium's fluid parts, or (`electrical`) the 24 V and
/// analog parts shared by both media. A search also looks in the other tabs: the shown
/// tab's matches first, then the rest, each category once, in palette order.
pub(crate) fn library_view(
    medium: fluidcraft_model::Medium,
    electrical: bool,
    query: &str,
) -> Vec<fluidcraft_model::LibraryEntry> {
    use fluidcraft_model::Medium;
    use fluidcraft_model::component::is_control_category;
    let fluid = |m: Medium| {
        ComponentKind::library_for(m)
            .into_iter()
            .filter(|e| !is_control_category(e.category))
    };
    let shown: Vec<_> = if electrical {
        ComponentKind::control_library(medium)
    } else {
        fluid(medium).collect()
    };
    let mut entries: Vec<_> = shown
        .into_iter()
        .filter(|e| library_matches(e, query))
        .collect();
    if !query.trim().is_empty() {
        let other = if medium == Medium::Hydraulic {
            Medium::Pneumatic
        } else {
            Medium::Hydraulic
        };
        let rest = fluid(medium)
            .chain(ComponentKind::control_library(medium))
            .chain(fluid(other));
        for e in rest {
            if library_matches(&e, query) && !entries.iter().any(|x| x.name == e.name) {
                entries.push(e);
            }
        }
        let rank = |c: &str| {
            fluidcraft_model::component::LIBRARY_CATEGORIES
                .iter()
                .position(|x| *x == c)
                .unwrap_or(usize::MAX)
        };
        entries.sort_by_key(|e| rank(e.category));
    }
    entries
}

/// The key a collapsed library category is remembered under. The control categories are
/// the same on both media, so they fold once for both.
pub(crate) fn category_key(medium: fluidcraft_model::Medium, category: &str) -> String {
    if fluidcraft_model::component::is_control_category(category) {
        return format!("control/{category}");
    }
    let medium = if medium == fluidcraft_model::Medium::Hydraulic {
        "hydraulic"
    } else {
        "pneumatic"
    };
    format!("{medium}/{category}")
}

impl FluidApp {
    pub(crate) fn library(&mut self, ui: &mut Ui, theme: &Theme) {
        use fluidcraft_model::Medium;
        use solidcraft_ui_kit as kit;
        // A floating window already carries the title.
        if self.library_place != crate::library_place::LibraryPlace::Floating {
            ui.heading("Library");
        }
        let media = [Medium::Pneumatic, Medium::Hydraulic];
        let mut chosen = if self.library_electrical {
            2
        } else {
            usize::from(self.library_medium == Medium::Hydraulic)
        };
        if kit::segmented(ui, &mut chosen, &LIBRARY_TABS, kit::Segments::default()) {
            self.library_electrical = chosen == 2;
            if let Some(m) = media.get(chosen) {
                self.library_medium = *m;
            }
        }
        let hydraulic = self.library_medium == Medium::Hydraulic;
        ui.label(
            egui::RichText::new("Click or drag onto the sheet. Shift keeps placing.")
                .small()
                .weak(),
        );
        ui.add_space(4.0);
        let searching = !self.library_query.trim().is_empty();
        // A circuit can mix air and oil, and needs its control parts: a search looks in
        // every tab.
        let entries = library_view(
            self.library_medium,
            self.library_electrical,
            &self.library_query,
        );
        ui.horizontal(|ui| {
            // The clear button first, from the right; the field fills exactly the rest.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if searching
                    && ui
                        .small_button("x")
                        .on_hover_text("Clear the search")
                        .clicked()
                {
                    self.library_query.clear();
                }
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.library_query)
                        .hint_text("Search components")
                        .char_limit(MAX_QUERY)
                        .desired_width(f32::INFINITY),
                );
                let (enter, escape) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::Enter),
                        i.key_pressed(egui::Key::Escape),
                    )
                });
                if field.lost_focus() && enter {
                    // Enter picks the first match for placing.
                    if let Some(first) = entries.first()
                        && self.sim.is_none()
                    {
                        self.placing = Some(first.kind.clone());
                        self.selection = crate::Selection::None;
                    }
                } else if escape && (field.has_focus() || field.lost_focus()) {
                    self.library_query.clear();
                }
            });
        });
        if searching && entries.is_empty() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new("No component matches.").weak());
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            let mut category = "";
            let mut folded = false;
            for entry in &entries {
                if entry.category != category {
                    category = entry.category;
                    let key = category_key(self.library_medium, category);
                    // While searching every category with a match is open.
                    folded = !searching && self.library_collapsed.contains(&key);
                    let count = entries.iter().filter(|e| e.category == category).count();
                    ui.add_space(4.0);
                    if category_header(ui, category, count, folded, theme) && !searching {
                        if folded {
                            self.library_collapsed.remove(&key);
                        } else if self.library_collapsed.len() < MAX_COLLAPSED {
                            self.library_collapsed.insert(key);
                        }
                        folded = !folded;
                    }
                }
                if folded {
                    continue;
                }
                let width = ui.available_width();
                self.library_tile(ui, entry, width, hydraulic, theme);
            }
        });
    }

    /// One component in a library list or gallery: its symbol and name; click or drag to
    /// place it.
    pub(crate) fn library_tile(
        &mut self,
        ui: &mut Ui,
        entry: &fluidcraft_model::LibraryEntry,
        width: f32,
        hydraulic: bool,
        theme: &Theme,
    ) -> bool {
        let editing = self.sim.is_none();
        let active = self.placing.as_ref() == Some(&entry.kind);
        let (rect, response) = ui.allocate_exact_size(vec2(width, 46.0), Sense::click_and_drag());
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
        symbols::preview(&painter, icon, &entry.kind, color, hydraulic);
        // Long names wrap to a second line and end in an ellipsis beyond that.
        let text_left = icon.right() + 6.0;
        let mut job = egui::text::LayoutJob::simple(
            entry.name.to_owned(),
            egui::FontId::proportional(12.5),
            if editing { theme.text } else { theme.text_dim },
            (rect.right() - text_left - 4.0).max(10.0),
        );
        job.wrap.max_rows = 2;
        job.wrap.overflow_character = Some('\u{2026}');
        let galley = painter.layout_job(job);
        let clipped = galley.elided;
        let top = rect.center().y - galley.size().y / 2.0;
        painter.galley(egui::pos2(text_left, top), galley, theme.text);
        let response = if clipped {
            response.on_hover_text(entry.name)
        } else {
            response
        };
        let picked = editing && (response.clicked() || response.drag_started());
        if picked {
            self.placing = if active && response.clicked() {
                None
            } else {
                Some(entry.kind.clone())
            };
            self.selection = Selection::None;
        }
        picked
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
        // A floating window already carries the title.
        if self.properties_place != crate::properties_place::PropertiesPlace::Floating {
            ui.heading("Properties");
            ui.add_space(4.0);
        }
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
                    if crate::widgets::icon_button(ui, "rotate", "Rotate").clicked() {
                        self.rotate_selection();
                    }
                    if crate::widgets::icon_button(ui, "delete", "Delete").clicked() {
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
                for tip in TIPS {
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
        // Drawn and labelled in the medium of its own network.
        let hydraulic = self.editor.doc.media().is_oil(id);
        let mut label = c.label.clone();
        let mut rotate = false;
        crate::widgets::card(ui, "", |ui| {
            // The component as drawn now, large, with its name and label.
            crate::widgets::picture(ui, &c.kind, 88.0, hydraulic);
            ui.vertical_centered(|ui| {
                ui.label(egui::RichText::new(c.kind.display_name()).strong());
            });
            ui.horizontal(|ui| {
                ui.label("Label");
                // The button first, from the right; the field takes exactly the rest.
                let (field, turn) = ui
                    .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let turn = crate::widgets::icon_button(ui, "rotate", "")
                            .on_hover_text("Rotate 90° (R)")
                            .clicked();
                        let field = ui.add(
                            egui::TextEdit::singleline(&mut label).desired_width(f32::INFINITY),
                        );
                        (field, turn)
                    })
                    .inner;
                rotate = turn;
                if field.changed() {
                    let _ = self.editor.execute_merged(
                        Command::SetLabel {
                            id,
                            label: label.clone(),
                        },
                        merge_key(id, 0),
                    );
                }
            });
        });
        if rotate {
            self.run(Command::RotateComponent { id });
        }
        ui.add_space(6.0);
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
        let labels_of = |pred: fn(&ComponentKind) -> bool| -> Vec<String> {
            self.editor
                .doc
                .components
                .iter()
                .filter(|c| pred(&c.kind) && !c.label.is_empty())
                .map(|c| c.label.clone())
                .collect()
        };
        let relays = labels_of(|k| {
            matches!(
                k,
                ComponentKind::RelayCoil { .. } | ComponentKind::CounterCoil { .. }
            )
        });
        let solenoids = labels_of(|k| matches!(k, ComponentKind::SolenoidCoil));
        let cylinders = labels_of(|k| {
            k.cylinder_marks().is_some() || matches!(k, ComponentKind::MultiPositionCylinder { .. })
        });
        let cx = EditContext {
            cylinders: &cylinders,
            label: &c.label,
            marks: &marks,
            relays: &relays,
            solenoids: &solenoids,
            hydraulic,
        };
        let changed = crate::widgets::card(ui, "Parameters", |ui| edit_kind(ui, &mut kind, &cx));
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
        if crate::widgets::icon_button(ui, "delete", "Delete component").clicked() {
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
        let hydraulic = self.editor.doc.media().is_oil(id);
        if edit_live(ui, &mut kind, hydraulic) && kind != c.kind {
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
        if matches!(c.kind, ComponentKind::Controller { .. }) {
            self.autotune_controls(ui, id);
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
                        PartView::Level { fill } => {
                            ui.label(name);
                            ui.label(format!("{:.0} % oil", fill * 100.0));
                            ui.end_row();
                        }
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
                        PartView::Signal { volts } => {
                            ui.label(name);
                            ui.label(format!("{volts:+.2} V"));
                            ui.end_row();
                        }
                        PartView::Cup {
                            vacuum_bar,
                            part,
                            holding,
                        } => {
                            ui.label(name);
                            let state = match (part, holding) {
                                (false, _) => "no part",
                                (true, true) => "holding",
                                (true, false) => "part slips",
                            };
                            ui.label(format!("-{vacuum_bar:.2} bar, {state}"));
                            ui.end_row();
                        }
                        PartView::Count { count, preset } => {
                            ui.label(name);
                            ui.label(format!("{count} / {preset}"));
                            ui.end_row();
                        }
                        PartView::Open { open } => {
                            ui.label(name);
                            ui.label(if open { "open" } else { "closed" });
                            ui.end_row();
                        }
                        PartView::Flow { l_min } => {
                            ui.label(name);
                            ui.label(format!("{l_min:.1} l/min"));
                            ui.end_row();
                        }
                        PartView::Motor { rpm, .. } => {
                            ui.label(name);
                            ui.label(format!("{rpm:.0} rpm"));
                            ui.end_row();
                        }
                        PartView::Contact { closed } => {
                            ui.label(name);
                            ui.label(if closed { "closed" } else { "open" });
                            ui.end_row();
                        }
                        PartView::ThreePoint { raise, lower } => {
                            ui.label(name);
                            ui.label(match (raise, lower) {
                                (true, _) => "raise",
                                (false, true) => "lower",
                                (false, false) => "hold",
                            });
                            ui.end_row();
                        }
                        PartView::Energized { on } => {
                            ui.label(name);
                            ui.label(if on { "energized" } else { "off" });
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
    crate::widgets::number_row(ui, label, v, range, suffix)
}

/// What the parameter editor needs to know about the rest of the circuit.
struct EditContext<'a> {
    /// Label of the component being edited (default prefix for new marks).
    label: &'a str,
    /// Every mark label defined on any cylinder, for roller and limit switch pickers.
    marks: &'a [String],
    /// Labels of relay coils, for relay contact pickers.
    relays: &'a [String],
    /// Labels of valve solenoid coils, for solenoid actuator pickers.
    solenoids: &'a [String],
    /// Labels of cylinders, for position sensors.
    cylinders: &'a [String],
    /// Oil circuit: open return ports drain to the tank, so they have no fittings.
    hydraulic: bool,
}

/// A label field with a picker of known labels next to it.
fn label_picker(ui: &mut Ui, value: &mut String, known: &[String], hint: &str) -> bool {
    let mut changed = ui
        .add(
            egui::TextEdit::singleline(value)
                .desired_width(56.0)
                .hint_text(hint),
        )
        .changed();
    if !known.is_empty() {
        ui.menu_button("…", |ui| {
            for k in known {
                if ui.button(k).clicked() {
                    *value = k.clone();
                    changed = true;
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text(format!("Pick a {hint}"));
    }
    changed
}

fn hint(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(text).small().weak());
}

/// Gains and output range of a PID controller; also used for live settings.
/// A PID controller's gains, setpoint weight, derivative filter and output range.
fn controller_settings(ui: &mut Ui, kind: &mut ComponentKind) -> bool {
    let ComponentKind::Controller {
        kp,
        ki,
        kd,
        out_min_v,
        out_max_v,
        setpoint_weight,
        d_filter_s,
    } = kind
    else {
        return false;
    };
    let mut c = number(ui, "Kp", kp, 0.0..=1000.0, "");
    c |= number(ui, "Ki", ki, 0.0..=1000.0, " /s");
    c |= number(ui, "Kd", kd, 0.0..=100.0, " s");
    c |= number(ui, "Setpoint weight b", setpoint_weight, 0.0..=1.0, "");
    c |= number(ui, "Derivative filter", d_filter_s, 0.0..=10.0, " s");
    c |= number(ui, "Output min", out_min_v, -10.0..=10.0, " V");
    c |= number(ui, "Output max", out_max_v, -10.0..=10.0, " V");
    if *out_max_v < *out_min_v {
        *out_max_v = *out_min_v;
    }
    c
}

/// Settings of the two- and three-point controllers and the function blocks; `None` for
/// other kinds. Shared by the properties and the live settings.
fn signal_block_settings(ui: &mut Ui, kind: &mut ComponentKind) -> Option<bool> {
    Some(match kind {
        ComponentKind::TwoPointController { hysteresis_v } => {
            number(ui, "Hysteresis", hysteresis_v, 0.0..=10.0, " V")
        }
        ComponentKind::ThreePointController {
            deadband_v,
            hysteresis_v,
        } => {
            let mut c = number(ui, "Dead band (±)", deadband_v, 0.0..=10.0, " V");
            c |= number(ui, "Hysteresis", hysteresis_v, 0.0..=10.0, " V");
            if *hysteresis_v > *deadband_v {
                *hysteresis_v = *deadband_v;
            }
            c
        }
        ComponentKind::AnalogSum {
            gain_a,
            gain_b,
            offset_v,
        } => {
            let mut c = number(ui, "Gain A", gain_a, -100.0..=100.0, "");
            c |= number(ui, "Gain B", gain_b, -100.0..=100.0, "");
            c |= number(ui, "Offset", offset_v, -10.0..=10.0, " V");
            c
        }
        ComponentKind::AnalogScale {
            gain,
            offset_v,
            min_v,
            max_v,
        } => {
            let mut c = number(ui, "Gain", gain, -100.0..=100.0, "");
            c |= number(ui, "Offset", offset_v, -10.0..=10.0, " V");
            c |= number(ui, "Lower limit", min_v, -10.0..=10.0, " V");
            c |= number(ui, "Upper limit", max_v, -10.0..=10.0, " V");
            if *max_v < *min_v {
                *max_v = *min_v;
            }
            c
        }
        ComponentKind::AnalogRateLimiter { rate_v_s } => {
            number(ui, "Rate", rate_v_s, 0.001..=1000.0, " V/s")
        }
        ComponentKind::AnalogLag { time_s } => {
            number(ui, "Time constant", time_s, 0.0..=3600.0, " s")
        }
        _ => return None,
    })
}

/// What a two- or three-point controller or a function block does, for the properties.
fn signal_block_hint(kind: &ComponentKind) -> Option<&'static str> {
    Some(match kind {
        ComponentKind::TwoPointController { .. } => {
            "On/off control: contact 13-14 closes when X falls half the hysteresis below W \
             and opens when X rises as far above it. Swap W and X to act on \"too high\"."
        }
        ComponentKind::ThreePointController { .. } => {
            "Raise / hold / lower: 13-14 closes when X is more than the dead band below W, \
             23-24 when it is that far above; each opens again the hysteresis inside the band. \
             Wire them to the two solenoids of a 5/3 valve."
        }
        ComponentKind::AnalogSum { .. } => {
            "Y = Gain A · A + Gain B · B + offset. A gain of −1 subtracts: feedforward, \
             error signals, bias."
        }
        ComponentKind::AnalogScale { .. } => {
            "Y = Gain · U + offset, held within the limits: scaling, inverting, clamping."
        }
        ComponentKind::AnalogRateLimiter { .. } => {
            "Y follows U at most this many volts per second: a setpoint ramp for soft starts."
        }
        ComponentKind::AnalogLag { .. } => {
            "First-order lag (PT1): Y reaches 63 % of a step in U after one time constant. \
             Smooths a noisy signal or models a slow process."
        }
        _ => return None,
    })
}

/// Cushioning and external force; also used for live settings.
fn cylinder_options(
    ui: &mut Ui,
    o: &mut fluidcraft_model::CylinderOptions,
    stroke_mm: f64,
) -> bool {
    let mut c = number(
        ui,
        "End cushions",
        &mut o.cushion_mm,
        0.0..=(stroke_mm / 2.0).max(0.0),
        " mm",
    );
    if o.cushion_mm > 0.0 {
        c |= slider_pct(ui, &mut o.cushion_pct, "Cushion opening %");
    }
    c |= number(
        ui,
        "Force against extension",
        &mut o.force_n,
        -100_000.0..=100_000.0,
        " N",
    );
    c
}

fn live_options(ui: &mut Ui, o: &mut fluidcraft_model::CylinderOptions) -> bool {
    let mut c = number(
        ui,
        "Force against extension",
        &mut o.force_n,
        -100_000.0..=100_000.0,
        " N",
    );
    if o.cushion_mm > 0.0 {
        c |= slider_pct(ui, &mut o.cushion_pct, "Cushion opening %");
    }
    c
}

fn slider_pct(ui: &mut Ui, v: &mut f64, text: &str) -> bool {
    ui.add(egui::Slider::new(v, 0.0..=100.0).text(text))
        .changed()
}

/// Actuators on one side of a valve: one row each, plus an add menu.
fn actuator_list(ui: &mut Ui, side: &str, list: &mut Vec<Actuator>, cx: &EditContext) -> bool {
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
            match a {
                Actuator::Roller { mark } => changed |= label_picker(ui, mark, cx.marks, "mark"),
                Actuator::Solenoid { label } => {
                    changed |= label_picker(ui, label, cx.solenoids, "coil")
                }
                _ => {}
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
    let ways: Vec<(Ways, &str)> = Ways::ALL.iter().map(|w| (*w, w.label())).collect();
    changed |= crate::widgets::choice_row(ui, &mut v.ways, &ways);
    if v.ways.has_normally_open() {
        changed |= crate::widgets::toggle(ui, &mut v.normally_open, "Normally open").changed();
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
    ui.add_space(6.0);
    changed |= crate::widgets::card(ui, "Actuators", |ui| {
        // The valve as it is now; click a side to edit what operates it.
        let side = crate::widgets::valve_picture(ui, v, cx.hydraulic);
        hint(ui, "Click a side of the valve to change what operates it.");
        match side {
            crate::widgets::ValveSide::Left => {
                actuator_list(ui, "Left side (switches to a)", &mut v.left, cx)
            }
            crate::widgets::ValveSide::Right => {
                actuator_list(ui, "Right side (switches to b)", &mut v.right, cx)
            }
        }
    });
    ui.add_space(4.0);
    changed |= crate::widgets::toggle(ui, &mut v.detent, "Detent")
        .on_hover_text("Manual actuators latch: each click moves the valve and it stays there.")
        .changed();
    ui.add_space(4.0);
    changed |= number(
        ui,
        "Nominal flow",
        &mut v.flow_l_min,
        1.0..=50_000.0,
        " l/min",
    );
    if v.has_left_pilot() || v.has_right_pilot() {
        changed |= number(
            ui,
            "Pilot switches at",
            &mut v.pilot_bar,
            0.2..=12.0,
            " bar",
        );
    }
    changed |= exhaust_editor(ui, v, cx.hydraulic);
    changed
}

/// Fittings of the valve's open exhaust ports; also adjustable while simulating.
fn exhaust_editor(ui: &mut Ui, v: &mut ValveSpec, hydraulic: bool) -> bool {
    let mut changed = false;
    let n = v.exhaust_port_count();
    if n == 0 || hydraulic {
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
fn edit_live(ui: &mut Ui, kind: &mut ComponentKind, hydraulic: bool) -> bool {
    if let Some(changed) = signal_block_settings(ui, kind) {
        return changed;
    }
    match kind {
        ComponentKind::AirSupply {
            pressure_bar,
            flow_l_min,
        } => {
            let mut c = number(ui, "Pressure", pressure_bar, 0.0..=16.0, " bar");
            c |= number(ui, "Delivery", flow_l_min, 1.0..=100_000.0, " l/min");
            c
        }
        ComponentKind::PressureRegulator { set_bar, .. }
        | ComponentKind::PressureReliefValve { set_bar }
        | ComponentKind::PressureControlValve { set_bar, .. } => {
            number(ui, "Set pressure", set_bar, 0.0..=16.0, " bar")
        }
        ComponentKind::DoubleFlowControl {
            opening_12_pct,
            opening_21_pct,
        } => {
            let mut c = slider_pct(ui, opening_12_pct, "1 → 2 opening %");
            c |= slider_pct(ui, opening_21_pct, "2 → 1 opening %");
            c
        }
        ComponentKind::VacuumGenerator { max_vacuum_bar } => {
            number(ui, "Rated vacuum", max_vacuum_bar, 0.05..=0.99, " bar")
        }
        ComponentKind::PowerUnit {
            flow_l_min,
            max_bar,
        } => {
            let mut c = number(ui, "Delivery", flow_l_min, 0.1..=5000.0, " l/min");
            c |= number(ui, "Relief setting", max_bar, 1.0..=700.0, " bar");
            c
        }
        ComponentKind::HydraulicPump {
            flow_l_min,
            variable,
            displacement_pct,
            compensator_bar,
        } => pump_settings(ui, flow_l_min, *variable, displacement_pct, compensator_bar),
        ComponentKind::CounterbalanceValve { set_bar, .. }
        | ComponentKind::PilotRelief { set_bar } => {
            number(ui, "Setting", set_bar, 1.0..=700.0, " bar")
        }
        ComponentKind::FlowControlValve { flow_l_min, .. } => {
            number(ui, "Flow", flow_l_min, 0.01..=5000.0, " l/min")
        }
        ComponentKind::ProportionalValve {
            command_pct,
            flow_l_min,
        } => {
            let mut c = ui
                .add(egui::Slider::new(command_pct, -100.0..=100.0).text("Command %"))
                .changed();
            c |= number(ui, "Nominal flow", flow_l_min, 1.0..=50_000.0, " l/min");
            c
        }
        ComponentKind::ProportionalRegulator { command_v } => ui
            .add(egui::Slider::new(command_v, 0.0..=10.0).text("Command V"))
            .changed(),
        ComponentKind::PneumaticCounter { preset } | ComponentKind::CounterCoil { preset } => {
            ui.horizontal(|ui| {
                ui.label("Preset");
                ui.add(egui::DragValue::new(preset).range(1..=9999))
                    .changed()
            })
            .inner
        }
        ComponentKind::TwoHandBlock { window_s } => {
            number(ui, "Time window", window_s, 0.05..=10.0, " s")
        }
        ComponentKind::SuctionCup { load_kg, .. } => {
            number(ui, "Workpiece", load_kg, 0.0..=10_000.0, " kg")
        }
        ComponentKind::FluidicMuscle { load_kg, .. } => {
            number(ui, "Hanging load", load_kg, 0.0..=10_000.0, " kg")
        }
        ComponentKind::VacuumSwitch { threshold_bar, .. } => {
            number(ui, "Switches at vacuum", threshold_bar, 0.01..=0.99, " bar")
        }
        ComponentKind::TimeDelayValve { opening_pct, .. } => {
            slider_pct(ui, opening_pct, "Throttle opening %")
        }
        ComponentKind::PilotedCheckValve { pilot_bar, .. } => {
            number(ui, "Pilot pressure", pilot_bar, 0.2..=12.0, " bar")
        }
        ComponentKind::AirMotor { load_nm, .. } => {
            number(ui, "Load torque", load_nm, 0.0..=100_000.0, " N·m")
        }
        ComponentKind::Throttle { opening_pct }
        | ComponentKind::OneWayFlowControl { opening_pct } => {
            slider_pct(ui, opening_pct, "Opening %")
        }
        ComponentKind::Valve(v) => {
            let mut changed = number(
                ui,
                "Nominal flow",
                &mut v.flow_l_min,
                1.0..=50_000.0,
                " l/min",
            );
            if v.has_left_pilot() || v.has_right_pilot() {
                changed |= number(
                    ui,
                    "Pilot switches at",
                    &mut v.pilot_bar,
                    0.2..=12.0,
                    " bar",
                );
            }
            changed |= exhaust_editor(ui, v, hydraulic);
            changed
        }
        ComponentKind::SingleActingCylinder {
            load_kg,
            spring_n,
            options,
            ..
        } => {
            let mut c = number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg");
            c |= number(ui, "Spring (retracted)", spring_n, 0.0..=10_000.0, " N");
            c |= live_options(ui, options);
            c
        }
        ComponentKind::DoubleActingCylinder {
            load_kg, options, ..
        } => {
            let mut c = number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg");
            c |= live_options(ui, options);
            c
        }
        ComponentKind::PressureSwitch { threshold_bar, .. } => {
            number(ui, "Switching pressure", threshold_bar, 0.05..=16.0, " bar")
        }
        ComponentKind::TandemCylinder {
            load_kg, options, ..
        } => {
            let mut c = number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg");
            c |= live_options(ui, options);
            c
        }
        ComponentKind::ValveDrive { load_kg, .. } => {
            number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg")
        }
        ComponentKind::AnalogSetpoint { volts } => ui
            .add(egui::Slider::new(volts, -10.0..=10.0).suffix(" V"))
            .changed(),
        ComponentKind::AnalogPressureSensor { range_bar } => {
            number(ui, "Full scale (10 V)", range_bar, 0.1..=700.0, " bar")
        }
        ComponentKind::AnalogFlowSensor { range_l_min } => number(
            ui,
            "Full scale (10 V)",
            range_l_min,
            1.0..=100_000.0,
            " l/min",
        ),
        ComponentKind::Controller { .. } => controller_settings(ui, kind),
        // Handled by signal_block_settings above.
        ComponentKind::TwoPointController { .. }
        | ComponentKind::ThreePointController { .. }
        | ComponentKind::AnalogSum { .. }
        | ComponentKind::AnalogScale { .. }
        | ComponentKind::AnalogRateLimiter { .. }
        | ComponentKind::AnalogLag { .. } => false,
        ComponentKind::AnalogComparator { threshold_v, .. } => {
            number(ui, "Switching voltage", threshold_v, -10.0..=10.0, " V")
        }
        ComponentKind::AnalogPositionSensor { .. } => {
            ui.label(egui::RichText::new("Nothing to adjust while simulating.").weak());
            false
        }
        ComponentKind::RelayCoil {
            on_delay_s,
            off_delay_s,
        } => {
            let mut c = number(ui, "On delay", on_delay_s, 0.0..=3600.0, " s");
            c |= number(ui, "Off delay", off_delay_s, 0.0..=3600.0, " s");
            c
        }
        ComponentKind::CheckValve { .. }
        | ComponentKind::ShuttleValve
        | ComponentKind::TwoPressureValve
        | ComponentKind::PressureGauge
        | ComponentKind::Junction
        | ComponentKind::QuickExhaustValve
        | ComponentKind::Tank
        | ComponentKind::AirOilTank { .. }
        | ComponentKind::PressureIntensifier { .. }
        | ComponentKind::Accumulator { .. }
        | ComponentKind::Conditioner { .. }
        | ComponentKind::Manifold { .. }
        | ComponentKind::StepperModule { .. }
        | ComponentKind::StepSequencer { .. }
        | ComponentKind::LogicGroup { .. }
        | ComponentKind::Drain { .. }
        | ComponentKind::MultiPositionCylinder { .. }
        | ComponentKind::Orifice { .. }
        | ComponentKind::ShutOffValve { .. }
        | ComponentKind::Silencer
        | ComponentKind::Plug
        | ComponentKind::FlowMeter
        | ComponentKind::SemiRotaryActuator { .. }
        | ComponentKind::Reservoir { .. }
        | ComponentKind::Tube { .. }
        | ComponentKind::ElectricSupply
        | ComponentKind::ElectricGround
        | ComponentKind::Contact { .. }
        | ComponentKind::SolenoidCoil
        | ComponentKind::Lamp => {
            ui.label(egui::RichText::new("Nothing to adjust while simulating.").weak());
            false
        }
    }
}

fn marks_editor(ui: &mut Ui, marks: &mut Vec<Mark>, stroke_mm: f64, cx: &EditContext) -> bool {
    ui.add_space(6.0);
    crate::widgets::card(ui, "Marks", |ui| marks_list(ui, marks, stroke_mm, cx))
}

/// The stroke bar with its marks, then one row per mark.
fn marks_list(ui: &mut Ui, marks: &mut Vec<Mark>, stroke_mm: f64, cx: &EditContext) -> bool {
    let mut changed = crate::widgets::stroke_bar(ui, marks, stroke_mm, cx.label);
    hint(
        ui,
        "Roller valves, limit switches and sensors with a mark's label switch while the \
         piston is there.",
    );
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
    if let Some(changed) = signal_block_settings(ui, kind) {
        if let Some(text) = signal_block_hint(kind) {
            hint(ui, text);
        }
        return changed;
    }
    match kind {
        ComponentKind::AirSupply {
            pressure_bar,
            flow_l_min,
        } => {
            let mut c = number(ui, "Pressure", pressure_bar, 0.0..=16.0, " bar");
            c |= number(ui, "Delivery", flow_l_min, 1.0..=100_000.0, " l/min");
            hint(
                ui,
                "What the compressor can deliver; a small one slows big cylinders.",
            );
            c
        }
        ComponentKind::Valve(v) => valve_editor(ui, v, cx),
        ComponentKind::CheckValve { crack_bar } => {
            let c = number(ui, "Opening pressure", crack_bar, 0.0..=10.0, " bar");
            hint(ui, "Passes flow from port 1 to port 2 only.");
            c
        }
        ComponentKind::PilotedCheckValve {
            crack_bar,
            pilot_bar,
            pilot_closes,
        } => {
            let mut c = number(ui, "Opening pressure", crack_bar, 0.0..=10.0, " bar");
            c |= number(ui, "Pilot pressure", pilot_bar, 0.2..=12.0, " bar");
            c |= crate::widgets::toggle(ui, pilot_closes, "Pilot closes it").changed();
            hint(
                ui,
                if *pilot_closes {
                    "Passes 1 → 2 until a pilot signal at 21 closes it."
                } else {
                    "Passes 1 → 2; a pilot signal at 21 also opens it 2 → 1."
                },
            );
            c
        }
        ComponentKind::PressureRegulator {
            set_bar,
            service_unit,
            relieving,
        } => {
            let mut c = number(ui, "Set pressure", set_bar, 0.0..=16.0, " bar");
            c |= crate::widgets::toggle(ui, relieving, "Relieving").changed();
            c |= crate::widgets::toggle(
                ui,
                service_unit,
                "Air service unit (filter, regulator, gauge)",
            )
            .changed();
            hint(
                ui,
                "Holds port 2 at the set pressure and vents it if pushed above.",
            );
            c
        }
        ComponentKind::PressureReliefValve { set_bar } => {
            let c = number(ui, "Opening pressure", set_bar, 0.0..=16.0, " bar");
            hint(ui, "Vents port 1 to atmosphere above the opening pressure.");
            c
        }
        ComponentKind::TimeDelayValve {
            normally_open,
            opening_pct,
        } => {
            let mut c = crate::widgets::toggle(ui, normally_open, "Normally open").changed();
            c |= slider_pct(ui, opening_pct, "Throttle opening %");
            hint(
                ui,
                "A signal at 12 fills a small reservoir through the throttle; the valve \
                 switches at 3 bar. Smaller opening, longer delay.",
            );
            c
        }
        ComponentKind::AnalogSetpoint { volts } => {
            let c = number(ui, "Voltage", volts, -10.0..=10.0, " V");
            hint(
                ui,
                "A fixed signal at U; drag it while simulating to change the setpoint.",
            );
            c
        }
        ComponentKind::AnalogPressureSensor { range_bar } => {
            let c = number(ui, "Full scale (10 V)", range_bar, 0.1..=700.0, " bar");
            hint(ui, "Gauge pressure at P as 0 … 10 V at U.");
            c
        }
        ComponentKind::AnalogFlowSensor { range_l_min } => {
            let c = number(
                ui,
                "Full scale (10 V)",
                range_l_min,
                1.0..=100_000.0,
                " l/min",
            );
            hint(
                ui,
                "Flow from 1 to 2 (ANR) as 0 … 10 V at U; reverse flow reads negative.",
            );
            c
        }
        ComponentKind::AnalogPositionSensor { cylinder } => {
            let c = ui
                .horizontal(|ui| {
                    ui.label("Cylinder");
                    label_picker(ui, cylinder, cx.cylinders, "cylinder")
                })
                .inner;
            hint(
                ui,
                "The piston position of that cylinder as 0 … 10 V over its stroke.",
            );
            c
        }
        ComponentKind::Controller { .. } => {
            let c = controller_settings(ui, kind);
            hint(
                ui,
                "Y = Kp·(b·W − X) + Ki·∫e dt − Kd·dX/dt, with e = W − X, held within the \
                 output range. The derivative acts on X through the filter, so a setpoint \
                 step gives no kick; b below 1 softens the answer to setpoint steps. Wire Y \
                 to a proportional valve's U to close the loop.",
            );
            c
        }
        // Handled by signal_block_settings above.
        ComponentKind::TwoPointController { .. }
        | ComponentKind::ThreePointController { .. }
        | ComponentKind::AnalogSum { .. }
        | ComponentKind::AnalogScale { .. }
        | ComponentKind::AnalogRateLimiter { .. }
        | ComponentKind::AnalogLag { .. } => false,
        ComponentKind::AnalogComparator {
            normally_closed,
            threshold_v,
        } => {
            let mut c = crate::widgets::toggle(ui, normally_closed, "Normally closed").changed();
            c |= number(ui, "Switching voltage", threshold_v, -10.0..=10.0, " V");
            hint(
                ui,
                "A 24 V contact, switched while the voltage at U is above the threshold.",
            );
            c
        }
        ComponentKind::LogicGroup { and } => {
            hint(
                ui,
                if *and {
                    "Two two-pressure valves in one: air at 2 only when all three inputs \
                     carry it (the lowest pressure)."
                } else {
                    "Two shuttle valves in one: air at 2 when any input carries it (the \
                     highest pressure)."
                },
            );
            false
        }
        ComponentKind::StepSequencer { steps } => {
            let c = ui
                .horizontal(|ui| {
                    ui.label("Steps");
                    ui.add(
                        egui::DragValue::new(steps)
                            .range(2..=fluidcraft_model::component::MAX_SEQUENCER_STEPS),
                    )
                    .changed()
                })
                .inner;
            hint(
                ui,
                "A pulse at St starts step 1. Step k feeds Ak from P until Xk acknowledges, \
                 then the next step takes over; after the last it waits for St. L resets.",
            );
            c
        }
        ComponentKind::Drain { automatic } => {
            let c = crate::widgets::toggle(ui, automatic, "Automatic (float)").changed();
            hint(
                ui,
                "Collects condensate at a low point; closed to the air in the simulation.",
            );
            c
        }
        ComponentKind::TandemCylinder {
            bore_mm,
            rod_mm,
            stroke_mm,
            load_kg,
            marks,
            options,
        } => {
            let mut c = number(ui, "Bore", bore_mm, 2.0..=500.0, " mm");
            let max_rod = (*bore_mm - 1.0).max(1.0);
            c |= number(ui, "Rod", rod_mm, 1.0..=max_rod, " mm");
            c |= number(ui, "Stroke", stroke_mm, 1.0..=3000.0, " mm");
            c |= number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg");
            c |= cylinder_options(ui, options, *stroke_mm);
            hint(
                ui,
                "Two pistons on one rod: A1/B1 drive the rear one, A2/B2 the front one. \
                 Both together push about twice as hard.",
            );
            c |= marks_editor(ui, marks, *stroke_mm, cx);
            c
        }
        ComponentKind::ValveDrive {
            bore_mm,
            stroke_mm,
            load_kg,
            marks,
            valve,
        } => {
            let mut c = number(ui, "Bore", bore_mm, 2.0..=500.0, " mm");
            c |= number(ui, "Stroke", stroke_mm, 1.0..=3000.0, " mm");
            c |= number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg");
            c |= marks_editor(ui, marks, *stroke_mm, cx);
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Mounted valve").strong());
            hint(
                ui,
                "Its ports 4 and 2 feed the drive inside; 1, 3 and 5 are outside.",
            );
            let mut edited = valve.clone();
            if valve_editor(ui, &mut edited, cx) {
                // The mounted valve has five ports: keep it a 5/2 or 5/3.
                if matches!(
                    edited.ways,
                    fluidcraft_model::Ways::W52 | fluidcraft_model::Ways::W53
                ) {
                    *valve = edited;
                    c = true;
                }
            }
            c
        }
        ComponentKind::MultiPositionCylinder {
            bore_mm,
            stroke1_mm,
            stroke2_mm,
            load_kg,
        } => {
            let mut c = number(ui, "Bore", bore_mm, 2.0..=500.0, " mm");
            c |= number(ui, "Stroke 1", stroke1_mm, 1.0..=3000.0, " mm");
            c |= number(ui, "Stroke 2", stroke2_mm, 1.0..=3000.0, " mm");
            c |= number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg");
            hint(
                ui,
                "A1/B1 drive the first cylinder, A2/B2 the second: four positions.",
            );
            c
        }
        ComponentKind::FluidicMuscle {
            diameter_mm,
            length_mm,
            load_kg,
        } => {
            let mut c = number(ui, "Diameter", diameter_mm, 5.0..=100.0, " mm");
            c |= number(ui, "Length", length_mm, 20.0..=10_000.0, " mm");
            c |= number(ui, "Hanging load", load_kg, 0.0..=10_000.0, " kg");
            hint(
                ui,
                "Contracts by up to a quarter of its length under pressure.",
            );
            c
        }
        ComponentKind::VacuumGenerator { max_vacuum_bar } => {
            let c = number(ui, "Rated vacuum", max_vacuum_bar, 0.05..=0.99, " bar");
            hint(
                ui,
                "Supply at 1 draws a vacuum at V (rated at 5 bar); air leaves at 3.",
            );
            c
        }
        ComponentKind::SuctionCup {
            diameter_mm,
            load_kg,
        } => {
            let mut c = number(ui, "Diameter", diameter_mm, 2.0..=500.0, " mm");
            c |= number(ui, "Workpiece", load_kg, 0.0..=10_000.0, " kg");
            hint(
                ui,
                "Click it while simulating to put the workpiece on or take it off.",
            );
            c
        }
        ComponentKind::VacuumSwitch {
            normally_closed,
            threshold_bar,
        } => {
            let mut c = crate::widgets::toggle(ui, normally_closed, "Normally closed").changed();
            c |= number(ui, "Switches at vacuum", threshold_bar, 0.01..=0.99, " bar");
            c
        }
        ComponentKind::Orifice {
            diameter_mm,
            nozzle,
        } => {
            let mut c = number(ui, "Diameter", diameter_mm, 0.05..=50.0, " mm");
            c |= crate::widgets::toggle(ui, nozzle, "Nozzle (rounded inlet)").changed();
            c
        }
        ComponentKind::ShutOffValve { open } => {
            let c = crate::widgets::toggle(ui, open, "Open at start").changed();
            hint(ui, "Click it while simulating to open or close it.");
            c
        }
        ComponentKind::DoubleFlowControl {
            opening_12_pct,
            opening_21_pct,
        } => {
            let mut c = slider_pct(ui, opening_12_pct, "1 → 2 opening %");
            c |= slider_pct(ui, opening_21_pct, "2 → 1 opening %");
            c
        }
        ComponentKind::PressureControlValve { set_bar, opening } => {
            let mut c = number(ui, "Set pressure", set_bar, 0.0..=16.0, " bar");
            c |= crate::widgets::toggle(ui, opening, "Opening (sequence) type").changed();
            hint(
                ui,
                if *opening {
                    "Opens 1 → 2 once port 1 exceeds the set pressure."
                } else {
                    "Closes once port 2 reaches the set pressure (does not vent)."
                },
            );
            c
        }
        ComponentKind::PowerUnit {
            flow_l_min,
            max_bar,
        } => {
            let mut c = number(ui, "Delivery", flow_l_min, 0.1..=5000.0, " l/min");
            c |= number(ui, "Relief setting", max_bar, 1.0..=700.0, " bar");
            hint(
                ui,
                "Pump, motor, relief valve and tank in one: pressure line P, return T.",
            );
            c
        }
        ComponentKind::HydraulicPump {
            flow_l_min,
            variable,
            displacement_pct,
            compensator_bar,
        } => {
            let c = pump_settings(ui, flow_l_min, *variable, displacement_pct, compensator_bar);
            hint(
                ui,
                if *compensator_bar > 0.0 {
                    "Variable pump that swivels back to no flow as the pressure reaches the \
                     compensator setting: holds pressure without a relief valve dumping oil."
                } else if *variable {
                    "Variable displacement, draws from the tank. Add a relief valve!"
                } else {
                    "Fixed displacement, draws from the tank. Add a relief valve!"
                },
            );
            c
        }
        ComponentKind::CounterbalanceValve {
            set_bar,
            pilot_ratio,
        } => {
            let mut c = number(ui, "Setting", set_bar, 1.0..=700.0, " bar");
            c |= number(ui, "Pilot ratio", pilot_ratio, 0.5..=20.0, " : 1");
            hint(
                ui,
                "Between the cylinder (1) and the directional valve (2). Holds a load that \
                 would run away; set it above the load pressure. Pilot X from the opposite \
                 line opens it when the cylinder is driven. Free flow 2 → 1.",
            );
            c
        }
        ComponentKind::PilotRelief { set_bar } => {
            let c = number(ui, "Setting", set_bar, 5.0..=700.0, " bar");
            hint(
                ui,
                "Relieves P to the tank. Vent port X: leave it open (plugged) to relieve at \
                 the setting; vent it to the tank to unload the pump; connect a small relief \
                 valve for a lower remote setting.",
            );
            c
        }
        ComponentKind::AirOilTank { volume_l } => {
            let c = number(ui, "Volume", volume_l, 0.01..=1000.0, " l");
            hint(
                ui,
                "Air-over-oil: compressed air on port 1 pushes oil out of port 2 at the same \
                 pressure. Gives an air-controlled drive the smooth, stiff feed of oil. \
                 Starts half full.",
            );
            c
        }
        ComponentKind::PressureIntensifier {
            ratio,
            air_bore_mm,
            stroke_mm,
        } => {
            let mut c = number(ui, "Ratio", ratio, 1.5..=50.0, " : 1");
            c |= number(ui, "Air piston", air_bore_mm, 10.0..=500.0, " mm");
            c |= number(ui, "Stroke", stroke_mm, 5.0..=1000.0, " mm");
            hint(
                ui,
                "Air on port 1 drives a piston; its plunger delivers oil on port 2 at the \
                 ratio times the air pressure, for as much oil as the stroke holds. \
                 Spring return.",
            );
            c
        }
        ComponentKind::Tank => {
            hint(ui, "Return to tank at atmospheric pressure.");
            false
        }
        ComponentKind::Accumulator {
            volume_l,
            precharge_bar,
        } => {
            let mut c = number(ui, "Volume", volume_l, 0.01..=1000.0, " l");
            c |= number(ui, "Gas precharge", precharge_bar, 1.0..=400.0, " bar");
            hint(
                ui,
                "Stores oil above the precharge pressure (isothermal gas).",
            );
            c
        }
        ComponentKind::FlowControlValve { flow_l_min, bypass } => {
            let mut c = number(ui, "Flow", flow_l_min, 0.01..=5000.0, " l/min");
            c |= crate::widgets::toggle(ui, bypass, "Check valve bypass (free 2 → 1)").changed();
            hint(
                ui,
                "Pressure compensated: holds the flow 1 → 2 whatever the load.",
            );
            c
        }
        ComponentKind::Conditioner { element } => {
            let mut changed = false;
            egui::ComboBox::from_id_salt("conditioning")
                .selected_text(element.label())
                .show_ui(ui, |ui| {
                    for e in fluidcraft_model::Conditioning::ALL {
                        changed |= ui.selectable_value(element, e, e.label()).changed();
                    }
                });
            hint(
                ui,
                "Air preparation; in the simulation a small flow resistance.",
            );
            changed
        }
        ComponentKind::Manifold { outlets } => {
            let c = ui
                .horizontal(|ui| {
                    ui.label("Outlets");
                    ui.add(egui::DragValue::new(outlets).range(2..=8)).changed()
                })
                .inner;
            hint(ui, "Unused outlets are plugged.");
            c
        }
        ComponentKind::TwoHandBlock { window_s } => {
            let c = number(ui, "Time window", window_s, 0.05..=10.0, " s");
            hint(
                ui,
                "Output 2 only while both 11 and 12 are on and came on within the window.",
            );
            c
        }
        ComponentKind::StepperModule { start } => {
            let c = crate::widgets::toggle(ui, start, "Start step (set at power-up)").changed();
            hint(
                ui,
                "Sets when Yn (previous step) and X (its condition) are on; reset by Zn \
                 (next step). While set, A carries P. Chain at least three steps in a ring.",
            );
            c
        }
        ComponentKind::CounterCoil { preset } => {
            let c = ui
                .horizontal(|ui| {
                    ui.label("Preset");
                    ui.add(egui::DragValue::new(preset).range(1..=9999))
                        .changed()
                })
                .inner;
            hint(
                ui,
                "Pulses on A1/A2 count; its contacts (relay contacts with its label) switch \
                 at the preset; a voltage on R1/R2 resets it.",
            );
            c
        }
        ComponentKind::PneumaticCounter { preset } => {
            let c = ui
                .horizontal(|ui| {
                    ui.label("Preset");
                    ui.add(egui::DragValue::new(preset).range(1..=9999))
                        .changed()
                })
                .inner;
            hint(ui, "Counts pulses at Z; A is on from the preset; Y resets.");
            c
        }
        ComponentKind::ProportionalValve {
            command_pct,
            flow_l_min,
        } => {
            let mut c = ui
                .add(egui::Slider::new(command_pct, -100.0..=100.0).text("Command %"))
                .changed();
            c |= number(ui, "Nominal flow", flow_l_min, 1.0..=50_000.0, " l/min");
            hint(
                ui,
                "+100 %: 1 → 4 and 2 → 3 fully open; -100 %: 1 → 2 and 4 → 5.",
            );
            c
        }
        ComponentKind::ProportionalRegulator { command_v } => {
            let c = ui
                .add(egui::Slider::new(command_v, 0.0..=10.0).text("Command V"))
                .changed();
            hint(ui, "0–10 V sets 0–10 bar at port 2.");
            c
        }
        ComponentKind::QuickExhaustValve => {
            hint(
                ui,
                "Supply passes 1 → 2; when 1 drops, 2 exhausts straight out of 3.",
            );
            false
        }
        ComponentKind::Silencer => {
            hint(
                ui,
                "Exhaust silencer: slightly restricts the flow to atmosphere.",
            );
            false
        }
        ComponentKind::Plug => {
            hint(ui, "Closes the port it is connected to.");
            false
        }
        ComponentKind::FlowMeter => {
            hint(
                ui,
                "Shows the flow from 1 to 2 while simulating (l/min, standard air).",
            );
            false
        }
        ComponentKind::SemiRotaryActuator {
            swing_deg,
            displacement_cm3,
            inertia_kgcm2,
        } => {
            let mut c = number(ui, "Swing", swing_deg, 10.0..=360.0, " °");
            c |= number(
                ui,
                "Displacement",
                displacement_cm3,
                0.1..=100_000.0,
                " cm³",
            );
            c |= number(ui, "Load inertia", inertia_kgcm2, 0.0..=1.0e7, " kg·cm²");
            c
        }
        ComponentKind::AirMotor {
            displacement_cm3,
            load_nm,
        } => {
            let mut c = number(
                ui,
                "Displacement",
                displacement_cm3,
                0.1..=100_000.0,
                " cm³/rev",
            );
            c |= number(ui, "Load torque", load_nm, 0.0..=100_000.0, " N·m");
            hint(
                ui,
                "Reversible: air in at A turns it one way, in at B the other.",
            );
            c
        }
        ComponentKind::SingleActingCylinder {
            bore_mm,
            rod_mm,
            stroke_mm,
            load_kg,
            spring_n,
            marks,
            options,
            spring_extends,
        } => {
            let mut c = number(ui, "Bore", bore_mm, 2.0..=500.0, " mm");
            let max_rod = (*bore_mm - 1.0).max(1.0);
            c |= number(ui, "Rod", rod_mm, 1.0..=max_rod, " mm");
            c |= number(ui, "Stroke", stroke_mm, 1.0..=3000.0, " mm");
            c |= number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg");
            c |= number(ui, "Spring force", spring_n, 0.0..=10_000.0, " N");
            c |= crate::widgets::toggle(ui, spring_extends, "Spring extends (air at B retracts)")
                .changed();
            c |= cylinder_options(ui, options, *stroke_mm);
            c |= marks_editor(ui, marks, *stroke_mm, cx);
            c
        }
        ComponentKind::DoubleActingCylinder {
            bore_mm,
            rod_mm,
            stroke_mm,
            load_kg,
            marks,
            options,
            through_rod,
            rodless,
        } => {
            let mut c = number(ui, "Bore", bore_mm, 2.0..=500.0, " mm");
            let max_rod = (*bore_mm - 1.0).max(1.0);
            c |= number(ui, "Rod", rod_mm, 1.0..=max_rod, " mm");
            c |= number(ui, "Stroke", stroke_mm, 1.0..=3000.0, " mm");
            c |= number(ui, "Moving load", load_kg, 0.0..=10_000.0, " kg");
            c |= crate::widgets::toggle(ui, through_rod, "Through rod (equal areas)").changed();
            c |= crate::widgets::toggle(ui, rodless, "Rodless (linear drive with carriage)")
                .changed();
            c |= cylinder_options(ui, options, *stroke_mm);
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
            ui.label("Joins any number of lines. Drop it on a line to split the line.");
            false
        }
        ComponentKind::Reservoir { volume_l } => {
            let c = number(ui, "Volume", volume_l, 0.001..=10_000.0, " l");
            ui.label(
                egui::RichText::new("Air flows through both ports; an unused port vents.")
                    .small()
                    .weak(),
            );
            c
        }
        ComponentKind::Tube {
            length_m,
            inner_diameter_mm,
        } => {
            let mut c = number(ui, "Length", length_m, 0.01..=1000.0, " m");
            c |= number(ui, "Inner diameter", inner_diameter_mm, 0.1..=100.0, " mm");
            ui.label(
                egui::RichText::new(
                    "Laminar resistance and volume along the line: long, thin tubes delay and \
                     smooth pressure changes.",
                )
                .small()
                .weak(),
            );
            c
        }
        ComponentKind::ElectricSupply => {
            ui.label("+24 V rail of the control circuit.");
            false
        }
        ComponentKind::ElectricGround => {
            ui.label("0 V rail of the control circuit.");
            false
        }
        ComponentKind::Contact {
            normally_closed,
            operation,
        } => {
            let mut changed =
                crate::widgets::toggle(ui, normally_closed, "Normally closed").changed();
            ui.horizontal(|ui| {
                ui.label("Operated by");
                egui::ComboBox::from_id_salt("contact_op")
                    .selected_text(operation.label())
                    .show_ui(ui, |ui| {
                        for choice in ContactOperation::choices() {
                            let same = std::mem::discriminant(&choice)
                                == std::mem::discriminant(operation);
                            if ui.selectable_label(same, choice.label()).clicked() && !same {
                                *operation = choice;
                                changed = true;
                            }
                        }
                    });
            });
            ui.horizontal(|ui| match operation {
                ContactOperation::Relay { label } => {
                    ui.label("Relay");
                    changed |= label_picker(ui, label, cx.relays, "relay");
                }
                ContactOperation::Limit { mark } => {
                    ui.label("Mark");
                    changed |= label_picker(ui, mark, cx.marks, "mark");
                }
                ContactOperation::Proximity { sensor, mark } => {
                    egui::ComboBox::from_id_salt("proximity_sensor")
                        .selected_text(sensor.label())
                        .show_ui(ui, |ui| {
                            for choice in fluidcraft_model::ProximitySensor::ALL {
                                if ui
                                    .selectable_label(*sensor == choice, choice.label())
                                    .clicked()
                                    && *sensor != choice
                                {
                                    *sensor = choice;
                                    changed = true;
                                }
                            }
                        });
                    ui.label("at mark");
                    changed |= label_picker(ui, mark, cx.marks, "mark");
                }
                ContactOperation::PushButton | ContactOperation::Latching => {}
            });
            changed
        }
        ComponentKind::PressureSwitch {
            normally_closed,
            threshold_bar,
        } => {
            let mut c = crate::widgets::toggle(ui, normally_closed, "Normally closed").changed();
            c |= number(ui, "Switching pressure", threshold_bar, 0.05..=16.0, " bar");
            c
        }
        ComponentKind::RelayCoil {
            on_delay_s,
            off_delay_s,
        } => {
            let mut c = number(ui, "On delay", on_delay_s, 0.0..=3600.0, " s");
            c |= number(ui, "Off delay", off_delay_s, 0.0..=3600.0, " s");
            ui.label(
                egui::RichText::new(format!(
                    "Contacts operated by relay {} follow this coil.",
                    cx.label
                ))
                .small()
                .weak(),
            );
            c
        }
        ComponentKind::SolenoidCoil => {
            ui.label(format!(
                "Valve actuators set to Solenoid {} follow this coil.",
                cx.label
            ));
            false
        }
        ComponentKind::Lamp => {
            ui.label("Lights while energized.");
            false
        }
    }
}

/// Delivery, displacement (variable pumps) and compensator setting of a hydraulic pump.
fn pump_settings(
    ui: &mut Ui,
    flow_l_min: &mut f64,
    variable: bool,
    displacement_pct: &mut f64,
    compensator_bar: &mut f64,
) -> bool {
    let mut c = number(ui, "Full delivery", flow_l_min, 0.1..=5000.0, " l/min");
    if variable {
        c |= slider_pct(ui, displacement_pct, "Displacement %");
    }
    if *compensator_bar > 0.0 {
        c |= number(ui, "Compensator", compensator_bar, 5.0..=700.0, " bar");
    }
    c
}

/// A library category's heading: a chevron, its name, and how many components it holds
/// while folded. Returns true when clicked.
fn category_header(ui: &mut Ui, name: &str, count: usize, folded: bool, theme: &Theme) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
    let painter = ui.painter_at(rect);
    if response.hovered() {
        painter.rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    // The chevron: pointing right when folded, down when open.
    let c = egui::pos2(rect.left() + 9.0, rect.center().y);
    let points = if folded {
        vec![
            c + vec2(-2.5, -4.5),
            c + vec2(3.5, 0.0),
            c + vec2(-2.5, 4.5),
        ]
    } else {
        vec![
            c + vec2(-4.5, -2.5),
            c + vec2(4.5, -2.5),
            c + vec2(0.0, 3.5),
        ]
    };
    painter.add(egui::Shape::convex_polygon(
        points,
        theme.text_dim,
        egui::Stroke::NONE,
    ));
    painter.text(
        egui::pos2(rect.left() + 20.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        name,
        egui::FontId::proportional(13.0),
        theme.text,
    );
    if folded {
        painter.text(
            egui::pos2(rect.right() - 6.0, rect.center().y),
            egui::Align2::RIGHT_CENTER,
            count.to_string(),
            egui::FontId::proportional(11.5),
            theme.text_dim,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

#[cfg(test)]
mod search_tests {
    use super::library_matches;
    use fluidcraft_model::ComponentKind;

    #[test]
    fn search_matches_every_word_in_name_category_or_kind() {
        let lib = ComponentKind::library();
        let names = |q: &str| -> Vec<&str> {
            lib.iter()
                .filter(|e| library_matches(e, q))
                .map(|e| e.name)
                .collect()
        };
        assert_eq!(names("").len(), lib.len(), "empty matches everything");
        assert_eq!(names("   ").len(), lib.len());
        let prox = names("PROXIMITY optical");
        assert_eq!(prox, vec!["Proximity sensor (optical)"]);
        // By category: every analog component.
        assert!(names("analog").contains(&"PID controller"));
        assert!(names("no such thing").is_empty());
    }

    #[test]
    fn the_electrical_tab_holds_the_shared_control_parts() {
        use super::library_view;
        use fluidcraft_model::Medium;
        use fluidcraft_model::component::is_control_category;
        for medium in [Medium::Pneumatic, Medium::Hydraulic] {
            let fluid = library_view(medium, false, "");
            assert!(!fluid.is_empty());
            assert!(fluid.iter().all(|e| !is_control_category(e.category)));
            let control = library_view(medium, true, "");
            assert!(control.iter().all(|e| is_control_category(e.category)));
            assert!(control.iter().any(|e| e.name == "Relay"));
            assert!(control.iter().any(|e| e.name == "PID controller"));
            // A search finds parts on the other tabs too.
            assert!(
                library_view(medium, false, "relay")
                    .iter()
                    .any(|e| e.name == "Relay")
            );
            assert!(
                library_view(medium, true, "pump")
                    .iter()
                    .any(|e| e.name == "Hydraulic pump")
            );
        }
        let names = |m| -> Vec<_> { library_view(m, true, "").iter().map(|e| e.name).collect() };
        assert_eq!(names(Medium::Pneumatic), names(Medium::Hydraulic));
        // Control categories fold once for both media.
        assert_eq!(
            super::category_key(Medium::Pneumatic, "Electrical"),
            super::category_key(Medium::Hydraulic, "Electrical")
        );
        assert_ne!(
            super::category_key(Medium::Pneumatic, "Supply"),
            super::category_key(Medium::Hydraulic, "Supply")
        );
    }
}
