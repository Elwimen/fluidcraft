//! FluidCraft's MCP server: JSON-RPC 2.0 over stdio, one message per line, with the MCP
//! lifecycle (`initialize`, `notifications/initialized`, `ping`) and tools (`tools/list`,
//! `tools/call`). Same shape as the other Craft apps' servers. Agents never touch files: a
//! circuit comes in and goes out as text.

use std::io::{self, BufRead, Write};

use serde_json::{Value, json};

use crate::session::Session;
use crate::tools;

pub const PROTOCOL_VERSION: &str = "2025-06-18";
const SUPPORTED_VERSIONS: &[&str] = &[PROTOCOL_VERSION, "2025-03-26", "2024-11-05"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// Longest request line accepted; longer ones are drained and refused.
pub const MAX_LINE: usize = 8 << 20;

const INSTRUCTIONS: &str = "FluidCraft designs and simulates pneumatic, hydraulic and 24 V \
electro-pneumatic circuits. Tools act on a headless circuit; attach_window switches them to the \
circuit open in the user's FluidCraft window. Start with load_example or new_circuit; library lists component \
kinds and their ports; add_component and connect build the circuit (or execute runs any editor \
command); inspect shows it. To simulate: simulate_start, operate valves (pressed true, run, \
pressed false), simulate_run for some seconds, read the states; simulate_stop before editing \
again. Ports without a line are open (air vents, oil drains to tank). circuit_json returns the \
file text to save.";

pub struct Server {
    session: Session,
    initialized: bool,
    /// While attached, tools run in the FluidCraft window instead of the headless session.
    #[cfg(not(target_arch = "wasm32"))]
    window: Option<crate::live::Remote>,
    /// Bridge mode (the in-app Assistant's server): bound to this control file only.
    #[cfg(not(target_arch = "wasm32"))]
    bridge: Option<std::path::PathBuf>,
}

impl Default for Server {
    fn default() -> Self {
        Self::new()
    }
}

fn reply(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message.into()}})
}

/// One line of at most `limit` bytes (without its newline); `Err(())` marks an oversized
/// line, which has been consumed. `None` at end of input.
fn read_line(input: &mut impl BufRead, limit: usize) -> io::Result<Option<Result<Vec<u8>, ()>>> {
    let mut line = Vec::new();
    let mut over = false;
    loop {
        let chunk = input.fill_buf()?;
        if chunk.is_empty() {
            return Ok(match (over, line.is_empty()) {
                (true, _) => Some(Err(())),
                (false, true) => None,
                (false, false) => Some(Ok(line)),
            });
        }
        let newline = chunk.iter().position(|&b| b == b'\n');
        let take = newline.unwrap_or(chunk.len());
        if !over {
            if line.len().saturating_add(take) > limit {
                over = true;
                line.clear();
            } else if let Some(part) = chunk.get(..take) {
                line.extend_from_slice(part);
            }
        }
        input.consume(take + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(Some(if over { Err(()) } else { Ok(line) }));
        }
    }
}

impl Server {
    pub fn new() -> Self {
        Self {
            session: Session::new(),
            initialized: false,
            #[cfg(not(target_arch = "wasm32"))]
            window: None,
            #[cfg(not(target_arch = "wasm32"))]
            bridge: None,
        }
    }

    /// A server whose tools always run in the window behind `control_file` (the in-app
    /// Assistant's endpoint): no headless circuit, no attaching elsewhere.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn bridged(control_file: std::path::PathBuf) -> Self {
        Self {
            bridge: Some(control_file),
            ..Self::new()
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn bridged_mode(&self) -> bool {
        self.bridge.is_some()
    }

    #[cfg(target_arch = "wasm32")]
    fn bridged_mode(&self) -> bool {
        false
    }

    pub fn session(&mut self) -> &mut Session {
        &mut self.session
    }

    /// Serve until `input` closes. Only protocol messages go to `output`.
    pub fn serve(&mut self, mut input: impl BufRead, mut output: impl Write) -> io::Result<()> {
        while let Some(line) = read_line(&mut input, MAX_LINE)? {
            let answer = match line {
                Err(()) => {
                    Some(error(Value::Null, INVALID_REQUEST, "request too large").to_string())
                }
                Ok(bytes) => match String::from_utf8(bytes) {
                    Ok(text) => self.handle_line(&text),
                    Err(_) => {
                        Some(error(Value::Null, PARSE_ERROR, "input is not UTF-8").to_string())
                    }
                },
            };
            if let Some(answer) = answer {
                output.write_all(answer.as_bytes())?;
                output.write_all(b"\n")?;
                output.flush()?;
            }
        }
        Ok(())
    }

    /// One line in, at most one line out (notifications get none).
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        if line.trim().is_empty() {
            return None;
        }
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                return Some(
                    error(Value::Null, PARSE_ERROR, format!("parse error: {e}")).to_string(),
                );
            }
        };
        if let Value::Array(batch) = &msg {
            let out: Vec<Value> = batch
                .iter()
                .take(1000)
                .filter_map(|m| self.handle(m))
                .collect();
            return (!out.is_empty()).then(|| Value::Array(out).to_string());
        }
        self.handle(&msg).map(|v| v.to_string())
    }

    fn handle(&mut self, msg: &Value) -> Option<Value> {
        let id = msg.get("id").cloned();
        let Some(method) = msg.get("method").and_then(Value::as_str) else {
            return id.map(|id| error(id, INVALID_REQUEST, "no method"));
        };
        let params = msg.get("params").cloned().unwrap_or(json!({}));
        // Notifications (no id) get no reply.
        let id = match id {
            Some(id) => id,
            None => {
                if method == "notifications/initialized" {
                    self.initialized = true;
                }
                return None;
            }
        };
        Some(match method {
            "initialize" => {
                let asked = params.get("protocolVersion").and_then(Value::as_str);
                let version = asked
                    .filter(|v| SUPPORTED_VERSIONS.contains(v))
                    .unwrap_or(PROTOCOL_VERSION);
                reply(
                    id,
                    json!({"protocolVersion": version,
                        "capabilities": {"tools": {"listChanged": false}},
                        "serverInfo": {"name": "fluidcraft", "version": env!("CARGO_PKG_VERSION")},
                        "instructions": INSTRUCTIONS}),
                )
            }
            "ping" => reply(id, json!({})),
            "tools/list" => {
                let mut list = tools::definitions();
                if !self.bridged_mode() {
                    list.extend(window_tools());
                }
                reply(id, json!({"tools": list}))
            }
            "tools/call" => {
                let Some(name) = params.get("name").and_then(Value::as_str) else {
                    return Some(error(id, INVALID_PARAMS, "tools/call needs a name"));
                };
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                let result = match self.call(name, &args) {
                    Ok(value) => json!({"content": [{"type": "text", "text": value.to_string()}],
                        "structuredContent": value_object(value), "isError": false}),
                    Err(message) => {
                        json!({"content": [{"type": "text", "text": message}], "isError": true})
                    }
                };
                reply(id, result)
            }
            "resources/list" => reply(id, json!({"resources": []})),
            "prompts/list" => reply(id, json!({"prompts": []})),
            other => error(id, METHOD_NOT_FOUND, format!("unknown method {other}")),
        })
    }

    /// Run a tool: in the attached window, or in the headless session.
    fn call(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(file) = &self.bridge {
            if matches!(name, "attach_window" | "detach_window") {
                return Err(format!("unknown tool {name:?}"));
            }
            if self.window.is_none() {
                self.window = Some(crate::live::Remote::attach_at(file)?);
            }
            return match &self.window {
                Some(remote) => remote.call(name, args),
                None => Err("the FluidCraft window is not reachable".into()),
            };
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            match name {
                "attach_window" => {
                    let remote = crate::live::Remote::attach()?;
                    let circuit = remote.call("inspect", &json!({}))?;
                    self.window = Some(remote);
                    return Ok(json!({"attached": true, "circuit": circuit}));
                }
                "detach_window" => {
                    let was = self.window.take().is_some();
                    return Ok(json!({"detached": was}));
                }
                _ => {}
            }
            if let Some(remote) = &self.window {
                return remote.call(name, args);
            }
        }
        tools::call(&mut self.session, name, args)
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized
    }
}

/// The tools that switch between the headless session and a FluidCraft window.
fn window_tools() -> Vec<Value> {
    if cfg!(target_arch = "wasm32") {
        return Vec::new();
    }
    vec![
        json!({"name": "attach_window", "description": "Work on the circuit open in the FluidCraft window (it must allow agent control: View, Allow agent control, or start it with --allow-agents). Every tool then acts there, visibly and in its undo history, until detach_window.",
            "inputSchema": {"type": "object", "properties": {}}}),
        json!({"name": "detach_window", "description": "Go back to the headless circuit.",
            "inputSchema": {"type": "object", "properties": {}}}),
    ]
}

/// MCP's structured content must be an object: arrays are wrapped.
fn value_object(v: Value) -> Value {
    if v.is_object() {
        v
    } else {
        json!({"result": v})
    }
}
