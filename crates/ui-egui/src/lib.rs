//! FluidCraft's egui front end: component library, circuit sheet, properties and the live
//! simulation view. File dialogs are left to the host app through [`FileAction`], so this
//! crate also builds for the web.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
#![forbid(unsafe_code)]

mod canvas;
mod diagram;
mod edit;
pub mod examples;
mod panels;
mod routing;
mod symbols;
mod theme;
mod view;

use egui::{Key, KeyboardShortcut, Modifiers};
use fluidcraft_model::{Command, ComponentId, ComponentKind, Document, Editor, LineId, Point};
use fluidcraft_sim::Simulation;

pub use theme::Theme;
use view::View;

/// Something the host has to do because it owns files and windows.
#[derive(Debug, PartialEq)]
pub enum FileAction {
    Open,
    /// Save `json`; `ask_path` when the user chose "Save as" or there is no path yet.
    Save {
        json: String,
        ask_path: bool,
    },
    /// Save some other text (the state diagram as CSV) under a suggested name.
    Export {
        file_name: String,
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Selection {
    None,
    Component(ComponentId),
    Line(LineId),
    /// Two or more components.
    Many(Vec<ComponentId>),
}

pub(crate) struct SimState {
    pub sim: Simulation,
    pub paused: bool,
    pub speed: f64,
}

pub(crate) enum Drag {
    None,
    /// Moving the selected components by `delta` (snapped to the grid).
    Move {
        ids: Vec<ComponentId>,
        start: Point,
        delta: Point,
    },
    Wire {
        from: fluidcraft_model::PortRef,
    },
    Pan,
    /// Rubber-band selection between two screen points.
    Box {
        start: egui::Pos2,
        now: egui::Pos2,
        add: bool,
    },
    /// Moving one segment of a line sideways.
    Segment {
        line: LineId,
        index: usize,
        route: Vec<Point>,
        to: Point,
    },
}

pub struct FluidApp {
    pub(crate) editor: Editor,
    pub(crate) sim: Option<SimState>,
    pub(crate) view: View,
    pub(crate) selection: Selection,
    pub(crate) drag: Drag,
    pub(crate) placing: Option<ComponentKind>,
    /// Valve whose manual actuator is held, and whether on its left side.
    pub(crate) pressed: Option<(ComponentId, bool)>,
    pub(crate) status: String,
    pub(crate) doc_name: Option<String>,
    saved_revision: u64,
    pub(crate) fit_pending: bool,
    pub(crate) show_port_numbers: bool,
    pub(crate) show_diagram: bool,
    /// Seconds of history shown in the diagram.
    pub(crate) diagram_window: f32,
    /// State diagram rows the user switched on or off (others use the default).
    pub(crate) diagram_rows: std::collections::HashMap<ComponentId, bool>,
    /// A file action raised outside the menu (diagram export), returned from [`Self::ui`].
    pub(crate) pending_action: Option<FileAction>,
    /// The diagram of the last run, kept after the simulation stops.
    pub(crate) last_history: Option<fluidcraft_sim::History>,
    pub(crate) clipboard: Option<fluidcraft_model::Clip>,
    /// Sheet position of the pointer the last time it was over the sheet.
    pub(crate) pointer_sheet: Option<Point>,
    /// Which library the palette shows. Follows the circuit's medium when one is loaded;
    /// either can be used in any circuit (air and oil meet at converters).
    pub(crate) library_medium: fluidcraft_model::Medium,
}

impl Default for FluidApp {
    fn default() -> Self {
        Self::new()
    }
}

impl FluidApp {
    pub fn new() -> Self {
        Self {
            editor: Editor::new(
                examples::all()
                    .into_iter()
                    .next()
                    .map(|(_, d)| d)
                    .unwrap_or_default(),
            ),
            sim: None,
            view: View::default(),
            selection: Selection::None,
            drag: Drag::None,
            placing: None,
            pressed: None,
            status: "Ready. Pick a component in the library, or press F5 to simulate.".into(),
            doc_name: None,
            saved_revision: 0,
            fit_pending: true,
            show_port_numbers: true,
            show_diagram: true,
            diagram_window: 10.0,
            diagram_rows: std::collections::HashMap::new(),
            pending_action: None,
            last_history: None,
            clipboard: None,
            pointer_sheet: None,
            library_medium: fluidcraft_model::Medium::Pneumatic,
        }
    }

    /// Window title for the host.
    pub fn title(&self) -> String {
        let name = self.doc_name.as_deref().unwrap_or("Untitled");
        let dirty = if self.is_dirty() { " •" } else { "" };
        format!("{name}{dirty} — FluidCraft")
    }

    /// Changes on every edit, undo, redo or load; hosts use it to autosave.
    pub fn revision(&self) -> u64 {
        self.editor.revision
    }

    /// The circuit as file text, or `None` if it cannot be serialised.
    pub fn circuit_json(&self) -> Option<String> {
        self.editor.doc.to_json().ok()
    }

    pub fn doc_name(&self) -> Option<&str> {
        self.doc_name.as_deref()
    }

    pub fn is_dirty(&self) -> bool {
        self.editor.revision != self.saved_revision
    }

    /// Load a circuit file's text. On error the current circuit stays open.
    pub fn open_document(&mut self, text: &str, name: String) -> Result<(), String> {
        let doc = Document::from_json(text).map_err(|e| e.to_string())?;
        self.load(doc, Some(name));
        Ok(())
    }

    pub(crate) fn load(&mut self, doc: Document, name: Option<String>) {
        self.stop_simulation();
        self.library_medium = doc.medium;
        self.editor.replace(doc);
        self.last_history = None;
        self.saved_revision = self.editor.revision;
        self.selection = Selection::None;
        self.doc_name = name;
        self.fit_pending = true;
        self.status = "Circuit loaded.".into();
    }

    pub fn mark_saved(&mut self, name: String) {
        self.saved_revision = self.editor.revision;
        self.status = format!("Saved {name}.");
        self.doc_name = Some(name);
    }

    pub fn set_status(&mut self, s: impl Into<String>) {
        self.status = s.into();
    }

    pub(crate) fn run(&mut self, cmd: Command) {
        if self.sim.is_some() {
            self.status = "Stop the simulation to edit the circuit.".into();
            return;
        }
        if let Err(e) = self.editor.execute(cmd) {
            self.status = format!("Not done: {e}.");
        }
    }

    pub(crate) fn start_simulation(&mut self) {
        self.placing = None;
        self.drag = Drag::None;
        let sim = Simulation::new(&self.editor.doc);
        let conflicts: Vec<String> = sim
            .media()
            .conflicts
            .iter()
            .filter_map(|id| self.editor.doc.component(*id))
            .map(|c| {
                if c.label.is_empty() {
                    c.kind.display_name().to_string()
                } else {
                    c.label.clone()
                }
            })
            .collect();
        self.status = if conflicts.is_empty() {
            "Simulating. Click pushbuttons and levers to operate valves.".into()
        } else {
            format!(
                "Air and oil meet without a converter (treated as oil): {}. \
                 Join them through an air-oil tank or intensifier.",
                conflicts.join(", ")
            )
        };
        self.sim = Some(SimState {
            sim,
            paused: false,
            speed: 1.0,
        });
    }

    pub(crate) fn stop_simulation(&mut self) {
        if let Some(s) = self.sim.take() {
            self.last_history = Some(s.sim.history().clone());
            self.status = "Simulation stopped.".into();
        }
        self.pressed = None;
    }

    fn save_action(&mut self, ask_path: bool) -> Option<FileAction> {
        match self.editor.doc.to_json() {
            Ok(json) => Some(FileAction::Save {
                json,
                ask_path: ask_path || self.doc_name.is_none(),
            }),
            Err(e) => {
                self.status = format!("Cannot save: {e}.");
                None
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) -> Option<FileAction> {
        let cmd = |k| KeyboardShortcut::new(Modifiers::COMMAND, k);
        let cmd_shift = |k| KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, k);
        let text_focus = ctx.memory(|m| m.focused().is_some());
        let (save, open) = ctx.input_mut(|i| {
            let save = if i.consume_shortcut(&cmd_shift(Key::S)) {
                Some(true)
            } else if i.consume_shortcut(&cmd(Key::S)) {
                Some(false)
            } else {
                None
            };
            (save, i.consume_shortcut(&cmd(Key::O)))
        });
        if open {
            return Some(FileAction::Open);
        }
        if let Some(ask) = save {
            return self.save_action(ask);
        }
        if !text_focus && self.sim.is_none() {
            self.clipboard_shortcuts(ctx);
        }
        let (undo, redo, f5, space, del, rot, esc) = ctx.input_mut(|i| {
            (
                i.consume_shortcut(&cmd(Key::Z)),
                i.consume_shortcut(&cmd_shift(Key::Z)) || i.consume_shortcut(&cmd(Key::Y)),
                i.consume_key(Modifiers::NONE, Key::F5),
                !text_focus && i.consume_key(Modifiers::NONE, Key::Space),
                !text_focus
                    && (i.consume_key(Modifiers::NONE, Key::Delete)
                        || i.consume_key(Modifiers::NONE, Key::Backspace)),
                !text_focus && i.consume_key(Modifiers::NONE, Key::R),
                i.consume_key(Modifiers::NONE, Key::Escape),
            )
        });
        if undo {
            self.undo();
        }
        if redo {
            self.redo();
        }
        if f5 {
            self.toggle_simulation();
        }
        if space {
            self.toggle_pause();
        }
        if del {
            self.delete_selection();
        }
        if rot {
            self.rotate_selection();
        }
        if esc {
            self.placing = None;
            self.drag = Drag::None;
            self.selection = Selection::None;
        }
        None
    }

    /// Ctrl+C / X / V arrive as clipboard events (the system clipboard is involved);
    /// Ctrl+D and Ctrl+A are plain shortcuts.
    fn clipboard_shortcuts(&mut self, ctx: &egui::Context) {
        let cmd = |k| KeyboardShortcut::new(Modifiers::COMMAND, k);
        let (events, duplicate, all) = ctx.input_mut(|i| {
            (
                i.events.clone(),
                i.consume_shortcut(&cmd(Key::D)),
                i.consume_shortcut(&cmd(Key::A)),
            )
        });
        for e in events {
            match e {
                egui::Event::Copy => {
                    if let Some(text) = self.copy_selection() {
                        ctx.copy_text(text);
                    }
                }
                egui::Event::Cut => {
                    if let Some(text) = self.copy_selection() {
                        ctx.copy_text(text);
                        self.delete_selection();
                    }
                }
                egui::Event::Paste(text) => {
                    // Text from outside FluidCraft is ignored; fall back to our own clipboard.
                    match fluidcraft_model::Clip::from_text(&text)
                        .or_else(|| self.clipboard.clone())
                    {
                        Some(clip) => self.paste(clip, true),
                        None => self.status = "Nothing to paste.".into(),
                    }
                }
                _ => {}
            }
        }
        if duplicate {
            self.duplicate_selection();
        }
        if all {
            self.select_all();
        }
    }

    pub(crate) fn toggle_pause(&mut self) {
        if let Some(s) = &mut self.sim {
            s.paused = !s.paused;
            self.status = if s.paused {
                "Paused: click a valve's box to switch it; adjust settings in Properties.".into()
            } else {
                "Simulating.".into()
            };
        }
    }

    pub(crate) fn toggle_simulation(&mut self) {
        if self.sim.is_some() {
            self.stop_simulation();
        } else {
            self.start_simulation();
        }
    }

    pub(crate) fn undo(&mut self) {
        if self.sim.is_some() {
            return;
        }
        if self.editor.undo().is_err() {
            self.status = "Nothing to undo.".into();
        }
        self.selection = Selection::None;
    }

    pub(crate) fn redo(&mut self) {
        if self.sim.is_some() {
            return;
        }
        if self.editor.redo().is_err() {
            self.status = "Nothing to redo.".into();
        }
        self.selection = Selection::None;
    }

    pub(crate) fn new_circuit(&mut self, medium: fluidcraft_model::Medium) {
        self.load(Document::new(medium), None);
        self.status = format!("New {} circuit.", medium.label().to_lowercase());
    }

    /// Draw the whole application for one frame.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<FileAction> {
        let theme = Theme::new(ui.visuals().dark_mode);
        let ctx = ui.ctx().clone();
        let mut action = self.shortcuts(&ctx);
        egui::Panel::top("menu").show(ui, |ui| {
            if let Some(a) = self.menu_bar(ui) {
                action = Some(a);
            }
        });
        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui, &theme));
        if self.show_diagram && (self.sim.is_some() || self.last_history.is_some()) {
            egui::Panel::bottom("diagram")
                .resizable(true)
                .default_size(170.0)
                .min_size(80.0)
                .show(ui, |ui| self.diagram(ui, &theme));
        }
        egui::Panel::left("library")
            .default_size(220.0)
            .show(ui, |ui| self.library(ui, &theme));
        egui::Panel::right("properties")
            .default_size(250.0)
            .show(ui, |ui| self.properties(ui));
        let selection = self.selection.clone();
        egui::CentralPanel::no_frame().show(ui, |ui| self.canvas(ui, &theme));
        if self.selection != selection {
            // The panels were drawn before the sheet changed the selection this frame.
            ctx.request_repaint();
        }
        if action.is_none() {
            action = self.pending_action.take();
        }
        if let Some(s) = &mut self.sim {
            if !s.paused {
                let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.05) as f64;
                s.sim.advance(dt * s.speed);
            }
            ctx.request_repaint();
        }
        action
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) -> Option<FileAction> {
        let mut action = None;
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("New pneumatic circuit").clicked() {
                    self.new_circuit(fluidcraft_model::Medium::Pneumatic);
                    ui.close();
                }
                if ui.button("New hydraulic circuit").clicked() {
                    self.new_circuit(fluidcraft_model::Medium::Hydraulic);
                    ui.close();
                }
                if ui.button("Open…  Ctrl+O").clicked() {
                    action = Some(FileAction::Open);
                    ui.close();
                }
                if ui.button("Save  Ctrl+S").clicked() {
                    action = self.save_action(false);
                    ui.close();
                }
                if ui.button("Save as…  Ctrl+Shift+S").clicked() {
                    action = self.save_action(true);
                    ui.close();
                }
                ui.separator();
                ui.menu_button("Examples", |ui| {
                    for (name, doc) in examples::all() {
                        if ui.button(name).clicked() {
                            self.load(doc, Some(name.to_string()));
                            ui.close();
                        }
                    }
                });
            });
            ui.menu_button("Edit", |ui| {
                let editing = self.sim.is_none();
                if ui
                    .add_enabled(
                        editing && self.editor.can_undo(),
                        egui::Button::new("Undo  Ctrl+Z"),
                    )
                    .clicked()
                {
                    self.undo();
                    ui.close();
                }
                if ui
                    .add_enabled(
                        editing && self.editor.can_redo(),
                        egui::Button::new("Redo  Ctrl+Y"),
                    )
                    .clicked()
                {
                    self.redo();
                    ui.close();
                }
                ui.separator();
                let comps = !self.selected_components().is_empty();
                let has_sel = self.selection != Selection::None;
                if ui
                    .add_enabled(editing && comps, egui::Button::new("Cut  Ctrl+X"))
                    .clicked()
                {
                    if let Some(text) = self.copy_selection() {
                        ui.ctx().copy_text(text);
                        self.delete_selection();
                    }
                    ui.close();
                }
                if ui
                    .add_enabled(comps, egui::Button::new("Copy  Ctrl+C"))
                    .clicked()
                {
                    if let Some(text) = self.copy_selection() {
                        ui.ctx().copy_text(text);
                    }
                    ui.close();
                }
                if ui
                    .add_enabled(
                        editing && self.clipboard.is_some(),
                        egui::Button::new("Paste  Ctrl+V"),
                    )
                    .clicked()
                {
                    if let Some(clip) = self.clipboard.clone() {
                        self.paste(clip, false);
                    }
                    ui.close();
                }
                if ui
                    .add_enabled(editing && comps, egui::Button::new("Duplicate  Ctrl+D"))
                    .clicked()
                {
                    self.duplicate_selection();
                    ui.close();
                }
                ui.separator();
                if ui
                    .add_enabled(editing, egui::Button::new("Select all  Ctrl+A"))
                    .clicked()
                {
                    self.select_all();
                    ui.close();
                }
                if ui
                    .add_enabled(editing && has_sel, egui::Button::new("Delete  Del"))
                    .clicked()
                {
                    self.delete_selection();
                    ui.close();
                }
                if ui
                    .add_enabled(editing && comps, egui::Button::new("Rotate  R"))
                    .clicked()
                {
                    self.rotate_selection();
                    ui.close();
                }
            });
            ui.menu_button("View", |ui| {
                if ui.button("Fit circuit").clicked() {
                    self.fit_pending = true;
                    ui.close();
                }
                ui.checkbox(&mut self.show_port_numbers, "Port numbers");
                ui.checkbox(&mut self.show_diagram, "State diagram");
            });
            ui.menu_button("Simulation", |ui| {
                let label = if self.sim.is_some() {
                    "Stop  F5"
                } else {
                    "Start  F5"
                };
                if ui.button(label).clicked() {
                    self.toggle_simulation();
                    ui.close();
                }
            });
        });
        action
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let running = self.sim.is_some();
            if ui
                .add_enabled(!running, egui::Button::new("▶ Start"))
                .on_hover_text("Start the simulation (F5)")
                .clicked()
            {
                self.start_simulation();
            }
            let paused = self.sim.as_ref().is_some_and(|s| s.paused);
            if ui
                .add_enabled(
                    running,
                    egui::Button::new(if paused { "▶ Resume" } else { "⏸ Pause" }),
                )
                .on_hover_text("Pause or resume (Space)")
                .clicked()
            {
                self.toggle_pause();
            }
            if ui
                .add_enabled(paused, egui::Button::new("⏭ Step"))
                .on_hover_text("Advance 10 ms while paused")
                .clicked()
                && let Some(s) = &mut self.sim
            {
                s.sim.advance(0.01);
            }
            if ui
                .add_enabled(running, egui::Button::new("■ Stop"))
                .on_hover_text("Stop and return to editing (F5)")
                .clicked()
            {
                self.stop_simulation();
            }
            if ui
                .add_enabled(running, egui::Button::new("⟲ Reset"))
                .on_hover_text("Restart the simulation from rest")
                .clicked()
            {
                self.start_simulation();
            }
            if let Some(s) = &mut self.sim {
                ui.separator();
                ui.label("Speed");
                ui.add(
                    egui::Slider::new(&mut s.speed, 0.02..=1.0)
                        .logarithmic(true)
                        .custom_formatter(|v, _| format!("{:.0} %", v * 100.0)),
                );
            }
            ui.separator();
            let editing = !running;
            if ui
                .add_enabled(editing && self.editor.can_undo(), egui::Button::new("Undo"))
                .on_hover_text("Undo")
                .clicked()
            {
                self.undo();
            }
            if ui
                .add_enabled(editing && self.editor.can_redo(), egui::Button::new("Redo"))
                .on_hover_text("Redo")
                .clicked()
            {
                self.redo();
            }
            if ui
                .add_enabled(
                    editing && !self.selected_components().is_empty(),
                    egui::Button::new("⟳ Rotate"),
                )
                .clicked()
            {
                self.rotate_selection();
            }
            if ui
                .add_enabled(
                    editing && self.selection != Selection::None,
                    egui::Button::new("🗑 Delete"),
                )
                .clicked()
            {
                self.delete_selection();
            }
            if ui
                .button("⛶ Fit")
                .on_hover_text("Fit the circuit in the window")
                .clicked()
            {
                self.fit_pending = true;
            }
        });
    }

    fn status_bar(&self, ui: &mut egui::Ui, theme: &Theme) {
        ui.horizontal(|ui| {
            match &self.sim {
                Some(s) => {
                    let state = if s.paused { "Paused" } else { "Running" };
                    ui.label(format!("{state} · t = {:.2} s", s.sim.time()));
                    if s.sim.short_circuit() {
                        ui.colored_label(
                            theme.warn,
                            "Short circuit: +24 V is connected straight to 0 V",
                        );
                    }
                    let leak = s.sim.leak_l_per_min();
                    if leak > 0.5 {
                        ui.colored_label(
                            theme.warn,
                            if s.sim.is_hydraulic() {
                                format!("Oil escaping from open ports: {leak:.1} l/min")
                            } else {
                                format!("Air escaping from open ports: {leak:.0} l/min")
                            },
                        );
                    }
                }
                None => {
                    ui.label("Editing");
                }
            }
            ui.separator();
            ui.label(&self.status);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(format!("{:.0} %", self.view.zoom * 100.0));
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_all_duplicate_undo_and_delete_many() {
        let mut app = FluidApp::new();
        let n = app.editor.doc.components.len();
        let lines = app.editor.doc.lines.len();
        assert!(n >= 3);
        app.select_all();
        assert_eq!(app.selected_components().len(), n);
        app.duplicate_selection();
        assert_eq!(app.editor.doc.components.len(), 2 * n);
        assert_eq!(
            app.editor.doc.lines.len(),
            2 * lines,
            "lines are copied too"
        );
        let copies = app.selected_components();
        assert_eq!(copies.len(), n, "the copies become the selection");
        assert!(
            copies
                .iter()
                .all(|id| app.editor.doc.component(*id).is_some())
        );
        app.undo();
        assert_eq!(
            app.editor.doc.components.len(),
            n,
            "duplicate is one undo step"
        );
        app.select_all();
        app.delete_selection();
        assert!(app.editor.doc.components.is_empty());
        assert!(app.editor.doc.lines.is_empty());
        app.undo();
        assert_eq!(
            app.editor.doc.components.len(),
            n,
            "delete is one undo step"
        );
        // Shift-click toggling.
        let first = app.editor.doc.components[0].id;
        let second = app.editor.doc.components[1].id;
        app.selection = Selection::Component(first);
        app.toggle_selected(second);
        assert_eq!(app.selected_components().len(), 2);
        app.toggle_selected(first);
        assert_eq!(app.selection, Selection::Component(second));
    }

    #[test]
    fn reciprocation_example_cycles_once_started() {
        let (_, doc) = examples::all()
            .into_iter()
            .find(|(n, _)| *n == "Automatic reciprocation")
            .unwrap();
        let start = doc
            .components
            .iter()
            .find(|c| c.label == "Start")
            .unwrap()
            .id;
        let cyl = doc
            .components
            .iter()
            .find(|c| c.kind.cylinder_marks().is_some())
            .unwrap()
            .id;
        let mut sim = Simulation::new(&doc);
        sim.advance(0.5);
        sim.set_pressed(start, true, true);
        sim.set_pressed(start, true, false);
        let (mut strokes, mut out) = (0, false);
        for _ in 0..1600 {
            sim.advance(0.005);
            if let fluidcraft_sim::PartView::Cylinder { position, .. } = sim.view(cyl) {
                if !out && position >= 1.0 {
                    out = true;
                    strokes += 1;
                } else if out && position <= 0.0 {
                    out = false;
                }
            }
        }
        assert!(strokes >= 2, "{strokes} strokes in 8 s");
    }

    fn example(name: &str) -> Document {
        examples::all()
            .into_iter()
            .find(|(n, _)| *n == name)
            .map(|(_, d)| d)
            .unwrap()
    }

    fn by_label(doc: &Document, label: &str) -> ComponentId {
        doc.components.iter().find(|c| c.label == label).unwrap().id
    }

    fn cylinder_position(sim: &Simulation, doc: &Document) -> f64 {
        let id = doc
            .components
            .iter()
            .find(|c| c.kind.cylinder_marks().is_some())
            .unwrap()
            .id;
        match sim.view(id) {
            fluidcraft_sim::PartView::Cylinder { position, .. } => position,
            _ => panic!(),
        }
    }

    fn run(sim: &mut Simulation, seconds: f64) {
        for _ in 0..(seconds / 0.05).round() as usize {
            sim.advance(0.05);
        }
    }

    #[test]
    fn electro_pneumatic_example_starts_and_stops() {
        let doc = example("Electro-pneumatic start / stop");
        assert_eq!(doc.lines.len(), 14);
        let mut sim = Simulation::new(&doc);
        let (start, stop) = (by_label(&doc, "S1"), by_label(&doc, "S2"));
        run(&mut sim, 0.3);
        assert_eq!(cylinder_position(&sim, &doc), 0.0);
        sim.set_pressed(start, true, true);
        run(&mut sim, 0.1);
        sim.set_pressed(start, true, false);
        run(&mut sim, 1.0);
        assert_eq!(cylinder_position(&sim, &doc), 1.0, "extends and stays out");
        sim.set_pressed(stop, true, true);
        run(&mut sim, 0.1);
        sim.set_pressed(stop, true, false);
        run(&mut sim, 1.0);
        assert_eq!(cylinder_position(&sim, &doc), 0.0, "stop retracts it");
    }

    #[test]
    fn reservoir_example_extends_only_after_a_delay() {
        let doc = example("Time delay with a reservoir");
        let mut sim = Simulation::new(&doc);
        let start = by_label(&doc, "Start");
        run(&mut sim, 0.3);
        sim.set_pressed(start, true, true);
        sim.set_pressed(start, true, false);
        run(&mut sim, 0.3);
        assert_eq!(cylinder_position(&sim, &doc), 0.0, "still waiting");
        let mut t = 0.3;
        while cylinder_position(&sim, &doc) < 1.0 && t < 20.0 {
            run(&mut sim, 0.1);
            t += 0.1;
        }
        assert!(t > 0.6 && t < 20.0, "extends after {t:.1} s");
    }

    #[test]
    fn hydraulic_example_extends_at_pump_speed() {
        let doc = example("Hydraulic cylinder");
        assert_eq!(doc.medium, fluidcraft_model::Medium::Hydraulic);
        let valve = doc
            .components
            .iter()
            .find(|c| matches!(c.kind, ComponentKind::Valve(_)))
            .unwrap()
            .id;
        let mut sim = Simulation::new(&doc);
        run(&mut sim, 0.3);
        sim.set_pressed(valve, true, true);
        let mut t = 0.0;
        while cylinder_position(&sim, &doc) < 1.0 && t < 5.0 {
            run(&mut sim, 0.05);
            t += 0.05;
        }
        // 200 mm at 10 l/min into a 40 mm bore: about 1.5 s.
        assert!(t > 1.2 && t < 2.0, "{t:.2} s");
    }

    fn first_valve(doc: &Document) -> ComponentId {
        doc.components
            .iter()
            .find(|c| matches!(c.kind, ComponentKind::Valve(_)))
            .unwrap()
            .id
    }

    fn time_to_end(sim: &mut Simulation, doc: &Document, limit: f64) -> f64 {
        let mut t = 0.0;
        while cylinder_position(sim, doc) < 1.0 && t < limit {
            run(sim, 0.05);
            t += 0.05;
        }
        t
    }

    #[test]
    fn air_over_oil_and_intensifier_examples_work() {
        let doc = example("Air-over-oil feed");
        assert!(doc.media().is_mixed());
        let mut sim = Simulation::new(&doc);
        let valve = first_valve(&doc);
        run(&mut sim, 0.3);
        sim.set_pressed(valve, true, true);
        sim.set_pressed(valve, true, false);
        let t = time_to_end(&mut sim, &doc, 10.0);
        assert!(t > 0.3 && t < 10.0, "air-over-oil extends in {t:.2} s");

        let doc = example("Pressure intensifier");
        let mut sim = Simulation::new(&doc);
        run(&mut sim, 0.3);
        sim.set_pressed(first_valve(&doc), true, true);
        run(&mut sim, 2.0);
        let oil = match sim.view(by_label(&doc, "Oil")) {
            fluidcraft_sim::PartView::Gauge { bar } => bar,
            other => panic!("{other:?}"),
        };
        assert!(oil > 50.0, "intensified to {oil:.1} bar");
    }

    #[test]
    fn regenerative_and_counterbalance_examples_work() {
        let doc = example("Regenerative circuit");
        let mut sim = Simulation::new(&doc);
        run(&mut sim, 0.3);
        sim.set_pressed(first_valve(&doc), true, true);
        sim.set_pressed(first_valve(&doc), true, false);
        // 400 mm at 10 l/min over a 22 mm rod: about 0.9 s.
        let t = time_to_end(&mut sim, &doc, 5.0);
        assert!(t > 0.6 && t < 1.3, "regenerative stroke {t:.2} s");

        let doc = example("Counterbalance valve");
        let mut sim = Simulation::new(&doc);
        run(&mut sim, 1.0);
        assert!(cylinder_position(&sim, &doc) < 0.02, "the load is held");
        sim.set_pressed(first_valve(&doc), true, true);
        let t = time_to_end(&mut sim, &doc, 5.0);
        assert!(t > 1.2 && t < 2.2, "lowered at pump speed: {t:.2} s");
    }

    #[test]
    fn every_example_is_valid_and_simulates() {
        for (name, doc) in examples::all() {
            let text = doc.to_json().unwrap();
            let again = Document::from_json(&text).unwrap();
            assert_eq!(again, doc, "{name}");
            let mut sim = Simulation::new(&doc);
            sim.advance(0.1);
            // The overview is a parts sheet: nothing is connected, the supply blows off.
            assert!(
                name == "Component overview" || sim.leak_l_per_min() < 1.0,
                "{name} leaks {} l/min at rest",
                sim.leak_l_per_min()
            );
        }
    }
}
