//! The Assistant's direct model backend: an OpenAI-compatible chat completions endpoint (OpenAI,
//! Ollama, LM Studio, any URL) or an Anthropic-compatible Messages endpoint, with FluidCraft
//! running the tool loop itself. Its tool calls go through the same window endpoint and gate as
//! an ACP agent's. HTTP is the host's ([`Http`]); the key comes from the system keychain for the
//! connection only and is refused over plain HTTP to another computer. After SolidCraft's
//! `agent_chat/api_client.rs` (MIT OR Apache-2.0), much reduced.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use serde_json::{Value, json};

use crate::assistant::{Backend, ChoiceOption, Endpoint, Event, Protocol, SYSTEM_NOTE};

/// The Messages API version FluidCraft speaks.
pub const ANTHROPIC_VERSION: &str = "2026-10-21";
/// Most model requests one message may take (each round may run several tools).
pub const MAX_ROUNDS: usize = 60;
/// Longest tool result passed back to the model, bytes.
const MAX_RESULT: usize = 64 * 1024;
/// Output allowance per request (non-streaming).
const MAX_TOKENS: u64 = 16000;

/// The host's HTTP client: JSON in, JSON out.
pub trait Http: Send + Sync {
    fn post(&self, url: &str, headers: &[(String, String)], body: &Value) -> Result<Value, String>;
    fn get(&self, url: &str, headers: &[(String, String)]) -> Result<Value, String>;
}

/// Runs one of FluidCraft's tools (in the window, through the Assistant's gate).
pub type ToolRunner = Box<dyn FnMut(&str, &Value) -> Result<Value, String> + Send>;

enum Command {
    Prompt(String),
    Model(String),
}

pub struct ApiBackend {
    commands: Sender<Command>,
    events: Receiver<Event>,
    cancel: Arc<AtomicBool>,
}

fn base(e: &Endpoint) -> String {
    e.base_url.trim().trim_end_matches('/').to_string()
}

fn headers(e: &Endpoint, key: Option<&str>) -> Vec<(String, String)> {
    let mut h = Vec::new();
    match e.protocol {
        Protocol::Anthropic => {
            h.push(("anthropic-version".into(), ANTHROPIC_VERSION.into()));
            if let Some(k) = key {
                h.push(("x-api-key".into(), k.into()));
            }
            if uses_fallbacks(e) {
                h.push((
                    "anthropic-beta".into(),
                    "server-side-fallback-2026-07-01".into(),
                ));
            }
        }
        Protocol::OpenAi => {
            if let Some(k) = key {
                h.push(("authorization".into(), format!("Bearer {k}")));
            }
        }
    }
    h
}

/// Anthropic's own API with a model that takes server-side refusal fallbacks: a declined
/// request is answered by a fallback model instead of stopping.
fn uses_fallbacks(e: &Endpoint) -> bool {
    e.protocol == Protocol::Anthropic
        && base(e) == "https://api.anthropic.com"
        && matches!(
            e.model.as_str(),
            "claude-opus-5-5"
                | "claude-opus-5"
                | "claude-sonnet-5-5"
                | "claude-fable-5-2"
                | "claude-fable-5-1"
        )
}

/// FluidCraft's tools in the endpoint's format.
fn tool_list(protocol: Protocol) -> Vec<Value> {
    crate::tools::definitions()
        .into_iter()
        .filter_map(|t| {
            let name = t.get("name")?.clone();
            let description = t.get("description").cloned().unwrap_or(json!(""));
            let schema = t
                .get("inputSchema")
                .cloned()
                .unwrap_or(json!({"type": "object"}));
            Some(match protocol {
                Protocol::Anthropic => {
                    json!({"name": name, "description": description, "input_schema": schema})
                }
                Protocol::OpenAi => json!({"type": "function", "function":
                    {"name": name, "description": description, "parameters": schema}}),
            })
        })
        .collect()
}

/// A tool result as text for the model, bounded.
fn result_text(result: &Result<Value, String>) -> (String, bool) {
    let (mut text, error) = match result {
        Ok(v) => (v.to_string(), false),
        Err(e) => (e.clone(), true),
    };
    if text.len() > MAX_RESULT {
        let mut cut = MAX_RESULT;
        while cut > 0 && !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str(" … (cut)");
    }
    (text, error)
}

/// The conversation with one endpoint, run on its own thread.
struct Conversation {
    endpoint: Endpoint,
    key: Option<String>,
    http: Arc<dyn Http>,
    tools: ToolRunner,
    messages: Vec<Value>,
    cancel: Arc<AtomicBool>,
    events: Sender<Event>,
}

impl Conversation {
    fn emit(&self, e: Event) {
        let _ = self.events.send(e);
    }

    /// The endpoint's models, or just the configured one when it cannot list them.
    fn models(&self) -> Vec<String> {
        let url = match self.endpoint.protocol {
            Protocol::Anthropic => format!("{}/v1/models", base(&self.endpoint)),
            Protocol::OpenAi => format!("{}/models", base(&self.endpoint)),
        };
        let mut list: Vec<String> = self
            .http
            .get(&url, &headers(&self.endpoint, self.key.as_deref()))
            .ok()
            .and_then(|v| v.get("data").and_then(Value::as_array).cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(|m| m.get("id").and_then(Value::as_str).map(str::to_string))
            .take(500)
            .collect();
        if !self.endpoint.model.is_empty() && !list.contains(&self.endpoint.model) {
            list.insert(0, self.endpoint.model.clone());
        }
        list
    }

    fn offer_models(&mut self) {
        let models = self.models();
        if self.endpoint.model.is_empty()
            && let Some(first) = models.first()
        {
            self.endpoint.model = first.clone();
        }
        self.emit(Event::Options(vec![ChoiceOption {
            id: "model".into(),
            name: "Model".into(),
            current: self.endpoint.model.clone(),
            values: models.iter().map(|m| (m.clone(), m.clone())).collect(),
        }]));
    }

    fn request(&self) -> Result<Value, String> {
        let e = &self.endpoint;
        let (url, body) = match e.protocol {
            Protocol::Anthropic => {
                let mut body = json!({"model": e.model, "max_tokens": MAX_TOKENS,
                    "system": SYSTEM_NOTE, "messages": self.messages,
                    "tools": tool_list(Protocol::Anthropic)});
                if uses_fallbacks(e)
                    && let Some(b) = body.as_object_mut()
                {
                    b.insert("fallbacks".into(), json!("default"));
                }
                (format!("{}/v1/messages", base(e)), body)
            }
            Protocol::OpenAi => {
                let mut messages = vec![json!({"role": "system", "content": SYSTEM_NOTE})];
                messages.extend(self.messages.iter().cloned());
                (
                    format!("{}/chat/completions", base(e)),
                    json!({"model": e.model, "messages": messages,
                        "tools": tool_list(Protocol::OpenAi)}),
                )
            }
        };
        self.http
            .post(&url, &headers(e, self.key.as_deref()), &body)
    }

    /// Answer one user message: request, run the tools asked for, repeat.
    fn answer(&mut self, text: &str) {
        self.messages.push(match self.endpoint.protocol {
            Protocol::Anthropic => {
                json!({"role": "user", "content": [{"type": "text", "text": text}]})
            }
            Protocol::OpenAi => json!({"role": "user", "content": text}),
        });
        for _ in 0..MAX_ROUNDS {
            if self.cancel.swap(false, Ordering::Relaxed) {
                self.emit(Event::TurnEnded {
                    reason: "cancelled".into(),
                });
                return;
            }
            let reply = match self.request() {
                Ok(r) => r,
                Err(e) => {
                    self.emit(Event::Notice(format!("The model endpoint: {e}")));
                    self.emit(Event::TurnEnded {
                        reason: "error".into(),
                    });
                    return;
                }
            };
            let more = match self.endpoint.protocol {
                Protocol::Anthropic => self.anthropic_round(&reply),
                Protocol::OpenAi => self.openai_round(&reply),
            };
            match more {
                Ok(true) => continue,
                Ok(false) => return,
                Err(e) => {
                    self.emit(Event::Notice(e));
                    self.emit(Event::TurnEnded {
                        reason: "error".into(),
                    });
                    return;
                }
            }
        }
        self.emit(Event::Notice(format!(
            "Stopped after {MAX_ROUNDS} model requests for one message."
        )));
        self.emit(Event::TurnEnded {
            reason: "max_rounds".into(),
        });
    }

    fn run_tool(&mut self, id: &str, name: &str, input: &Value) -> Result<Value, String> {
        self.emit(Event::Tool {
            id: id.into(),
            title: name.into(),
            status: "in_progress".into(),
        });
        let result = (self.tools)(name, input);
        let status = if result.is_ok() {
            "completed"
        } else {
            "failed"
        };
        self.emit(Event::Tool {
            id: id.into(),
            title: String::new(),
            status: status.into(),
        });
        result
    }

    /// One Anthropic Messages reply; true when tools ran and the model should go on.
    fn anthropic_round(&mut self, reply: &Value) -> Result<bool, String> {
        if let Some(err) = reply.get("error") {
            return Err(format!("the model endpoint refused: {err}"));
        }
        let content = reply
            .get("content")
            .and_then(Value::as_array)
            .cloned()
            .ok_or("the model's reply has no content")?;
        let stop = reply
            .get("stop_reason")
            .and_then(Value::as_str)
            .unwrap_or("");
        // The whole content goes back unchanged (thinking and fallback blocks included).
        self.messages
            .push(json!({"role": "assistant", "content": content}));
        let mut results = Vec::new();
        for block in &content {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(t) = block.get("text").and_then(Value::as_str) {
                        self.emit(Event::Text(t.to_string()));
                    }
                }
                Some("tool_use") => {
                    let id = block
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let name = block
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let input = block.get("input").cloned().unwrap_or(json!({}));
                    let (text, error) = result_text(&self.run_tool(&id, &name, &input));
                    results.push(json!({"type": "tool_result", "tool_use_id": id,
                        "content": text, "is_error": error}));
                }
                _ => {}
            }
        }
        if stop == "refusal" {
            self.emit(Event::Notice("The model declined this request.".into()));
        }
        if results.is_empty() || stop != "tool_use" {
            if !results.is_empty() {
                // Tool calls without a tool_use stop (should not happen): answer them anyway.
                self.messages
                    .push(json!({"role": "user", "content": results}));
            }
            self.emit(Event::TurnEnded {
                reason: if stop.is_empty() {
                    "end_turn".into()
                } else {
                    stop.into()
                },
            });
            return Ok(false);
        }
        // All of a round's results in one user message.
        self.messages
            .push(json!({"role": "user", "content": results}));
        Ok(true)
    }

    /// One chat completions reply; true when tools ran and the model should go on.
    fn openai_round(&mut self, reply: &Value) -> Result<bool, String> {
        if let Some(err) = reply.get("error") {
            return Err(format!("the model endpoint refused: {err}"));
        }
        let choice = reply
            .pointer("/choices/0")
            .cloned()
            .ok_or("the model's reply has no choices")?;
        let message = choice.get("message").cloned().unwrap_or(json!({}));
        if let Some(t) = message.get("content").and_then(Value::as_str)
            && !t.is_empty()
        {
            self.emit(Event::Text(t.to_string()));
        }
        let calls = message
            .get("tool_calls")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut kept = json!({"role": "assistant", "content": message.get("content").cloned().unwrap_or(Value::Null)});
        if !calls.is_empty()
            && let Some(k) = kept.as_object_mut()
        {
            k.insert("tool_calls".into(), json!(calls));
        }
        self.messages.push(kept);
        if calls.is_empty() {
            let reason = choice
                .get("finish_reason")
                .and_then(Value::as_str)
                .unwrap_or("stop");
            self.emit(Event::TurnEnded {
                reason: reason.into(),
            });
            return Ok(false);
        }
        for call in &calls {
            let id = call
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let name = call
                .pointer("/function/name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let args = call
                .pointer("/function/arguments")
                .and_then(Value::as_str)
                .map(|a| serde_json::from_str::<Value>(a).unwrap_or(json!({})))
                .unwrap_or(json!({}));
            let (text, error) = result_text(&self.run_tool(&id, &name, &args));
            let content = if error {
                format!("Error: {text}")
            } else {
                text
            };
            self.messages
                .push(json!({"role": "tool", "tool_call_id": id, "content": content}));
        }
        Ok(true)
    }
}

impl ApiBackend {
    /// Start a conversation with `endpoint`. `key` is from the keychain (refused over plain
    /// HTTP to another computer); `tools` runs FluidCraft's tools.
    pub fn start(
        endpoint: Endpoint,
        key: Option<String>,
        http: Arc<dyn Http>,
        tools: ToolRunner,
    ) -> Result<Self, String> {
        endpoint.validate()?;
        if key.is_some() && endpoint.base_url.trim().starts_with("http://") && !endpoint.is_local()
        {
            return Err(
                "a key is never sent over plain http:// to another computer: use https://".into(),
            );
        }
        if endpoint.needs_key && key.is_none() {
            return Err(format!(
                "{} needs a key: add it in the endpoint's settings",
                endpoint.name
            ));
        }
        let (commands, inbox) = mpsc::channel::<Command>();
        let (events_tx, events) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut convo = Conversation {
            endpoint,
            key,
            http,
            tools,
            messages: Vec::new(),
            cancel: cancel.clone(),
            events: events_tx,
        };
        thread::Builder::new()
            .name("fluidcraft-api".into())
            .spawn(move || {
                convo.offer_models();
                convo.emit(Event::Ready {
                    agent: format!("{} ({})", convo.endpoint.name, convo.endpoint.model),
                });
                while let Ok(cmd) = inbox.recv() {
                    match cmd {
                        Command::Prompt(text) => {
                            convo.cancel.store(false, Ordering::Relaxed);
                            convo.answer(&text);
                        }
                        Command::Model(m) => {
                            convo.endpoint.model = m;
                            // A different model starts a fresh conversation.
                            convo.messages.clear();
                            convo.offer_models();
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            commands,
            events,
            cancel,
        })
    }
}

impl Backend for ApiBackend {
    fn poll(&mut self) -> Vec<Event> {
        self.events.try_iter().take(512).collect()
    }

    fn prompt(&mut self, text: &str) -> Result<(), String> {
        self.commands
            .send(Command::Prompt(text.to_string()))
            .map_err(|_| "the endpoint's connection has ended: Connect again".to_string())
    }

    fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    fn shutdown(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        // Dropping the sender ends the worker once it finishes the current request.
        let (dead, _) = mpsc::channel();
        self.commands = dead;
    }

    fn set_option(&mut self, id: &str, value: &str) -> Result<(), String> {
        if id != "model" || value.is_empty() || value.len() > 200 {
            return Err("unknown setting".into());
        }
        self.commands
            .send(Command::Model(value.to_string()))
            .map_err(|_| "the endpoint's connection has ended".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use std::time::Duration;

    /// A request the fake endpoint received: URL, headers, body.
    type Sent = (String, Vec<(String, String)>, Value);

    /// Answers posts from a script and records what was sent.
    struct Scripted {
        replies: Mutex<Vec<Value>>,
        sent: Mutex<Vec<Sent>>,
    }

    impl Http for Scripted {
        fn post(&self, url: &str, h: &[(String, String)], body: &Value) -> Result<Value, String> {
            if let Ok(mut s) = self.sent.lock() {
                s.push((url.to_string(), h.to_vec(), body.clone()));
            }
            let mut r = self.replies.lock().map_err(|_| "lock".to_string())?;
            if r.is_empty() {
                Err("no more replies".into())
            } else {
                Ok(r.remove(0))
            }
        }
        fn get(&self, _url: &str, _h: &[(String, String)]) -> Result<Value, String> {
            Ok(json!({"data": [{"id": "model-a"}, {"id": "model-b"}]}))
        }
    }

    fn run(
        endpoint: Endpoint,
        key: Option<&str>,
        replies: Vec<Value>,
    ) -> (Vec<Event>, Arc<Scripted>, Vec<String>) {
        let http = Arc::new(Scripted {
            replies: Mutex::new(replies),
            sent: Mutex::new(Vec::new()),
        });
        let ran = Arc::new(Mutex::new(Vec::new()));
        let r = ran.clone();
        let tools: ToolRunner = Box::new(move |name, _args| {
            if let Ok(mut v) = r.lock() {
                v.push(name.to_string());
            }
            Ok(json!({"components": 3}))
        });
        let mut b = ApiBackend::start(endpoint, key.map(str::to_string), http.clone(), tools)
            .unwrap_or_else(|e| panic!("{e}"));
        b.prompt("how many parts?")
            .unwrap_or_else(|e| panic!("{e}"));
        let mut events = Vec::new();
        for _ in 0..200 {
            events.extend(b.poll());
            if events.iter().any(|e| matches!(e, Event::TurnEnded { .. })) {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let names = ran.lock().map(|v| v.clone()).unwrap_or_default();
        (events, http, names)
    }

    #[test]
    fn anthropic_tool_loop_runs_tools_and_passes_content_back() {
        let endpoint = Endpoint::presets().remove(0);
        let (events, http, ran) = run(
            endpoint,
            Some("sk-test"),
            vec![
                json!({"content": [{"type": "thinking", "thinking": ""},
                {"type": "text", "text": "Let me look."},
                {"type": "tool_use", "id": "t1", "name": "inspect", "input": {}}],
                "stop_reason": "tool_use"}),
                json!({"content": [{"type": "text", "text": "It has 3 parts."}], "stop_reason": "end_turn"}),
            ],
        );
        assert_eq!(ran, vec!["inspect"]);
        assert!(
            events.contains(&Event::Text("It has 3 parts.".into())),
            "{events:?}"
        );
        assert!(events.contains(&Event::TurnEnded {
            reason: "end_turn".into()
        }));
        let sent = http.sent.lock().map(|s| s.clone()).unwrap_or_default();
        let (url, headers, second) = &sent[1];
        assert_eq!(url, "https://api.anthropic.com/v1/messages");
        assert!(
            headers
                .iter()
                .any(|(k, v)| k == "anthropic-version" && v == ANTHROPIC_VERSION)
        );
        assert!(
            headers
                .iter()
                .any(|(k, v)| k == "x-api-key" && v == "sk-test")
        );
        assert_eq!(
            second["fallbacks"], "default",
            "refusal fallbacks on for Opus 5.5"
        );
        // The assistant turn goes back unchanged, thinking block included, then one user
        // message with the round's results.
        assert_eq!(second["messages"][1]["content"][0]["type"], "thinking");
        assert_eq!(second["messages"][2]["content"][0]["type"], "tool_result");
        assert_eq!(second["messages"][2]["content"][0]["tool_use_id"], "t1");
        assert!(
            second["tools"]
                .as_array()
                .is_some_and(|t| t.iter().any(|t| t["name"] == "inspect"))
        );
    }

    #[test]
    fn openai_tool_loop_runs_tools() {
        let mut endpoint = Endpoint::presets().remove(2); // Ollama, local, no key
        endpoint.model = "qwen".into();
        let (events, http, ran) = run(
            endpoint,
            None,
            vec![
                json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
                {"id": "c1", "type": "function", "function": {"name": "inspect", "arguments": "{}"}}]},
                "finish_reason": "tool_calls"}]}),
                json!({"choices": [{"message": {"role": "assistant", "content": "3 parts."}, "finish_reason": "stop"}]}),
            ],
        );
        assert_eq!(ran, vec!["inspect"]);
        assert!(events.contains(&Event::Text("3 parts.".into())));
        let sent = http.sent.lock().map(|s| s.clone()).unwrap_or_default();
        let (url, headers, second) = &sent[1];
        assert_eq!(url, "http://localhost:11434/v1/chat/completions");
        assert!(headers.is_empty(), "no key for a local server");
        assert_eq!(second["messages"][0]["role"], "system");
        assert_eq!(second["messages"][3]["role"], "tool");
        assert_eq!(second["messages"][3]["tool_call_id"], "c1");
        // Models were listed for the picker.
        assert!(events.iter().any(
            |e| matches!(e, Event::Options(o) if o[0].current == "qwen" && o[0].values.len() == 3)
        ));
    }

    #[test]
    fn keys_are_guarded() {
        let tools = || -> ToolRunner { Box::new(|_, _| Ok(json!({}))) };
        let http: Arc<dyn Http> = Arc::new(Scripted {
            replies: Mutex::new(vec![]),
            sent: Mutex::new(vec![]),
        });
        let mut remote = Endpoint::presets().remove(1);
        remote.base_url = "http://example.com/v1".into();
        assert!(
            ApiBackend::start(remote, Some("k".into()), http.clone(), tools()).is_err(),
            "no key over plain http to another computer"
        );
        let cloud = Endpoint::presets().remove(0);
        assert!(
            ApiBackend::start(cloud, None, http, tools()).is_err(),
            "a cloud endpoint needs its key"
        );
    }
}
