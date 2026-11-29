//! The in-app Assistant's conversation and the backend it talks to, without any transport: the
//! panel (in `fluidcraft-ui-egui`) shows [`Item`]s and drives a [`Backend`]; the desktop app
//! supplies the backend (an ACP coding agent, [`crate::acp`]). After SolidCraft's agent chat
//! (`crates/ui-egui/src/agent_chat`, MIT OR Apache-2.0), much reduced.

/// What the backend reports, polled once per frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Connected and ready for a message; the agent's name and version as it gave them.
    Ready { agent: String },
    /// A piece of the agent's answer, streamed.
    Text(String),
    /// A piece of the agent's reasoning, streamed.
    Thought(String),
    /// A tool call started or changed: its id, title and status (pending, in_progress,
    /// completed, failed).
    Tool {
        id: String,
        title: String,
        status: String,
    },
    /// The agent finished the message (`end_turn`, `cancelled`, `refusal`, `max_tokens` …).
    TurnEnded { reason: String },
    /// Something the user should read (a declined tool, a protocol hiccup).
    Notice(String),
    /// The agent is not signed in: how to sign in, as shown to the user.
    SignIn(Vec<String>),
    /// The agent stopped or could not start.
    Failed(String),
}

/// A conversation entry.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    User(String),
    Agent(String),
    Thought(String),
    Tool {
        id: String,
        title: String,
        status: String,
    },
    Notice(String),
    /// A request that waits for the user: replacing the circuit.
    Approval {
        id: u64,
        text: String,
        answer: Option<bool>,
    },
}

/// A coding agent (or any other assistant) the panel can talk to.
pub trait Backend: Send {
    /// Events since the last poll.
    fn poll(&mut self) -> Vec<Event>;
    /// Send the user's message.
    fn prompt(&mut self, text: &str) -> Result<(), String>;
    /// Stop the message in progress.
    fn cancel(&mut self);
    /// Stop the agent.
    fn shutdown(&mut self);
}

/// An agent FluidCraft knows how to start.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentChoice {
    pub name: String,
    /// The program and its arguments.
    pub argv: Vec<String>,
    /// Found on this computer.
    pub installed: bool,
}

/// The note every agent gets with its session: what it is working on and how.
pub const SYSTEM_NOTE: &str = "You are the assistant inside FluidCraft, a designer and simulator \
for pneumatic, hydraulic and 24 V electro-pneumatic circuits. The user is looking at a circuit in \
the FluidCraft window; your fluidcraft-app tools act on that circuit, visibly, and everything you \
change in one message is one undo step for the user. Use inspect (and library for component kinds \
and ports) before editing; add_component, connect and set_parameters to edit; simulate_start, \
operate, simulate_run and read to try a circuit, simulate_stop before editing again. Replacing the \
whole circuit (new_circuit, load_example, open_circuit) asks the user first. You have no file or \
shell access. Keep answers short and say what you changed.";

/// Agents FluidCraft offers, in order; `installed` tells which are on this computer.
pub fn known_agents(on_path: impl Fn(&str) -> bool) -> Vec<AgentChoice> {
    let list: [(&str, &[&str]); 4] = [
        ("Claude Code", &["claude-agent-acp"]),
        ("OpenCode", &["opencode", "acp"]),
        ("Codex", &["codex-acp"]),
        ("Gemini CLI", &["gemini", "--acp"]),
    ];
    list.iter()
        .map(|(name, argv)| AgentChoice {
            name: (*name).to_string(),
            argv: argv.iter().map(|a| (*a).to_string()).collect(),
            installed: argv.first().is_some_and(|p| on_path(p)),
        })
        .collect()
}

/// Add an event to the conversation: streamed text joins the entry it continues.
pub fn apply(items: &mut Vec<Item>, event: &Event) {
    match event {
        Event::Text(t) => match items.last_mut() {
            Some(Item::Agent(text)) => text.push_str(t),
            _ => items.push(Item::Agent(t.clone())),
        },
        Event::Thought(t) => match items.last_mut() {
            Some(Item::Thought(text)) => text.push_str(t),
            _ => items.push(Item::Thought(t.clone())),
        },
        Event::Tool { id, title, status } => {
            let found = items.iter_mut().rev().find_map(|i| match i {
                Item::Tool {
                    id: known,
                    title: t,
                    status: s,
                } if known == id => Some((t, s)),
                _ => None,
            });
            match found {
                Some((t, s)) => {
                    if !title.is_empty() {
                        *t = title.clone();
                    }
                    if !status.is_empty() {
                        *s = status.clone();
                    }
                }
                None => items.push(Item::Tool {
                    id: id.clone(),
                    title: title.clone(),
                    status: status.clone(),
                }),
            }
        }
        Event::Notice(n) => items.push(Item::Notice(n.clone())),
        Event::SignIn(how) => items.push(Item::Notice(format!(
            "The agent needs you to sign in: {}",
            how.join("; ")
        ))),
        Event::Failed(why) => items.push(Item::Notice(format!("The agent stopped: {why}"))),
        Event::Ready { .. } | Event::TurnEnded { .. } => {}
    }
}

/// Longest conversation kept, entries; the oldest go first.
pub const MAX_ITEMS: usize = 2000;
/// Longest text kept in one entry, bytes.
pub const MAX_ENTRY: usize = 256 * 1024;

/// Keep the conversation within [`MAX_ITEMS`] and each entry within [`MAX_ENTRY`].
pub fn bound(items: &mut Vec<Item>) {
    if items.len() > MAX_ITEMS {
        let extra = items.len() - MAX_ITEMS;
        items.drain(..extra);
    }
    if let Some(Item::Agent(t) | Item::Thought(t)) = items.last_mut()
        && t.len() > MAX_ENTRY
    {
        let mut cut = MAX_ENTRY;
        while cut > 0 && !t.is_char_boundary(cut) {
            cut -= 1;
        }
        t.truncate(cut);
        t.push_str(" …");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streamed_text_joins_and_tool_updates_replace() {
        let mut items = vec![Item::User("hi".into())];
        apply(&mut items, &Event::Text("Hel".into()));
        apply(&mut items, &Event::Text("lo".into()));
        apply(
            &mut items,
            &Event::Tool {
                id: "1".into(),
                title: "inspect".into(),
                status: "pending".into(),
            },
        );
        apply(
            &mut items,
            &Event::Tool {
                id: "1".into(),
                title: String::new(),
                status: "completed".into(),
            },
        );
        apply(&mut items, &Event::Text("Done".into()));
        assert_eq!(items.len(), 4, "{items:?}");
        assert_eq!(items[1], Item::Agent("Hello".into()));
        assert_eq!(
            items[2],
            Item::Tool {
                id: "1".into(),
                title: "inspect".into(),
                status: "completed".into()
            }
        );
    }

    #[test]
    fn the_conversation_stays_bounded() {
        let mut items: Vec<Item> = (0..MAX_ITEMS + 10)
            .map(|i| Item::User(i.to_string()))
            .collect();
        items.push(Item::Agent("é".repeat(MAX_ENTRY)));
        bound(&mut items);
        assert!(items.len() <= MAX_ITEMS + 1);
        if let Some(Item::Agent(t)) = items.last() {
            assert!(t.len() <= MAX_ENTRY + 4);
        }
    }

    #[test]
    fn agents_are_offered_when_installed() {
        let agents = known_agents(|p| p == "claude-agent-acp");
        assert!(
            agents
                .iter()
                .any(|a| a.name == "Claude Code" && a.installed)
        );
        assert!(agents.iter().any(|a| a.name == "OpenCode" && !a.installed));
    }
}
