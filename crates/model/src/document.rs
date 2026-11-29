//! The circuit document and its file format (`.fluidcraft.json`).

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::{ComponentKind, Domain, ModelError, Point};

pub const FORMAT_VERSION: u32 = 2;
pub const MAX_COMPONENTS: usize = 5_000;
pub const MAX_LINES: usize = 20_000;
pub const MAX_WAYPOINTS: usize = 64;
pub const MAX_LABEL_LEN: usize = 64;
pub const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ComponentId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LineId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PortRef {
    pub component: ComponentId,
    pub port: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Component {
    pub id: ComponentId,
    pub kind: ComponentKind,
    pub pos: Point,
    /// Quarter turns clockwise, 0..=3.
    #[serde(default)]
    pub rotation: u8,
    #[serde(default)]
    pub label: String,
}

impl Component {
    /// Absolute sheet position of port `index`, if the port exists.
    pub fn port_position(&self, index: usize) -> Option<Point> {
        let def = self.kind.ports().get(index).copied()?;
        Some(self.pos.add(def.offset.rotated(self.rotation)))
    }

    pub fn port_count(&self) -> usize {
        self.kind.ports().len()
    }
}

/// A tubing line between two ports. Waypoints are optional bends; without them the
/// renderer routes an orthogonal path.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Line {
    pub id: LineId,
    pub a: PortRef,
    pub b: PortRef,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waypoints: Vec<Point>,
}

impl Line {
    pub fn touches(&self, c: ComponentId) -> bool {
        self.a.component == c || self.b.component == c
    }

    pub fn joins(&self, a: PortRef, b: PortRef) -> bool {
        (self.a == a && self.b == b) || (self.a == b && self.b == a)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Document {
    pub format: u32,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub components: Vec<Component>,
    #[serde(default)]
    pub lines: Vec<Line>,
    /// Air or oil. Electrical control works with both.
    #[serde(default)]
    pub medium: Medium,
    #[serde(default)]
    next_id: u64,
}

/// What flows in the circuit's lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Medium {
    #[default]
    Pneumatic,
    Hydraulic,
}

impl Medium {
    pub fn label(self) -> &'static str {
        match self {
            Medium::Pneumatic => "Pneumatic",
            Medium::Hydraulic => "Hydraulic",
        }
    }
}

impl Default for Document {
    fn default() -> Self {
        Self {
            format: FORMAT_VERSION,
            title: String::new(),
            components: Vec::new(),
            lines: Vec::new(),
            medium: Medium::Pneumatic,
            next_id: 1,
        }
    }
}

impl Document {
    /// An empty circuit for `medium`.
    pub fn new(medium: Medium) -> Self {
        Self {
            medium,
            ..Self::default()
        }
    }

    pub fn component(&self, id: ComponentId) -> Option<&Component> {
        self.components.iter().find(|c| c.id == id)
    }

    pub(crate) fn component_mut(&mut self, id: ComponentId) -> Result<&mut Component, ModelError> {
        self.components
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or(ModelError::NoComponent(id.0))
    }

    pub fn port_position(&self, p: PortRef) -> Option<Point> {
        self.component(p.component)?.port_position(p.port)
    }

    pub(crate) fn fresh_id(&mut self) -> u64 {
        let id = self.next_id.max(1);
        self.next_id = id.saturating_add(1);
        id
    }

    /// Next free automatic label such as `V3` for this kind.
    pub fn auto_label(&self, kind: &ComponentKind) -> String {
        let prefix = kind.label_prefix();
        if prefix.is_empty() {
            return String::new();
        }
        let used: HashSet<&str> = self.components.iter().map(|c| c.label.as_str()).collect();
        (1..=MAX_COMPONENTS + 1)
            .map(|n| format!("{prefix}{n}"))
            .find(|l| !used.contains(l.as_str()))
            .unwrap_or_default()
    }

    pub fn check_port(&self, p: PortRef) -> Result<(), ModelError> {
        let c = self
            .component(p.component)
            .ok_or(ModelError::NoComponent(p.component.0))?;
        if p.port < c.port_count() {
            Ok(())
        } else {
            Err(ModelError::NoPort {
                component: p.component.0,
                port: p.port,
            })
        }
    }

    /// Which domains (air, 24 V, analog) the line network containing `p` touches,
    /// following lines through junctions.
    pub fn net_domains(&self, p: PortRef) -> NetDomains {
        let mut seen: HashSet<PortRef> = HashSet::new();
        let mut stack = vec![p];
        let mut d = NetDomains::default();
        while let Some(q) = stack.pop() {
            if !seen.insert(q) || seen.len() > MAX_LINES * 2 + 2 {
                continue;
            }
            let domain = self
                .component(q.component)
                .and_then(|c| c.kind.ports().get(q.port).map(|d| d.role.domain()));
            match domain {
                Some(Domain::Pneumatic) => d.air = true,
                Some(Domain::Electric) => d.electric = true,
                Some(Domain::Analog) => d.analog = true,
                Some(Domain::Any) | None => {}
            }
            for l in &self.lines {
                if l.a == q {
                    stack.push(l.b);
                } else if l.b == q {
                    stack.push(l.a);
                }
            }
        }
        d
    }

    /// Refuse a line that would join air ports, 24 V terminals or analog signals into one
    /// network.
    pub fn check_domains(&self, a: PortRef, b: PortRef) -> Result<(), ModelError> {
        if self.net_domains(a).join(self.net_domains(b)).mixed() {
            return Err(ModelError::MixedDomains);
        }
        Ok(())
    }

    pub fn to_json(&self) -> Result<String, ModelError> {
        serde_json::to_string_pretty(self).map_err(|e| ModelError::Parse(e.to_string()))
    }

    /// Parse and fully validate a circuit file. Hostile input yields an error, never a panic.
    pub fn from_json(text: &str) -> Result<Self, ModelError> {
        if text.len() > MAX_FILE_BYTES {
            return Err(ModelError::TooLarge("file"));
        }
        let mut value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| ModelError::Parse(e.to_string()))?;
        migrate(&mut value);
        let mut doc: Document =
            serde_json::from_value(value).map_err(|e| ModelError::Parse(e.to_string()))?;
        doc.validate()?;
        Ok(doc)
    }

    /// Validate every invariant and repair `next_id`.
    pub fn validate(&mut self) -> Result<(), ModelError> {
        if self.format != FORMAT_VERSION {
            return Err(ModelError::UnsupportedFormat(self.format));
        }
        if self.components.len() > MAX_COMPONENTS {
            return Err(ModelError::TooLarge("components"));
        }
        if self.lines.len() > MAX_LINES {
            return Err(ModelError::TooLarge("lines"));
        }
        let mut ids = HashSet::new();
        let mut max_id = 0u64;
        for c in &mut self.components {
            if !ids.insert(c.id.0) {
                return Err(ModelError::InvalidValue {
                    field: "id",
                    reason: format!("duplicate id {}", c.id.0),
                });
            }
            max_id = max_id.max(c.id.0);
            if !c.pos.is_valid() {
                return Err(ModelError::InvalidValue {
                    field: "pos",
                    reason: "not a finite on-sheet position".into(),
                });
            }
            c.rotation %= 4;
            truncate_label(&mut c.label);
            c.kind.validate()?;
        }
        for i in 0..self.lines.len() {
            let Some(line) = self.lines.get(i).cloned() else {
                break;
            };
            if !ids.insert(line.id.0) {
                return Err(ModelError::InvalidValue {
                    field: "id",
                    reason: format!("duplicate id {}", line.id.0),
                });
            }
            max_id = max_id.max(line.id.0);
            self.check_port(line.a)?;
            self.check_port(line.b)?;
            if line.a == line.b {
                return Err(ModelError::SelfConnection);
            }
            if line.waypoints.len() > MAX_WAYPOINTS || !line.waypoints.iter().all(|p| p.is_valid())
            {
                return Err(ModelError::InvalidValue {
                    field: "waypoints",
                    reason: "too many or not finite".into(),
                });
            }
        }
        for l in &self.lines {
            if self.net_domains(l.a).mixed() {
                return Err(ModelError::MixedDomains);
            }
        }
        self.next_id = self.next_id.max(max_id.saturating_add(1));
        Ok(())
    }
}

/// Upgrade older files in place. Version 1 had fixed `Valve32` / `Valve52` kinds with one
/// `actuation`; version 2 has the configurable `Valve`. Port indices are unchanged.
fn migrate(value: &mut serde_json::Value) {
    use serde_json::{Value, json};
    if value.get("format").and_then(Value::as_u64) != Some(1) {
        return;
    }
    if let Some(components) = value.get_mut("components").and_then(Value::as_array_mut) {
        for c in components.iter_mut() {
            let Some(kind) = c.get_mut("kind") else {
                continue;
            };
            let ways = match kind.get("type").and_then(Value::as_str) {
                Some("Valve32") => "W32",
                Some("Valve52") => "W52",
                _ => continue,
            };
            let normally_open = kind
                .get("normally_open")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let actuation = kind.get("actuation").and_then(Value::as_str).unwrap_or("");
            let (left, right, detent) = match actuation {
                "Toggle" => (json!([{"type": "Lever"}]), json!([]), true),
                "Pilot" => (
                    json!([{"type": "Pilot"}]),
                    json!([{"type": "Spring"}]),
                    false,
                ),
                "DoublePilot" if ways == "W52" => (
                    json!([{"type": "Pilot"}]),
                    json!([{"type": "Pilot"}]),
                    false,
                ),
                "DoublePilot" => (
                    json!([{"type": "Pilot"}]),
                    json!([{"type": "Spring"}]),
                    false,
                ),
                _ => (
                    json!([{"type": "PushButton"}]),
                    json!([{"type": "Spring"}]),
                    false,
                ),
            };
            *kind = json!({
                "type": "Valve",
                "ways": ways,
                "normally_open": normally_open,
                "left": left,
                "right": right,
                "detent": detent,
            });
        }
    }
    if let Some(f) = value.get_mut("format") {
        *f = json!(2);
    }
}

pub(crate) fn truncate_label(label: &mut String) {
    if label.chars().count() > MAX_LABEL_LEN {
        *label = label.chars().take(MAX_LABEL_LEN).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_files_never_panic() {
        let cases = [
            "",
            "null",
            "{}",
            r#"{"format":2,"components":[{"id":1,"kind":{"type":"Junction"},"pos":{"x":1e39,"y":0}}]}"#,
            r#"{"format":2,"components":[],"lines":[{"id":1,"a":{"component":9,"port":0},"b":{"component":9,"port":1}}]}"#,
            r#"{"format":2,"components":[{"id":1,"kind":{"type":"Junction"},"pos":{"x":0,"y":0}},{"id":1,"kind":{"type":"Junction"},"pos":{"x":0,"y":0}}]}"#,
            r#"{"format":2,"components":[{"id":1,"kind":{"type":"Junction"},"pos":{"x":0,"y":0}}],"lines":[{"id":2,"a":{"component":1,"port":99},"b":{"component":1,"port":0}}]}"#,
            r#"{"format":1,"components":[{"id":1,"kind":{"type":"Valve32"},"pos":{"x":0,"y":0}}],"lines":[{"id":2,"a":{"component":1,"port":4},"b":{"component":1,"port":0}}]}"#,
            r#"{"format":99}"#,
        ];
        for text in cases {
            assert!(Document::from_json(text).is_err(), "{text}");
        }
    }

    #[test]
    fn version_1_valves_are_upgraded_with_their_lines() {
        let text = r#"{"format":1,"components":[
            {"id":1,"kind":{"type":"Valve52","actuation":"DoublePilot"},"pos":{"x":0,"y":0}},
            {"id":2,"kind":{"type":"Valve32","actuation":"Toggle","normally_open":true},"pos":{"x":0,"y":100}},
            {"id":3,"kind":{"type":"Junction"},"pos":{"x":0,"y":200}}],
            "lines":[{"id":4,"a":{"component":1,"port":6},"b":{"component":3,"port":0}}]}"#;
        let doc = Document::from_json(text).unwrap();
        assert_eq!(doc.format, FORMAT_VERSION);
        let ComponentKind::Valve(v) = &doc.components[0].kind else {
            panic!()
        };
        assert_eq!(
            v.ports()[6].name,
            "12",
            "the line to pilot 12 still lands on 12"
        );
        let ComponentKind::Valve(v) = &doc.components[1].kind else {
            panic!()
        };
        assert!(v.detent && v.normally_open);
        assert_eq!(doc.lines.len(), 1);
    }

    #[test]
    fn round_trip_keeps_the_circuit_and_repairs_next_id() {
        let text = r#"{"format":2,"components":[{"id":7,"kind":{"type":"AirSupply","pressure_bar":6.0},"pos":{"x":0,"y":0},"rotation":6}]}"#;
        let mut doc = Document::from_json(text).unwrap();
        assert_eq!(doc.components[0].rotation, 2);
        assert_eq!(doc.fresh_id(), 8);
        let again = Document::from_json(&doc.to_json().unwrap()).unwrap();
        assert_eq!(again.components, doc.components);
    }
}

/// The domains one line network touches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetDomains {
    pub air: bool,
    pub electric: bool,
    pub analog: bool,
}

impl NetDomains {
    fn join(self, o: Self) -> Self {
        Self {
            air: self.air || o.air,
            electric: self.electric || o.electric,
            analog: self.analog || o.analog,
        }
    }

    /// More than one domain: not allowed.
    pub fn mixed(self) -> bool {
        u8::from(self.air) + u8::from(self.electric) + u8::from(self.analog) > 1
    }
}
