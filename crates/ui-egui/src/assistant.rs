//! The in-app Assistant: a panel (or its own window) where the user talks to a coding agent they
//! already have, or to a model endpoint they set up, and it works on the open circuit through
//! FluidCraft's tools. The desktop host supplies the agents, how to start one and the system
//! keychain ([`FluidApp::set_assistant`]); the tools the agent calls come back here through
//! [`FluidApp::assistant_call`], the gate: they run only while it answers a message, replacing
//! the circuit waits for the user's Allow, and each message is one undo step.

use egui::{RichText, Ui};
use fluidcraft_agent::assistant::{
    self, AgentChoice, Backend, ChoiceOption, Endpoint, Event, Item, Protocol,
};
use serde_json::Value;
use solidcraft_theme::Tokens;

use crate::{FluidApp, markdown};

/// How a tool call's answer goes back to the agent.
pub type Reply = Box<dyn FnOnce(Result<Value, String>) + Send>;
/// How the host starts an agent or connects an endpoint.
pub type Connect = Box<dyn FnMut(&AgentChoice) -> Result<Box<dyn Backend>, String>>;

/// The system keychain, where endpoint keys live (never in FluidCraft's settings).
pub trait Keychain {
    fn save(&self, id: &str, key: &str) -> Result<(), String>;
    fn has(&self, id: &str) -> bool;
    fn delete(&self, id: &str) -> Result<(), String>;
}

/// Most tool calls the agent may make for one message.
pub const MAX_CALLS_PER_MESSAGE: usize = 400;
/// Most endpoints a user may set up.
pub const MAX_ENDPOINTS: usize = 32;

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

/// The endpoint being added or edited, with the key typed for it (kept only until saved).
struct Draft {
    endpoint: Endpoint,
    /// Index of the endpoint it edits, or none for a new one.
    editing: Option<usize>,
    key: String,
}

#[derive(Default)]
pub struct Assistant {
    pub open: bool,
    /// In its own window instead of the side panel.
    pub detached: bool,
    /// The coding agents FluidCraft knows (from the host).
    pub agents: Vec<AgentChoice>,
    /// The model endpoints the user set up (saved with the preferences, keys excepted).
    pub endpoints: Vec<Endpoint>,
    pub selected: usize,
    connect: Option<Connect>,
    keychain: Option<Box<dyn Keychain>>,
    backend: Option<Box<dyn Backend>>,
    pub status: Option<Status>,
    pub options: Vec<ChoiceOption>,
    pub items: Vec<Item>,
    pub draft: String,
    /// Tell the agent what is selected on the sheet with the next message.
    pub attach_selection: bool,
    pub in_turn: bool,
    /// The undo depth when the message was sent.
    mark: Option<usize>,
    calls: usize,
    parked: Vec<Parked>,
    next_id: u64,
    editor: Option<Draft>,
    show_endpoints: bool,
}

impl Assistant {
    pub fn available(&self) -> bool {
        self.connect.is_some()
    }

    fn status(&self) -> Status {
        self.status.clone().unwrap_or(Status::Off)
    }

    /// Coding agents first, then the user's endpoints.
    pub fn choices(&self) -> Vec<AgentChoice> {
        self.agents
            .iter()
            .cloned()
            .chain(self.endpoints.iter().map(|e| AgentChoice {
                name: e.name.clone(),
                argv: Vec::new(),
                installed: true,
                endpoint: Some(e.clone()),
            }))
            .collect()
    }
}

impl FluidApp {
    /// Offer the Assistant (desktop): the coding agents FluidCraft knows, how to start one or
    /// connect an endpoint, and the system keychain for endpoint keys.
    pub fn set_assistant(
        &mut self,
        agents: Vec<AgentChoice>,
        connect: Connect,
        keychain: Option<Box<dyn Keychain>>,
    ) {
        self.assistant.selected = agents.iter().position(|a| a.installed).unwrap_or(0);
        self.assistant.agents = agents;
        self.assistant.connect = Some(connect);
        self.assistant.keychain = keychain;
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
        let Some(choice) = self
            .assistant
            .choices()
            .get(self.assistant.selected)
            .cloned()
        else {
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
                self.assistant.options.clear();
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
        self.assistant.options.clear();
        self.assistant.status = Some(Status::Off);
    }

    /// What is selected on the sheet, for the agent.
    fn selection_note(&self) -> Option<String> {
        let ids = self.selected_components();
        if ids.is_empty() {
            return None;
        }
        let parts: Vec<String> = ids
            .iter()
            .filter_map(|id| self.editor.doc.component(*id))
            .map(|c| {
                let label = if c.label.is_empty() {
                    "(no label)"
                } else {
                    &c.label
                };
                format!("{label} (id {}, {})", c.id.0, c.kind.display_name())
            })
            .collect();
        Some(format!("[Selected on the sheet: {}]", parts.join(", ")))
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
        let prompt = match (self.assistant.attach_selection, self.selection_note()) {
            (true, Some(note)) => format!("{note}\n\n{text}"),
            _ => text.clone(),
        };
        self.assistant.draft.clear();
        self.assistant.items.push(Item::User(prompt.clone()));
        self.assistant.mark = Some(self.editor.undo_depth());
        self.assistant.calls = 0;
        self.assistant.in_turn = true;
        let sent = match &mut self.assistant.backend {
            Some(b) => b.prompt(&prompt),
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
                    self.assistant.status = Some(Status::Ready(agent.clone()));
                }
                Event::Options(o) => self.assistant.options = o.clone(),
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

    /// The Assistant as its own window, when popped out.
    pub(crate) fn assistant_window(&mut self, ctx: &egui::Context) {
        if !(self.assistant.open && self.assistant.detached) {
            return;
        }
        let id = egui::ViewportId::from_hash_of("fluidcraft_assistant");
        let builder = egui::ViewportBuilder::default()
            .with_title("FluidCraft Assistant")
            .with_inner_size([420.0, 640.0])
            .with_min_inner_size([300.0, 360.0]);
        ctx.show_viewport_immediate(id, builder, |ctx, _class| {
            if ctx.input(|i| i.viewport().close_requested()) {
                // Closing the window docks the Assistant again.
                self.assistant.detached = false;
            }
            egui::CentralPanel::default().show(ctx, |ui| self.assistant_panel(ui));
        });
    }

    /// The Assistant's contents (side panel or window).
    pub(crate) fn assistant_panel(&mut self, ui: &mut Ui) {
        let t = Tokens::get();
        ui.horizontal(|ui| {
            ui.heading("Assistant");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    self.assistant.open = false;
                }
                let label = if self.assistant.detached {
                    "Dock"
                } else {
                    "Pop out"
                };
                if ui.button(label).clicked() {
                    self.assistant.detached = !self.assistant.detached;
                }
            });
        });
        self.agent_row(ui, &t);
        self.option_row(ui);
        if self.assistant.show_endpoints {
            ui.separator();
            self.endpoints_ui(ui, &t);
        }
        ui.separator();
        let bottom = 140.0;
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
        let choices = self.assistant.choices();
        let names: Vec<String> = choices
            .iter()
            .map(|a| match (&a.endpoint, a.installed) {
                (Some(_), _) => format!("{} (endpoint)", a.name),
                (None, true) => a.name.clone(),
                (None, false) => format!("{} (not installed)", a.name),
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
            if ui.button("Endpoints").clicked() {
                self.assistant.show_endpoints = !self.assistant.show_endpoints;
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

    /// The agent's or endpoint's settings: model, mode, reasoning effort …
    fn option_row(&mut self, ui: &mut Ui) {
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            for o in &self.assistant.options {
                let current = o
                    .values
                    .iter()
                    .find(|(v, _)| *v == o.current)
                    .map_or(o.current.clone(), |(_, l)| l.clone());
                ui.label(RichText::new(&o.name).small());
                egui::ComboBox::from_id_salt(("assistant_option", &o.id))
                    .selected_text(current)
                    .show_ui(ui, |ui| {
                        for (value, label) in &o.values {
                            if ui.selectable_label(*value == o.current, label).clicked() {
                                change = Some((o.id.clone(), value.clone()));
                            }
                        }
                    });
            }
        });
        if let Some((id, value)) = change
            && let Some(b) = &mut self.assistant.backend
            && let Err(e) = b.set_option(&id, &value)
        {
            self.assistant.items.push(Item::Notice(e));
        }
    }

    /// The user's model endpoints: list, add from a preset, edit, remove; keys go to the
    /// system keychain.
    fn endpoints_ui(&mut self, ui: &mut Ui, t: &Tokens) {
        if self.assistant.editor.is_some() {
            self.endpoint_form(ui, t);
            return;
        }
        let mut edit = None;
        let mut remove = None;
        for (i, e) in self.assistant.endpoints.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(&e.name);
                ui.label(RichText::new(&e.base_url).small().color(t.text_dim));
                if ui.small_button("Edit").clicked() {
                    edit = Some(i);
                }
                if ui.small_button("Remove").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            let e = self.assistant.endpoints.remove(i);
            if let Some(k) = &self.assistant.keychain {
                let _ = k.delete(&e.id);
            }
            self.assistant.selected = 0;
        }
        if let Some(i) = edit
            && let Some(e) = self.assistant.endpoints.get(i)
        {
            self.assistant.editor = Some(Draft {
                endpoint: e.clone(),
                editing: Some(i),
                key: String::new(),
            });
        }
        if self.assistant.endpoints.len() < MAX_ENDPOINTS {
            ui.horizontal_wrapped(|ui| {
                ui.label("Add:");
                for preset in Endpoint::presets() {
                    if ui.small_button(&preset.name).clicked() {
                        let mut e = preset.clone();
                        e.id = self.fresh_endpoint_id(&preset.id);
                        self.assistant.editor = Some(Draft {
                            endpoint: e,
                            editing: None,
                            key: String::new(),
                        });
                    }
                }
            });
        }
    }

    fn fresh_endpoint_id(&self, base: &str) -> String {
        let taken = |id: &str| self.assistant.endpoints.iter().any(|e| e.id == id);
        if !taken(base) {
            return base.to_string();
        }
        (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|id| !taken(id))
            .unwrap_or_else(|| base.to_string())
    }

    fn endpoint_form(&mut self, ui: &mut Ui, t: &Tokens) {
        let has_key = self.assistant.editor.as_ref().is_some_and(|d| {
            self.assistant
                .keychain
                .as_ref()
                .is_some_and(|k| k.has(&d.endpoint.id))
        });
        let Some(draft) = &mut self.assistant.editor else {
            return;
        };
        let mut save = false;
        let mut cancel = false;
        egui::Grid::new("endpoint_form")
            .num_columns(2)
            .show(ui, |ui| {
                ui.label("Name");
                ui.text_edit_singleline(&mut draft.endpoint.name);
                ui.end_row();
                ui.label("Speaks");
                egui::ComboBox::from_id_salt("endpoint_protocol")
                    .selected_text(match draft.endpoint.protocol {
                        Protocol::OpenAi => "OpenAI-compatible",
                        Protocol::Anthropic => "Anthropic-compatible",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut draft.endpoint.protocol,
                            Protocol::OpenAi,
                            "OpenAI-compatible",
                        );
                        ui.selectable_value(
                            &mut draft.endpoint.protocol,
                            Protocol::Anthropic,
                            "Anthropic-compatible",
                        );
                    });
                ui.end_row();
                ui.label("URL");
                ui.text_edit_singleline(&mut draft.endpoint.base_url);
                ui.end_row();
                ui.label("Model");
                ui.add(
                    egui::TextEdit::singleline(&mut draft.endpoint.model)
                        .hint_text("empty: pick from the endpoint's list"),
                );
                ui.end_row();
                ui.label("Key");
                ui.vertical(|ui| {
                    ui.checkbox(&mut draft.endpoint.needs_key, "needs a key");
                    if draft.endpoint.needs_key {
                        ui.add(
                            egui::TextEdit::singleline(&mut draft.key)
                                .password(true)
                                .hint_text(if has_key {
                                    "a key is saved (type to replace)"
                                } else {
                                    "paste the key"
                                }),
                        );
                    }
                });
                ui.end_row();
            });
        ui.label(
            RichText::new("Keys go to the system keychain, never into FluidCraft's settings.")
                .small()
                .color(t.text_dim),
        );
        ui.horizontal(|ui| {
            if ui.button("Save").clicked() {
                save = true;
            }
            if ui.button("Cancel").clicked() {
                cancel = true;
            }
        });
        if cancel {
            self.assistant.editor = None;
            return;
        }
        if !save {
            return;
        }
        let Some(draft) = self.assistant.editor.take() else {
            return;
        };
        if let Err(e) = draft.endpoint.validate() {
            self.assistant.items.push(Item::Notice(e));
            self.assistant.editor = Some(draft);
            return;
        }
        if !draft.key.trim().is_empty() {
            let saved = match &self.assistant.keychain {
                Some(k) => k.save(&draft.endpoint.id, draft.key.trim()),
                None => Err("no system keychain here".into()),
            };
            if let Err(e) = saved {
                self.assistant
                    .items
                    .push(Item::Notice(format!("The key was not saved: {e}")));
            }
        }
        match draft.editing {
            Some(i) if i < self.assistant.endpoints.len() => {
                if let Some(slot) = self.assistant.endpoints.get_mut(i) {
                    *slot = draft.endpoint;
                }
            }
            _ => self.assistant.endpoints.push(draft.endpoint),
        }
    }

    fn conversation(&mut self, ui: &mut Ui, t: &Tokens) {
        if self.assistant.items.is_empty() {
            ui.label(
                RichText::new(
                    "Ask the assistant to build, change or test the circuit, for example \
                     \"add a pressure gauge on the cylinder's A line and run it\". It works on \
                     the circuit in this window; each message is one undo step. Pick a coding \
                     agent you have, or set up a model endpoint under Endpoints.",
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
                Item::Agent(text) => markdown::show(ui, text),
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
        let selected = !self.selected_components().is_empty();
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
            ui.add_enabled(
                selected,
                egui::Checkbox::new(&mut self.assistant.attach_selection, "Attach selection"),
            );
            if !self.assistant.items.is_empty() && !busy && ui.button("Clear").clicked() {
                self.assistant.items.clear();
            }
        });
    }

    /// The Assistant is answering a message.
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
        prompts: Arc<Mutex<Vec<String>>>,
    }

    impl Backend for Scripted {
        fn poll(&mut self) -> Vec<Event> {
            std::mem::take(&mut self.events)
        }
        fn prompt(&mut self, text: &str) -> Result<(), String> {
            if let Ok(mut p) = self.prompts.lock() {
                p.push(text.to_string());
            }
            self.events.push(Event::Ready {
                agent: "stub".into(),
            });
            Ok(())
        }
        fn cancel(&mut self) {}
        fn shutdown(&mut self) {}
    }

    struct MemoryKeys(Mutex<Vec<(String, String)>>);

    impl Keychain for MemoryKeys {
        fn save(&self, id: &str, key: &str) -> Result<(), String> {
            self.0
                .lock()
                .map_err(|_| "lock")?
                .push((id.into(), key.into()));
            Ok(())
        }
        fn has(&self, id: &str) -> bool {
            self.0.lock().is_ok_and(|k| k.iter().any(|(i, _)| i == id))
        }
        fn delete(&self, id: &str) -> Result<(), String> {
            self.0.lock().map_err(|_| "lock")?.retain(|(i, _)| i != id);
            Ok(())
        }
    }

    fn app_with(prompts: Arc<Mutex<Vec<String>>>) -> FluidApp {
        let mut app = FluidApp::new();
        app.set_assistant(
            vec![AgentChoice {
                name: "Stub".into(),
                argv: vec!["stub".into()],
                installed: true,
                endpoint: None,
            }],
            Box::new(move |_| {
                Ok(Box::new(Scripted {
                    events: Vec::new(),
                    prompts: prompts.clone(),
                }) as Box<dyn Backend>)
            }),
            Some(Box::new(MemoryKeys(Mutex::new(Vec::new())))),
        );
        app
    }

    fn app() -> FluidApp {
        app_with(Arc::new(Mutex::new(Vec::new())))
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

    #[test]
    fn the_selection_goes_with_the_message_when_attached() {
        let prompts = Arc::new(Mutex::new(Vec::new()));
        let mut app = app_with(prompts.clone());
        let first = app.editor.doc.components.first().map(|c| c.id);
        if let Some(id) = first {
            app.selection = crate::Selection::Component(id);
        }
        app.assistant.attach_selection = true;
        app.assistant.draft = "what is this?".into();
        app.send_message();
        let sent = prompts.lock().map(|p| p.clone()).unwrap_or_default();
        assert!(sent[0].starts_with("[Selected on the sheet: "), "{sent:?}");
        assert!(sent[0].ends_with("what is this?"));
    }

    #[test]
    fn endpoints_are_offered_after_the_agents_and_their_ids_stay_unique() {
        let mut app = app();
        let mut e = Endpoint::presets().remove(2);
        e.id = app.fresh_endpoint_id("ollama");
        app.assistant.endpoints.push(e);
        assert_eq!(app.fresh_endpoint_id("ollama"), "ollama-2");
        let choices = app.assistant.choices();
        assert_eq!(choices.len(), 2);
        assert!(choices[1].endpoint.is_some());
    }
}
