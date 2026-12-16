//! FluidCraft desktop app: an eframe window around `fluidcraft-ui-egui`, plus native file
//! dialogs. `fluidcraft [--allow-agents] [circuit.fluidcraft.json]` opens a circuit at startup;
//! `--allow-agents` lets agents control the window (View › Allow agent control).
// No console window behind the app in Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
#![forbid(unsafe_code)]

mod control;
mod services;

use std::path::{Path, PathBuf};

use fluidcraft_model::document::MAX_FILE_BYTES;
use fluidcraft_ui_egui::{FileAction, FluidApp, PREFS_KEY};

struct App {
    fluid: FluidApp,
    path: Option<PathBuf>,
    title: String,
    /// Agent calls waiting for the window, from either endpoint.
    jobs: control::Jobs,
    /// Listening for an external agent, while the user allows it (Settings).
    control: Option<fluidcraft_agent::live::ControlServer>,
}

fn file_name_of(p: &Path) -> String {
    file_name(p)
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

fn read_circuit(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_FILE_BYTES as u64 {
        return Err("file is too large to be a circuit".into());
    }
    std::fs::read_to_string(path).map_err(|e| e.to_string())
}

impl App {
    fn open_path(&mut self, path: PathBuf) {
        let result =
            read_circuit(&path).and_then(|t| self.fluid.open_document(&t, file_name(&path)));
        match result {
            Ok(()) => self.path = Some(path),
            Err(e) => self
                .fluid
                .set_status(format!("Cannot open {}: {e}", path.display())),
        }
    }

    fn handle(&mut self, action: FileAction) {
        match action {
            FileAction::Open => {
                if let Some(p) = rfd::FileDialog::new()
                    .add_filter("FluidCraft circuit", &["json"])
                    .pick_file()
                {
                    self.open_path(p);
                }
            }
            FileAction::Export { file_name, text } => {
                let Some(path) = rfd::FileDialog::new()
                    .add_filter("CSV table", &["csv"])
                    .set_file_name(&file_name)
                    .save_file()
                else {
                    return;
                };
                match std::fs::write(&path, text) {
                    Ok(()) => self
                        .fluid
                        .set_status(format!("Exported {}.", file_name_of(&path))),
                    Err(e) => self
                        .fluid
                        .set_status(format!("Cannot export {}: {e}", path.display())),
                }
            }
            FileAction::SavePdf { file_name, bytes } => {
                let Some(path) = rfd::FileDialog::new()
                    .add_filter("PDF document", &["pdf"])
                    .set_file_name(&file_name)
                    .save_file()
                else {
                    return;
                };
                match std::fs::write(&path, bytes) {
                    Ok(()) => self
                        .fluid
                        .set_status(format!("Saved {}.", file_name_of(&path))),
                    Err(e) => self
                        .fluid
                        .set_status(format!("Cannot save {}: {e}", path.display())),
                }
            }
            FileAction::PrintPdf {
                file_name,
                bytes,
                printer,
                copies,
            } => {
                // The PDF goes to the print service (CUPS `lp`); without one it opens in
                // the default viewer to print from there.
                let path = std::env::temp_dir().join(&file_name);
                if let Err(e) = std::fs::write(&path, bytes) {
                    self.fluid.set_status(format!("Cannot print: {e}"));
                    return;
                }
                let status = match print_file(&path, printer.as_deref(), copies) {
                    Ok(()) => format!(
                        "Sent to {}.",
                        printer.as_deref().unwrap_or("the default printer")
                    ),
                    Err(e) => match open_in_browser(&path) {
                        Ok(()) => {
                            format!("Printing directly failed ({e}): opened the PDF instead.")
                        }
                        Err(e2) => format!("Cannot print: {e}; cannot open the PDF: {e2}"),
                    },
                };
                self.fluid.set_status(status);
            }
            FileAction::Save { json, ask_path } => {
                let target = match (&self.path, ask_path) {
                    (Some(p), false) => Some(p.clone()),
                    _ => rfd::FileDialog::new()
                        .add_filter("FluidCraft circuit", &["json"])
                        .set_file_name("circuit.fluidcraft.json")
                        .save_file(),
                };
                let Some(path) = target else { return };
                match std::fs::write(&path, json) {
                    Ok(()) => {
                        self.fluid.mark_saved(file_name(&path));
                        self.path = Some(path);
                    }
                    Err(e) => self
                        .fluid
                        .set_status(format!("Cannot save {}: {e}", path.display())),
                }
            }
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.agent_control(ui.ctx());
        if let Some(action) = self.fluid.ui(ui) {
            self.handle(action);
        }
        let title = self.fluid.title();
        if title != self.title {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        // A window move or resize hands the press to the OS; X11 never returns the release.
        solidcraft_ui_kit::window_chrome::release_press_taken_by_os(ctx, raw);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string(PREFS_KEY, self.fluid.preferences());
    }
}

impl App {
    /// Start or stop listening for agents as the user's setting says, and run their calls.
    fn agent_control(&mut self, ctx: &egui::Context) {
        let wanted = self.fluid.agent_control_wanted();
        match (&self.control, wanted) {
            (None, true) => match control::start_control(&self.jobs) {
                Ok(c) => self.control = Some(c),
                Err(e) => {
                    self.fluid
                        .set_status(format!("Agent control could not start: {e}"));
                }
            },
            (Some(_), false) => self.control = None,
            _ => {}
        }
        self.fluid
            .set_agent_control_listening(self.control.is_some());
        self.jobs.run_pending(&mut self.fluid);
        let _ = ctx;
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("FluidCraft")
            .with_app_id("fluidcraft")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([640.0, 400.0])
            .with_icon(std::sync::Arc::new(egui::IconData {
                // assets/icon/fluidcraft.svg at 64 px, as raw RGBA (no image decoder needed).
                rgba: include_bytes!("../../../assets/icon/fluidcraft-64.rgba").to_vec(),
                width: 64,
                height: 64,
            }))
            // The app bar is the title bar: drag, double-click, caption buttons, edge resize.
            .with_decorations(false),
        ..Default::default()
    };
    // `--allow-agents` turns agent control on (as View › Allow agent control does); anything else is a circuit.
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let allow_agents = args.iter().any(|a| a == "--allow-agents");
    let start = args
        .into_iter()
        .find(|a| a != "--allow-agents")
        .map(PathBuf::from);
    eframe::run_native(
        "FluidCraft",
        options,
        Box::new(move |cc| {
            let mut fluid = FluidApp::new();
            fluid.set_agent_control_available(true);
            fluid.set_printers(printers());
            fluid.set_integrated_titlebar(true);
            let jobs = control::Jobs::new(&cc.egui_ctx);
            control::offer_assistant(&mut fluid, &jobs);
            if allow_agents {
                fluid.allow_agent_control_for_this_run();
            }
            if let Some(text) = cc.storage.and_then(|s| s.get_string(PREFS_KEY)) {
                fluid.apply_preferences(&text);
            }
            let mut app = App {
                fluid,
                path: None,
                title: String::new(),
                control: None,
                jobs,
            };
            if let Some(p) = start {
                app.open_path(p);
            }
            Ok(Box::new(app))
        }),
    )
}

/// Open a local file with the system's default program (the browser for a page).
fn open_in_browser(path: &std::path::Path) -> Result<(), String> {
    let mut cmd = if cfg!(target_os = "windows") {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", ""]);
        c
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else {
        std::process::Command::new("xdg-open")
    };
    cmd.arg(path).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Printers of the system print service (CUPS: `lpstat -e`), or none.
fn printers() -> Vec<String> {
    if cfg!(target_os = "windows") {
        return Vec::new();
    }
    std::process::Command::new("lpstat")
        .arg("-e")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Send a PDF to a printer through the print service (`lp`; no shell involved).
fn print_file(path: &std::path::Path, printer: Option<&str>, copies: u32) -> Result<(), String> {
    if cfg!(target_os = "windows") {
        return Err("no print service".into());
    }
    let mut cmd = std::process::Command::new("lp");
    if let Some(p) = printer {
        cmd.arg("-d").arg(p);
    }
    let out = cmd
        .arg("-n")
        .arg(copies.clamp(1, 99).to_string())
        .arg("--")
        .arg(path)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}
