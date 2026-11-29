//! Agents in this window: calls arriving on a loopback endpoint (`fluidcraft_agent::live`) are
//! queued for the window's thread and run there between frames. Two endpoints feed the queue:
//! "Allow agent control" (an external MCP client attached to the window) and the in-app
//! Assistant's own, whose calls go through the Assistant's gate.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fluidcraft_agent::acp::{AcpBackend, Bridge};
use fluidcraft_agent::api::{ApiBackend, ToolRunner};
use fluidcraft_agent::assistant::{AgentChoice, Backend};
use fluidcraft_agent::live::{self, ControlServer, Dispatch};
use fluidcraft_ui_egui::FluidApp;
use serde_json::Value;

/// How long a connection waits for the window (it may be busy, hidden or asking the user).
const WINDOW_TIMEOUT: Duration = Duration::from_secs(300);

struct Job {
    tool: String,
    args: Value,
    /// From the Assistant's endpoint: through its gate.
    assistant: bool,
    reply: Sender<Result<Value, String>>,
}

/// The queue between the endpoints' connection threads and the window.
pub struct Jobs {
    queue: Arc<Mutex<Sender<Job>>>,
    jobs: Receiver<Job>,
    ctx: egui::Context,
}

impl Jobs {
    pub fn new(ctx: &egui::Context) -> Self {
        let (queue, jobs) = mpsc::channel();
        Self {
            queue: Arc::new(Mutex::new(queue)),
            jobs,
            ctx: ctx.clone(),
        }
    }

    /// The dispatcher an endpoint hands its calls to.
    pub fn dispatch(&self, assistant: bool) -> Dispatch {
        let queue = self.queue.clone();
        let ctx = self.ctx.clone();
        Arc::new(move |tool, args| {
            let (reply, answer) = mpsc::channel();
            queue
                .lock()
                .map_err(|_| "the window is gone".to_string())?
                .send(Job {
                    tool,
                    args,
                    assistant,
                    reply,
                })
                .map_err(|_| "the window is gone".to_string())?;
            // Wake the window: it runs the call on its next frame.
            ctx.request_repaint();
            answer
                .recv_timeout(WINDOW_TIMEOUT)
                .map_err(|_| "the window did not answer in time".to_string())?
        })
    }

    /// Run the calls that arrived since the last frame.
    pub fn run_pending(&self, fluid: &mut FluidApp) {
        // A bounded number per frame keeps the window responsive.
        for _ in 0..64 {
            let Ok(job) = self.jobs.try_recv() else {
                return;
            };
            if job.assistant {
                let reply = job.reply;
                fluid.assistant_call(
                    &job.tool,
                    job.args,
                    Box::new(move |r| {
                        let _ = reply.send(r);
                    }),
                );
            } else {
                let _ = job.reply.send(fluid.agent_call(&job.tool, &job.args));
            }
        }
    }
}

/// Listening for an external agent ("Allow agent control").
pub fn start_control(jobs: &Jobs) -> std::io::Result<ControlServer> {
    ControlServer::start(jobs.dispatch(false))
}

/// The CLI that serves the Assistant's agent its MCP tools: next to this program, else on PATH.
fn cli() -> PathBuf {
    std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name("fluidcraft-cli"))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| "fluidcraft-cli".into())
}

/// The agent's working folder: FluidCraft's own, not the user's files.
fn agent_folder() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(std::env::temp_dir);
    data.join("fluidcraft").join("agent")
}

/// Offer the in-app Assistant: the known agents, and how to start one with a bridge to this
/// window through the Assistant's own endpoint (started on first use, fresh token).
pub fn offer_assistant(fluid: &mut FluidApp, jobs: &Jobs) {
    let agents = fluidcraft_agent::assistant::known_agents(fluidcraft_agent::acp::on_path);
    let dispatch = jobs.dispatch(true);
    let mut endpoint: Option<ControlServer> = None;
    let http = std::sync::Arc::new(crate::services::UreqHttp::new());
    fluid.set_assistant(
        agents,
        Box::new(move |choice: &AgentChoice| {
            if endpoint.is_none() {
                let file = live::assistant_file();
                endpoint = Some(
                    ControlServer::start_at(dispatch.clone(), file)
                        .map_err(|e| format!("the Assistant's endpoint could not start: {e}"))?,
                );
            }
            if let Some(model) = &choice.endpoint {
                // A model endpoint: FluidCraft runs the tool loop; its tools reach the window
                // through the same endpoint and gate as an ACP agent's.
                let key = crate::services::SystemKeychain::get(&model.id);
                let mut window: Option<live::Remote> = None;
                let tools: ToolRunner = Box::new(move |name, args| {
                    if window.is_none() {
                        window = Some(live::Remote::attach_at(&live::assistant_file())?);
                    }
                    match &window {
                        Some(w) => w.call(name, args),
                        None => Err("the window is not reachable".into()),
                    }
                });
                let backend = ApiBackend::start(model.clone(), key, http.clone(), tools)?;
                return Ok(Box::new(backend) as Box<dyn Backend>);
            }
            let bridge = Bridge {
                cli: cli(),
                control_file: live::assistant_file(),
            };
            let backend = AcpBackend::start(&choice.argv, agent_folder(), bridge)?;
            Ok(Box::new(backend) as Box<dyn Backend>)
        }),
        Some(Box::new(crate::services::SystemKeychain)),
    );
}
