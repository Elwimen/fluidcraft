//! The Assistant's ACP backend: a coding agent the user already has (Claude Code through
//! `claude-agent-acp`, OpenCode, Codex …) started as a child process and spoken to over the Agent
//! Client Protocol (JSON-RPC 2.0, one message per line on its stdin and stdout). FluidCraft is the
//! client: it offers no file system and no terminal, turns the Claude adapter's own shell, file
//! and web tools off, and gives the agent one MCP server, `fluidcraft-cli mcp --window-file …`,
//! bridged to the window through the Assistant's own endpoint. The agent uses the user's own
//! login; FluidCraft never sees a credential. After SolidCraft's `agent_chat/acp.rs`
//! (MIT OR Apache-2.0), much reduced.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use serde_json::{Value, json};

use crate::assistant::{Backend, ChoiceOption, Event, SYSTEM_NOTE};

pub const PROTOCOL_VERSION: u64 = 1;
/// The name the Assistant gives its MCP server: not `fluidcraft`, the name a user's own setup
/// uses, so an agent that merges in its own servers cannot shadow the bridge.
pub const BRIDGE_NAME: &str = "fluidcraft-app";
/// Longest line read from the agent.
const MAX_LINE: u64 = 16 << 20;
/// The Claude Code adapter's own tools that reach the computer: off for the session, so the
/// agent works only through FluidCraft's tools.
const CLAUDE_DISALLOWED: &[&str] = &[
    "Bash",
    "BashOutput",
    "KillShell",
    "Read",
    "Write",
    "Edit",
    "MultiEdit",
    "NotebookEdit",
    "Glob",
    "Grep",
    "WebFetch",
    "WebSearch",
    "Task",
];

/// How the agent reaches the window: the CLI to start as its MCP server and the Assistant
/// endpoint's control file.
#[derive(Clone, Debug)]
pub struct Bridge {
    pub cli: PathBuf,
    pub control_file: PathBuf,
}

impl Bridge {
    fn to_json(&self) -> Value {
        json!({"name": BRIDGE_NAME, "command": self.cli.to_string_lossy(),
            "args": ["mcp", "--window-file", self.control_file.to_string_lossy()], "env": []})
    }
}

/// Whether a permission question is about one of the bridge's tools (the Claude adapter names
/// them `mcp__fluidcraft-app__<tool>`), which the window's gate checks. Strict: the whole title is
/// the tool name, and the kind is an MCP tool's (`other`) or absent.
pub fn is_bridge_tool(title: &str, kind: Option<&str>) -> bool {
    let tool = title
        .strip_prefix("mcp__")
        .and_then(|t| t.strip_prefix(BRIDGE_NAME))
        .and_then(|t| t.strip_prefix("__"));
    let named = tool.is_some_and(|t| {
        !t.is_empty()
            && t.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    });
    named && matches!(kind, None | Some("other"))
}

pub fn initialize_params() -> Value {
    json!({"protocolVersion": PROTOCOL_VERSION,
        "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false},
            "terminal": false, "auth": {"terminal": true}, "_meta": {"terminal-auth": true}},
        "clientInfo": {"name": "fluidcraft", "title": "FluidCraft", "version": env!("CARGO_PKG_VERSION")}})
}

pub fn session_new_params(cwd: &std::path::Path, bridge: &Bridge, init: &Value) -> Value {
    let mut params = json!({
        "cwd": cwd.to_string_lossy(),
        "mcpServers": [bridge.to_json()],
        "_meta": {
            "systemPrompt": {"append": SYSTEM_NOTE},
            "claudeCode": {"options": {
                "allowDangerouslySkipPermissions": false,
                "disallowedTools": CLAUDE_DISALLOWED,
                "tools": [],
                "strictMcpConfig": true,
            }},
        },
    });
    let offers_note = init
        .pointer("/agentCapabilities/sessionCapabilities/systemPrompt")
        .is_some_and(|v| !v.is_null());
    if offers_note && let Some(p) = params.as_object_mut() {
        p.insert(
            "systemPrompt".into(),
            json!({"mode": "append", "content": [{"type": "text", "text": SYSTEM_NOTE}]}),
        );
    }
    params
}

/// How to sign in, from the agent's `authMethods`: a command to run in a terminal where the agent
/// gives one, else the method's name and description.
pub fn sign_in_hints(init: &Value) -> Vec<String> {
    let methods = init
        .get("authMethods")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out: Vec<String> = methods
        .iter()
        .map(|m| {
            let name = m.get("name").and_then(Value::as_str).unwrap_or("sign in");
            let terminal = m.pointer("/_meta/terminal-auth").or_else(|| {
                (m.get("type").and_then(Value::as_str) == Some("terminal")).then_some(m)
            });
            let command = terminal.and_then(|t| {
                let cmd = t.get("command").and_then(Value::as_str)?;
                let args: Vec<&str> = t
                    .get("args")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                Some(
                    std::iter::once(cmd)
                        .chain(args)
                        .collect::<Vec<_>>()
                        .join(" "),
                )
            });
            match command {
                Some(c) => format!("{name}: run `{c}` in a terminal, then Connect"),
                None => {
                    let desc = m.get("description").and_then(Value::as_str).unwrap_or("");
                    format!("{name} {desc}").trim().to_string()
                }
            }
        })
        .collect();
    if out.is_empty() {
        out.push("sign in with the agent's own command line tool, then Connect".into());
    }
    out
}

/// What a sent request was, to read its reply.
enum Pending {
    Initialize,
    NewSession,
    Prompt,
    /// A settings change; the reply carries the new snapshot (or, for the legacy calls, the
    /// value that was asked for).
    SetOption {
        id: String,
        value: String,
    },
}

/// The settings an ACP session offers: its `configOptions` (selects, flat or grouped), or the
/// legacy `models` / `modes` lists of agents without them.
pub fn session_options(result: &Value) -> Vec<ChoiceOption> {
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    if let Some(list) = result.get("configOptions").and_then(Value::as_array) {
        return list
            .iter()
            .filter(|o| o.get("type").and_then(Value::as_str).unwrap_or("select") == "select")
            .map(|o| {
                let mut values = Vec::new();
                for entry in o
                    .get("options")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
                {
                    // A group holds its own options.
                    let inner = entry.get("options").and_then(Value::as_array).cloned();
                    for v in inner.unwrap_or_else(|| vec![entry.clone()]) {
                        let value = text(&v, "value");
                        let name = text(&v, "name");
                        if !value.is_empty() {
                            values
                                .push((value.clone(), if name.is_empty() { value } else { name }));
                        }
                    }
                }
                ChoiceOption {
                    id: text(o, "id"),
                    name: text(o, "name"),
                    current: o
                        .get("currentValue")
                        .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string))
                        .unwrap_or_default(),
                    values,
                }
            })
            .filter(|o| !o.id.is_empty() && !o.values.is_empty())
            .take(16)
            .collect();
    }
    let list =
        |key: &str, items: &str, id: &str, name: &str, current: &str, oid: &str, label: &str| {
            let m = result.get(key)?;
            let values: Vec<(String, String)> = m
                .get(items)
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|x| (text(x, id), text(x, name)))
                .filter(|(v, _)| !v.is_empty())
                .collect();
            (!values.is_empty()).then(|| ChoiceOption {
                id: oid.into(),
                name: label.into(),
                current: text(m, current),
                values,
            })
        };
    [
        list(
            "models",
            "availableModels",
            "modelId",
            "name",
            "currentModelId",
            "_model",
            "Model",
        ),
        list(
            "modes",
            "availableModes",
            "id",
            "name",
            "currentModeId",
            "_mode",
            "Mode",
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// A line from the agent, or its end.
enum Incoming {
    Message(Value),
    Ended(String),
}

pub struct AcpBackend {
    child: Child,
    stdin: ChildStdin,
    incoming: Receiver<Incoming>,
    next_id: u64,
    pending: HashMap<u64, Pending>,
    init: Value,
    session: Option<String>,
    cwd: PathBuf,
    bridge: Bridge,
    /// A message sent before the session was ready.
    queued: Option<String>,
    ended: bool,
    /// The settings last offered, for the legacy calls that answer without a snapshot.
    options: Vec<ChoiceOption>,
}

impl AcpBackend {
    /// Start `argv` in `cwd` and begin the handshake.
    pub fn start(argv: &[String], cwd: PathBuf, bridge: Bridge) -> Result<Self, String> {
        let program = argv.first().ok_or("no agent program")?;
        std::fs::create_dir_all(&cwd).map_err(|e| format!("{}: {e}", cwd.display()))?;
        let mut command = Command::new(program);
        command
            .args(argv.iter().skip(1))
            .current_dir(&cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .env_remove("FLUIDCRAFT_CONTROL_TOKEN");
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt as _;
            // Its own process group: stopping the agent ends what it started too.
            command.process_group(0);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("could not start {program}: {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin for the agent")?;
        let stdout = child.stdout.take().ok_or("no stdout from the agent")?;
        let (tx, incoming) = mpsc::channel();
        thread::Builder::new()
            .name("fluidcraft-acp-reader".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let mut line = String::new();
                    match (&mut reader).take(MAX_LINE).read_line(&mut line) {
                        Ok(0) => {
                            let _ = tx.send(Incoming::Ended("the agent ended".into()));
                            return;
                        }
                        Ok(_) => {
                            if !line.ends_with('\n') && line.len() as u64 >= MAX_LINE {
                                let _ = tx.send(Incoming::Ended(
                                    "the agent sent too much at once".into(),
                                ));
                                return;
                            }
                            if let Ok(v) = serde_json::from_str::<Value>(&line)
                                && tx.send(Incoming::Message(v)).is_err()
                            {
                                return;
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Incoming::Ended(format!("reading the agent: {e}")));
                            return;
                        }
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let mut backend = Self {
            child,
            stdin,
            incoming,
            next_id: 1,
            pending: HashMap::new(),
            init: Value::Null,
            session: None,
            cwd,
            bridge,
            queued: None,
            ended: false,
            options: Vec::new(),
        };
        backend.request("initialize", initialize_params(), Pending::Initialize)?;
        Ok(backend)
    }

    fn send(&mut self, msg: &Value) -> Result<(), String> {
        writeln!(self.stdin, "{msg}")
            .and_then(|()| self.stdin.flush())
            .map_err(|e| format!("the agent is not listening: {e}"))
    }

    fn request(&mut self, method: &str, params: Value, kind: Pending) -> Result<(), String> {
        let id = self.next_id;
        self.next_id += 1;
        self.pending.insert(id, kind);
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
    }

    fn send_prompt(&mut self, text: &str) -> Result<(), String> {
        let session = self.session.clone().ok_or("the agent is not ready")?;
        self.request(
            "session/prompt",
            json!({"sessionId": session, "prompt": [{"type": "text", "text": text}]}),
            Pending::Prompt,
        )
    }

    fn handle(&mut self, msg: &Value, out: &mut Vec<Event>) {
        let method = msg.get("method").and_then(Value::as_str);
        let id = msg.get("id").cloned();
        match (method, id) {
            // A reply to one of ours.
            (None, Some(id)) => {
                let Some(kind) = id.as_u64().and_then(|n| self.pending.remove(&n)) else {
                    return;
                };
                self.reply(kind, msg, out);
            }
            // A request from the agent.
            (Some(method), Some(id)) => {
                let answer = if method == "session/request_permission" {
                    let params = msg.get("params").cloned().unwrap_or(Value::Null);
                    json!({"jsonrpc": "2.0", "id": id, "result": self.permission(&params, out)})
                } else {
                    json!({"jsonrpc": "2.0", "id": id,
                        "error": {"code": -32601, "message": format!("FluidCraft does not offer {method}")}})
                };
                if let Err(e) = self.send(&answer) {
                    out.push(Event::Failed(e));
                }
            }
            (Some("session/update"), None) => {
                if let Some(update) = msg.pointer("/params/update") {
                    update_event(update, out);
                }
            }
            _ => {}
        }
    }

    fn reply(&mut self, kind: Pending, msg: &Value, out: &mut Vec<Event>) {
        let error = msg.get("error");
        let auth = error.and_then(|e| e.get("code")).and_then(Value::as_i64) == Some(-32000);
        let error_text = || {
            error
                .and_then(|e| e.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("the agent refused")
                .to_string()
        };
        match kind {
            Pending::Initialize => match msg.get("result") {
                Some(init) => {
                    self.init = init.clone();
                    let params = session_new_params(&self.cwd, &self.bridge, &self.init);
                    if let Err(e) = self.request("session/new", params, Pending::NewSession) {
                        out.push(Event::Failed(e));
                    }
                }
                None => out.push(Event::Failed(error_text())),
            },
            Pending::NewSession => match msg.pointer("/result/sessionId").and_then(Value::as_str) {
                Some(session) => {
                    self.session = Some(session.to_string());
                    let info = self.init.get("agentInfo");
                    let name = info
                        .and_then(|i| i.get("title").or_else(|| i.get("name")))
                        .and_then(Value::as_str)
                        .unwrap_or("agent");
                    let version = info
                        .and_then(|i| i.get("version"))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    out.push(Event::Ready {
                        agent: format!("{name} {version}").trim().to_string(),
                    });
                    if let Some(result) = msg.get("result") {
                        self.options = session_options(result);
                        if !self.options.is_empty() {
                            out.push(Event::Options(self.options.clone()));
                        }
                    }
                    if let Some(text) = self.queued.take()
                        && let Err(e) = self.send_prompt(&text)
                    {
                        out.push(Event::Failed(e));
                    }
                }
                None if auth => out.push(Event::SignIn(sign_in_hints(&self.init))),
                None => out.push(Event::Failed(error_text())),
            },
            Pending::SetOption { id, value } => {
                if error.is_some() {
                    out.push(Event::Notice(format!(
                        "The agent kept its setting: {}",
                        error_text()
                    )));
                } else if let Some(result) = msg
                    .get("result")
                    .filter(|r| r.get("configOptions").is_some())
                {
                    self.options = session_options(result);
                } else if let Some(o) = self.options.iter_mut().find(|o| o.id == id) {
                    o.current = value;
                }
                out.push(Event::Options(self.options.clone()));
            }
            Pending::Prompt => {
                if auth {
                    out.push(Event::SignIn(sign_in_hints(&self.init)));
                } else if error.is_some() {
                    out.push(Event::Notice(error_text()));
                }
                let reason = msg
                    .pointer("/result/stopReason")
                    .and_then(Value::as_str)
                    .unwrap_or("error");
                out.push(Event::TurnEnded {
                    reason: reason.to_string(),
                });
            }
        }
    }

    /// Answer a permission question: FluidCraft's own tools are allowed (the window's gate
    /// checks each call); anything else is declined.
    fn permission(&self, params: &Value, out: &mut Vec<Event>) -> Value {
        let call = params.get("toolCall").cloned().unwrap_or(Value::Null);
        let title = call.get("title").and_then(Value::as_str).unwrap_or("");
        let kind = call.get("kind").and_then(Value::as_str);
        let ours = is_bridge_tool(title, kind)
            || call
                .pointer("/_meta/claudeCode/mcpServer")
                .and_then(Value::as_str)
                == Some(BRIDGE_NAME);
        let options = params
            .get("options")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let pick = |wanted: &[&str]| {
            options
                .iter()
                .find(|o| {
                    o.get("kind")
                        .and_then(Value::as_str)
                        .is_some_and(|k| wanted.contains(&k))
                })
                .and_then(|o| o.get("optionId").cloned())
        };
        let chosen = if ours {
            pick(&["allow_once", "allow_always"])
        } else {
            out.push(Event::Notice(format!(
                "Declined {title:?}: the assistant works only through FluidCraft's tools"
            )));
            pick(&["reject_once", "reject_always"])
        };
        match chosen {
            Some(option) => json!({"outcome": {"outcome": "selected", "optionId": option}}),
            None => json!({"outcome": {"outcome": "cancelled"}}),
        }
    }
}

/// A `session/update` as an event.
fn update_event(update: &Value, out: &mut Vec<Event>) {
    let text = |p: &str| {
        update
            .pointer(p)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    match update.get("sessionUpdate").and_then(Value::as_str) {
        Some("agent_message_chunk") => out.push(Event::Text(text("/content/text"))),
        Some("agent_thought_chunk") => out.push(Event::Thought(text("/content/text"))),
        Some("tool_call" | "tool_call_update") => out.push(Event::Tool {
            id: text("/toolCallId"),
            title: text("/title"),
            status: text("/status"),
        }),
        _ => {}
    }
}

impl Backend for AcpBackend {
    fn poll(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        // A bounded number per frame keeps the window responsive.
        for _ in 0..512 {
            match self.incoming.try_recv() {
                Ok(Incoming::Message(msg)) => self.handle(&msg, &mut out),
                Ok(Incoming::Ended(why)) => {
                    if !self.ended {
                        self.ended = true;
                        out.push(Event::Failed(why));
                    }
                    break;
                }
                Err(_) => break,
            }
        }
        out
    }

    fn prompt(&mut self, text: &str) -> Result<(), String> {
        if self.ended {
            return Err("the agent has stopped: Connect again".into());
        }
        if self.session.is_none() {
            self.queued = Some(text.to_string());
            return Ok(());
        }
        self.send_prompt(text)
    }

    fn set_option(&mut self, id: &str, value: &str) -> Result<(), String> {
        let session = self.session.clone().ok_or("the agent is not ready")?;
        if !self
            .options
            .iter()
            .any(|o| o.id == id && o.values.iter().any(|(v, _)| v == value))
        {
            return Err("the agent does not offer that".into());
        }
        let pending = Pending::SetOption {
            id: id.to_string(),
            value: value.to_string(),
        };
        match id {
            "_model" => self.request(
                "session/set_model",
                json!({"sessionId": session, "modelId": value}),
                pending,
            ),
            "_mode" => self.request(
                "session/set_mode",
                json!({"sessionId": session, "modeId": value}),
                pending,
            ),
            _ => self.request(
                "session/set_config_option",
                json!({"sessionId": session, "configId": id, "value": value}),
                pending,
            ),
        }
    }

    fn cancel(&mut self) {
        if let Some(session) = self.session.clone() {
            let _ = self.send(&json!({"jsonrpc": "2.0", "method": "session/cancel",
                "params": {"sessionId": session}}));
        }
    }

    fn shutdown(&mut self) {
        #[cfg(unix)]
        {
            // The whole process group (the agent started it as its leader): the agent and
            // anything it started. Through the system call: an external `kill` program can
            // misread a negative group id and signal its own group instead.
            if let Ok(id) = i32::try_from(self.child.id())
                && id > 1
            {
                let _ = nix::sys::signal::killpg(
                    nix::unistd::Pid::from_raw(id),
                    nix::sys::signal::Signal::SIGTERM,
                );
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.ended = true;
    }
}

impl Drop for AcpBackend {
    fn drop(&mut self) {
        if !self.ended {
            self.shutdown();
        }
    }
}

/// Whether `program` is on `PATH` (or is a path to a file).
pub fn on_path(program: &str) -> bool {
    if program.contains('/') {
        return std::path::Path::new(program).is_file();
    }
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_bridges_own_tools_count_as_ours() {
        assert!(is_bridge_tool("mcp__fluidcraft-app__inspect", None));
        assert!(is_bridge_tool(
            "mcp__fluidcraft-app__simulate_run",
            Some("other")
        ));
        for not_ours in [
            "mcp__fluidcraft__inspect",
            "mcp__fluidcraft-app__",
            "mcp__fluidcraft-app__rm -rf /",
            "Bash",
            " mcp__fluidcraft-app__inspect",
        ] {
            assert!(!is_bridge_tool(not_ours, None), "{not_ours}");
        }
        assert!(!is_bridge_tool(
            "mcp__fluidcraft-app__inspect",
            Some("execute")
        ));
    }

    #[test]
    fn sessions_turn_the_agents_own_tools_off_and_bridge_to_the_window() {
        let bridge = Bridge {
            cli: "/x/fluidcraft-cli".into(),
            control_file: "/run/f.json".into(),
        };
        let p = session_new_params(std::path::Path::new("/tmp/a"), &bridge, &json!({}));
        assert_eq!(p["mcpServers"][0]["name"], BRIDGE_NAME);
        assert_eq!(p["mcpServers"][0]["args"][1], "--window-file");
        let off = p["_meta"]["claudeCode"]["options"]["disallowedTools"].to_string();
        assert!(off.contains("Bash") && off.contains("Write") && off.contains("WebFetch"));
        assert_eq!(p["_meta"]["claudeCode"]["options"]["strictMcpConfig"], true);
        assert!(
            p.get("systemPrompt").is_none(),
            "only for agents that offer it"
        );
    }

    #[test]
    fn sign_in_hints_show_terminal_commands() {
        let init = json!({"authMethods": [
            {"id": "claude-login", "name": "Claude Subscription",
             "_meta": {"terminal-auth": {"command": "claude-agent-acp", "args": ["--cli", "auth", "login"]}}},
            {"id": "chat-gpt", "name": "ChatGPT", "description": "opens the browser"}]});
        let hints = sign_in_hints(&init);
        assert!(hints[0].contains("`claude-agent-acp --cli auth login`"));
        assert_eq!(hints[1], "ChatGPT opens the browser");
    }

    #[test]
    fn session_settings_are_read_from_config_options_or_legacy_lists() {
        let modern = json!({"configOptions": [
            {"id": "model", "name": "Model", "type": "select", "currentValue": "opus",
             "options": [{"value": "opus", "name": "Opus"}, {"group": "Other", "name": "Other",
                "options": [{"value": "haiku", "name": "Haiku"}]}]},
            {"id": "flag", "name": "A flag", "type": "boolean", "currentValue": true}]});
        let o = session_options(&modern);
        assert_eq!(o.len(), 1, "only selects");
        assert_eq!(o[0].current, "opus");
        assert_eq!(
            o[0].values,
            vec![
                ("opus".into(), "Opus".into()),
                ("haiku".into(), "Haiku".into())
            ]
        );
        let legacy = json!({"models": {"currentModelId": "a", "availableModels": [{"modelId": "a", "name": "A"}]},
            "modes": {"currentModeId": "ask", "availableModes": [{"id": "ask", "name": "Ask"}, {"id": "code", "name": "Code"}]}});
        let o = session_options(&legacy);
        assert_eq!(
            o.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(),
            vec!["_model", "_mode"]
        );
    }

    #[test]
    fn updates_become_events() {
        let mut out = Vec::new();
        update_event(
            &json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Hi"}}),
            &mut out,
        );
        update_event(
            &json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "mcp__fluidcraft-app__inspect", "status": "pending"}),
            &mut out,
        );
        update_event(&json!({"sessionUpdate": "usage_update"}), &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], Event::Text("Hi".into()));
    }

    /// A stand-in agent: a shell script speaking just enough ACP.
    #[cfg(unix)]
    #[test]
    fn a_session_with_a_scripted_agent() {
        let dir = std::env::temp_dir().join(format!("fluidcraft-acp-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let script = dir.join("agent.sh");
        let body = r#"#!/bin/sh
read init
echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":1,"agentInfo":{"name":"stub","version":"1"}}}'
read new
echo '{"jsonrpc":"2.0","id":2,"result":{"sessionId":"s1"}}'
read prompt
echo '{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"s1","update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"Hello"}}}}'
echo '{"jsonrpc":"2.0","id":9,"method":"session/request_permission","params":{"sessionId":"s1","toolCall":{"title":"Bash"},"options":[{"optionId":"y","kind":"allow_once"},{"optionId":"n","kind":"reject_once"}]}}'
read answer
case "$answer" in *'"optionId":"n"'*) ;; *) echo '{"jsonrpc":"2.0","method":"session/update","params":{"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"WRONG"}}}}';; esac
echo '{"jsonrpc":"2.0","id":3,"result":{"stopReason":"end_turn"}}'
read rest
"#;
        let _ = std::fs::write(&script, body);
        let argv = vec!["sh".to_string(), script.to_string_lossy().to_string()];
        let bridge = Bridge {
            cli: "fluidcraft-cli".into(),
            control_file: dir.join("c.json"),
        };
        let mut b = AcpBackend::start(&argv, dir.clone(), bridge).unwrap_or_else(|e| panic!("{e}"));
        b.prompt("hi").unwrap_or_else(|e| panic!("{e}"));
        let mut events = Vec::new();
        for _ in 0..200 {
            events.extend(b.poll());
            if events.iter().any(|e| matches!(e, Event::TurnEnded { .. })) {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            events.contains(&Event::Ready {
                agent: "stub 1".into()
            }),
            "{events:?}"
        );
        assert!(events.contains(&Event::Text("Hello".into())), "{events:?}");
        assert!(
            !events.contains(&Event::Text("WRONG".into())),
            "Bash was declined"
        );
        assert!(events.contains(&Event::TurnEnded {
            reason: "end_turn".into()
        }));
        b.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
