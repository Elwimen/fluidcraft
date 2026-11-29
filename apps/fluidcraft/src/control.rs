//! Agent control of this window: the loopback listener from `fluidcraft_agent::live`, with its
//! tool calls handed to the window's thread and run there between frames.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use fluidcraft_agent::live::{ControlServer, Dispatch};
use fluidcraft_ui_egui::FluidApp;
use serde_json::Value;

/// How long a connection waits for the window to run a call (it may be busy or hidden).
const WINDOW_TIMEOUT: Duration = Duration::from_secs(300);

struct Job {
    tool: String,
    args: Value,
    reply: Sender<Result<Value, String>>,
}

/// The listener and the queue of calls waiting for the window.
pub struct Control {
    _server: ControlServer,
    jobs: Receiver<Job>,
}

impl Control {
    pub fn start(ctx: &egui::Context) -> std::io::Result<Self> {
        let (queue, jobs) = mpsc::channel::<Job>();
        let queue = Mutex::new(queue);
        let ctx = ctx.clone();
        let dispatch: Dispatch = Arc::new(move |tool, args| {
            let (reply, answer) = mpsc::channel();
            let sent = queue
                .lock()
                .map_err(|_| "the window is gone".to_string())?
                .send(Job { tool, args, reply });
            sent.map_err(|_| "the window is gone".to_string())?;
            // Wake the window: it runs the call on its next frame.
            ctx.request_repaint();
            answer
                .recv_timeout(WINDOW_TIMEOUT)
                .map_err(|_| "the window did not answer in time".to_string())?
        });
        Ok(Self {
            _server: ControlServer::start(dispatch)?,
            jobs,
        })
    }

    /// Run the calls that arrived since the last frame.
    pub fn run_pending(&self, fluid: &mut FluidApp) {
        // A bounded number per frame keeps the window responsive.
        for _ in 0..64 {
            let Ok(job) = self.jobs.try_recv() else {
                return;
            };
            let result = fluid.agent_call(&job.tool, &job.args);
            let _ = job.reply.send(result);
        }
    }
}
