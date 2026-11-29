//! A manual end-to-end check of the Assistant's chain without a window: an ACP agent (argv from
//! the command line, e.g. `claude-agent-acp`), bridged through `fluidcraft-cli mcp --window-file`
//! to a loopback endpoint backed by a headless session. Prints the conversation.
//!
//! `cargo run -p fluidcraft-agent --example acp_check -- claude-agent-acp`

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fluidcraft_agent::acp::{AcpBackend, Bridge};
use fluidcraft_agent::assistant::{Backend, Event};
use fluidcraft_agent::live::{ControlServer, Dispatch};
use fluidcraft_agent::{Session, tools};

fn main() -> Result<(), String> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.is_empty() {
        return Err("usage: acp_check AGENT [ARGS…]".into());
    }
    let session = Arc::new(Mutex::new(Session::new()));
    let s = session.clone();
    let dispatch: Dispatch = Arc::new(move |tool, args| {
        eprintln!("[tool] {tool} {args}");
        let mut s = s.lock().map_err(|_| "poisoned".to_string())?;
        tools::call(&mut s, &tool, &args)
    });
    let file =
        std::env::temp_dir().join(format!("fluidcraft-acp-check-{}.json", std::process::id()));
    let _server = ControlServer::start_at(dispatch, file.clone()).map_err(|e| e.to_string())?;
    let cli = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent()?.parent().map(|d| d.join("fluidcraft-cli")))
        .filter(|p| p.is_file())
        .ok_or("build fluidcraft-cli first (cargo build -p fluidcraft-cli)")?;
    let cwd = std::env::temp_dir().join("fluidcraft-acp-check");
    let mut agent = AcpBackend::start(
        &argv,
        cwd,
        Bridge {
            cli,
            control_file: file,
        },
    )?;
    agent.prompt(
        "Load the example named 'Single-acting cylinder'. Then start the simulation, press the \
         pushbutton of valve V1, run 1 second, and tell me the cylinder's position. One short answer.",
    )?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(240) {
        for e in agent.poll() {
            match &e {
                Event::Text(t) => print!("{t}"),
                Event::TurnEnded { reason } => {
                    println!("\n[turn ended: {reason}]");
                    agent.shutdown();
                    return Ok(());
                }
                other => println!("\n[{other:?}]"),
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    agent.shutdown();
    Err("timed out".into())
}
