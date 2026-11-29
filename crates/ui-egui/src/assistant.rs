//! The in-app Assistant: a panel where the user talks to a coding agent they already have, which
//! works on the open circuit through FluidCraft's tools. The desktop host supplies the agents
//! and how to start one ([`FluidApp::set_assistant`]); the tools it calls come back here
//! through [`FluidApp::assistant_call`], the gate: they run only while the agent answers a
//! message, replacing the circuit waits for the user's Allow, and each message is one undo step.

use egui::{RichText, Ui};
use fluidcraft_agent::assistant::{self, AgentChoice, Backend, Event, Item};
use serde_json::Value;
use solidcraft_theme::Tokens;

use crate::FluidApp;

/// How a tool call's answer goes back to the agent.
pub type Reply = Box<dyn FnOnce(Result<Value, String>) + Send>;
/// How the host starts an agent.
pub type Connect = Box<dyn FnMut(&AgentChoice) -> Result<Box<dyn Backend>, String>>;

/// Most tool calls the agent may make for one message.
pub const MAX_CALLS_PER_MESSAGE: usize = 400;

/// Tools that replace the whole circuit: they wait for the user's answer.
fn replaces_circuit(tool: &str) -> bool {
    matches!(tool, "new_circuit" | "load_example" | "open_circuit")
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Off,
    Starting,
    Ready(String),
    Failed(String),
}

struct Parked {
    id: u64,
    tool: String,
    args: Value,
    reply: Reply,
}

#[derive(Default)]
pub struct Assistant {
    pub open: bool,
    pub agents: Vec<AgentChoice>,
    pub selected: usize,
    connect: Option<Connect>,
    backend: Option<Box<dyn Backend>>,
    pub status: Option<Status>,
    pub items: Vec<Item>,
    pub draft: String,
    pub in_turn: bool,
    /// The undo depth when the message was sent.
    mark: Option<usize>,
    calls: usize,
    parked: Vec<Parked>,
    next_id: u64,
}

impl Assistant {
    pub fn available(&self) -> bool {
        self.connect.is_some()
    }

    fn status(&self) -> Status {
        self.status.clone().unwrap_or(Status::Off)
    }
}

impl FluidApp {
    /// Offer the Assistant (desktop): the agents FluidCraft knows, and how to start one.
    pub fn set_assistant(&mut self, agents: Vec<AgentChoice>, connect: Connect) {
        self.assistant.selected = agents.iter().position(|a| a.installed).unwrap_or(0);
        self.assistant.agents = agents;
        self.assistant.connect = Some(connect);
    }

    pub(crate) fn toggle_assistant(&mut self) {
        if self.assistant.available() {
            self.assistant.open = !self.assistant.open;
        }
    }

    /// A tool call from the Assistant's agent: run, held for the user, or refused.
    pub fn assistant_call(&mut self, tool: &str, args: Value, reply: Reply) {
        let a = &mut self.assistant;
        if !a.in_turn {
            reply(Err(
                "FluidCraft runs the assistant's tools only while it answers a message".into(),
            ));
            return;
        }
        a.calls += 1;
        if a.calls > MAX_CALLS_PER_MESSAGE {
            reply(Err(format!(
                "this message has used its {MAX_CALLS_PER_MESSAGE} tool calls: stop and say what is left"
            )));
            return;
        }
        if replaces_circuit(tool) {
            a.next_id += 1;
            let id = a.next_id;
            let what = args
                .get("name")
                .and_then(Value::as_str)
                .map(|n| format!(" ({n})"))
                .unwrap_or_default();
            a.items.push(Item::Approval {
                id,
                text: format!("The assistant wants to replace the circuit: {tool}{what}."),
                answer: None,
            });
            a.parked.push(Parked {
                id,
                tool: tool.to_string(),
                args,
                reply,
            });
            return;
        }
        reply(self.agent_call(tool, &args));
    }

    fn answer(&mut self, id: u64, allow: bool) {
        let Some(i) = self.assistant.parked.iter().position(|p| p.id == id) else {
            return;
        };
        let p = self.assistant.parked.remove(i);
        for item in &mut self.assistant.items {
            if let Item::Approval { id: n, answer, .. } = item
                && *n == id
            {
                *answer = Some(allow);
            }
        }
        if allow {
            let result = self.agent_call(&p.tool, &p.args);
            (p.reply)(result);
        } else {
            (p.reply)(Err("the user declined".into()));
        }
    }

    fn decline_waiting(&mut self) {
        let ids: Vec<u64> = self.assistant.parked.iter().map(|p| p.id).collect();
        for id in ids {
            self.answer(id, false);
        }
    }

    fn end_turn(&mut self) {
        self.decline_waiting();
        self.assistant.in_turn = false;
        if let Some(mark) = self.assistant.mark.take() {
            // Everything the agent changed for this message is one undo step.
            self.editor.squash_since(mark);
        }
    }

    fn connect_agent(&mut self) {
        let Some(choice) = self.assistant.agents.get(self.assistant.selected).cloned() else {
            return;
        };
        if !choice.installed {
            self.assistant.items.push(Item::Notice(format!(
                "{} is not installed (looked for `{}`).",
                choice.name,
                choice.argv.join(" ")
            )));
            return;
        }
        let started = match &mut self.assistant.connect {
            Some(connect) => connect(&choice),
            None => Err("the Assistant needs the desktop app".into()),
        };
        match started {
            Ok(b) => {
                self.assistant.backend = Some(b);
                self.assistant.status = Some(Status::Starting);
            }
            Err(e) => {
                self.assistant.status = Some(Status::Failed(e.clone()));
                self.assistant.items.push(Item::Notice(e));
            }
        }
    }

    fn disconnect_agent(&mut self) {
        if let Some(mut b) = self.assistant.backend.take() {
            b.shutdown();
        }
        self.end_turn();
        self.assistant.status = Some(Status::Off);
    }

    fn send_message(&mut self) {
        let text = self.assistant.draft.trim().to_string();
        if text.is_empty() || self.assistant.in_turn {
            return;
        }
        if self.assistant.backend.is_none() {
            self.connect_agent();
        }
        if self.assistant.backend.is_none() {
            return;
        }
        self.assistant.draft.clear();
        self.assistant.items.push(Item::User(text.clone()));
        self.assistant.mark = Some(self.editor.undo_depth());
        self.assistant.calls = 0;
        self.assistant.in_turn = true;
        let sent = match &mut self.assistant.backend {
            Some(b) => b.prompt(&text),
            None => Err("not connected".into()),
        };
        if let Err(e) = sent {
            self.assistant.items.push(Item::Notice(e));
            self.end_turn();
        }
    }

    /// Take the agent's news, once per frame.
    pub(crate) fn assistant_tick(&mut self, ctx: &egui::Context) {
        let events = match &mut self.assistant.backend {
            Some(b) => b.poll(),
            None => return,
        };
        for event in &events {
            assistant::apply(&mut self.assistant.items, event);
            match event {
                Event::Ready { agent } => {
                    self.assistant.status = Some(Status::Ready(agent.clone()))
                }
                Event::TurnEnded { .. } => self.end_turn(),
                Event::SignIn(_) => {
                    self.end_turn();
                    self.assistant.status = Some(Status::Failed("sign-in needed".into()));
                }
                Event::Failed(why) => {
                    self.assistant.backend = None;
                    self.assistant.status = Some(Status::Failed(why.clone()));
                    self.end_turn();
                }
                _ => {}
            }
        }
        assistant::bound(&mut self.assistant.items);
        // Keep listening while the agent is busy.
        if self.assistant.backend.is_some() {
            let busy = self.assistant.in_turn || self.assistant.status() == Status::Starting;
            ctx.request_repaint_after(std::time::Duration::from_millis(if busy {
                30
            } else {
                250
            }));
        }
    }

    /// The Assistant panel's contents.
    pub(crate) fn assistant_panel(&mut self, ui: &mut Ui) {
        let t = Tokens::get();
        ui.horizontal(|ui| {
            ui.heading("Assistant");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    self.assistant.open = false;
                }
            });
        });
        self.agent_row(ui, &t);
        ui.separator();
        let bottom = 120.0;
        let height = (ui.available_height() - bottom).max(80.0);
        egui::ScrollArea::vertical()
            .max_height(height)
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show(ui, |ui| self.conversation(ui, &t));
        ui.separator();
        self.composer(ui);
    }

    fn agent_row(&mut self, ui: &mut Ui, t: &Tokens) {
        let names: Vec<String> = self
            .assistant
            .agents
            .iter()
            .map(|a| {
                if a.installed {
                    a.name.clone()
                } else {
                    format!("{} (not installed)", a.name)
                }
            })
            .collect();
        let connected = self.assistant.backend.is_some();
        ui.horizontal(|ui| {
            ui.add_enabled_ui(!connected, |ui| {
                egui::ComboBox::from_id_salt("assistant_agent")
                    .selected_text(
                        names
                            .get(self.assistant.selected)
                            .cloned()
                            .unwrap_or_default(),
                    )
                    .show_ui(ui, |ui| {
                        for (i, n) in names.iter().enumerate() {
                            ui.selectable_value(&mut self.assistant.selected, i, n);
                        }
                    });
            });
            if connected {
                if ui.button("Disconnect").clicked() {
                    self.disconnect_agent();
                }
            } else if ui.button("Connect").clicked() {
                self.connect_agent();
            }
        });
        let (text, colour) = match self.assistant.status() {
            Status::Off => ("Not connected".to_string(), t.text_dim),
            Status::Starting => ("Starting…".to_string(), t.text_dim),
            Status::Ready(agent) => (format!("Ready: {agent}"), t.accent),
            Status::Failed(why) => (format!("Not connected: {why}"), t.warning),
        };
        ui.label(RichText::new(text).small().color(colour));
    }

    fn conversation(&mut self, ui: &mut Ui, t: &Tokens) {
        if self.assistant.items.is_empty() {
            ui.label(
                RichText::new(
                    "Ask the assistant to build, change or test the circuit, for example \
                     \"add a pressure gauge on the cylinder's A line and run it\". It works on \
                     the circuit in this window; each message is one undo step.",
                )
                .color(t.text_dim),
            );
        }
        let mut answers = Vec::new();
        for item in &self.assistant.items {
            match item {
                Item::User(text) => {
                    egui::Frame::new()
                        .fill(t.accent_soft)
                        .corner_radius(t.radius_md)
                        .inner_margin(egui::Margin::same(t.space_6 as i8))
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(text.as_str()).wrap());
                        });
                }
                Item::Agent(text) => {
                    ui.add(egui::Label::new(text.as_str()).wrap().selectable(true));
                }
                Item::Thought(text) => {
                    let short: String = text.chars().take(300).collect();
                    ui.label(RichText::new(short).small().italics().color(t.text_dim));
                }
                Item::Tool { title, status, .. } => {
                    let name = title
                        .strip_prefix("mcp__fluidcraft-app__")
                        .unwrap_or(title.as_str());
                    ui.label(
                        RichText::new(format!("Tool {name}: {status}"))
                            .small()
                            .color(t.text_dim),
                    );
                }
                Item::Notice(text) => {
                    ui.label(RichText::new(text.as_str()).small().color(t.warning));
                }
                Item::Approval { id, text, answer } => {
                    egui::Frame::new()
                        .stroke(egui::Stroke::new(1.0, t.warning))
                        .corner_radius(t.radius_md)
                        .inner_margin(egui::Margin::same(t.space_6 as i8))
                        .show(ui, |ui| {
                            ui.add(egui::Label::new(text.as_str()).wrap());
                            match answer {
                                None => {
                                    ui.horizontal(|ui| {
                                        if ui.button("Allow").clicked() {
                                            answers.push((*id, true));
                                        }
                                        if ui.button("Deny").clicked() {
                                            answers.push((*id, false));
                                        }
                                    });
                                }
                                Some(true) => {
                                    ui.label(RichText::new("Allowed").small().color(t.text_dim));
                                }
                                Some(false) => {
                                    ui.label(RichText::new("Declined").small().color(t.text_dim));
                                }
                            }
                        });
                }
            }
            ui.add_space(t.space_4);
        }
        for (id, allow) in answers {
            self.answer(id, allow);
        }
    }

    fn composer(&mut self, ui: &mut Ui) {
        let busy = self.assistant.in_turn;
        let edit = ui.add(
            egui::TextEdit::multiline(&mut self.assistant.draft)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text("Message the assistant (Enter sends, Shift+Enter: new line)"),
        );
        // Enter sends; Shift+Enter keeps the new line.
        let enter =
            edit.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
        if enter && !busy {
            // The text edit already took the newline: drop it.
            while self.assistant.draft.ends_with('\n') {
                self.assistant.draft.pop();
            }
            self.send_message();
            edit.request_focus();
        }
        ui.horizontal(|ui| {
            if busy {
                if ui.button("Stop").clicked() {
                    if let Some(b) = &mut self.assistant.backend {
                        b.cancel();
                    }
                    self.decline_waiting();
                }
                ui.label(RichText::new("Working…").small());
            } else if ui
                .add_enabled(
                    !self.assistant.draft.trim().is_empty(),
                    egui::Button::new("Send"),
                )
                .clicked()
            {
                self.send_message();
            }
            if !self.assistant.items.is_empty() && !busy && ui.button("Clear").clicked() {
                self.assistant.items.clear();
            }
        });
    }

    /// The Assistant's state for agents and tests: whether a message is being answered.
    pub fn assistant_busy(&self) -> bool {
        self.assistant.in_turn
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    /// A backend that answers each message by itself, for the gate's tests.
    struct Scripted {
        events: Vec<Event>,
    }

    impl Backend for Scripted {
        fn poll(&mut self) -> Vec<Event> {
            std::mem::take(&mut self.events)
        }
        fn prompt(&mut self, _text: &str) -> Result<(), String> {
            self.events.push(Event::Ready {
                agent: "stub".into(),
            });
            Ok(())
        }
        fn cancel(&mut self) {}
        fn shutdown(&mut self) {}
    }

    fn app() -> FluidApp {
        let mut app = FluidApp::new();
        app.set_assistant(
            vec![AgentChoice {
                name: "Stub".into(),
                argv: vec!["stub".into()],
                installed: true,
            }],
            Box::new(|_| Ok(Box::new(Scripted { events: Vec::new() }) as Box<dyn Backend>)),
        );
        app
    }

    type Got = Arc<Mutex<Option<Result<Value, String>>>>;

    fn reply() -> (Got, Reply) {
        let got: Got = Arc::new(Mutex::new(None));
        let g = got.clone();
        (
            got,
            Box::new(move |r| *g.lock().unwrap_or_else(|e| e.into_inner()) = Some(r)),
        )
    }

    fn take(got: &Got) -> Option<Result<Value, String>> {
        got.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    #[test]
    fn tools_run_only_during_a_message_and_a_message_is_one_undo_step() {
        let mut app = app();
        let (got, r) = reply();
        app.assistant_call("inspect", json!({}), r);
        assert!(
            take(&got).is_some_and(|r| r.is_err()),
            "no message, no tools"
        );

        app.assistant.draft = "add two gauges".into();
        app.send_message();
        assert!(app.assistant_busy());
        let before = app.editor.doc.components.len();
        for _ in 0..2 {
            let (got, r) = reply();
            app.assistant_call(
                "add_component",
                json!({"kind": {"type": "PressureGauge"}, "x": 0, "y": 0}),
                r,
            );
            assert!(take(&got).is_some_and(|r| r.is_ok()));
        }
        app.end_turn();
        assert_eq!(app.editor.doc.components.len(), before + 2);
        app.undo();
        assert_eq!(
            app.editor.doc.components.len(),
            before,
            "one undo takes both back"
        );
    }

    #[test]
    fn replacing_the_circuit_waits_for_the_user() {
        let mut app = app();
        app.assistant.draft = "load the motor".into();
        app.send_message();
        let (got, r) = reply();
        app.assistant_call("load_example", json!({"name": "Hydraulic motor"}), r);
        assert!(take(&got).is_none(), "held");
        let id = app.assistant.parked.first().map(|p| p.id).unwrap_or(0);
        app.answer(id, true);
        assert!(take(&got).is_some_and(|r| r.is_ok()));
        assert_eq!(app.doc_name.as_deref(), Some("Hydraulic motor"));

        let (got, r) = reply();
        app.assistant_call("new_circuit", json!({}), r);
        app.end_turn();
        assert!(
            take(&got).is_some_and(|r| r.is_err()),
            "a question left open when the message ends is declined"
        );
    }
}
