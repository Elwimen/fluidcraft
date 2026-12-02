//! The window around the sheet, drawn with SolidCraft's shared UI kit (`solidcraft-ui-kit`,
//! MIT OR Apache-2.0): the application bar, the ribbon's tabs and command groups, the menus and
//! the status bar, in SolidCraft's theme tokens and IBM Plex faces.
//!
//! Every button and menu row names a command id; [`FluidApp::run_command`] runs it, so the bar,
//! the ribbon, the menus and the keyboard share one path.

use std::sync::Arc;

use egui::{FontDefinitions, FontFamily, Id, Rect, Ui, pos2, vec2};
use fluidcraft_model::Medium;
use solidcraft_theme::{AccentRamp, TabAccent, Tokens};
use solidcraft_ui_kit::{self as kit, Menu, MenuItem, app_bar, ribbon};

use crate::{FileAction, FluidApp, Selection, examples, icons};

/// The few messages the kit components FluidCraft uses read by id.
static ENGLISH: solidcraft_ui_text::Catalog =
    solidcraft_ui_text::Catalog::new("en", "English", r#"{"ui.ribbon_workspace": "Workspace"}"#);

/// IBM Plex Sans, variable (SIL OFL 1.1, `fonts/ibm-plex-sans/OFL.txt`).
const PLEX_SANS: &[u8] = include_bytes!("../fonts/ibm-plex-sans/IBMPlexSans-Variable.ttf");
/// IBM Plex Mono Regular (SIL OFL 1.1, `fonts/ibm-plex-mono/OFL.txt`).
const PLEX_MONO: &[u8] = include_bytes!("../fonts/ibm-plex-mono/IBMPlexMono-Regular.ttf");

/// The ribbon's tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Circuit,
    /// The component library, when it is at the top (the default place).
    Library,
    Simulate,
    View,
}

impl Tab {
    fn id(self) -> &'static str {
        match self {
            Tab::Circuit => "circuit",
            Tab::Library => "library",
            Tab::Simulate => "simulate",
            Tab::View => "view",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Tab::Circuit => "Circuit",
            Tab::Library => "Library",
            Tab::Simulate => "Simulate",
            Tab::View => "View",
        }
    }

    fn ramp(self) -> AccentRamp {
        match self {
            Tab::Circuit => AccentRamp::Main,
            Tab::Library => AccentRamp::Surface,
            Tab::Simulate => AccentRamp::Render,
            Tab::View => AccentRamp::Sheet,
        }
    }
}

/// An open menu: which one, where it hangs, and whether it opened this frame.
#[derive(Clone, Debug)]
pub struct OpenMenu {
    pub which: &'static str,
    pub anchor: Rect,
    pub fresh: bool,
}

/// One row of a bar menu.
enum MenuRow {
    Sep,
    Heading(String),
    Item {
        id: String,
        label: String,
        icon: &'static str,
        shortcut: &'static str,
        enabled: bool,
        checked: Option<bool>,
    },
}

/// Install what the kit draws with, once per process and context: the messages, FluidCraft's
/// icons, the IBM Plex faces and the theme.
pub fn install(ctx: &egui::Context, dark: bool) {
    static LOCALES: [&solidcraft_ui_text::Catalog; 1] = [&ENGLISH];
    solidcraft_ui_text::install(&LOCALES);
    icons::install();
    crate::glyphs::install();
    // Tool windows get the release the OS keeps after a move or resize (tool_window.rs).
    ctx.add_plugin(crate::tool_window::ReleaseAfterOsGrab);
    ctx.set_fonts(fonts());
    ctx.global_style_mut(|style| {
        if let Some(heading) = style.text_styles.get_mut(&egui::TextStyle::Heading) {
            heading.family = kit::type_face::semibold(heading.size).family;
        }
    });
    set_theme(ctx, dark);
}

/// Switch the kit and egui to the light or dark theme.
pub fn set_theme(ctx: &egui::Context, dark: bool) {
    solidcraft_theme::set_dark(dark);
    solidcraft_theme::apply(ctx);
}

/// IBM Plex Sans at the kit's four weights and Plex Mono, egui's faces as fallbacks.
/// Adapted from SolidCraft's look crate (`crates/look/src/fonts.rs`, MIT OR Apache-2.0).
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let weights = [
        ("plex-sans", 400.0),
        (kit::type_face::MEDIUM_FAMILY, 500.0),
        (kit::type_face::SEMIBOLD_FAMILY, 600.0),
        (kit::type_face::BOLD_FAMILY, 700.0),
    ];
    for ((name, weight), family) in weights.into_iter().zip(kit::type_face::sans_families()) {
        let mut data = egui::FontData::from_static(PLEX_SANS);
        data.tweak.coords = egui::epaint::text::VariationCoords::new([(b"wght", weight)]);
        fonts.font_data.insert(name.to_owned(), Arc::new(data));
        fonts.families.insert(
            family,
            std::iter::once(name.to_owned())
                .chain(fallbacks.iter().cloned())
                .collect(),
        );
    }
    fonts.font_data.insert(
        "plex-mono".to_owned(),
        Arc::new(egui::FontData::from_static(PLEX_MONO)),
    );
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "plex-mono".to_owned());
    fonts
}

/// FluidCraft's mark: a cylinder with its piston, in the accent colour (original artwork).
pub(crate) fn mark(painter: &egui::Painter, at: egui::Pos2) {
    let t = Tokens::get();
    let r = Rect::from_center_size(at, vec2(20.0, 12.0));
    let stroke = egui::Stroke::new(1.8, t.accent);
    painter.rect_stroke(r, 2.0, stroke, egui::StrokeKind::Middle);
    painter.rect_filled(
        Rect::from_min_size(
            pos2(r.left() + 6.0, r.top() + 1.5),
            vec2(3.0, r.height() - 3.0),
        ),
        0.5,
        t.accent,
    );
    painter.line_segment(
        [pos2(r.left() + 9.0, at.y), pos2(r.right() + 5.0, at.y)],
        stroke,
    );
}

const BAR_HANDLES: app_bar::Handles<'static> = app_bar::Handles {
    home: &["bar:home"],
    home_rect: &["bar:home"],
    file: &["bar:file"],
    file_rect: &["bar:file"],
    button: &["bar:"],
    separator: "bar:separator:",
    search: "bar:search",
    report: "bar:report",
    plugins: "bar:plugins",
    settings: "bar:settings",
    version: "bar:version",
};

const TAB_HANDLES: ribbon::TabHandles<'static> = ribbon::TabHandles {
    tab: "tab:",
    tab_rect: "tab_rect:",
    add: "ribbon:add_tab",
    action: "ribbon:action:",
};

const RIBBON_HANDLES: ribbon::Handles<'static> = ribbon::Handles {
    button: &["ribbon:"],
    button_rect: "ribbon_rect:",
    split: "ribbon:split:",
    cell: &["ribbon:cell:"],
    collapsed: "ribbon:collapsed:",
    section: "ribbon:section:",
    section_target: "ribbon:section_target:",
    group: "ribbon:group:",
    running: "ribbon:running:",
    reveal: "ribbon:reveal",
    more: "ribbon:more",
    more_row: "ribbon:more:",
    collapsed_count: "ribbon:collapsed_count",
    more_count: "ribbon:more_count",
    trimmed_count: "ribbon:trimmed_count",
    drag: "ribbon:drag",
    drag_remove: "ribbon:drag_remove",
};

/// Height of the ribbon: its tab row and one row of labelled command groups.
pub const RIBBON_HEIGHT: f32 = ribbon::TAB_ROW_HEIGHT + ribbon::GROUP_HEIGHT + 1.0;

/// A ribbon command: id, label, icon, enabled, pressed.
type Cmd = (&'static str, &'static str, &'static str, bool, bool);

fn button(c: Cmd) -> ribbon::Button<'static> {
    let (id, label, icon, enabled, pressed) = c;
    ribbon::Button {
        id,
        run: id,
        label,
        name: label,
        icon,
        size: ribbon::ButtonSize {
            width: ribbon::BUTTON_MAX_WIDTH,
            min_width: ribbon::BUTTON_MIN_WIDTH,
        },
        enabled,
        pressed,
        exit: false,
        split: None,
        app_paints: false,
        covers: &[],
    }
}

fn group(key: &'static str, label: &'static str, cmds: &[Cmd]) -> ribbon::Group<'static> {
    ribbon::Group {
        key,
        name: label,
        label,
        tip: label,
        buttons: cmds.iter().copied().map(button).collect(),
        cells: Vec::new(),
        commands: cmds.iter().map(|c| c.0).collect(),
        icon: cmds.first().map(|c| c.2),
        enabled: true,
        open: false,
        running: None,
        more: cmds
            .iter()
            .map(|&(id, label, icon, enabled, pressed)| ribbon::MoreRow {
                id,
                label,
                icon,
                shortcut: "",
                enabled,
                checked: pressed.then_some(true),
                hint: None,
            })
            .collect(),
    }
}

impl FluidApp {
    /// The ribbon's tabs: Library only while the library is at the top.
    pub(crate) fn ribbon_tabs(&self) -> Vec<Tab> {
        let mut tabs = vec![Tab::Circuit];
        if self.library_place == crate::library_place::LibraryPlace::Top {
            tabs.push(Tab::Library);
        }
        tabs.extend([Tab::Simulate, Tab::View]);
        tabs
    }

    /// The groups of the selected ribbon tab, enabled for the current state.
    fn ribbon_groups(&self) -> Vec<ribbon::Group<'static>> {
        let editing = self.sim.is_none();
        let running = !editing;
        let paused = self.sim.as_ref().is_some_and(|s| s.paused);
        let comps = !self.selected_components().is_empty();
        let any = self.selection != Selection::None;
        match self.ribbon_tab {
            Tab::Circuit => vec![
                group(
                    "history",
                    "History",
                    &[
                        (
                            "undo",
                            "Undo",
                            "undo",
                            editing && self.editor.can_undo(),
                            false,
                        ),
                        (
                            "redo",
                            "Redo",
                            "redo",
                            editing && self.editor.can_redo(),
                            false,
                        ),
                    ],
                ),
                group(
                    "clipboard",
                    "Clipboard",
                    &[
                        ("cut", "Cut", "cut", editing && comps, false),
                        ("copy", "Copy", "copy", comps, false),
                        (
                            "paste",
                            "Paste",
                            "paste",
                            editing && self.clipboard.is_some(),
                            false,
                        ),
                        (
                            "duplicate",
                            "Duplicate",
                            "duplicate",
                            editing && comps,
                            false,
                        ),
                    ],
                ),
                group(
                    "draw",
                    "Draw",
                    &[
                        ("line_tool", "Line", "line", editing, self.line_tool),
                        (
                            "junction_tool",
                            "Junction",
                            "junction",
                            editing,
                            self.junction_tool,
                        ),
                    ],
                ),
                group(
                    "arrange",
                    "Arrange",
                    &[
                        ("rotate", "Rotate", "rotate", editing && comps, false),
                        ("tidy", "Tidy lines", "tidy", editing, false),
                        ("delete", "Delete", "delete", editing && any, false),
                        ("select_all", "Select all", "select_all", editing, false),
                    ],
                ),
            ],
            // The Library tab draws its own row (library_place.rs).
            Tab::Library => Vec::new(),
            Tab::Simulate => vec![
                group(
                    "run",
                    "Run",
                    &[
                        ("start", "Start", "start", editing, false),
                        (
                            "pause",
                            if paused { "Resume" } else { "Pause" },
                            "pause",
                            running,
                            paused,
                        ),
                        ("step", "Step", "step", paused, false),
                        ("stop", "Stop", "stop", running, false),
                        ("reset", "Reset", "reset", running, false),
                    ],
                ),
                group(
                    "results",
                    "Results",
                    &[("diagram", "Diagram", "diagram", true, self.show_diagram)],
                ),
            ],
            Tab::View => vec![
                group("zoom", "Zoom", &[("fit", "Fit", "fit", true, false)]),
                group(
                    "show",
                    "Show",
                    &[
                        (
                            "ports",
                            "Port numbers",
                            "ports",
                            true,
                            self.show_port_numbers,
                        ),
                        (
                            "paths",
                            "Current paths",
                            "paths",
                            true,
                            self.show_current_paths,
                        ),
                        ("diagram", "Diagram", "diagram", true, self.show_diagram),
                        (
                            "library_panel",
                            "Library",
                            "library",
                            true,
                            self.show_library,
                        ),
                        (
                            "assistant",
                            "Assistant",
                            "assistant",
                            self.assistant.available(),
                            self.assistant.open,
                        ),
                    ],
                ),
                group(
                    "library_place",
                    "Library place",
                    &[
                        (
                            "library_side",
                            "Side",
                            "dock_side",
                            true,
                            self.library_place == crate::library_place::LibraryPlace::Side,
                        ),
                        (
                            "library_floating",
                            "Floating",
                            "dock_float",
                            true,
                            self.library_place == crate::library_place::LibraryPlace::Floating,
                        ),
                        (
                            "library_top",
                            "Top",
                            "dock_top",
                            true,
                            self.library_place == crate::library_place::LibraryPlace::Top,
                        ),
                    ],
                ),
                group(
                    "properties_place",
                    "Properties place",
                    &crate::properties_place::PropertiesPlace::ALL.map(|p| {
                        (
                            p.action(),
                            p.label(),
                            p.icon(),
                            true,
                            self.properties_place == p,
                        )
                    }),
                ),
                group(
                    "diagram_place",
                    "Diagram place",
                    &crate::diagram::DiagramPlace::ALL.map(|p| {
                        (
                            p.action(),
                            p.label(),
                            p.icon(),
                            true,
                            self.diagram_place == p,
                        )
                    }),
                ),
                group(
                    "appearance",
                    "Appearance",
                    &[(
                        "theme",
                        if self.dark { "Light" } else { "Dark" },
                        "theme",
                        true,
                        false,
                    )],
                ),
            ],
        }
    }

    /// The application bar across the top of the window.
    pub(crate) fn app_bar(&mut self, ui: &mut Ui) -> Option<FileAction> {
        let ctx = ui.ctx().clone();
        let container = kit::Container::new(&ctx, kit::Surface::ApplicationBar);
        let panel = container
            .edge("app_bar", kit::Edge::Top)
            .exact_size(app_bar::HEIGHT)
            .resizable(false);
        let t = Tokens::get();
        let frame = container.frame(&ctx, t.app_bar, kit::frame::Side::Left);
        let editing = self.sim.is_none();
        let name = self.doc_name.clone().unwrap_or_else(|| "Untitled".into());
        let file_open = self.open_menu.as_ref().is_some_and(|m| m.which == "file");
        let out = container
            .show_edge(ui, panel, frame, |ui| {
                let whole = ui.max_rect();
                let integrated = self.integrated_titlebar;
                // As the title bar: empty bar space moves the window (registered first, so the
                // bar's own buttons take their clicks), caption buttons at the right end.
                if integrated {
                    kit::window_chrome::drag_area(ui, whole);
                }
                let rect = if integrated {
                    Rect::from_min_max(
                        whole.min,
                        pos2(whole.right() - kit::window_chrome::WIDTH, whole.bottom()),
                    )
                } else {
                    whole
                };
                let bar_button = |id, icon, tip, enabled| app_bar::BarButton {
                    id,
                    icon,
                    tip,
                    enabled,
                    narrow: true,
                    wide_only: false,
                };
                let data = app_bar::AppBar {
                    mark: &mark,
                    name: "FluidCraft",
                    home: app_bar::BarButton {
                        narrow: false,
                        ..bar_button("home", "examples", "Examples", true)
                    },
                    file: "File",
                    file_open,
                    plugins: None,
                    actions: vec![
                        bar_button("open", "open", "Open (Ctrl+O)", true),
                        bar_button("save", "save", "Save (Ctrl+S)", true),
                        bar_button(
                            "undo",
                            "undo",
                            "Undo (Ctrl+Z)",
                            editing && self.editor.can_undo(),
                        ),
                        bar_button(
                            "redo",
                            "redo",
                            "Redo (Ctrl+Y)",
                            editing && self.editor.can_redo(),
                        ),
                    ]
                    .into_iter()
                    .chain(self.assistant.available().then(|| {
                        bar_button("assistant", "assistant", "Assistant (Ctrl+Shift+A)", true)
                    }))
                    .collect(),
                    quick: 0,
                    help: app_bar::BarButton {
                        narrow: false,
                        ..bar_button("help", "help", "Help", true)
                    },
                    settings: app_bar::BarButton {
                        narrow: false,
                        ..bar_button("settings", "settings", "Settings", true)
                    },
                    report: app_bar::Report {
                        label: "Report a bug",
                        tip: "Report a problem",
                        icon_only: true,
                    },
                    search: false,
                    search_shortcut: None,
                    assistant: false,
                    version: None,
                    handles: BAR_HANDLES,
                };
                let out = app_bar::show(ui, &data, rect, rect);
                if integrated && let Some(window) = kit::window_chrome::caption_buttons(ui, whole) {
                    window.send(ui.ctx());
                }
                // The document's name, centred in the bar's free middle.
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    if self.is_dirty() {
                        format!("{name} •")
                    } else {
                        name.clone()
                    },
                    egui::FontId::proportional(t.font_label),
                    t.text_dim,
                );
                out
            })
            .inner;
        let mut action = None;
        for a in out.actions {
            match a {
                app_bar::BarAction::Home => {
                    self.toggle_menu("examples", self.last_rect(&ctx, "bar:home"))
                }
                app_bar::BarAction::File { rect } => self.toggle_menu("file", rect),
                app_bar::BarAction::Help { x } => {
                    let r = Rect::from_min_size(pos2(x, app_bar::HEIGHT), vec2(1.0, 1.0));
                    self.toggle_menu("help", r);
                }
                app_bar::BarAction::Button { id } if id == "settings" => {
                    self.toggle_menu("settings", self.last_rect(&ctx, "bar:settings"));
                }
                app_bar::BarAction::Button { id } => {
                    action = self.run_command(&id).or(action);
                }
                app_bar::BarAction::Report => {
                    self.status = "Report problems at github.com/Elwimen/fluidcraft/issues.".into();
                }
                _ => {}
            }
        }
        action
    }

    /// Where a published kit widget was drawn last frame, or the top-left corner.
    fn last_rect(&self, ctx: &egui::Context, handle: &str) -> Rect {
        solidcraft_ui_registry::rect_of(handle).unwrap_or_else(|| {
            let r = ctx.content_rect();
            Rect::from_min_size(pos2(r.left() + 8.0, app_bar::HEIGHT), vec2(1.0, 1.0))
        })
    }

    fn toggle_menu(&mut self, which: &'static str, anchor: Rect) {
        self.open_menu = match &self.open_menu {
            Some(m) if m.which == which => None,
            _ => Some(OpenMenu {
                which,
                anchor,
                fresh: true,
            }),
        };
    }

    /// The ribbon: its tab row, then the selected tab's command groups.
    pub(crate) fn ribbon(&mut self, ui: &mut Ui) -> Option<FileAction> {
        let ctx = ui.ctx().clone();
        let container = kit::Container::new(&ctx, kit::Surface::Chrome);
        let panel = container
            .edge("ribbon", kit::Edge::Top)
            .exact_size(RIBBON_HEIGHT)
            .resizable(false);
        let t = Tokens::get();
        let frame = container.frame(&ctx, t.toolbar, kit::frame::Side::Left);
        let groups = self.ribbon_groups();
        let visible = self.ribbon_tabs();
        if !visible.contains(&self.ribbon_tab) {
            self.ribbon_tab = Tab::Circuit;
        }
        let active = self.ribbon_tab;
        let theme = crate::Theme::new(self.dark);
        let accent = TabAccent::for_ramp(&t, active.ramp());
        let (tabs_out, row_out) = container
            .show_edge(ui, panel, frame, |ui| {
                let whole = ui.max_rect();
                let tab_row = Rect::from_min_max(
                    whole.min,
                    pos2(whole.right(), whole.top() + ribbon::TAB_ROW_HEIGHT),
                );
                let row = Rect::from_min_max(pos2(whole.left(), tab_row.bottom()), whole.max);
                let tabs = ribbon::Tabs {
                    tabs: visible
                        .iter()
                        .map(|tab| ribbon::Tab {
                            id: tab.id(),
                            label: tab.label(),
                            accent: TabAccent::for_ramp(&t, tab.ramp()),
                            contextual: false,
                            aliases: &[],
                        })
                        .collect(),
                    active: active.id(),
                    add: None,
                    menu_open_from: &|_| false,
                    search_width: 0.0,
                    buttons: Vec::new(),
                    floating: false,
                    underline: None,
                    handles: TAB_HANDLES,
                };
                let tabs_out = ribbon::tabs(ui, &tabs, tab_row);
                let data = ribbon::Row {
                    groups,
                    labels: true,
                    accent,
                    exit: false,
                    reveal: None,
                    more_tip: "More",
                    handles: RIBBON_HANDLES,
                };
                let row_out = if active == Tab::Library {
                    self.library_strip(ui, row, &theme);
                    None
                } else {
                    Some(ribbon::show(ui, &data, row, &mut |_, _| false))
                };
                (tabs_out, row_out)
            })
            .inner;
        for a in tabs_out.actions {
            if let ribbon::TabAction::Select { index, .. } = a
                && let Some(tab) = visible.get(index)
            {
                self.ribbon_tab = *tab;
            }
        }
        let mut action = None;
        for a in row_out.map(|o| o.actions).unwrap_or_default() {
            if let ribbon::Action::Run { id, .. } = a {
                action = self.run_command(&id).or(action);
            }
        }
        action
    }

    /// The open menu, if any, drawn over everything.
    pub(crate) fn menus(&mut self, ctx: &egui::Context) -> Option<FileAction> {
        let open = self.open_menu.clone()?;
        let rows = self.menu_rows(open.which);
        let mut picked: Option<String> = None;
        let shown = kit::Container::new(ctx, kit::Surface::Popup)
            .area(Id::unique(("fluid_menu", open.which)))
            .fixed_pos(open.anchor.left_bottom())
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                Menu::show(ui, kit::LIST_W, |ui| {
                    for row in &rows {
                        match row {
                            MenuRow::Sep => Menu::separator(ui),
                            MenuRow::Heading(text) => Menu::heading(ui, text),
                            MenuRow::Item {
                                id,
                                label,
                                icon,
                                shortcut,
                                enabled,
                                checked,
                            } => {
                                let mut item = MenuItem::new(id, label, *icon);
                                item.shortcut = shortcut;
                                item.enabled = *enabled;
                                item.checked = *checked;
                                if item.show(ui).clicked() {
                                    picked = Some(id.clone());
                                }
                            }
                        }
                    }
                })
            });
        if let Some(m) = &mut self.open_menu {
            m.fresh = false;
        }
        let clicked_outside = !open.fresh
            && ctx.input(|i| i.pointer.any_click())
            && !shown.response.contains_pointer();
        let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if let Some(id) = picked {
            // The File menu's Examples row opens the examples in its place.
            if id == "examples_menu" {
                self.open_menu = Some(OpenMenu {
                    which: "examples",
                    anchor: open.anchor,
                    fresh: true,
                });
                return None;
            }
            self.open_menu = None;
            return self.run_command(&id);
        }
        if clicked_outside || escape {
            self.open_menu = None;
        }
        None
    }

    fn menu_rows(&self, which: &str) -> Vec<MenuRow> {
        let editing = self.sim.is_none();
        let item = |id: &str, label: &str, icon: &'static str| MenuRow::Item {
            id: id.to_string(),
            label: label.to_string(),
            icon,
            shortcut: "",
            enabled: true,
            checked: None,
        };
        let with = |row: MenuRow, shortcut: &'static str, enabled: bool, checked: Option<bool>| {
            match row {
                MenuRow::Item {
                    id, label, icon, ..
                } => MenuRow::Item {
                    id,
                    label,
                    icon,
                    shortcut,
                    enabled,
                    checked,
                },
                other => other,
            }
        };
        match which {
            "file" => vec![
                with(item("new", "New circuit", "new"), "", editing, None),
                MenuRow::Sep,
                with(item("open", "Open…", "open"), "Ctrl+O", true, None),
                with(item("save", "Save", "save"), "Ctrl+S", true, None),
                with(
                    item("save_as", "Save as…", "save"),
                    "Ctrl+Shift+S",
                    true,
                    None,
                ),
                MenuRow::Sep,
                with(item("print", "Print…", "print"), "Ctrl+P", true, None),
                MenuRow::Sep,
                item("examples_menu", "Examples…", "examples"),
            ],
            "examples" => {
                // One heading per folder of examples/.
                let mut v = Vec::new();
                let mut heading = None;
                for e in examples::catalog() {
                    if heading != Some(e.category) {
                        if heading.is_some() {
                            v.push(MenuRow::Sep);
                        }
                        v.push(MenuRow::Heading(e.category.label().into()));
                        heading = Some(e.category);
                    }
                    let icon = if e.doc.media().main() == Medium::Hydraulic {
                        "oil"
                    } else {
                        "air"
                    };
                    v.push(item(&format!("example:{}", e.name), e.name, icon));
                }
                v
            }
            "settings" => {
                let mut rows = vec![
                    with(
                        item("theme_light", "Light theme", "theme"),
                        "",
                        true,
                        Some(!self.dark),
                    ),
                    with(
                        item("theme_dark", "Dark theme", "theme"),
                        "",
                        true,
                        Some(self.dark),
                    ),
                    MenuRow::Sep,
                    with(
                        item("ports", "Port numbers", "ports"),
                        "",
                        true,
                        Some(self.show_port_numbers),
                    ),
                    with(
                        item("paths", "Current paths", "paths"),
                        "",
                        true,
                        Some(self.show_current_paths),
                    ),
                    with(
                        item("diagram", "State diagram", "diagram"),
                        "",
                        true,
                        Some(self.show_diagram),
                    ),
                ];
                rows.push(MenuRow::Sep);
                for (id, place) in [
                    ("library_side", crate::library_place::LibraryPlace::Side),
                    (
                        "library_floating",
                        crate::library_place::LibraryPlace::Floating,
                    ),
                    ("library_top", crate::library_place::LibraryPlace::Top),
                ] {
                    rows.push(with(
                        item(id, &format!("Library: {}", place.label()), "library"),
                        "",
                        true,
                        Some(self.library_place == place),
                    ));
                }
                rows.push(MenuRow::Sep);
                for place in crate::diagram::DiagramPlace::ALL {
                    rows.push(with(
                        item(
                            place.action(),
                            &format!("State diagram: {}", place.label()),
                            "diagram",
                        ),
                        "",
                        true,
                        Some(self.diagram_place == place),
                    ));
                }
                rows.push(MenuRow::Sep);
                for place in crate::properties_place::PropertiesPlace::ALL {
                    rows.push(with(
                        item(
                            place.action(),
                            &format!("Properties: {}", place.label()),
                            "settings",
                        ),
                        "",
                        true,
                        Some(self.properties_place == place),
                    ));
                }
                if self.agent_control_available {
                    rows.push(MenuRow::Sep);
                    rows.push(with(
                        item("agent_control", "Allow agent control", "settings"),
                        "",
                        true,
                        Some(self.agent_control || self.agent_control_this_run),
                    ));
                }
                rows
            }
            "help" => {
                let mut v = vec![MenuRow::Heading("How to".into())];
                for tip in crate::panels::TIPS {
                    v.push(with(item("noop", tip, "help"), "", false, None));
                }
                v
            }
            _ => Vec::new(),
        }
    }

    /// Run a command by id: from the bar, the ribbon or a menu.
    pub(crate) fn run_command(&mut self, id: &str) -> Option<FileAction> {
        let editing = self.sim.is_none();
        match id {
            "new" if editing => self.new_circuit(),
            "print" => self.print_open = true,
            "open" => return Some(FileAction::Open),
            "save" => return self.save_action(false),
            "save_as" => return self.save_action(true),
            "undo" => self.undo(),
            "redo" => self.redo(),
            "cut" if editing => {
                if let Some(text) = self.copy_selection() {
                    self.copy_to_system(text);
                    self.delete_selection();
                }
            }
            "copy" => {
                if let Some(text) = self.copy_selection() {
                    self.copy_to_system(text);
                }
            }
            "paste" if editing => {
                if let Some(clip) = self.clipboard.clone() {
                    self.paste(clip, false);
                }
            }
            "duplicate" if editing => self.duplicate_selection(),
            "rotate" if editing => self.rotate_selection(),
            "delete" if editing => self.delete_selection(),
            "select_all" if editing => self.select_all(),
            "tidy" if editing => self.tidy_now(),
            "line_tool" if editing => self.set_line_tool(!self.line_tool),
            "junction_tool" if editing => self.set_junction_tool(!self.junction_tool),
            "start" if editing => self.start_simulation(),
            "pause" => self.toggle_pause(),
            "step" => {
                if let Some(s) = &mut self.sim
                    && s.paused
                {
                    s.sim.advance(0.01);
                }
            }
            "stop" => self.stop_simulation(),
            "reset" if !editing => self.start_simulation(),
            "fit" => self.fit_pending = true,

            "ports" => self.show_port_numbers = !self.show_port_numbers,
            "paths" => self.show_current_paths = !self.show_current_paths,
            "diagram" => self.show_diagram = !self.show_diagram,
            "library_panel" => self.show_library = !self.show_library,
            "library_side" => self.set_library_place(crate::library_place::LibraryPlace::Side),
            "library_floating" => {
                self.set_library_place(crate::library_place::LibraryPlace::Floating);
            }
            "library_top" => self.set_library_place(crate::library_place::LibraryPlace::Top),
            "assistant" => self.toggle_assistant(),
            a if crate::diagram::DiagramPlace::from_action(a).is_some() => {
                if let Some(p) = crate::diagram::DiagramPlace::from_action(a) {
                    self.set_diagram_place(p);
                }
            }
            a if crate::properties_place::PropertiesPlace::from_action(a).is_some() => {
                if let Some(p) = crate::properties_place::PropertiesPlace::from_action(a) {
                    self.properties_place = p;
                }
            }
            "theme" => self.set_dark(!self.dark),
            "agent_control" => {
                self.agent_control = !self.agent_control;
                self.agent_control_this_run = false;
                self.status = if self.agent_control {
                    "Agents may now control this window (through the FluidCraft MCP server)."
                } else {
                    "Agent control is off."
                }
                .into();
            }
            "theme_light" => self.set_dark(false),
            "theme_dark" => self.set_dark(true),
            other => {
                if let Some(name) = other.strip_prefix("example:")
                    && let Some((name, doc)) = examples::all().into_iter().find(|(n, _)| *n == name)
                {
                    self.load(doc, Some(name.to_string()));
                }
            }
        }
        None
    }

    fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
        self.theme_chosen = true;
        self.theme_changed = true;
    }

    /// The status bar along the bottom: run state, warnings, the message, speed and zoom.
    pub(crate) fn status_bar(&mut self, ui: &mut Ui, theme: &crate::Theme) {
        let ctx = ui.ctx().clone();
        let container = kit::Container::new(&ctx, kit::Surface::ApplicationBar);
        let t = Tokens::get();
        let panel = container
            .edge("status", kit::Edge::Bottom)
            .exact_size(t.control_height + t.space_8)
            .resizable(false);
        // The status bar sits on the window's toolbar colour, where the theme's text reads.
        let frame = container
            .frame(&ctx, t.toolbar, kit::frame::Side::Left)
            .inner_margin(egui::Margin::symmetric(t.space_8 as i8, t.space_4 as i8));
        container.show_edge(ui, panel, frame, |ui| {
            ui.horizontal_centered(|ui| {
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
                                format!("Escaping from open ports: {leak:.1} l/min"),
                            );
                        }
                    }
                    None => {
                        ui.label("Editing");
                    }
                }
                if self.agent_control_listening {
                    ui.separator();
                    ui.label(egui::RichText::new("Agent control on").color(t.accent))
                        .on_hover_text("Agents can edit and simulate this circuit through the FluidCraft MCP server. Turn off in Settings.");
                }
                ui.separator();
                ui.label(egui::RichText::new(&self.status).color(t.text_dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!("{:.0} %", self.view.zoom * 100.0));
                    if let Some(s) = &mut self.sim {
                        ui.separator();
                        // The kit's slider expects left-to-right (rail, then value box); in
                        // this right-to-left strip it would draw the value over a second
                        // handle, so it gets a left-to-right area of its own.
                        ui.allocate_ui_with_layout(
                            vec2(240.0, t.control_height),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                            kit::slider(
                                ui,
                                &mut s.speed,
                                0.02..=1.0,
                                kit::Slider {
                                    format: |v| format!("{:.0} %", v * 100.0),
                                    ..Default::default()
                                },
                            )
                        },
                        );
                        ui.label("Speed");
                    }
                });
            });
        });
    }
}

#[cfg(test)]
mod icon_tests {
    use super::{MenuRow, Tab};
    use crate::FluidApp;

    /// Every button and menu item names an icon FluidCraft has artwork for: an unknown name
    /// draws the kit's placeholder.
    #[test]
    fn every_ribbon_button_and_menu_item_has_an_icon() {
        let mut missing = Vec::new();
        let mut app = FluidApp::new();
        for running in [false, true] {
            if running {
                app.start_simulation();
            }
            for tab in [Tab::Circuit, Tab::Library, Tab::Simulate, Tab::View] {
                app.ribbon_tab = tab;
                for g in app.ribbon_groups() {
                    let names = g
                        .buttons
                        .iter()
                        .map(|b| b.icon)
                        .chain(g.more.iter().map(|m| m.icon))
                        .chain(g.icon);
                    missing.extend(names.filter(|n| !crate::icons::has(n)).map(String::from));
                }
            }
            for menu in ["file", "examples", "settings", "help"] {
                for row in app.menu_rows(menu) {
                    if let MenuRow::Item { icon, .. } = row
                        && !crate::icons::has(icon)
                    {
                        missing.push(icon.to_string());
                    }
                }
            }
        }
        missing.sort();
        missing.dedup();
        assert!(missing.is_empty(), "no artwork for {missing:?}");
    }
}

#[cfg(test)]
mod glyph_tests {
    /// Every character in the UI's text has a glyph in FluidCraft's fonts: a symbol the fonts
    /// lack (🗑, ⟳, ◀) draws as an empty box. Use an icon (`widgets::icon_button`) instead.
    #[test]
    fn every_character_in_the_ui_text_has_a_glyph() {
        let ctx = egui::Context::default();
        ctx.set_fonts(super::fonts());
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        let font = egui::FontId::proportional(14.0);
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut missing = Vec::new();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
            // The program, not its tests (which may test other scripts on purpose).
            let code = text.split("#[cfg(test)]").next().unwrap_or_default();
            for line in code.lines().filter(|l| !l.trim_start().starts_with("//")) {
                // Inside string literals only.
                for (i, part) in line.split('"').enumerate() {
                    if i % 2 == 0 {
                        continue;
                    }
                    for c in part.chars().filter(|c| !c.is_ascii()) {
                        if !ctx.fonts_mut(|f| f.has_glyph(&font, c)) {
                            missing.push((entry.file_name(), c));
                        }
                    }
                }
            }
        }
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        assert!(missing.is_empty(), "no glyph for {missing:?}");
    }
}
