//! The Assistant's direct model backend: an OpenAI-compatible chat completions endpoint (OpenAI,
//! Ollama, LM Studio, any URL) or an Anthropic-compatible Messages endpoint, with FluidCraft
//! running the tool loop itself. Answers stream (server-sent events), so text shows as it
//! arrives; an endpoint that answers in one piece instead is read that way. Tool calls go through
//! the same window endpoint and gate as an ACP agent's. HTTP is the host's ([`Http`]); the key
//! comes from the system keychain for the connection only and is refused over plain HTTP to
//! another computer. After SolidCraft's `agent_chat/api_client.rs` (MIT OR Apache-2.0), reduced.

use std::collections::BTreeMap;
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
/// Output allowance per request: streamed requests have no HTTP timeout to fear.
const MAX_TOKENS: u64 = 64000;
/// Most text kept from a reply that is not an event stream, bytes.
const MAX_PLAIN_REPLY: usize = 32 << 20;
/// What the model is told when the user stops an answer.
const STOPPED: &str = "(stopped by the user)";

/// The host's HTTP client.
pub trait Http: Send + Sync {
    fn get(&self, url: &str, headers: &[(String, String)]) -> Result<Value, String>;
    /// POST `body` and hand the reply to `line` one line at a time (an event stream, or a plain
    /// reply line by line); `line` returns false to stop reading. A failed status is an error
    /// with the endpoint's message.
    fn post_stream(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: &Value,
        line: &mut dyn FnMut(&str) -> bool,
    ) -> Result<(), String>;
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

/// Anthropic's own API (not a compatible proxy, which may not know its newer fields).
fn first_party(e: &Endpoint) -> bool {
    e.protocol == Protocol::Anthropic && base(e) == "https://api.anthropic.com"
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
    first_party(e)
        && matches!(
            e.model.as_str(),
            "claude-opus-5-5"
                | "claude-opus-5"
                | "claude-sonnet-5-5"
                | "claude-fable-5-2"
                | "claude-fable-5-1"
        )
}

/// FluidCraft's tools in the endpoint's format. On Anthropic's own API their inputs stream as
/// they are written (`eager_input_streaming`); FluidCraft parses them strictly before running.
fn tool_list(e: &Endpoint) -> Vec<Value> {
    let eager = first_party(e);
    crate::tools::definitions()
        .into_iter()
        .filter_map(|t| {
            let name = t.get("name")?.clone();
            let description = t.get("description").cloned().unwrap_or(json!(""));
            let schema = t
                .get("inputSchema")
                .cloned()
                .unwrap_or(json!({"type": "object"}));
            Some(match e.protocol {
                Protocol::Anthropic => {
                    let mut tool =
                        json!({"name": name, "description": description, "input_schema": schema});
                    if eager && let Some(o) = tool.as_object_mut() {
                        o.insert("eager_input_streaming".into(), json!(true));
                    }
                    tool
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

/// A tool call's input that did not parse: what the model sent, for it to retry.
fn invalid_json(raw: &str) -> String {
    json!({"INVALID_JSON": raw}).to_string()
}

/// One streamed reply, as it is put together.
#[derive(Default)]
struct Reply {
    /// Anthropic: the content blocks; OpenAI: unused.
    blocks: Vec<Value>,
    /// Anthropic: tool input JSON per block index, as it arrives.
    partial: BTreeMap<usize, String>,
    /// Tool calls whose input did not parse: id → what was received.
    invalid: BTreeMap<String, String>,
    /// OpenAI: the answer text and the tool calls by index.
    text: String,
    calls: BTreeMap<u64, (String, String, String)>,
    stop: String,
    error: Option<String>,
    /// Lines of a reply that was not an event stream.
    plain: String,
    streamed: bool,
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

    fn request_body(&self) -> (String, Value) {
        let e = &self.endpoint;
        match e.protocol {
            Protocol::Anthropic => {
                let mut body = json!({"model": e.model, "max_tokens": MAX_TOKENS, "stream": true,
                    "system": SYSTEM_NOTE, "messages": self.messages, "tools": tool_list(e)});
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
                    json!({"model": e.model, "messages": messages, "stream": true,
                        "tools": tool_list(e)}),
                )
            }
        }
    }

    /// Send the conversation and read the streamed reply, showing text as it comes.
    fn stream(&mut self) -> Result<Reply, String> {
        let (url, body) = self.request_body();
        let hdrs = headers(&self.endpoint, self.key.as_deref());
        let protocol = self.endpoint.protocol;
        let cancel = self.cancel.clone();
        let events = self.events.clone();
        let mut reply = Reply::default();
        let mut on_line = |line: &str| -> bool {
            if cancel.load(Ordering::Relaxed) {
                return false;
            }
            match line.strip_prefix("data:") {
                Some(data) => {
                    reply.streamed = true;
                    let data = data.trim();
                    if data == "[DONE]" {
                        return true;
                    }
                    if let Ok(v) = serde_json::from_str::<Value>(data) {
                        match protocol {
                            Protocol::Anthropic => anthropic_event(&mut reply, &v, &events),
                            Protocol::OpenAi => openai_chunk(&mut reply, &v, &events),
                        }
                    }
                }
                // Event names and keep-alives; or a reply that is not a stream at all.
                None if !reply.streamed && reply.plain.len() < MAX_PLAIN_REPLY => {
                    reply.plain.push_str(line);
                    reply.plain.push('\n');
                }
                None => {}
            }
            reply.error.is_none()
        };
        self.http.post_stream(&url, &hdrs, &body, &mut on_line)?;
        Ok(reply)
    }

    /// Answer one user message: request, run the tools asked for, repeat.
    fn answer(&mut self, text: &str) {
        self.add_user_text(text);
        for _ in 0..MAX_ROUNDS {
            if self.cancel.load(Ordering::Relaxed) {
                self.stopped(String::new());
                return;
            }
            let reply = match self.stream() {
                Ok(r) => r,
                Err(e) => {
                    self.emit(Event::Notice(format!("The model endpoint: {e}")));
                    self.close_turn("error");
                    return;
                }
            };
            if self.cancel.load(Ordering::Relaxed) {
                let partial = match self.endpoint.protocol {
                    Protocol::Anthropic => reply
                        .blocks
                        .iter()
                        .filter_map(|b| b.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join(""),
                    Protocol::OpenAi => reply.text.clone(),
                };
                self.stopped(partial);
                return;
            }
            if let Some(e) = &reply.error {
                self.emit(Event::Notice(format!("The model endpoint: {e}")));
                self.close_turn("error");
                return;
            }
            let more = if reply.streamed {
                match self.endpoint.protocol {
                    Protocol::Anthropic => {
                        self.anthropic_finish(reply.blocks, &reply.stop, &reply.invalid, true)
                    }
                    Protocol::OpenAi => self.openai_finish(reply, true),
                }
            } else {
                // Not an event stream: one JSON reply.
                match serde_json::from_str::<Value>(reply.plain.trim()) {
                    Ok(v) => self.plain_round(&v),
                    Err(_) => Err("the model endpoint's reply was not understood".into()),
                }
            };
            match more {
                Ok(true) => continue,
                Ok(false) => return,
                Err(e) => {
                    self.emit(Event::Notice(e));
                    self.close_turn("error");
                    return;
                }
            }
        }
        self.emit(Event::Notice(format!(
            "Stopped after {MAX_ROUNDS} model requests for one message."
        )));
        self.close_turn("max_rounds");
    }

    /// The user's message: a new message, or joined to tool results still waiting to be sent
    /// (Anthropic wants user and assistant turns to alternate).
    fn add_user_text(&mut self, text: &str) {
        match self.endpoint.protocol {
            Protocol::Anthropic => {
                let block = json!({"type": "text", "text": text});
                if let Some(last) = self.messages.last_mut()
                    && last.get("role").and_then(Value::as_str) == Some("user")
                    && let Some(content) = last.get_mut("content").and_then(Value::as_array_mut)
                {
                    content.push(block);
                    return;
                }
                self.messages
                    .push(json!({"role": "user", "content": [block]}));
            }
            Protocol::OpenAi => self.messages.push(json!({"role": "user", "content": text})),
        }
    }

    /// End the turn so the next message makes a valid request: the model's last word must be
    /// its own (an assistant turn), so a cut-off answer is closed with what it said so far.
    fn stopped(&mut self, partial: String) {
        let text = if partial.trim().is_empty() {
            STOPPED.to_string()
        } else {
            format!("{partial}\n{STOPPED}")
        };
        self.messages.push(match self.endpoint.protocol {
            Protocol::Anthropic => {
                json!({"role": "assistant", "content": [{"type": "text", "text": text}]})
            }
            Protocol::OpenAi => json!({"role": "assistant", "content": text}),
        });
        self.cancel.store(false, Ordering::Relaxed);
        self.emit(Event::TurnEnded {
            reason: "cancelled".into(),
        });
    }

    /// End the turn after an error: the same closing as a stop, so the conversation stays
    /// valid, but reported as the error.
    fn close_turn(&mut self, reason: &str) {
        let waits_for_model = self
            .messages
            .last()
            .and_then(|m| m.get("role"))
            .and_then(Value::as_str)
            .is_some_and(|r| r != "assistant");
        if waits_for_model {
            self.messages.push(match self.endpoint.protocol {
                Protocol::Anthropic => {
                    json!({"role": "assistant", "content": [{"type": "text", "text": "(no answer: the request failed)"}]})
                }
                Protocol::OpenAi => {
                    json!({"role": "assistant", "content": "(no answer: the request failed)"})
                }
            });
        }
        self.emit(Event::TurnEnded {
            reason: reason.into(),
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

    /// A reply that came in one piece (an endpoint that does not stream).
    fn plain_round(&mut self, reply: &Value) -> Result<bool, String> {
        if let Some(err) = reply.get("error") {
            return Err(format!("the model endpoint refused: {err}"));
        }
        match self.endpoint.protocol {
            Protocol::Anthropic => {
                let content = reply
                    .get("content")
                    .and_then(Value::as_array)
                    .cloned()
                    .ok_or("the model's reply has no content")?;
                let stop = reply
                    .get("stop_reason")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                self.anthropic_finish(content, &stop, &BTreeMap::new(), false)
            }
            Protocol::OpenAi => {
                let choice = reply
                    .pointer("/choices/0")
                    .cloned()
                    .ok_or("the model's reply has no choices")?;
                let message = choice.get("message").cloned().unwrap_or(json!({}));
                let mut r = Reply {
                    text: message
                        .get("content")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    stop: choice
                        .get("finish_reason")
                        .and_then(Value::as_str)
                        .unwrap_or("stop")
                        .to_string(),
                    ..Reply::default()
                };
                for (i, call) in message
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                {
                    let s = |p: &str| {
                        call.pointer(p)
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string()
                    };
                    r.calls.insert(
                        i as u64,
                        (s("/id"), s("/function/name"), s("/function/arguments")),
                    );
                }
                self.openai_finish(r, false)
            }
        }
    }

    /// An Anthropic reply put together: kept unchanged in the conversation, its tools run.
    /// True when tools ran and the model should go on.
    fn anthropic_finish(
        &mut self,
        content: Vec<Value>,
        stop: &str,
        invalid: &BTreeMap<String, String>,
        streamed: bool,
    ) -> Result<bool, String> {
        // The whole content goes back unchanged (thinking and fallback blocks included).
        self.messages
            .push(json!({"role": "assistant", "content": content}));
        // A cut-off or declined turn's tools never run.
        let cut = matches!(stop, "max_tokens" | "refusal");
        let mut results = Vec::new();
        for block in &content {
            match block.get("type").and_then(Value::as_str) {
                Some("text") if !streamed => {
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
                    let (text, error) = if cut {
                        ("not run: the answer was cut off".to_string(), true)
                    } else if let Some(raw) = invalid.get(&id) {
                        (invalid_json(raw), true)
                    } else {
                        let input = block.get("input").cloned().unwrap_or(json!({}));
                        result_text(&self.run_tool(&id, &name, &input))
                    };
                    results.push(json!({"type": "tool_result", "tool_use_id": id,
                        "content": text, "is_error": error}));
                }
                _ => {}
            }
        }
        match stop {
            "refusal" => self.emit(Event::Notice("The model declined this request.".into())),
            "max_tokens" => self.emit(Event::Notice(
                "The answer reached the model's output limit and was cut off.".into(),
            )),
            _ => {}
        }
        if !results.is_empty() {
            // All of a round's results in one user message.
            self.messages
                .push(json!({"role": "user", "content": results}));
        }
        if results.is_empty() || cut || stop != "tool_use" {
            // Results that were not run wait in the last user message; the next message
            // joins them.
            self.emit(Event::TurnEnded {
                reason: if stop.is_empty() {
                    "end_turn".into()
                } else {
                    stop.into()
                },
            });
            return Ok(false);
        }
        Ok(true)
    }

    /// An OpenAI reply put together: kept in the conversation, its tools run. True when tools
    /// ran and the model should go on.
    fn openai_finish(&mut self, reply: Reply, streamed: bool) -> Result<bool, String> {
        if !streamed && !reply.text.is_empty() {
            self.emit(Event::Text(reply.text.clone()));
        }
        let calls: Vec<(String, String, String)> = reply.calls.into_values().collect();
        let mut kept = json!({"role": "assistant",
            "content": if reply.text.is_empty() { Value::Null } else { json!(reply.text) }});
        if !calls.is_empty()
            && let Some(k) = kept.as_object_mut()
        {
            let list: Vec<Value> = calls
                .iter()
                .map(|(id, name, args)| {
                    json!({"id": id, "type": "function",
                    "function": {"name": name, "arguments": args}})
                })
                .collect();
            k.insert("tool_calls".into(), json!(list));
        }
        self.messages.push(kept);
        if calls.is_empty() {
            self.emit(Event::TurnEnded {
                reason: if reply.stop.is_empty() {
                    "stop".into()
                } else {
                    reply.stop
                },
            });
            return Ok(false);
        }
        let cut = reply.stop == "length";
        for (id, name, args) in &calls {
            let content = if cut {
                "Error: not run, the answer was cut off".to_string()
            } else {
                let raw = if args.trim().is_empty() {
                    "{}"
                } else {
                    args.as_str()
                };
                match serde_json::from_str::<Value>(raw) {
                    Ok(input) => {
                        let (text, error) = result_text(&self.run_tool(id, name, &input));
                        if error {
                            format!("Error: {text}")
                        } else {
                            text
                        }
                    }
                    Err(_) => format!("Error: {}", invalid_json(args)),
                }
            };
            self.messages
                .push(json!({"role": "tool", "tool_call_id": id, "content": content}));
        }
        if cut {
            self.emit(Event::Notice(
                "The answer reached the model's output limit and was cut off.".into(),
            ));
            self.emit(Event::TurnEnded {
                reason: "length".into(),
            });
            return Ok(false);
        }
        Ok(true)
    }
}

/// One Anthropic stream event: put the reply together, show text as it comes.
fn anthropic_event(reply: &mut Reply, v: &Value, events: &Sender<Event>) {
    let index = v.get("index").and_then(Value::as_u64).map(|i| i as usize);
    match v.get("type").and_then(Value::as_str) {
        Some("content_block_start") => {
            if let Some(block) = v.get("content_block") {
                reply.blocks.push(block.clone());
            }
        }
        Some("content_block_delta") => {
            let (Some(i), Some(delta)) = (index, v.get("delta")) else {
                return;
            };
            let Some(block) = reply.blocks.get_mut(i) else {
                return;
            };
            let text = |k: &str| delta.get(k).and_then(Value::as_str).unwrap_or("");
            let append = |block: &mut Value, field: &str, add: &str| {
                if let Some(o) = block.as_object_mut() {
                    let now = o
                        .get(field)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    o.insert(field.into(), json!(now + add));
                }
            };
            match delta.get("type").and_then(Value::as_str) {
                Some("text_delta") => {
                    append(block, "text", text("text"));
                    let _ = events.send(Event::Text(text("text").to_string()));
                }
                Some("thinking_delta") => {
                    append(block, "thinking", text("thinking"));
                    if !text("thinking").is_empty() {
                        let _ = events.send(Event::Thought(text("thinking").to_string()));
                    }
                }
                Some("signature_delta") => append(block, "signature", text("signature")),
                Some("input_json_delta") => {
                    reply
                        .partial
                        .entry(i)
                        .or_default()
                        .push_str(text("partial_json"));
                }
                _ => {}
            }
        }
        Some("content_block_stop") => {
            let Some(i) = index else { return };
            let Some(block) = reply.blocks.get_mut(i) else {
                return;
            };
            if block.get("type").and_then(Value::as_str) == Some("tool_use") {
                let raw = reply.partial.remove(&i).unwrap_or_default();
                let parsed = if raw.trim().is_empty() {
                    Ok(json!({}))
                } else {
                    serde_json::from_str::<Value>(&raw)
                };
                match parsed {
                    Ok(input) if input.is_object() => {
                        if let Some(o) = block.as_object_mut() {
                            o.insert("input".into(), input);
                        }
                    }
                    _ => {
                        // Never run on input that does not parse; the model gets it back.
                        let id = block
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if let Some(o) = block.as_object_mut() {
                            o.insert("input".into(), json!({}));
                        }
                        reply.invalid.insert(id, raw);
                    }
                }
            }
        }
        Some("message_delta") => {
            if let Some(stop) = v.pointer("/delta/stop_reason").and_then(Value::as_str) {
                reply.stop = stop.to_string();
            }
        }
        Some("error") => {
            let message = v
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("error")
                .to_string();
            reply.error = Some(message);
        }
        _ => {}
    }
}

/// One OpenAI stream chunk: put the reply together, show text as it comes.
fn openai_chunk(reply: &mut Reply, v: &Value, events: &Sender<Event>) {
    if let Some(e) = v.get("error") {
        reply.error = Some(
            e.get("message")
                .and_then(Value::as_str)
                .map_or_else(|| e.to_string(), str::to_string),
        );
        return;
    }
    let Some(choice) = v.pointer("/choices/0") else {
        return;
    };
    if let Some(t) = choice.pointer("/delta/content").and_then(Value::as_str)
        && !t.is_empty()
    {
        reply.text.push_str(t);
        let _ = events.send(Event::Text(t.to_string()));
    }
    for call in choice
        .pointer("/delta/tool_calls")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
    {
        let index = call.get("index").and_then(Value::as_u64).unwrap_or(0);
        let entry = reply.calls.entry(index).or_default();
        if let Some(id) = call.get("id").and_then(Value::as_str) {
            entry.0 = id.to_string();
        }
        if let Some(name) = call.pointer("/function/name").and_then(Value::as_str) {
            entry.1.push_str(name);
        }
        if let Some(args) = call.pointer("/function/arguments").and_then(Value::as_str) {
            entry.2.push_str(args);
        }
    }
    if let Some(f) = choice.get("finish_reason").and_then(Value::as_str) {
        reply.stop = f.to_string();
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
        self.events.try_iter().take(2048).collect()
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

    /// Answers posts from a script of replies (each a list of lines) and records what was sent.
    struct Scripted {
        replies: Mutex<Vec<Vec<String>>>,
        sent: Mutex<Vec<Sent>>,
    }

    impl Http for Scripted {
        fn get(&self, _url: &str, _h: &[(String, String)]) -> Result<Value, String> {
            Ok(json!({"data": [{"id": "model-a"}, {"id": "model-b"}]}))
        }
        fn post_stream(
            &self,
            url: &str,
            h: &[(String, String)],
            body: &Value,
            line: &mut dyn FnMut(&str) -> bool,
        ) -> Result<(), String> {
            if let Ok(mut s) = self.sent.lock() {
                s.push((url.to_string(), h.to_vec(), body.clone()));
            }
            let lines = {
                let mut r = self.replies.lock().map_err(|_| "lock".to_string())?;
                if r.is_empty() {
                    return Err("no more replies".into());
                }
                r.remove(0)
            };
            for l in lines {
                if !line(&l) {
                    break;
                }
            }
            Ok(())
        }
    }

    fn sse(events: &[Value]) -> Vec<String> {
        events
            .iter()
            .flat_map(|e| [format!("data: {e}"), String::new()])
            .collect()
    }

    fn plain(reply: Value) -> Vec<String> {
        serde_json::to_string_pretty(&reply)
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn run(
        endpoint: Endpoint,
        key: Option<&str>,
        replies: Vec<Vec<String>>,
    ) -> (Vec<Event>, Arc<Scripted>, Vec<(String, Value)>) {
        let http = Arc::new(Scripted {
            replies: Mutex::new(replies),
            sent: Mutex::new(Vec::new()),
        });
        let ran = Arc::new(Mutex::new(Vec::new()));
        let r = ran.clone();
        let tools: ToolRunner = Box::new(move |name, args| {
            if let Ok(mut v) = r.lock() {
                v.push((name.to_string(), args.clone()));
            }
            Ok(json!({"components": 3}))
        });
        let mut b = ApiBackend::start(endpoint, key.map(str::to_string), http.clone(), tools)
            .unwrap_or_else(|e| panic!("{e}"));
        b.prompt("how many parts?")
            .unwrap_or_else(|e| panic!("{e}"));
        let mut events = Vec::new();
        for _ in 0..400 {
            events.extend(b.poll());
            if events.iter().any(|e| matches!(e, Event::TurnEnded { .. })) {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let calls = ran.lock().map(|v| v.clone()).unwrap_or_default();
        (events, http, calls)
    }

    fn sent(http: &Scripted) -> Vec<Sent> {
        http.sent.lock().map(|s| s.clone()).unwrap_or_default()
    }

    #[test]
    fn anthropic_stream_shows_text_as_it_comes_and_rebuilds_the_content() {
        let first = sse(&[
            json!({"type": "message_start", "message": {"id": "m1"}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "thinking", "thinking": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "signature_delta", "signature": "sig"}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "content_block_start", "index": 1, "content_block": {"type": "text", "text": ""}}),
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "Let me "}}),
            json!({"type": "content_block_delta", "index": 1, "delta": {"type": "text_delta", "text": "look."}}),
            json!({"type": "content_block_stop", "index": 1}),
            json!({"type": "content_block_start", "index": 2, "content_block": {"type": "tool_use", "id": "t1", "name": "read", "input": {}}}),
            json!({"type": "content_block_delta", "index": 2, "delta": {"type": "input_json_delta", "partial_json": "{\"compo"}}),
            json!({"type": "content_block_delta", "index": 2, "delta": {"type": "input_json_delta", "partial_json": "nents\": [\"A1\"]}"}}),
            json!({"type": "content_block_stop", "index": 2}),
            json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}}),
            json!({"type": "message_stop"}),
        ]);
        let second = sse(&[
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "3 parts."}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}}),
        ]);
        let (events, http, ran) = run(
            Endpoint::presets().remove(0),
            Some("sk-test"),
            vec![first, second],
        );
        assert_eq!(
            ran,
            vec![("read".to_string(), json!({"components": ["A1"]}))]
        );
        let texts: Vec<&Event> = events
            .iter()
            .filter(|e| matches!(e, Event::Text(_)))
            .collect();
        assert_eq!(texts.len(), 3, "each piece shown as it came: {events:?}");
        assert!(events.contains(&Event::TurnEnded {
            reason: "end_turn".into()
        }));
        let sent = sent(&http);
        let (url, headers, second_body) = &sent[1];
        assert_eq!(url, "https://api.anthropic.com/v1/messages");
        assert!(
            headers
                .iter()
                .any(|(k, v)| k == "x-api-key" && v == "sk-test")
        );
        assert_eq!(second_body["stream"], true);
        assert_eq!(second_body["max_tokens"], MAX_TOKENS);
        assert_eq!(second_body["fallbacks"], "default");
        assert_eq!(second_body["tools"][0]["eager_input_streaming"], true);
        let assistant = &second_body["messages"][1]["content"];
        assert_eq!(
            assistant[0]["signature"], "sig",
            "thinking passed back unchanged"
        );
        assert_eq!(assistant[1]["text"], "Let me look.");
        assert_eq!(assistant[2]["input"], json!({"components": ["A1"]}));
        assert_eq!(
            second_body["messages"][2]["content"][0]["tool_use_id"],
            "t1"
        );
    }

    #[test]
    fn broken_or_cut_off_tool_input_is_never_run() {
        let bad = sse(&[
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "t1", "name": "inspect", "input": {}}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": "{\"detail\": tr"}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}}),
        ]);
        let done = sse(&[json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}})]);
        let (_, http, ran) = run(Endpoint::presets().remove(0), Some("k"), vec![bad, done]);
        assert!(ran.is_empty(), "invalid JSON is not run");
        let body = &sent(&http)[1].2;
        let result = &body["messages"][2]["content"][0];
        assert_eq!(result["is_error"], true);
        assert!(
            result["content"]
                .as_str()
                .is_some_and(|c| c.contains("INVALID_JSON"))
        );

        let cut = sse(&[
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "tool_use", "id": "t2", "name": "inspect", "input": {}}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "input_json_delta", "partial_json": "{}"}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "message_delta", "delta": {"stop_reason": "max_tokens"}}),
        ]);
        let (events, _, ran) = run(Endpoint::presets().remove(0), Some("k"), vec![cut]);
        assert!(ran.is_empty(), "a cut-off turn's tools are not run");
        assert!(events.contains(&Event::TurnEnded {
            reason: "max_tokens".into()
        }));
    }

    #[test]
    fn openai_stream_assembles_tool_calls_by_index() {
        let mut endpoint = Endpoint::presets().remove(2); // Ollama, local, no key
        endpoint.model = "qwen".into();
        let chunk = |d: Value, finish: Value| json!({"choices": [{"index": 0, "delta": d, "finish_reason": finish}]});
        let mut first = sse(&[
            chunk(
                json!({"role": "assistant", "content": "Checking"}),
                Value::Null,
            ),
            chunk(
                json!({"tool_calls": [{"index": 0, "id": "c1", "type": "function", "function": {"name": "inspect", "arguments": "{\"det"}}]}),
                Value::Null,
            ),
            chunk(
                json!({"tool_calls": [{"index": 0, "function": {"arguments": "ail\": true}"}}]}),
                Value::Null,
            ),
            chunk(json!({}), json!("tool_calls")),
        ]);
        first.push("data: [DONE]".into());
        let second = sse(&[
            chunk(json!({"content": "3 "}), Value::Null),
            chunk(json!({"content": "parts."}), json!("stop")),
        ]);
        let (events, http, ran) = run(endpoint, None, vec![first, second]);
        assert_eq!(ran, vec![("inspect".to_string(), json!({"detail": true}))]);
        assert!(events.contains(&Event::Text("parts.".into())));
        let sent = sent(&http);
        let (url, headers, body) = &sent[1];
        assert_eq!(url, "http://localhost:11434/v1/chat/completions");
        assert!(headers.is_empty(), "no key for a local server");
        assert_eq!(body["stream"], true);
        assert_eq!(body["messages"][2]["content"], "Checking");
        assert_eq!(
            body["messages"][2]["tool_calls"][0]["function"]["arguments"],
            "{\"detail\": true}"
        );
        assert_eq!(body["messages"][3]["role"], "tool");
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::Options(o) if o[0].current == "qwen"))
        );
    }

    #[test]
    fn an_endpoint_that_does_not_stream_is_read_in_one_piece() {
        let mut endpoint = Endpoint::presets().remove(2);
        endpoint.model = "qwen".into();
        let (events, _, ran) = run(
            endpoint,
            None,
            vec![
                plain(
                    json!({"choices": [{"message": {"role": "assistant", "content": null, "tool_calls": [
                {"id": "c1", "type": "function", "function": {"name": "inspect", "arguments": "{}"}}]},
                "finish_reason": "tool_calls"}]}),
                ),
                plain(
                    json!({"choices": [{"message": {"role": "assistant", "content": "3 parts."}, "finish_reason": "stop"}]}),
                ),
            ],
        );
        assert_eq!(ran.len(), 1);
        assert!(events.contains(&Event::Text("3 parts.".into())));
    }

    #[test]
    fn errors_in_the_stream_end_the_turn_with_the_message() {
        let failing = sse(&[
            json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}}),
        ]);
        let (events, _, _) = run(Endpoint::presets().remove(0), Some("k"), vec![failing]);
        assert!(
            events
                .iter()
                .any(|e| matches!(e, Event::Notice(n) if n.contains("Overloaded")))
        );
        assert!(events.contains(&Event::TurnEnded {
            reason: "error".into()
        }));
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
