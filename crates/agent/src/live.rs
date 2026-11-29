//! Live control of a running FluidCraft window (desktop only).
//!
//! The window listens on the IPv4 loopback address, on a port the system picks, and accepts
//! requests that carry a 256-bit random token. The port and token are written to a control file
//! only the user can read; the MCP server reads it to attach. Each request is one JSON line,
//! `{"token": …, "tool": …, "args": {…}}`; the reply is one line, `{"ok": true, "result": …}`
//! or `{"ok": false, "error": …}`. The same security model as the other Craft apps.

use std::fmt::Write as _;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

/// Longest request or reply line, bytes.
const MAX_LINE: u64 = 16 << 20;
/// Longest control file accepted.
const MAX_CONTROL_FILE: u64 = 4096;
/// How long a client waits for the window to answer (a long simulate_run takes a while).
const REPLY_TIMEOUT: Duration = Duration::from_secs(300);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// Where the running window leaves its port and token.
pub fn control_file() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|d| d.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let user = std::env::var("USER").unwrap_or_default();
    let user: String = user.chars().filter(char::is_ascii_alphanumeric).collect();
    if user.is_empty() {
        dir.join("fluidcraft-control.json")
    } else {
        dir.join(format!("fluidcraft-control-{user}.json"))
    }
}

/// Where a window's in-app Assistant endpoint leaves its port and token (one per window process,
/// read only by the MCP server the Assistant's agent starts).
pub fn assistant_file() -> PathBuf {
    let file = control_file();
    let name = file
        .file_name()
        .map(|n| {
            n.to_string_lossy()
                .replace("fluidcraft-control", "fluidcraft-assistant")
        })
        .unwrap_or_else(|| "fluidcraft-assistant.json".into());
    let name = name.replace(".json", &format!("-{}.json", std::process::id()));
    file.with_file_name(name)
}

/// A fresh 256-bit token from the operating system, as hex.
pub fn generate_token() -> io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| io::Error::other(format!("no random token: {e}")))?;
    let mut hex = String::with_capacity(64);
    for b in bytes {
        let _ = write!(hex, "{b:02x}");
    }
    Ok(hex)
}

/// Compare tokens without stopping at the first difference.
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Write the control file, readable by the user only.
fn write_control_file(path: PathBuf, port: u16, token: &str) -> io::Result<PathBuf> {
    let text = json!({"port": port, "token": token, "pid": std::process::id()}).to_string();
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    file.write_all(text.as_bytes())?;
    Ok(path)
}

/// One line of at most `MAX_LINE` bytes.
fn read_bounded_line(stream: &mut impl BufRead) -> io::Result<String> {
    let mut line = String::new();
    stream.take(MAX_LINE).read_line(&mut line)?;
    if !line.ends_with('\n') && line.len() as u64 >= MAX_LINE {
        return Err(io::Error::other("message too large"));
    }
    Ok(line)
}

/// Runs one tool on the window's circuit: called on a connection thread, it must hand the call
/// to the window's own thread and wait for the answer.
pub type Dispatch = Arc<dyn Fn(String, Value) -> Result<Value, String> + Send + Sync>;

/// The window's end: a loopback listener and its control file. Stops when dropped.
pub struct ControlServer {
    port: u16,
    stop: Arc<AtomicBool>,
    file: PathBuf,
}

impl ControlServer {
    /// Listen on a free loopback port and publish it with a new token in [`control_file`].
    pub fn start(dispatch: Dispatch) -> io::Result<Self> {
        Self::start_at(dispatch, control_file())
    }

    /// As [`Self::start`], publishing to `file`.
    pub fn start_at(dispatch: Dispatch, file: PathBuf) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let token = generate_token()?;
        let file = write_control_file(file, port, &token)?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        thread::Builder::new()
            .name("fluidcraft-control".into())
            .spawn(move || {
                while !stopping.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            let (dispatch, token) = (dispatch.clone(), token.clone());
                            let _ = thread::Builder::new()
                                .name("fluidcraft-control-peer".into())
                                .spawn(move || serve_peer(stream, &token, &dispatch));
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(50));
                        }
                        Err(_) => thread::sleep(Duration::from_millis(200)),
                    }
                }
            })?;
        Ok(Self { port, stop, file })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for ControlServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_file(&self.file);
    }
}

fn serve_peer(stream: TcpStream, token: &str, dispatch: &Dispatch) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(600)));
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    loop {
        let line = match read_bounded_line(&mut reader) {
            Ok(l) if l.is_empty() => return,
            Ok(l) => l,
            Err(_) => {
                let _ = writeln!(
                    writer,
                    "{}",
                    json!({"ok": false, "error": "message too large"})
                );
                return;
            }
        };
        let reply = match serde_json::from_str::<Value>(&line) {
            Err(e) => json!({"ok": false, "error": format!("not JSON: {e}")}),
            Ok(msg) => {
                let given = msg.get("token").and_then(Value::as_str).unwrap_or("");
                if !same(given, token) {
                    // A wrong token ends the connection.
                    let _ = writeln!(writer, "{}", json!({"ok": false, "error": "bad token"}));
                    return;
                }
                match msg.get("tool").and_then(Value::as_str) {
                    None => json!({"ok": false, "error": "no tool"}),
                    Some(tool) => {
                        let args = msg.get("args").cloned().unwrap_or(json!({}));
                        match dispatch(tool.to_string(), args) {
                            Ok(result) => json!({"ok": true, "result": result}),
                            Err(error) => json!({"ok": false, "error": error}),
                        }
                    }
                }
            }
        };
        if writeln!(writer, "{reply}").is_err() {
            return;
        }
    }
}

/// The agent's end: the window found through its control file.
pub struct Remote {
    port: u16,
    token: String,
}

impl Remote {
    /// Attach to the running window through [`control_file`].
    pub fn attach() -> Result<Self, String> {
        Self::attach_at(&control_file())
    }

    /// Attach through the control file at `path`.
    pub fn attach_at(path: &std::path::Path) -> Result<Self, String> {
        let not_running = || {
            "no FluidCraft window allows agent control: open FluidCraft and turn on \
             View, Allow agent control (or start it with --allow-agents)"
                .to_string()
        };
        let meta = std::fs::metadata(path).map_err(|_| not_running())?;
        if meta.len() > MAX_CONTROL_FILE {
            return Err("the control file is not FluidCraft's".into());
        }
        let text = std::fs::read_to_string(path).map_err(|_| not_running())?;
        let v: Value = serde_json::from_str(&text).map_err(|_| not_running())?;
        let port = v
            .get("port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .filter(|p| *p != 0)
            .ok_or_else(not_running)?;
        let token = v
            .get("token")
            .and_then(Value::as_str)
            .filter(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(not_running)?
            .to_string();
        let remote = Self { port, token };
        // Make sure someone answers.
        remote.call("list_examples", &json!({}))?;
        Ok(remote)
    }

    /// Run `tool` in the window.
    pub fn call(&self, tool: &str, args: &Value) -> Result<Value, String> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)
            .map_err(|_| "the FluidCraft window is no longer listening".to_string())?;
        let _ = stream.set_read_timeout(Some(REPLY_TIMEOUT));
        let mut writer = stream.try_clone().map_err(|e| e.to_string())?;
        let request = json!({"token": self.token, "tool": tool, "args": args});
        writeln!(writer, "{request}").map_err(|e| e.to_string())?;
        let line = read_bounded_line(&mut BufReader::new(stream)).map_err(|e| e.to_string())?;
        let reply: Value =
            serde_json::from_str(&line).map_err(|_| "no answer from the window".to_string())?;
        if reply.get("ok").and_then(Value::as_bool) == Some(true) {
            Ok(reply.get("result").cloned().unwrap_or(Value::Null))
        } else {
            Err(reply
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("the window refused")
                .to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_random_hex_and_compared_whole() {
        let a = generate_token().unwrap_or_default();
        let b = generate_token().unwrap_or_default();
        assert_eq!(a.len(), 64);
        assert_ne!(a, b);
        assert!(same(&a, &a.clone()));
        assert!(!same(&a, &b) && !same(&a, &a[..63]));
    }

    #[test]
    fn a_wrong_token_is_refused_and_the_right_one_runs_tools() {
        let dispatch: Dispatch = Arc::new(|tool, _args| Ok(json!({"ran": tool})));
        // A private file, so a running window's own control file is left alone.
        let file =
            std::env::temp_dir().join(format!("fluidcraft-test-{}.json", std::process::id()));
        let server =
            ControlServer::start_at(dispatch, file.clone()).unwrap_or_else(|e| panic!("{e}"));
        let good = Remote::attach_at(&file).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            good.call("read", &json!({})).ok(),
            Some(json!({"ran": "read"}))
        );
        let bad = Remote {
            port: server.port(),
            token: "0".repeat(64),
        };
        assert_eq!(bad.call("read", &json!({})), Err("bad token".into()));
        drop(server);
        assert!(!file.exists(), "the control file goes with the window");
        assert!(Remote::attach_at(&file).is_err());
    }
}
