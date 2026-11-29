//! FluidCraft on the command line.
//!
//! ```text
//! fluidcraft-cli mcp                          serve the MCP tools on stdio (for agents)
//! fluidcraft-cli examples                     list the built-in examples
//! fluidcraft-cli example NAME [-o FILE]       write an example as .fluidcraft.json
//! fluidcraft-cli inspect FILE                 components, ports and lines as JSON
//! fluidcraft-cli run FILE [--seconds S] [--press LABEL[:right]@T]... [--release LABEL[:right]@T]...
//!                         [--csv OUT.csv]     simulate; print the final states as JSON
//! ```
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
#![forbid(unsafe_code)]

use std::io::{self, BufReader};
use std::process::ExitCode;

use fluidcraft_agent::{Server, Session, tools};
use fluidcraft_model::document::MAX_FILE_BYTES;
use serde_json::{Value, json};

const USAGE: &str = "usage:
  fluidcraft-cli mcp [--window-file FILE]
  fluidcraft-cli examples
  fluidcraft-cli example NAME [-o FILE]
  fluidcraft-cli inspect FILE
  fluidcraft-cli run FILE [--seconds S] [--press LABEL[:right]@T]... [--release LABEL[:right]@T]... [--csv OUT]";

/// Longest simulated run from the command line, s.
const MAX_SECONDS: f64 = 3600.0;

fn read_circuit(path: &str) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{path}: {e}"))?;
    if meta.len() > MAX_FILE_BYTES as u64 {
        return Err(format!("{path}: larger than a circuit file can be"));
    }
    std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))
}

fn print(v: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
    );
}

/// A timed press or release: `LABEL[:side]@seconds`.
struct Event {
    at: f64,
    component: String,
    side: String,
    pressed: bool,
}

fn parse_event(spec: &str, pressed: bool) -> Result<Event, String> {
    let (target, at) = spec
        .rsplit_once('@')
        .ok_or_else(|| format!("{spec:?}: expected LABEL[:side]@SECONDS"))?;
    let at: f64 = at
        .parse()
        .ok()
        .filter(|t: &f64| t.is_finite() && *t >= 0.0)
        .ok_or_else(|| format!("{spec:?}: bad time"))?;
    let (component, side) = target.split_once(':').unwrap_or((target, "left"));
    Ok(Event {
        at,
        component: component.to_string(),
        side: side.to_string(),
        pressed,
    })
}

fn run(args: &[String]) -> Result<(), String> {
    let path = args.first().ok_or(USAGE)?;
    let mut seconds = 5.0;
    let mut csv: Option<String> = None;
    let mut events = Vec::new();
    let mut rest = args.iter().skip(1);
    while let Some(flag) = rest.next() {
        let mut value = || rest.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--seconds" => {
                seconds = value()?
                    .parse()
                    .ok()
                    .filter(|s: &f64| s.is_finite() && *s > 0.0)
                    .ok_or("--seconds needs a positive number")?;
            }
            "--press" => events.push(parse_event(value()?, true)?),
            "--release" => events.push(parse_event(value()?, false)?),
            "--csv" => csv = Some(value()?.clone()),
            other => return Err(format!("unknown option {other}\n{USAGE}")),
        }
    }
    let seconds = seconds.min(MAX_SECONDS);
    events.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut s = Session::new();
    s.open_circuit(&read_circuit(path)?, Some(path))?;
    s.simulate_start()?;
    let mut now = 0.0;
    for e in events.iter().filter(|e| e.at <= seconds) {
        advance(&mut s, e.at - now)?;
        now = e.at;
        s.operate(&json!(e.component), &e.side, e.pressed)?;
    }
    advance(&mut s, seconds - now)?;
    if let Some(out) = csv {
        let table = s.history_csv()?;
        std::fs::write(&out, table["csv"].as_str().unwrap_or_default())
            .map_err(|e| format!("{out}: {e}"))?;
    }
    print(&s.read(None)?);
    Ok(())
}

/// Advance in chunks a tool call allows.
fn advance(s: &mut Session, mut seconds: f64) -> Result<(), String> {
    while seconds > 1e-9 {
        let step = seconds.min(fluidcraft_agent::session::MAX_RUN_SECONDS);
        s.simulate_run(step)?;
        seconds -= step;
    }
    Ok(())
}

fn main_inner(args: &[String]) -> Result<(), String> {
    let command = args.first().map(String::as_str).unwrap_or("");
    let rest = args.get(1..).unwrap_or_default();
    let mut s = Session::new();
    match command {
        "mcp" => {
            let stdin = io::stdin();
            // `--window-file F`: the in-app Assistant's bridge, bound to that window endpoint.
            let mut server = match (rest.first().map(String::as_str), rest.get(1)) {
                (Some("--window-file"), Some(file)) => Server::bridged(file.into()),
                (None, _) => Server::new(),
                _ => return Err(USAGE.into()),
            };
            server
                .serve(BufReader::new(stdin.lock()), io::stdout().lock())
                .map_err(|e| e.to_string())
        }
        "examples" => {
            print(&tools::call(&mut s, "list_examples", &json!({}))?);
            Ok(())
        }
        "example" => {
            let name = rest.first().ok_or(USAGE)?;
            s.load_example(name)?;
            let text = s.circuit_json()?["json"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            match (rest.get(1).map(String::as_str), rest.get(2)) {
                (Some("-o"), Some(path)) => {
                    std::fs::write(path, text).map_err(|e| format!("{path}: {e}"))
                }
                (None, _) => {
                    println!("{text}");
                    Ok(())
                }
                _ => Err(USAGE.into()),
            }
        }
        "inspect" => {
            let path = rest.first().ok_or(USAGE)?;
            print(&s.open_circuit(&read_circuit(path)?, Some(path))?);
            Ok(())
        }
        "run" => run(rest),
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match main_inner(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fluidcraft-cli: {e}");
            ExitCode::FAILURE
        }
    }
}
