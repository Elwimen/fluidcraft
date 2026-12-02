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

mod agent;
mod assistant;
mod autotune;
mod canvas;
mod chrome;
mod diagram;
mod edit;
mod glyphs;
mod library_place;
mod line_tool;
mod markdown;
mod pdf;
mod print;
mod properties_place;
mod tool_window;
mod widgets;
pub use fluidcraft_model::examples;
mod autoroute;
mod icons;
mod panels;
mod prefs;
mod routing;
mod symbols;
mod theme;
mod view;

use egui::{Key, KeyboardShortcut, Modifiers};
use fluidcraft_model::{Command, ComponentId, ComponentKind, Document, Editor, LineId, Point};
use fluidcraft_sim::Simulation;

pub use assistant::Keychain;
pub use prefs::PREFS_KEY;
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
    /// Save the printout as a PDF file (ask where).
    SavePdf {
        file_name: String,
        bytes: Vec<u8>,
    },
    /// Print the printout: to `printer` (`None`: the default) where the host can print,
    /// otherwise open the PDF for the user to print.
    PrintPdf {
        file_name: String,
        bytes: Vec<u8>,
        printer: Option<String>,
        copies: u32,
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
    /// The Line tool is on, and the line it is drawing.
    pub(crate) line_tool: bool,
    pub(crate) line_draft: line_tool::LineDraft,
    /// The Junction tool is on: every click places a junction (on a line: splits it).
    pub(crate) junction_tool: bool,
    /// Valve whose manual actuator is held, and whether on its left side.
    pub(crate) pressed: Option<(ComponentId, bool)>,
    pub(crate) status: String,
    pub(crate) doc_name: Option<String>,
    saved_revision: u64,
    pub(crate) fit_pending: bool,
    pub(crate) show_port_numbers: bool,
    /// Current-path numbers and contact tables on the ladder diagram.
    pub(crate) show_current_paths: bool,
    pub(crate) show_diagram: bool,
    /// Where the state diagram is: docked, floating or a window of its own.
    pub(crate) diagram_place: diagram::DiagramPlace,
    /// Seconds of history shown in the diagram.
    pub(crate) diagram_window: f32,
    /// State diagram rows the user switched on or off (others use the default).
    pub(crate) diagram_rows: std::collections::HashMap<ComponentId, bool>,
    /// Rows of the state diagram dragged to another height.
    pub(crate) diagram_heights: std::collections::HashMap<ComponentId, f32>,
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
    /// The library shows its third tab: the 24 V and analog parts, shared by both media
    /// (their fluid-reading defaults follow `library_medium`).
    pub(crate) library_electrical: bool,
    /// The tuning rule the next PID autotune uses.
    pub(crate) autotune_rule: fluidcraft_sim::TuningRule,
    /// The ribbon tab shown.
    pub(crate) ribbon_tab: chrome::Tab,
    /// The bar or ribbon menu that is open.
    pub(crate) open_menu: Option<chrome::OpenMenu>,
    /// Dark theme; `theme_changed` asks for it to be applied on the next frame.
    pub(crate) dark: bool,
    pub(crate) theme_changed: bool,
    pub(crate) show_library: bool,
    /// The kit's fonts, icons and theme are installed in the context.
    installed: bool,
    /// The theme was chosen by the user (saved), rather than following the system.
    pub(crate) theme_chosen: bool,
    /// Simulation speed (fraction of real time) for the next run and the running one.
    pub(crate) sim_speed: f64,
    /// Agents may control this window (a saved choice, off by default) …
    pub(crate) agent_control: bool,
    /// … if the host can listen for them (the desktop app), and whether it is listening.
    pub(crate) agent_control_available: bool,
    pub(crate) agent_control_listening: bool,
    /// Allowed by a start-up flag, for this run only (not saved).
    pub(crate) agent_control_this_run: bool,
    /// The app bar is the window's title bar (no OS decorations; desktop).
    pub(crate) integrated_titlebar: bool,
    /// Where the component library is, and its open category gallery (top).
    pub(crate) library_place: library_place::LibraryPlace,
    pub(crate) library_gallery: Option<library_place::Gallery>,
    /// Library categories folded away in the side or floating list, as `medium/category`.
    pub(crate) library_collapsed: std::collections::BTreeSet<String>,
    /// Search text of the side or floating library (not saved).
    pub(crate) library_query: String,
    /// Where the properties panel is.
    pub(crate) properties_place: properties_place::PropertiesPlace,
    /// Routes of the lines without waypoints, and the sheet geometry they were made for.
    /// Routes of the lines without waypoints, each with the key of its ends
    /// (`autoroute::line_key`): a line is routed again only when its own ends change.
    pub(crate) routes:
        std::collections::HashMap<fluidcraft_model::LineId, (u64, Vec<fluidcraft_model::Point>)>,
    /// The sheet geometry the routes were last checked against.
    pub(crate) routes_key: Option<u64>,
    /// Drawing for the printout: no editing marks.
    pub(crate) printing: bool,
    pub(crate) print_open: bool,
    pub(crate) print_options: print::PrintOptions,
    /// The page shown in the print preview.
    pub(crate) print_page: usize,
    /// Printers the host can print to (desktop with a print service).
    pub(crate) printers: Vec<String>,
    /// The in-app Assistant (desktop: the host offers the agents).
    pub(crate) assistant: assistant::Assistant,
    /// Text a command put on the system clipboard, handed to egui on the next frame.
    pending_copy: Option<String>,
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
            line_tool: false,
            line_draft: line_tool::LineDraft::default(),
            junction_tool: false,
            pressed: None,
            status: "Ready. Pick a component in the library, or press F5 to simulate.".into(),
            doc_name: None,
            saved_revision: 0,
            fit_pending: true,
            show_port_numbers: true,
            show_current_paths: true,
            show_diagram: true,
            diagram_place: diagram::DiagramPlace::Bottom,
            diagram_window: 10.0,
            diagram_rows: std::collections::HashMap::new(),
            diagram_heights: std::collections::HashMap::new(),
            pending_action: None,
            last_history: None,
            clipboard: None,
            pointer_sheet: None,
            library_medium: fluidcraft_model::Medium::Pneumatic,
            library_electrical: false,
            autotune_rule: fluidcraft_sim::TuningRule::default(),
            ribbon_tab: chrome::Tab::Circuit,
            open_menu: None,
            dark: false,
            theme_changed: false,
            show_library: true,
            installed: false,
            theme_chosen: false,
            sim_speed: 1.0,
            agent_control: false,
            agent_control_available: false,
            agent_control_listening: false,
            agent_control_this_run: false,
            integrated_titlebar: false,
            assistant: assistant::Assistant::default(),
            library_place: library_place::LibraryPlace::Top,
            library_gallery: None,
            library_collapsed: std::collections::BTreeSet::new(),
            library_query: String::new(),
            properties_place: properties_place::PropertiesPlace::Right,
            routes: std::collections::HashMap::new(),
            routes_key: None,
            printing: false,
            print_open: false,
            print_options: print::PrintOptions::default(),
            print_page: 0,
            printers: Vec::new(),
            pending_copy: None,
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
        // Show the part list that matches what the circuit is made of.
        self.library_medium = doc.media().main();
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
        self.line_tool = false;
        self.line_draft = line_tool::LineDraft::default();
        self.junction_tool = false;
        self.drag = Drag::None;
        self.ribbon_tab = chrome::Tab::Simulate;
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
            speed: self.sim_speed,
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
            if i.consume_shortcut(&cmd(Key::P)) {
                self.print_open = true;
            }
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
        let (undo, redo, f5, space, del, rot, esc, line_key, junction_key) = ctx.input_mut(|i| {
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
                !text_focus && i.consume_key(Modifiers::NONE, Key::L),
                !text_focus && i.consume_key(Modifiers::NONE, Key::J),
            )
        });
        if junction_key && self.sim.is_none() {
            self.set_junction_tool(!self.junction_tool);
        }
        if line_key && self.sim.is_none() {
            self.set_line_tool(!self.line_tool);
        }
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
        if esc && self.line_tool {
            // Esc ends the line being drawn, then the tool.
            if self.line_draft.from.is_some() {
                self.line_draft = line_tool::LineDraft::default();
                self.status = "Line cancelled.".into();
            } else {
                self.set_line_tool(false);
            }
        } else if esc {
            self.junction_tool = false;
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

    /// An empty circuit. Air and oil parts can both go in it; each network takes its medium
    /// from what is connected.
    pub(crate) fn new_circuit(&mut self) {
        self.load(Document::new(fluidcraft_model::Medium::Pneumatic), None);
        self.status = "New circuit.".into();
    }

    /// Draw the whole application for one frame.
    pub fn ui(&mut self, ui: &mut egui::Ui) -> Option<FileAction> {
        let ctx = ui.ctx().clone();
        if !self.installed {
            self.installed = true;
            if !self.theme_chosen {
                self.dark = ctx.system_theme() == Some(egui::Theme::Dark);
            }
            chrome::install(&ctx, self.dark);
        } else if self.theme_changed {
            chrome::set_theme(&ctx, self.dark);
        }
        self.theme_changed = false;
        solidcraft_ui_registry::clear_handles();
        let theme = Theme::new(self.dark);
        if let Some(text) = self.pending_copy.take() {
            ctx.copy_text(text);
        }
        self.assistant_tick(&ctx);
        if ctx.input_mut(|i| {
            i.consume_shortcut(&KeyboardShortcut::new(
                Modifiers::COMMAND | Modifiers::SHIFT,
                Key::A,
            ))
        }) {
            self.toggle_assistant();
        }
        let mut action = self.shortcuts(&ctx);
        if let Some(a) = self.app_bar(ui) {
            action = Some(a);
        }
        if let Some(a) = self.ribbon(ui) {
            action = Some(a);
        }
        self.status_bar(ui, &theme);
        self.side_panels(ui, &theme);
        let selection = self.selection.clone();
        egui::CentralPanel::no_frame().show(ui, |ui| self.canvas(ui, &theme));
        if self.selection != selection {
            // The panels were drawn before the sheet changed the selection this frame.
            ctx.request_repaint();
        }
        if let Some(a) = self.menus(&ctx) {
            action = Some(a);
        }
        if let Some(a) = self.print_dialog(&ctx) {
            action = Some(a);
        }
        self.assistant_window(&ctx);
        self.floating_library(&ctx, &theme);
        self.floating_properties(&ctx);
        self.diagram_elsewhere(&ctx, &theme);
        self.library_gallery_popup(&ctx, &theme);
        if self.integrated_titlebar {
            // Without OS decorations the window's edges resize it.
            solidcraft_ui_kit::window_chrome::resize_zones(ui);
        }
        if action.is_none() {
            action = self.pending_action.take();
        }
        if let Some(s) = &mut self.sim {
            self.sim_speed = s.speed;
            if !s.paused {
                let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.05) as f64;
                s.sim.advance(dt * s.speed);
            }
            ctx.request_repaint();
        }
        self.apply_autotunes();
        action
    }

    /// Put text on the system clipboard (on the next frame, where egui's context is at hand).
    pub(crate) fn copy_to_system(&mut self, text: String) {
        self.pending_copy = Some(text);
    }

    /// The library (left), properties (right) and state diagram (bottom) as kit panels.
    fn side_panels(&mut self, ui: &mut egui::Ui, theme: &Theme) {
        use solidcraft_ui_kit as kit;
        let ctx = ui.ctx().clone();
        let t = solidcraft_theme::Tokens::get();
        let container = kit::Container::new(&ctx, kit::Surface::Panel);
        let margin = egui::Margin::same(t.space_8 as i8);
        if self.show_diagram
            && self.diagram_place == diagram::DiagramPlace::Bottom
            && (self.sim.is_some() || self.last_history.is_some())
        {
            let panel = container
                .edge("diagram", kit::Edge::Bottom)
                .resizable(true)
                .default_size(170.0)
                .min_size(80.0);
            let frame = container
                .frame(&ctx, t.panel, kit::frame::Side::Left)
                .inner_margin(margin);
            container.show_edge(ui, panel, frame, |ui| self.diagram(ui, theme));
        }
        if self.show_library && self.library_place == library_place::LibraryPlace::Side {
            let panel = container
                .edge("library", kit::Edge::Left)
                .default_size(230.0)
                .resizable(true);
            let frame = container
                .frame(&ctx, t.panel, kit::frame::Side::Left)
                .inner_margin(margin);
            container.show_edge(ui, panel, frame, |ui| self.library(ui, theme));
        }
        if self.assistant.open && !self.assistant.detached {
            let panel = container
                .edge("assistant", kit::Edge::Right)
                .default_size(360.0)
                .min_size(260.0)
                .resizable(true);
            let frame = container
                .frame(&ctx, t.panel, kit::frame::Side::Right)
                .inner_margin(margin);
            container.show_edge(ui, panel, frame, |ui| self.assistant_panel(ui));
        }
        let (edge, side) = match self.properties_place {
            properties_place::PropertiesPlace::Right => (kit::Edge::Right, kit::frame::Side::Right),
            properties_place::PropertiesPlace::Left => (kit::Edge::Left, kit::frame::Side::Left),
            properties_place::PropertiesPlace::Floating => return,
        };
        let panel = container
            .edge("properties", edge)
            .default_size(280.0)
            .min_size(240.0)
            .resizable(true);
        let frame = container.frame(&ctx, t.panel, side).inner_margin(margin);
        container.show_edge(ui, panel, frame, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| self.properties(ui));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_a_component_stretches_its_lines_and_never_reroutes_them() {
        use fluidcraft_model::Point;
        let mut app = FluidApp::new();
        app.refresh_routes();
        let line = app.editor.doc.lines.first().cloned().expect("a line");
        let before = app.base_route(&line).expect("a route");
        let delta = Point::new(20.0, 0.0);
        let cmds = app.moved_line_commands(&[line.a.component], delta);
        let Some(Command::SetWaypoints { waypoints, .. }) = cmds
            .iter()
            .find(|c| matches!(c, Command::SetWaypoints { id, .. } if *id == line.id))
        else {
            panic!("the line is stored stretched: {cmds:?}");
        };
        // Stretched from the route it had: everything past the first bend is unchanged.
        let tail: Vec<Point> = before.iter().skip(2).copied().collect();
        for p in tail.iter().take(tail.len().saturating_sub(1)) {
            assert!(waypoints.contains(p), "{p:?} kept in {waypoints:?}");
        }
        // Both ends moved: the same shape, shifted.
        let both = app.moved_line_commands(&[line.a.component, line.b.component], delta);
        let Some(Command::SetWaypoints { waypoints, .. }) = both
            .iter()
            .find(|c| matches!(c, Command::SetWaypoints { id, .. } if *id == line.id))
        else {
            panic!("{both:?}");
        };
        let shifted: Vec<Point> = crate::routing::as_waypoints(&before)
            .iter()
            .map(|p| p.add(delta))
            .collect();
        assert_eq!(*waypoints, shifted);
    }

    #[test]
    fn a_new_line_keeps_its_first_route_in_the_same_undo_step() {
        let mut app = FluidApp::new();
        app.refresh_routes();
        // Two free ports: the supply's and a new gauge's.
        let gauge = app
            .editor
            .execute(Command::AddComponent {
                kind: fluidcraft_model::ComponentKind::PressureGauge,
                pos: fluidcraft_model::Point::new(400.0, 0.0),
                rotation: 0,
            })
            .ok()
            .and_then(|o| match o {
                fluidcraft_model::command::Outcome::Component(id) => Some(id),
                _ => None,
            })
            .expect("gauge");
        let lines_before = app.editor.doc.lines.len();
        let depth = app.editor.undo_depth();
        let supply = app
            .editor
            .doc
            .components
            .iter()
            .find(|c| matches!(c.kind, fluidcraft_model::ComponentKind::AirSupply { .. }))
            .map(|c| c.id)
            .expect("supply");
        app.run(Command::Connect {
            a: fluidcraft_model::PortRef {
                component: gauge,
                port: 0,
            },
            b: fluidcraft_model::PortRef {
                component: supply,
                port: 0,
            },
        });
        app.refresh_routes();
        let new = app.editor.doc.lines.last().expect("the new line");
        assert!(!new.waypoints.is_empty(), "its route is stored");
        assert_eq!(app.editor.undo_depth(), depth + 1, "in the same step");
        app.undo();
        assert_eq!(
            app.editor.doc.lines.len(),
            lines_before,
            "one undo removes it"
        );
    }

    #[test]
    fn tidy_lines_reroutes_in_one_undo_step() {
        let mut app = FluidApp::new();
        let ids: Vec<_> = app.editor.doc.lines.iter().map(|l| l.id).collect();
        assert!(!ids.is_empty());
        let detour = vec![fluidcraft_model::Point::new(500.0, 500.0)];
        for id in &ids {
            app.run(Command::SetWaypoints {
                id: *id,
                waypoints: detour.clone(),
            });
        }
        app.refresh_routes();
        app.selection = Selection::None;
        app.tidy_now();
        assert!(
            app.editor.doc.lines.iter().all(|l| l.waypoints != detour),
            "every line re-routed"
        );
        app.undo();
        assert!(
            app.editor.doc.lines.iter().all(|l| l.waypoints == detour),
            "one undo brings every old route back"
        );
    }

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
