use serde_json::{Value, json};

use crate::{Server, Session, tools};

fn call(s: &mut Session, name: &str, args: Value) -> Value {
    match tools::call(s, name, &args) {
        Ok(v) => v,
        Err(e) => panic!("{name}: {e}"),
    }
}

/// The library entry named `name`, as an add_component kind.
fn kind(s: &mut Session, name: &str) -> Value {
    let lib = call(s, "library", json!({}));
    lib.as_array()
        .and_then(|l| l.iter().find(|e| e["name"] == name))
        .map(|e| e["kind"].clone())
        .unwrap_or_else(|| panic!("no {name} in the library"))
}

#[test]
fn an_agent_builds_and_runs_a_circuit_through_the_tools() {
    let mut s = Session::new();
    call(&mut s, "new_circuit", json!({"medium": "pneumatic"}));
    let supply = kind(&mut s, "Compressed air supply");
    let valve = kind(&mut s, "3/2-way, pushbutton");
    let cylinder = kind(&mut s, "Single-acting cylinder");
    let p = call(
        &mut s,
        "add_component",
        json!({"kind": supply, "x": 200, "y": 260}),
    );
    let v = call(
        &mut s,
        "add_component",
        json!({"kind": valve, "x": 190, "y": 180, "label": "Start"}),
    );
    let a = call(
        &mut s,
        "add_component",
        json!({"kind": cylinder, "x": 230, "y": 80}),
    );
    assert_eq!(v["label"], "Start");
    call(
        &mut s,
        "connect",
        json!({"a": {"component": p["component"], "port": 0},
        "b": {"component": "Start", "port": "1"}}),
    );
    call(
        &mut s,
        "connect",
        json!({"a": {"component": "Start", "port": "2"},
        "b": {"component": a["component"], "port": "A"}}),
    );
    let circuit = call(&mut s, "inspect", json!({}));
    assert_eq!(circuit["lines"].as_array().map(Vec::len), Some(2));

    call(&mut s, "simulate_start", json!({}));
    assert!(
        tools::call(
            &mut s,
            "add_component",
            &json!({"kind": supply_kind(), "x": 0, "y": 0})
        )
        .is_err(),
        "no editing while simulating"
    );
    call(
        &mut s,
        "operate",
        json!({"component": "Start", "pressed": true}),
    );
    let out = call(&mut s, "simulate_run", json!({"seconds": 1.0}));
    let label = a["label"].as_str().unwrap_or("A1");
    assert_eq!(out["states"][label]["position"], 1.0, "{out}");
    call(
        &mut s,
        "operate",
        json!({"component": "Start", "pressed": false}),
    );
    let out = call(&mut s, "simulate_run", json!({"seconds": 2.0}));
    assert_eq!(out["states"][label]["position"], 0.0, "{out}");
    let csv = call(&mut s, "history_csv", json!({}));
    assert!(csv["csv"].as_str().is_some_and(|c| c.starts_with("time_s")));
    call(&mut s, "simulate_stop", json!({}));
    call(&mut s, "undo", json!({}));
    assert_eq!(
        call(&mut s, "inspect", json!({}))["lines"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    // The circuit round-trips as text.
    let text = call(&mut s, "circuit_json", json!({}))["json"].clone();
    let mut t = Session::new();
    call(&mut t, "open_circuit", json!({"json": text}));
    assert_eq!(
        call(&mut t, "inspect", json!({}))["components"]
            .as_array()
            .map(Vec::len),
        Some(3)
    );
}

fn supply_kind() -> Value {
    json!({"type": "AirSupply", "pressure_bar": 6.0, "flow_l_min": 1000.0})
}

#[test]
fn examples_load_and_hydraulic_ports_go_by_p_t_a_b() {
    let mut s = Session::new();
    let list = call(&mut s, "list_examples", json!({}));
    assert!(list.as_array().is_some_and(|l| l.len() >= 10));
    call(
        &mut s,
        "load_example",
        json!({"name": "hydraulic cylinder"}),
    );
    call(&mut s, "simulate_start", json!({}));
    call(
        &mut s,
        "operate",
        json!({"component": "V1", "side": "left", "pressed": true}),
    );
    let out = call(&mut s, "simulate_run", json!({"seconds": 3.0}));
    assert_eq!(out["states"]["A1"]["position"], 1.0, "{out}");
    call(&mut s, "simulate_stop", json!({}));
    // Remove the valve's P line and lay it again by name.
    let doc = call(&mut s, "inspect", json!({}));
    let unit = doc["components"]
        .as_array()
        .and_then(|c| c.iter().find(|c| c["type"] == "PowerUnit"))
        .map(|c| c["id"].clone())
        .unwrap_or(Value::Null);
    assert!(
        tools::call(
            &mut s,
            "connect",
            &json!({"a": {"component": "V1", "port": "P"},
        "b": {"component": unit, "port": "P"}})
        )
        .is_err(),
        "already connected"
    );
}

#[test]
fn hostile_arguments_are_refused_not_crashed() {
    let mut s = Session::new();
    for (name, args) in [
        ("load_example", json!({"name": "nope"})),
        ("open_circuit", json!({"json": "{not json"})),
        (
            "add_component",
            json!({"kind": {"type": "Warp drive"}, "x": 0, "y": 0}),
        ),
        (
            "add_component",
            json!({"kind": supply_kind(), "x": "a", "y": 0}),
        ),
        (
            "connect",
            json!({"a": {"component": 99, "port": 0}, "b": {"component": "X", "port": 0}}),
        ),
        (
            "execute",
            json!({"command": {"command": "remove_component", "id": 12345}}),
        ),
        ("simulate_run", json!({"seconds": 1.0})),
        ("operate", json!({"component": 1, "pressed": true})),
        ("new_circuit", json!({"medium": "plasma"})),
        ("no_such_tool", json!({})),
    ] {
        assert!(tools::call(&mut s, name, &args).is_err(), "{name} {args}");
    }
    call(
        &mut s,
        "load_example",
        json!({"name": "Single-acting cylinder"}),
    );
    call(&mut s, "simulate_start", json!({}));
    for seconds in [f64::NAN, -1.0, 0.0] {
        assert!(s.simulate_run(seconds).is_err());
    }
    // A huge request is capped, not run for ever.
    let out = call(&mut s, "simulate_run", json!({"seconds": 1e12}));
    assert!(out["time_s"].as_f64().is_some_and(|t| t <= 60.01));
    assert!(
        tools::call(
            &mut s,
            "operate",
            &json!({"component": "P1", "pressed": true})
        )
        .is_err(),
        "a supply has no button"
    );
}

fn rpc(server: &mut Server, msg: Value) -> Value {
    server
        .handle_line(&msg.to_string())
        .and_then(|l| serde_json::from_str(&l).ok())
        .unwrap_or(Value::Null)
}

#[test]
fn mcp_lifecycle_tools_and_errors() {
    let mut server = Server::new();
    let init = rpc(
        &mut server,
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "t"}}}),
    );
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert!(
        server
            .handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .is_none()
    );
    assert!(server.is_initialized());
    let list = rpc(
        &mut server,
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    );
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .map(|t| t.iter().filter_map(|t| t["name"].as_str()).collect())
        .unwrap_or_default();
    assert!(names.contains(&"simulate_run") && names.contains(&"connect"));
    let ok = rpc(
        &mut server,
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
        "params": {"name": "load_example", "arguments": {"name": "Memory valve"}}}),
    );
    assert_eq!(ok["result"]["isError"], false);
    let bad = rpc(
        &mut server,
        json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call",
        "params": {"name": "read", "arguments": {}}}),
    );
    assert_eq!(bad["result"]["isError"], true, "{bad}");
    let unknown = rpc(
        &mut server,
        json!({"jsonrpc": "2.0", "id": 5, "method": "nope"}),
    );
    assert_eq!(unknown["error"]["code"], -32601);
    let garbage: Value = server
        .handle_line("{{{")
        .and_then(|l| serde_json::from_str(&l).ok())
        .unwrap_or(Value::Null);
    assert_eq!(garbage["error"]["code"], -32700);
}

#[test]
fn mcp_serve_frames_lines_and_refuses_oversized_ones() {
    let big = "x".repeat(crate::mcp::MAX_LINE + 10);
    let input = format!(
        "{big}\n{}\n",
        json!({"jsonrpc": "2.0", "id": 7, "method": "ping"})
    );
    let mut out = Vec::new();
    Server::new()
        .serve(input.as_bytes(), &mut out)
        .unwrap_or_else(|e| panic!("{e}"));
    let text = String::from_utf8(out).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(lines[0].contains("too large"));
    assert!(lines[1].contains("\"id\":7"));
}

#[test]
fn read_keeps_parts_that_share_a_label_apart() {
    let mut s = Session::new();
    call(
        &mut s,
        "load_example",
        json!({"name": "Electro-pneumatic start / stop"}),
    );
    call(&mut s, "simulate_start", json!({}));
    call(
        &mut s,
        "operate",
        json!({"component": "S1", "pressed": true}),
    );
    let out = call(&mut s, "simulate_run", json!({"seconds": 0.3}));
    let states = out["states"].as_object().cloned().unwrap_or_default();
    let k1: Vec<&String> = states.keys().filter(|k| k.starts_with("K1#")).collect();
    assert_eq!(k1.len(), 3, "coil and two contacts: {states:?}");
    assert!(states.values().any(|v| v["energized"] == true));
}

#[test]
fn parameters_change_while_editing_and_live_settings_while_simulating() {
    let mut s = Session::new();
    call(
        &mut s,
        "load_example",
        json!({"name": "Single-acting cylinder"}),
    );
    let out = call(
        &mut s,
        "set_parameters",
        json!({"component": "P1", "values": {"pressure_bar": 4.0}}),
    );
    assert_eq!(out["kind"]["pressure_bar"], 4.0);
    call(&mut s, "simulate_start", json!({}));
    // Live: supply pressure.
    call(
        &mut s,
        "set_parameters",
        json!({"component": "P1", "values": {"pressure_bar": 2.0}}),
    );
    // Not live: a cylinder's bore.
    assert!(
        tools::call(
            &mut s,
            "set_parameters",
            &json!({"component": "A1", "values": {"bore_mm": 50.0}})
        )
        .is_err()
    );
    for bad in [
        json!({"component": "P1", "values": {"pressure_bar": -3}}),
        json!({"component": "P1", "values": {"type": "Tank"}}),
        json!({"component": "P1", "values": 5}),
    ] {
        assert!(
            tools::call(&mut s, "set_parameters", &bad).is_err(),
            "{bad}"
        );
    }
    let out = call(
        &mut s,
        "set_valve_position",
        json!({"component": "V1", "position": 1.0}),
    );
    assert_eq!(out["states"]["V1"]["valve_position"], 1.0, "{out}");
    // Physics resumes: nothing holds the pushbutton, so its spring returns the valve.
    let out = call(&mut s, "simulate_run", json!({"seconds": 0.5}));
    assert_eq!(out["states"]["V1"]["valve_position"], 0.0, "{out}");
    assert!(
        tools::call(
            &mut s,
            "set_valve_position",
            &json!({"component": "A1", "position": 1.0})
        )
        .is_err()
    );
    call(&mut s, "simulate_stop", json!({}));
    let circuit = call(&mut s, "inspect", json!({"detail": true}));
    let supply = circuit["components"]
        .as_array()
        .and_then(|c| c.iter().find(|c| c["label"] == "P1"))
        .map(|c| c["kind"]["pressure_bar"].clone());
    assert_eq!(
        supply,
        Some(json!(2.0)),
        "the live change stays in the circuit"
    );
}

#[test]
fn an_agent_autotunes_a_pid_controller() {
    use fluidcraft_model::ComponentKind;
    let mut s = Session::new();
    call(
        &mut s,
        "load_example",
        json!({"name": "Closed-loop position control"}),
    );
    let pid = s
        .editor
        .doc
        .components
        .iter()
        .find(|c| matches!(c.kind, ComponentKind::Controller { .. }))
        .map(|c| c.id.0)
        .expect("controller");
    let gains = |s: &Session| {
        s.editor.doc.components.iter().find_map(|c| match c.kind {
            ComponentKind::Controller { kp, ki, kd, .. } if c.id.0 == pid => Some((kp, ki, kd)),
            _ => None,
        })
    };
    let before = gains(&s);
    assert!(
        tools::call(&mut s, "autotune", &json!({"component": pid})).is_err(),
        "needs a simulation"
    );
    call(&mut s, "simulate_start", json!({}));
    call(&mut s, "simulate_run", json!({"seconds": 2.0}));
    assert!(
        tools::call(
            &mut s,
            "autotune",
            &json!({"component": pid, "rule": "fastest"})
        )
        .is_err()
    );
    let started = call(
        &mut s,
        "autotune",
        json!({"component": pid, "rule": "tyreus_luyben"}),
    );
    assert_eq!(started["rule"], "tyreus_luyben");
    let mut result = Value::Null;
    for _ in 0..30 {
        let out = call(&mut s, "simulate_run", json!({"seconds": 2.0}));
        if let Some(t) = out.get("autotune") {
            result = t.clone();
            break;
        }
    }
    assert_eq!(result[0]["tuned"], true, "{result}");
    assert_eq!(result[0]["saved"], true, "{result}");
    assert_ne!(gains(&s), before);
    call(&mut s, "simulate_stop", json!({}));
    call(&mut s, "undo", json!({}));
    assert_eq!(gains(&s), before, "undo restores the old gains");
}
