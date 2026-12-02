//! One circuit an agent works on: the editor (with undo) and, while running, its simulation.
//!
//! Every edit goes through [`fluidcraft_model::Command`], the same path as the editor's menus.
//! Inputs come from outside and are checked: ids and ports must exist, times are bounded.

use fluidcraft_model::{
    Command, ComponentId, ComponentKind, Document, Editor, Medium, Point, PortRef, PortRole,
    command::Outcome, examples,
};
use fluidcraft_sim::{Autotune, MAX_ADVANCE, PartView, Simulation, TuningRule};
use serde_json::{Value, json};

/// Most simulated time one `simulate_run` call may advance, s.
pub const MAX_RUN_SECONDS: f64 = 60.0;

pub struct Session {
    pub editor: Editor,
    pub sim: Option<Simulation>,
    /// The circuit's name (an example's, or what the agent set).
    pub name: String,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

fn medium_name(m: Medium) -> &'static str {
    match m {
        Medium::Pneumatic => "pneumatic",
        Medium::Hydraulic => "hydraulic",
    }
}

fn role_name(r: PortRole) -> &'static str {
    match r {
        PortRole::Supply => "supply",
        PortRole::Working => "working",
        PortRole::Exhaust => "exhaust",
        PortRole::Pilot => "pilot",
        PortRole::Gauge => "gauge",
        PortRole::Junction => "junction",
        PortRole::Electric => "electric",
        PortRole::Analog => "analog",
    }
}

/// The `type` tag a kind serializes with (`"Valve"`, `"PowerUnit"` …).
fn kind_type(kind: &ComponentKind) -> String {
    serde_json::to_value(kind)
        .ok()
        .and_then(|v| v.get("type").and_then(Value::as_str).map(str::to_string))
        .unwrap_or_default()
}

/// What a component shows while simulating, as JSON.
fn view_json(v: PartView) -> Option<Value> {
    Some(match v {
        PartView::Valve {
            spool,
            three_position,
        } => json!({"valve_position": spool, "three_position": three_position}),
        PartView::Cylinder { position, speed } => {
            json!({"position": position, "speed_m_s": speed})
        }
        PartView::Logic { open_input } => json!({"open_input": open_input}),
        PartView::Gauge { bar } => json!({"pressure_bar": bar}),
        PartView::Flow { l_min } => json!({"flow_l_min": l_min}),
        PartView::Cup {
            vacuum_bar,
            part,
            holding,
        } => json!({"vacuum_bar": vacuum_bar, "workpiece": part, "holding": holding}),
        PartView::Open { open } => json!({"open": open}),
        PartView::Count { count, preset } => json!({"count": count, "preset": preset}),
        PartView::Level { fill } => json!({"oil_level": fill}),
        PartView::Motor { rpm, .. } => json!({"rpm": rpm}),
        PartView::Contact { closed } => json!({"closed": closed}),
        PartView::ThreePoint { raise, lower } => json!({"raise": raise, "lower": lower}),
        PartView::Signal { volts } => json!({"volts": volts}),
        PartView::Energized { on } => json!({"energized": on}),
        PartView::None => return None,
    })
}

/// The dotted paths of the leaves that differ between `a` and `b` (arrays count as leaves).
fn changes(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            for k in keys {
                let p = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                match (x.get(k), y.get(k)) {
                    (Some(va), Some(vb)) => changes(va, vb, &p, out),
                    _ => out.push(p),
                }
            }
        }
        _ if a != b => out.push(path.to_string()),
        _ => {}
    }
}

/// Merge `patch` into `into`: objects key by key (recursively), anything else replaced.
fn merge(into: &mut Value, patch: &Value) {
    match (into, patch) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                match a.get_mut(k) {
                    Some(slot) => merge(slot, v),
                    None => {
                        a.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (slot, v) => *slot = v.clone(),
    }
}

impl Session {
    pub fn new() -> Self {
        Self {
            editor: Editor::new(Document::default()),
            sim: None,
            name: "Untitled".into(),
        }
    }

    fn doc(&self) -> &Document {
        &self.editor.doc
    }

    fn editing(&self) -> Result<(), String> {
        if self.sim.is_some() {
            Err("the simulation is running: stop it (simulate_stop) before editing".into())
        } else {
            Ok(())
        }
    }

    fn replace(&mut self, doc: Document, name: &str) {
        self.sim = None;
        self.editor.replace(doc);
        self.name = name.to_string();
    }

    /// A component by id (number) or label (string).
    pub fn component(&self, r: &Value) -> Result<ComponentId, String> {
        let doc = self.doc();
        let found = match r {
            Value::Number(n) => n
                .as_u64()
                .map(ComponentId)
                .filter(|id| doc.component(*id).is_some()),
            Value::String(s) => {
                let mut hits = doc.components.iter().filter(|c| c.label == *s);
                match (hits.next(), hits.next()) {
                    (Some(c), None) => Some(c.id),
                    (Some(_), Some(_)) => {
                        return Err(format!("label {s:?} is not unique: use the id"));
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        found.ok_or_else(|| format!("no component {r}"))
    }

    /// A port of `id` by index or by its printed name ("2", "P", "A" …).
    fn port(&self, id: ComponentId, r: &Value) -> Result<usize, String> {
        let c = self
            .doc()
            .component(id)
            .ok_or_else(|| format!("no component {}", id.0))?;
        let ports = c.kind.ports();
        if let Some(i) = r.as_u64() {
            let i = usize::try_from(i).map_err(|_| "port index too large".to_string())?;
            return if i < ports.len() {
                Ok(i)
            } else {
                Err(format!("{} has ports 0..{}", c.label, ports.len()))
            };
        }
        let name = r.as_str().ok_or("a port is an index or a name")?;
        // Hydraulic valves print P, T, A, B for 1, 3, 4, 2.
        let alias = match (matches!(c.kind, ComponentKind::Valve(_)), name) {
            (true, "P") => "1",
            (true, "T") => "3",
            (true, "A") => "4",
            (true, "B") => "2",
            _ => name,
        };
        ports
            .iter()
            .position(|p| p.name == name)
            .or_else(|| ports.iter().position(|p| p.name == alias))
            .ok_or_else(|| {
                let names: Vec<&str> = ports.iter().map(|p| p.name).collect();
                format!("{} has no port {name:?} (ports: {names:?})", c.label)
            })
    }

    // ---- circuits ------------------------------------------------------------------------

    pub fn new_circuit(&mut self, medium: Option<&str>) -> Result<Value, String> {
        let m = match medium.unwrap_or("pneumatic") {
            "pneumatic" => Medium::Pneumatic,
            "hydraulic" => Medium::Hydraulic,
            other => return Err(format!("medium is pneumatic or hydraulic, not {other:?}")),
        };
        self.replace(Document::new(m), "Untitled");
        Ok(json!({"medium": medium_name(m)}))
    }

    pub fn list_examples(&self) -> Value {
        Value::Array(
            examples::catalog()
                .into_iter()
                .map(|e| {
                    json!({"name": e.name, "category": e.category.id(), "title": e.doc.title,
                        "medium": medium_name(e.doc.medium), "components": e.doc.components.len()})
                })
                .collect(),
        )
    }

    pub fn load_example(&mut self, name: &str) -> Result<Value, String> {
        let (n, doc) = examples::all()
            .into_iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("no example {name:?}: see list_examples"))?;
        self.replace(doc, n);
        Ok(self.inspect())
    }

    pub fn open_circuit(&mut self, json_text: &str, name: Option<&str>) -> Result<Value, String> {
        let doc = Document::from_json(json_text).map_err(|e| e.to_string())?;
        self.replace(doc, name.unwrap_or("Untitled"));
        Ok(self.inspect())
    }

    pub fn circuit_json(&self) -> Result<Value, String> {
        let text = self.doc().to_json().map_err(|e| e.to_string())?;
        Ok(json!({"name": self.name, "json": text}))
    }

    pub fn library(&self, medium: Option<&str>) -> Value {
        let list = match medium {
            Some("hydraulic") => ComponentKind::hydraulic_library(),
            _ => ComponentKind::library(),
        };
        Value::Array(
            list.into_iter()
                .map(|e| {
                    let ports: Vec<Value> = e
                        .kind
                        .ports()
                        .iter()
                        .enumerate()
                        .map(|(i, p)| json!({"index": i, "name": p.name, "role": role_name(p.role)}))
                        .collect();
                    json!({"category": e.category, "name": e.name,
                        "kind": serde_json::to_value(&e.kind).unwrap_or(Value::Null), "ports": ports})
                })
                .collect(),
        )
    }

    /// The circuit: components with their ports and connections, lines, and media; with
    /// `detail`, each component's parameters too.
    pub fn inspect(&self) -> Value {
        self.inspect_with(false)
    }

    pub fn inspect_with(&self, detail: bool) -> Value {
        let doc = self.doc();
        let media = doc.media();
        let connected = |p: PortRef| doc.lines.iter().any(|l| l.a == p || l.b == p);
        let components: Vec<Value> = doc
            .components
            .iter()
            .map(|c| {
                let ports: Vec<Value> = c
                    .kind
                    .ports()
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let r = PortRef {
                            component: c.id,
                            port: i,
                        };
                        json!({"index": i, "name": p.name, "role": role_name(p.role),
                            "medium": media.of_port(r).map(medium_name),
                            "connected": connected(r)})
                    })
                    .collect();
                let mut v = json!({"id": c.id.0, "label": c.label, "type": kind_type(&c.kind),
                    "name": c.kind.display_name(), "x": c.pos.x, "y": c.pos.y,
                    "rotation": c.rotation, "ports": ports});
                if detail && let Some(o) = v.as_object_mut() {
                    o.insert(
                        "kind".into(),
                        serde_json::to_value(&c.kind).unwrap_or(Value::Null),
                    );
                }
                v
            })
            .collect();
        let lines: Vec<Value> = doc
            .lines
            .iter()
            .map(|l| {
                json!({"id": l.id.0, "a": {"component": l.a.component.0, "port": l.a.port},
                    "b": {"component": l.b.component.0, "port": l.b.port}})
            })
            .collect();
        json!({"name": self.name, "title": doc.title, "medium": medium_name(doc.medium),
            "simulating": self.sim.is_some(), "components": components, "lines": lines,
            "air_oil_conflicts": media.conflicts.iter().map(|c| c.0).collect::<Vec<_>>()})
    }

    // ---- editing -------------------------------------------------------------------------

    fn outcome(o: Outcome) -> Value {
        match o {
            Outcome::Done => json!({"done": true}),
            Outcome::Component(id) => json!({"component": id.0}),
            Outcome::Line(id) => json!({"line": id.0}),
            Outcome::Pasted(ids) => {
                json!({"components": ids.iter().map(|i| i.0).collect::<Vec<_>>()})
            }
        }
    }

    pub fn execute(&mut self, command: &Value) -> Result<Value, String> {
        self.editing()?;
        let cmd: Command =
            serde_json::from_value(command.clone()).map_err(|e| format!("not a command: {e}"))?;
        self.editor
            .execute(cmd)
            .map(Self::outcome)
            .map_err(|e| e.to_string())
    }

    pub fn add_component(
        &mut self,
        kind: &Value,
        x: f64,
        y: f64,
        rotation: u8,
        label: Option<&str>,
    ) -> Result<Value, String> {
        self.editing()?;
        let kind: ComponentKind = serde_json::from_value(kind.clone())
            .map_err(|e| format!("not a component kind: {e} (see library)"))?;
        if !(x.is_finite() && y.is_finite()) {
            return Err("x and y must be finite".into());
        }
        let out = self
            .editor
            .execute(Command::AddComponent {
                kind,
                pos: Point::new(x as f32, y as f32).snapped(),
                rotation: rotation % 4,
            })
            .map_err(|e| e.to_string())?;
        let Outcome::Component(id) = out else {
            return Err("the component was not added".into());
        };
        if let Some(label) = label {
            self.editor
                .execute(Command::SetLabel {
                    id,
                    label: label.to_string(),
                })
                .map_err(|e| e.to_string())?;
        }
        let label = self.doc().component(id).map(|c| c.label.clone());
        Ok(json!({"component": id.0, "label": label}))
    }

    pub fn connect(&mut self, a: &Value, b: &Value) -> Result<Value, String> {
        self.editing()?;
        let end = |s: &Self, v: &Value| -> Result<PortRef, String> {
            let c = s.component(v.get("component").ok_or("each end needs a component")?)?;
            let p = s.port(c, v.get("port").ok_or("each end needs a port")?)?;
            Ok(PortRef {
                component: c,
                port: p,
            })
        };
        let (a, b) = (end(self, a)?, end(self, b)?);
        self.editor
            .execute(Command::Connect { a, b })
            .map(Self::outcome)
            .map_err(|e| e.to_string())
    }

    pub fn undo(&mut self) -> Result<Value, String> {
        self.editing()?;
        self.editor.undo().map_err(|e| e.to_string())?;
        Ok(json!({"done": true}))
    }

    pub fn redo(&mut self) -> Result<Value, String> {
        self.editing()?;
        self.editor.redo().map_err(|e| e.to_string())?;
        Ok(json!({"done": true}))
    }

    // ---- simulation ----------------------------------------------------------------------

    fn sim_mut(&mut self) -> Result<&mut Simulation, String> {
        self.sim
            .as_mut()
            .ok_or_else(|| "no simulation: call simulate_start".to_string())
    }

    pub fn simulate_start(&mut self) -> Result<Value, String> {
        let sim = Simulation::new(self.doc());
        let conflicts = sim.media().conflicts.len();
        self.sim = Some(sim);
        let mut out = self.read(None)?;
        if conflicts > 0
            && let Some(o) = out.as_object_mut()
        {
            o.insert(
                "warning".into(),
                "air and oil meet without a converter; treated as oil".into(),
            );
        }
        Ok(out)
    }

    pub fn simulate_stop(&mut self) -> Value {
        let was = self.sim.take().is_some();
        json!({"stopped": was})
    }

    pub fn simulate_run(&mut self, seconds: f64) -> Result<Value, String> {
        if !(seconds.is_finite() && seconds > 0.0) {
            return Err("seconds must be positive".into());
        }
        let seconds = seconds.min(MAX_RUN_SECONDS);
        let sim = self.sim_mut()?;
        let mut left = seconds;
        while left > 1e-9 {
            let step = left.min(MAX_ADVANCE);
            sim.advance(step);
            left -= step;
        }
        let tuned = self.apply_autotunes();
        let mut out = self.read(None)?;
        if !tuned.is_empty()
            && let Some(map) = out.as_object_mut()
        {
            map.insert("autotune".into(), Value::Array(tuned));
        }
        Ok(out)
    }

    /// Start a relay autotune of a PID controller (see the `autotune` tool).
    pub fn autotune(&mut self, component: &Value, rule: Option<&str>) -> Result<Value, String> {
        let id = self.component(component)?;
        let rule = match rule {
            None => TuningRule::default(),
            Some(r) => TuningRule::from_id(r).ok_or_else(|| {
                let ids: Vec<&str> = TuningRule::ALL.iter().map(|r| r.id()).collect();
                format!("unknown rule {r:?}: one of {ids:?}")
            })?,
        };
        let sim = self.sim_mut()?;
        if !sim.start_autotune(id, rule) {
            return Err(
                "autotune needs a PID controller whose X and Y are wired into a loop".into(),
            );
        }
        Ok(json!({"component": id.0, "rule": rule.id(),
            "note": "relay test running: call simulate_run until its result shows under \"autotune\""}))
    }

    /// Write the gains of finished autotunes into the circuit; what ended, for the caller.
    fn apply_autotunes(&mut self) -> Vec<Value> {
        let Some(sim) = &mut self.sim else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (id, outcome) in sim.take_autotunes() {
            match outcome {
                Autotune::Done {
                    kp: new_kp,
                    ki: new_ki,
                    kd: new_kd,
                    ku,
                    tu,
                } => {
                    let mut kind = match self.editor.doc.component(id) {
                        Some(c) => c.kind.clone(),
                        None => continue,
                    };
                    if let ComponentKind::Controller { kp, ki, kd, .. } = &mut kind {
                        *kp = new_kp;
                        *ki = new_ki;
                        *kd = new_kd;
                    }
                    let saved = self.editor.execute(Command::SetKind { id, kind }).is_ok();
                    out.push(
                        json!({"component": id.0, "tuned": true, "kp": new_kp, "ki": new_ki,
                        "kd": new_kd, "ku": ku, "tu_s": tu, "saved": saved}),
                    );
                }
                Autotune::Failed(why) => {
                    out.push(json!({"component": id.0, "tuned": false, "reason": why}));
                }
                Autotune::Running { .. } => {}
            }
        }
        out
    }

    /// Press or release a manual actuator (pushbutton, lever, electrical button).
    pub fn operate(
        &mut self,
        component: &Value,
        side: &str,
        pressed: bool,
    ) -> Result<Value, String> {
        let id = self.component(component)?;
        let left = match side {
            "left" | "a" => true,
            "right" | "b" => false,
            other => return Err(format!("side is left or right, not {other:?}")),
        };
        let sim = self.sim_mut()?;
        let (l, r) = sim.manual_sides(id);
        if !(if left { l } else { r }) {
            return Err(format!(
                "component {} has no manual actuator on the {side} side",
                id.0
            ));
        }
        sim.set_pressed(id, left, pressed);
        Ok(json!({"component": id.0, "side": side, "pressed": pressed}))
    }

    /// Time, warnings and every component's state, or just `only`'s.
    pub fn read(&self, only: Option<&[Value]>) -> Result<Value, String> {
        let sim = self
            .sim
            .as_ref()
            .ok_or_else(|| "no simulation: call simulate_start".to_string())?;
        let ids: Vec<ComponentId> = match only {
            Some(list) => list
                .iter()
                .map(|v| self.component(v))
                .collect::<Result<_, _>>()?,
            None => self.doc().components.iter().map(|c| c.id).collect(),
        };
        let mut states = serde_json::Map::new();
        for id in ids {
            let Some(c) = self.doc().component(id) else {
                continue;
            };
            if let Some(v) = view_json(sim.view(id)) {
                // Relay coils and their contacts share a label: those get the id too.
                let shared = self
                    .doc()
                    .components
                    .iter()
                    .filter(|o| o.label == c.label)
                    .count()
                    > 1;
                let key = if c.label.is_empty() {
                    id.0.to_string()
                } else if shared {
                    format!("{}#{}", c.label, id.0)
                } else {
                    c.label.clone()
                };
                states.insert(key, v);
            }
        }
        Ok(
            json!({"time_s": sim.time(), "leak_l_min": sim.leak_l_per_min(),
            "short_circuit": sim.short_circuit(), "states": states}),
        )
    }

    /// Change some of a component's parameters (`values` merged into its kind, as `library`
    /// and `inspect` with detail show it). While simulating only live settings may change
    /// (supply pressure, throttle openings, loads, set points …); they apply at once.
    pub fn set_parameters(&mut self, component: &Value, values: &Value) -> Result<Value, String> {
        let id = self.component(component)?;
        let current = self
            .doc()
            .component(id)
            .map(|c| c.kind.clone())
            .ok_or_else(|| format!("no component {}", id.0))?;
        let mut merged = serde_json::to_value(&current).map_err(|e| e.to_string())?;
        if !values.is_object() {
            return Err("values must be an object of parameters".into());
        }
        merge(&mut merged, values);
        let kind: ComponentKind =
            serde_json::from_value(merged).map_err(|e| format!("not valid parameters: {e}"))?;
        kind.validate().map_err(|e| e.to_string())?;
        if std::mem::discriminant(&kind) != std::mem::discriminant(&current) {
            return Err("set_parameters keeps the component's type".into());
        }
        if self.sim.is_some() {
            let before = serde_json::to_value(&current).map_err(|e| e.to_string())?;
            let after = serde_json::to_value(&kind).map_err(|e| e.to_string())?;
            let mut changed = Vec::new();
            changes(&before, &after, "", &mut changed);
            let live = current.live_fields();
            let fixed: Vec<&String> = changed
                .iter()
                .filter(|p| {
                    !live
                        .iter()
                        .any(|f| *p == f || p.starts_with(&format!("{f}.")))
                })
                .collect();
            if !fixed.is_empty() {
                return Err(format!(
                    "{fixed:?} cannot change while simulating (live here: {live:?}); stop the simulation first"
                ));
            }
        }
        if let Some(sim) = &mut self.sim
            && !sim.retune(id, &kind)
        {
            return Err(
                "that cannot change while simulating: stop the simulation first \
                (live: supply pressure, throttle openings, loads, springs, set points …)"
                    .into(),
            );
        }
        self.editor
            .execute(Command::SetKind {
                id,
                kind: kind.clone(),
            })
            .map_err(|e| e.to_string())?;
        Ok(
            json!({"component": id.0, "kind": serde_json::to_value(&kind).unwrap_or(Value::Null),
            "live": self.sim.is_some()}),
        )
    }

    /// Put a valve straight into a position: 1 is box a, 0 rest (or centre), -1 box b of a
    /// three-position valve. Mainly with the window paused.
    pub fn set_valve_position(
        &mut self,
        component: &Value,
        position: f64,
    ) -> Result<Value, String> {
        let id = self.component(component)?;
        if !position.is_finite() {
            return Err("position must be a number".into());
        }
        let is_valve = self
            .doc()
            .component(id)
            .is_some_and(|c| matches!(c.kind, ComponentKind::Valve(_)));
        if !is_valve {
            return Err(format!("component {} is not a directional valve", id.0));
        }
        let sim = self.sim_mut()?;
        sim.set_valve_position(id, position.clamp(-1.0, 1.0));
        self.read(Some(&[json!(id.0)]))
    }

    pub fn history_csv(&self) -> Result<Value, String> {
        let sim = self
            .sim
            .as_ref()
            .ok_or_else(|| "no simulation: call simulate_start".to_string())?;
        let doc = self.doc();
        let csv = sim.history().to_csv(|t| {
            doc.component(t.id)
                .map(|c| {
                    if c.label.is_empty() {
                        c.kind.display_name().to_string()
                    } else {
                        c.label.clone()
                    }
                })
                .unwrap_or_default()
        });
        Ok(json!({"csv": csv}))
    }
}
