//! Agents working in this window: the same tools as the headless session
//! (`fluidcraft_agent::tools`), run on the window's own editor and simulation, so every change
//! shows at once and is in the window's undo history.

use fluidcraft_agent::{Session, tools};
use fluidcraft_model::{Document, Editor};
use serde_json::{Value, json};

use crate::{FluidApp, SimState};

impl FluidApp {
    /// Run agent tool `tool` on the circuit in this window.
    pub fn agent_call(&mut self, tool: &str, args: &Value) -> Result<Value, String> {
        let result = match tool {
            // Through the window's own start and stop: the ribbon tab, the kept diagram.
            "simulate_start" => {
                self.start_simulation();
                self.with_session(|s| s.read(None)).0
            }
            "simulate_stop" => {
                let was = self.sim.is_some();
                self.stop_simulation();
                Ok(json!({"stopped": was}))
            }
            "pause" => match (&mut self.sim, args.get("paused").and_then(Value::as_bool)) {
                (Some(s), Some(paused)) => {
                    s.paused = paused;
                    Ok(json!({"paused": paused}))
                }
                (None, _) => Err("no simulation: call simulate_start".into()),
                (_, None) => Err("\"paused\" must be true or false".into()),
            },
            _ => {
                let loads = matches!(tool, "new_circuit" | "load_example" | "open_circuit");
                let (result, name) = self.with_session(|s| tools::call(s, tool, args));
                if loads && result.is_ok() {
                    // As if opened from the menu: fitted, a fresh undo history.
                    let doc = self.editor.doc.clone();
                    self.load(doc, Some(name));
                }
                result
            }
        };
        self.status = match &result {
            Ok(_) => format!("Agent: {tool}"),
            Err(e) => format!("Agent: {tool} refused: {e}"),
        };
        result
    }

    /// Lend the editor and simulation to a headless [`Session`] for one call, then take them
    /// back with the session's circuit name.
    fn with_session<R>(&mut self, f: impl FnOnce(&mut Session) -> R) -> (R, String) {
        let old = self.sim.take();
        let (paused, speed) = old
            .as_ref()
            .map_or((false, self.sim_speed), |s| (s.paused, s.speed));
        let mut session = Session {
            editor: std::mem::replace(&mut self.editor, Editor::new(Document::default())),
            sim: old.map(|s| s.sim),
            name: self.doc_name.clone().unwrap_or_else(|| "Untitled".into()),
        };
        let result = f(&mut session);
        self.editor = session.editor;
        self.sim = session.sim.map(|sim| SimState { sim, paused, speed });
        (result, session.name)
    }

    /// Allow agent control for this run only (a start-up flag); the saved setting is unchanged.
    pub fn allow_agent_control_for_this_run(&mut self) {
        self.agent_control_this_run = true;
    }

    /// The printers the host can send to; empty where it cannot print directly (then Print
    /// opens the PDF). Names that are not plain printer names are dropped.
    pub fn set_printers(&mut self, printers: Vec<String>) {
        self.printers = printers
            .into_iter()
            .filter(|p| {
                !p.is_empty()
                    && p.len() <= 128
                    && p.chars().all(|c| c.is_alphanumeric() || "-_.@".contains(c))
            })
            .take(64)
            .collect();
    }

    /// The app bar is the window's title bar: the host has dropped the OS decorations.
    pub fn set_integrated_titlebar(&mut self, integrated: bool) {
        self.integrated_titlebar = integrated;
    }

    /// The host can let agents control this window (desktop only).
    pub fn set_agent_control_available(&mut self, available: bool) {
        self.agent_control_available = available;
    }

    /// The user allows agent control (Settings), and the host should listen.
    pub fn agent_control_wanted(&self) -> bool {
        self.agent_control_available && (self.agent_control || self.agent_control_this_run)
    }

    /// The host is listening for agents, or not.
    pub fn set_agent_control_listening(&mut self, listening: bool) {
        self.agent_control_listening = listening;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_edits_land_in_the_window_and_its_undo_history() {
        let mut app = FluidApp::new();
        let call = |app: &mut FluidApp, tool: &str, args: Value| {
            app.agent_call(tool, &args)
                .unwrap_or_else(|e| panic!("{tool}: {e}"))
        };
        call(
            &mut app,
            "load_example",
            json!({"name": "Hydraulic cylinder"}),
        );
        assert_eq!(app.doc_name.as_deref(), Some("Hydraulic cylinder"));
        assert!(!app.editor.can_undo(), "a load starts a fresh history");
        let before = app.editor.doc.components.len();
        call(
            &mut app,
            "add_component",
            json!({"kind": {"type": "PressureGauge"}, "x": 100, "y": 100}),
        );
        assert_eq!(app.editor.doc.components.len(), before + 1);
        app.undo();
        assert_eq!(
            app.editor.doc.components.len(),
            before,
            "undone in the window"
        );

        call(&mut app, "simulate_start", json!({}));
        assert!(app.sim.is_some());
        assert!(
            app.agent_call(
                "add_component",
                &json!({"kind": {"type": "PressureGauge"}, "x": 0, "y": 0})
            )
            .is_err()
        );
        call(
            &mut app,
            "operate",
            json!({"component": "V1", "pressed": true}),
        );
        let out = call(&mut app, "simulate_run", json!({"seconds": 3.0}));
        assert_eq!(out["states"]["A1"]["position"], 1.0, "{out}");
        assert!(app.sim.is_some(), "the window's simulation goes on");
        call(&mut app, "pause", json!({"paused": true}));
        assert!(app.sim.as_ref().is_some_and(|s| s.paused));
        call(&mut app, "pause", json!({"paused": false}));
        assert!(app.sim.as_ref().is_some_and(|s| !s.paused));
        call(&mut app, "simulate_stop", json!({}));
        assert!(
            app.sim.is_none() && app.last_history.is_some(),
            "the diagram is kept"
        );
        assert!(app.status.starts_with("Agent:"));
    }

    #[test]
    fn agent_control_needs_a_host_and_the_users_consent() {
        let mut app = FluidApp::new();
        app.agent_control = true;
        assert!(!app.agent_control_wanted(), "the web host cannot listen");
        app.set_agent_control_available(true);
        assert!(app.agent_control_wanted());
        app.agent_control = false;
        assert!(!app.agent_control_wanted());
    }
}
