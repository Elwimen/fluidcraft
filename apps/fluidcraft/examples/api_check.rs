//! A manual end-to-end check of the Assistant's model-endpoint backend without a window: the
//! real HTTPS client, the tool loop, and FluidCraft's tools on a headless circuit behind a
//! loopback endpoint (as the window's gate would be). Prints the conversation.
//!
//! `cargo run -p fluidcraft --example api_check -- openai http://localhost:11434/v1 MODEL [KEY]`
//! `cargo run -p fluidcraft --example api_check -- anthropic https://api.anthropic.com claude-opus-5-5 KEY`

// Only the HTTPS client is used here.
#[allow(dead_code)]
#[path = "../src/services.rs"]
mod services;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fluidcraft_agent::api::{ApiBackend, ToolRunner};
use fluidcraft_agent::assistant::{Backend, Endpoint, Event, Protocol};
use fluidcraft_agent::{Session, tools};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [protocol, url, model, rest @ ..] = args.as_slice() else {
        return Err("usage: api_check openai|anthropic URL MODEL [KEY]".into());
    };
    let endpoint = Endpoint {
        id: "check".into(),
        name: "check".into(),
        protocol: if protocol == "anthropic" {
            Protocol::Anthropic
        } else {
            Protocol::OpenAi
        },
        base_url: url.clone(),
        model: model.clone(),
        needs_key: !rest.is_empty(),
    };
    let session = Arc::new(Mutex::new(Session::new()));
    let tools: ToolRunner = Box::new(move |name, args| {
        eprintln!("[tool] {name} {args}");
        let mut s = session.lock().map_err(|_| "poisoned".to_string())?;
        tools::call(&mut s, name, args)
    });
    let http = Arc::new(services::UreqHttp::new());
    let mut b = ApiBackend::start(endpoint, rest.first().cloned(), http, tools)?;
    b.prompt(
        "Load the example named 'Single-acting cylinder'. Then start the simulation, press the \
         pushbutton of valve V1, run 1 second, and tell me the cylinder's position. One short answer.",
    )?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(300) {
        for e in b.poll() {
            match &e {
                Event::Text(t) => print!("{t}"),
                Event::TurnEnded { reason } => {
                    println!("\n[turn ended: {reason}]");
                    return Ok(());
                }
                Event::Options(o) => println!(
                    "[options: {} values for {}]",
                    o.first().map_or(0, |o| o.values.len()),
                    o.first().map_or("", |o| o.name.as_str())
                ),
                other => println!("\n[{other:?}]"),
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("timed out".into())
}
