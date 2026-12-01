//! The tools agents call: names, descriptions, input schemas, and the dispatcher onto
//! [`Session`]. The same table serves MCP (`tools/list`, `tools/call`) and the CLI.

use serde_json::{Value, json};

use crate::session::{MAX_RUN_SECONDS, Session};

/// A component reference: its id or its label.
fn component_ref() -> Value {
    json!({"description": "Component id (number) or label (\"V1\")",
        "anyOf": [{"type": "integer"}, {"type": "string"}]})
}

fn end() -> Value {
    json!({"type": "object", "properties": {
        "component": component_ref(),
        "port": {"description": "Port index, or its printed name (\"1\", \"2\", \"P\", \"A\" …)",
            "anyOf": [{"type": "integer"}, {"type": "string"}]}},
        "required": ["component", "port"]})
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required})
}

/// Every tool as MCP describes it.
pub fn definitions() -> Vec<Value> {
    let none = obj(json!({}), &[]);
    let tool = |name: &str, description: &str, schema: Value| json!({"name": name, "description": description, "inputSchema": schema});
    vec![
        tool(
            "new_circuit",
            "Start an empty circuit. Air and oil parts can both go in it: each network takes its medium from what is connected (supply, pump, tank …), and a network with nothing deciding it follows the rest of the circuit. `medium` (optional, default pneumatic) only matters while nothing in the circuit decides.",
            obj(
                json!({"medium": {"type": "string", "enum": ["pneumatic", "hydraulic"]}}),
                &[],
            ),
        ),
        tool(
            "list_examples",
            "The built-in example circuits.",
            none.clone(),
        ),
        tool(
            "load_example",
            "Open a built-in example circuit by name (see list_examples).",
            obj(json!({"name": {"type": "string"}}), &["name"]),
        ),
        tool(
            "open_circuit",
            "Open a circuit from .fluidcraft.json text.",
            obj(
                json!({"json": {"type": "string"}, "name": {"type": "string"}}),
                &["json"],
            ),
        ),
        tool(
            "circuit_json",
            "The circuit as .fluidcraft.json text, to save.",
            none.clone(),
        ),
        tool(
            "library",
            "Component kinds with their default parameters and ports. Pass a kind from here to add_component (edit its numbers as needed).",
            obj(
                json!({"medium": {"type": "string", "enum": ["pneumatic", "hydraulic"]}}),
                &[],
            ),
        ),
        tool(
            "inspect",
            "The circuit: components (id, label, type, position, ports with medium and connection) and lines. With detail: true, each component's parameters too (its kind, as set_kind takes it).",
            obj(json!({"detail": {"type": "boolean"}}), &[]),
        ),
        tool(
            "add_component",
            "Add a component at sheet position x, y (grid 10). Returns its id and label.",
            obj(
                json!({"kind": {"type": "object", "description": "A kind from library, e.g. {\"type\": \"PressureGauge\"}"},
                "x": {"type": "number"}, "y": {"type": "number"},
                "rotation": {"type": "integer", "minimum": 0, "maximum": 3, "description": "Quarter turns clockwise"},
                "label": {"type": "string"}}),
                &["kind", "x", "y"],
            ),
        ),
        tool(
            "connect",
            "Lay a line between two ports.",
            obj(json!({"a": end(), "b": end()}), &["a", "b"]),
        ),
        tool(
            "execute",
            "Run any editor command, tagged by \"command\": add_component, remove_component, move_component, rotate_component, set_kind, set_label, connect, remove_line, set_waypoints, split_line, insert_into_line. E.g. {\"command\": \"remove_component\", \"id\": 3} or {\"command\": \"set_kind\", \"id\": 3, \"kind\": {...}}.",
            obj(json!({"command": {"type": "object"}}), &["command"]),
        ),
        tool("undo", "Undo the last edit.", none.clone()),
        tool("redo", "Redo the last undone edit.", none.clone()),
        tool(
            "simulate_start",
            "Start (or restart) the simulation from rest. Editing is blocked until simulate_stop.",
            none.clone(),
        ),
        tool(
            "simulate_run",
            &format!(
                "Advance the simulation by `seconds` of simulated time (at most {MAX_RUN_SECONDS} per call); returns every component's state."
            ),
            obj(
                json!({"seconds": {"type": "number", "exclusiveMinimum": 0}}),
                &["seconds"],
            ),
        ),
        tool(
            "operate",
            "Press (pressed: true) or release a manual actuator: a pushbutton or lever on a valve's left or right side, or an electrical pushbutton. Levers with detent latch on a press.",
            obj(
                json!({"component": component_ref(), "side": {"type": "string", "enum": ["left", "right"]},
                "pressed": {"type": "boolean"}}),
                &["component", "pressed"],
            ),
        ),
        tool(
            "read",
            "Simulation time, open-port leakage, short circuit, and the state of every component (or only those listed): positions 0..1, pressures in bar, flows, rpm, valve positions, contacts.",
            obj(
                json!({"components": {"type": "array", "items": component_ref()}}),
                &[],
            ),
        ),
        tool(
            "history_csv",
            "The state diagram recorded so far, as CSV (time and one column per trace).",
            none.clone(),
        ),
        tool(
            "set_parameters",
            "Change some parameters of a component: `values` is merged into its kind (see inspect with detail), e.g. {\"pressure_bar\": 4} for a supply or {\"opening_pct\": 20} for a throttle. While simulating only live settings change (supply pressure, throttle openings, loads, springs, set points); they apply at once and stay in the circuit.",
            obj(
                json!({"component": component_ref(), "values": {"type": "object"}}),
                &["component", "values"],
            ),
        ),
        tool(
            "pause",
            "Pause or resume the window's real-time simulation (simulate_run still steps it while paused). The headless simulation only advances with simulate_run.",
            obj(json!({"paused": {"type": "boolean"}}), &["paused"]),
        ),
        tool(
            "set_valve_position",
            "Put a directional valve straight into a position while simulating: 1 = box a, 0 = rest or centre, -1 = box b of a 3-position valve.",
            obj(
                json!({"component": component_ref(), "position": {"type": "number", "minimum": -1, "maximum": 1}}),
                &["component", "position"],
            ),
        ),
        tool(
            "autotune",
            "While simulating: tune a PID controller with a relay test. Its output switches around its present value until the loop oscillates steadily; the gains then follow from the oscillation by `rule` (default some_overshoot). Keep calling simulate_run (a few seconds at a time); when the test ends its result appears under \"autotune\" and tuned gains are written to the circuit (undo restores the old ones).",
            obj(
                json!({"component": component_ref(),
                "rule": {"type": "string", "enum": ["ziegler_nichols", "some_overshoot", "no_overshoot", "tyreus_luyben"]}}),
                &["component"],
            ),
        ),
        tool(
            "simulate_stop",
            "Stop the simulation and return to editing.",
            none,
        ),
    ]
}

fn s<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str)
}

fn need<'a>(args: &'a Value, key: &str) -> Result<&'a Value, String> {
    args.get(key)
        .ok_or_else(|| format!("missing argument {key:?}"))
}

fn number(args: &Value, key: &str) -> Result<f64, String> {
    need(args, key)?
        .as_f64()
        .ok_or_else(|| format!("{key:?} must be a number"))
}

/// Run tool `name` on `session`.
pub fn call(session: &mut Session, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "new_circuit" => session.new_circuit(s(args, "medium")),
        "list_examples" => Ok(session.list_examples()),
        "load_example" => session.load_example(s(args, "name").ok_or("missing argument \"name\"")?),
        "open_circuit" => session.open_circuit(
            s(args, "json").ok_or("missing argument \"json\"")?,
            s(args, "name"),
        ),
        "circuit_json" => session.circuit_json(),
        "library" => Ok(session.library(s(args, "medium"))),
        "inspect" => {
            Ok(session.inspect_with(args.get("detail").and_then(Value::as_bool).unwrap_or(false)))
        }
        "add_component" => {
            let rotation = args.get("rotation").and_then(Value::as_u64).unwrap_or(0);
            session.add_component(
                need(args, "kind")?,
                number(args, "x")?,
                number(args, "y")?,
                u8::try_from(rotation % 4).unwrap_or(0),
                s(args, "label"),
            )
        }
        "connect" => session.connect(need(args, "a")?, need(args, "b")?),
        "execute" => session.execute(need(args, "command")?),
        "undo" => session.undo(),
        "redo" => session.redo(),
        "simulate_start" => session.simulate_start(),
        "simulate_run" => session.simulate_run(number(args, "seconds")?),
        "autotune" => session.autotune(need(args, "component")?, s(args, "rule")),
        "operate" => session.operate(
            need(args, "component")?,
            s(args, "side").unwrap_or("left"),
            need(args, "pressed")?
                .as_bool()
                .ok_or("\"pressed\" must be true or false")?,
        ),
        "read" => session.read(
            args.get("components")
                .and_then(Value::as_array)
                .map(Vec::as_slice),
        ),
        "history_csv" => session.history_csv(),
        "set_parameters" => session.set_parameters(need(args, "component")?, need(args, "values")?),
        "set_valve_position" => {
            session.set_valve_position(need(args, "component")?, number(args, "position")?)
        }
        "pause" => {
            let paused = need(args, "paused")?
                .as_bool()
                .ok_or("\"paused\" must be true or false")?;
            session.read(None)?;
            Ok(json!({"paused": paused, "note": "headless: time only advances with simulate_run"}))
        }
        "simulate_stop" => Ok(session.simulate_stop()),
        other => Err(format!("unknown tool {other:?}")),
    }
}
