//! Component kinds, their parameters and their port layouts.
//!
//! Symbols follow the ISO 1219-1 conventions (a public standard). Port layouts here are the
//! single source of truth: the renderer draws each symbol around these positions and the
//! simulator uses the same port indices.

use serde::{Deserialize, Serialize};

use crate::{ModelError, Point};

/// How a directional valve is switched.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Actuation {
    /// Pushbutton, spring return: switched while held.
    PushButton,
    /// Manual lever with detent: each click toggles the position.
    Toggle,
    /// Pneumatic pilot signal (port 12 on a 3/2, 14 on a 5/2), spring return.
    Pilot,
    /// Pilot signals on both sides (14 and 12): the valve keeps its last position (memory).
    DoublePilot,
}

impl Actuation {
    pub const ALL: [Actuation; 4] = [
        Actuation::PushButton,
        Actuation::Toggle,
        Actuation::Pilot,
        Actuation::DoublePilot,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Actuation::PushButton => "Pushbutton, spring return",
            Actuation::Toggle => "Lever with detent",
            Actuation::Pilot => "Pneumatic pilot, spring return",
            Actuation::DoublePilot => "Double pilot (memory)",
        }
    }

    pub fn is_manual(self) -> bool {
        matches!(self, Actuation::PushButton | Actuation::Toggle)
    }
}

/// What a port is for. Used by the simulator and to decorate unconnected ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortRole {
    Supply,
    Working,
    Exhaust,
    Pilot,
    Gauge,
    Junction,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PortDef {
    /// ISO 5599 / ISO 11727 port number as printed next to the port.
    pub name: &'static str,
    /// Offset from the component origin before rotation.
    pub offset: Point,
    pub role: PortRole,
}

impl PortDef {
    /// Unit direction a line leaves this port in, before rotation. Ports above or below the
    /// symbol's centre line face up or down; ports on it (pilots, logic inputs) face sideways;
    /// a port at the origin (junction) has no preferred direction.
    pub fn facing(&self) -> Point {
        let o = self.offset;
        if o.y != 0.0 {
            Point::new(0.0, o.y.signum())
        } else if o.x != 0.0 {
            Point::new(o.x.signum(), 0.0)
        } else {
            Point::default()
        }
    }
}

const fn port(name: &'static str, x: f32, y: f32, role: PortRole) -> PortDef {
    PortDef {
        name,
        offset: Point::new(x, y),
        role,
    }
}

/// A component and its parameters. Units are in the field names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ComponentKind {
    AirSupply {
        pressure_bar: f64,
    },
    Valve32 {
        actuation: Actuation,
        normally_open: bool,
    },
    Valve52 {
        actuation: Actuation,
    },
    SingleActingCylinder {
        bore_mm: f64,
        rod_mm: f64,
        stroke_mm: f64,
        load_kg: f64,
        spring_n: f64,
    },
    DoubleActingCylinder {
        bore_mm: f64,
        rod_mm: f64,
        stroke_mm: f64,
        load_kg: f64,
    },
    OneWayFlowControl {
        opening_pct: f64,
    },
    Throttle {
        opening_pct: f64,
    },
    CheckValve,
    ShuttleValve,
    TwoPressureValve,
    PressureGauge,
    Junction,
}

/// One entry in the component library palette.
pub struct LibraryEntry {
    pub category: &'static str,
    pub name: &'static str,
    pub kind: ComponentKind,
}

impl ComponentKind {
    /// The default library, grouped by category, in palette order.
    pub fn library() -> Vec<LibraryEntry> {
        let e = |category, name, kind| LibraryEntry {
            category,
            name,
            kind,
        };
        vec![
            e(
                "Supply",
                "Compressed air supply",
                ComponentKind::AirSupply { pressure_bar: 6.0 },
            ),
            e(
                "Directional valves",
                "3/2-way valve, pushbutton",
                ComponentKind::Valve32 {
                    actuation: Actuation::PushButton,
                    normally_open: false,
                },
            ),
            e(
                "Directional valves",
                "3/2-way valve, pilot",
                ComponentKind::Valve32 {
                    actuation: Actuation::Pilot,
                    normally_open: false,
                },
            ),
            e(
                "Directional valves",
                "5/2-way valve, lever",
                ComponentKind::Valve52 {
                    actuation: Actuation::Toggle,
                },
            ),
            e(
                "Directional valves",
                "5/2-way valve, pilot",
                ComponentKind::Valve52 {
                    actuation: Actuation::Pilot,
                },
            ),
            e(
                "Directional valves",
                "5/2-way valve, double pilot",
                ComponentKind::Valve52 {
                    actuation: Actuation::DoublePilot,
                },
            ),
            e(
                "Actuators",
                "Single-acting cylinder",
                ComponentKind::SingleActingCylinder {
                    bore_mm: 20.0,
                    rod_mm: 8.0,
                    stroke_mm: 50.0,
                    load_kg: 0.5,
                    spring_n: 15.0,
                },
            ),
            e(
                "Actuators",
                "Double-acting cylinder",
                ComponentKind::DoubleActingCylinder {
                    bore_mm: 20.0,
                    rod_mm: 8.0,
                    stroke_mm: 100.0,
                    load_kg: 0.5,
                },
            ),
            e(
                "Flow and logic",
                "One-way flow control",
                ComponentKind::OneWayFlowControl { opening_pct: 30.0 },
            ),
            e(
                "Flow and logic",
                "Throttle",
                ComponentKind::Throttle { opening_pct: 30.0 },
            ),
            e("Flow and logic", "Check valve", ComponentKind::CheckValve),
            e(
                "Flow and logic",
                "Shuttle valve (OR)",
                ComponentKind::ShuttleValve,
            ),
            e(
                "Flow and logic",
                "Two-pressure valve (AND)",
                ComponentKind::TwoPressureValve,
            ),
            e("Measuring", "Pressure gauge", ComponentKind::PressureGauge),
            e("Lines", "Junction", ComponentKind::Junction),
        ]
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            ComponentKind::AirSupply { .. } => "Compressed air supply",
            ComponentKind::Valve32 { .. } => "3/2-way valve",
            ComponentKind::Valve52 { .. } => "5/2-way valve",
            ComponentKind::SingleActingCylinder { .. } => "Single-acting cylinder",
            ComponentKind::DoubleActingCylinder { .. } => "Double-acting cylinder",
            ComponentKind::OneWayFlowControl { .. } => "One-way flow control",
            ComponentKind::Throttle { .. } => "Throttle",
            ComponentKind::CheckValve => "Check valve",
            ComponentKind::ShuttleValve => "Shuttle valve",
            ComponentKind::TwoPressureValve => "Two-pressure valve",
            ComponentKind::PressureGauge => "Pressure gauge",
            ComponentKind::Junction => "Junction",
        }
    }

    /// Prefix for automatic labels (`1V1`-style numbering is a later milestone).
    pub fn label_prefix(&self) -> &'static str {
        match self {
            ComponentKind::AirSupply { .. } => "P",
            ComponentKind::Valve32 { .. }
            | ComponentKind::Valve52 { .. }
            | ComponentKind::OneWayFlowControl { .. }
            | ComponentKind::Throttle { .. }
            | ComponentKind::CheckValve
            | ComponentKind::ShuttleValve
            | ComponentKind::TwoPressureValve => "V",
            ComponentKind::SingleActingCylinder { .. }
            | ComponentKind::DoubleActingCylinder { .. } => "A",
            ComponentKind::PressureGauge => "G",
            ComponentKind::Junction => "",
        }
    }

    /// Port layout before rotation. Indices are stable: lines refer to ports by index.
    pub fn ports(&self) -> Vec<PortDef> {
        use PortRole::{Exhaust, Gauge, Junction, Pilot, Supply, Working};
        match self {
            ComponentKind::AirSupply { .. } => vec![port("1", 0.0, -20.0, Supply)],
            ComponentKind::Valve32 { actuation, .. } => {
                let mut v = vec![
                    port("1", 10.0, 20.0, Supply),
                    port("2", 10.0, -20.0, Working),
                    port("3", 20.0, 20.0, Exhaust),
                ];
                if matches!(actuation, Actuation::Pilot | Actuation::DoublePilot) {
                    v.push(port("12", -50.0, 0.0, Pilot));
                }
                v
            }
            ComponentKind::Valve52 { actuation } => {
                let mut v = vec![
                    port("1", 20.0, 20.0, Supply),
                    port("2", 30.0, -20.0, Working),
                    port("3", 30.0, 20.0, Exhaust),
                    port("4", 10.0, -20.0, Working),
                    port("5", 10.0, 20.0, Exhaust),
                ];
                match actuation {
                    Actuation::Pilot => v.push(port("14", -60.0, 0.0, Pilot)),
                    Actuation::DoublePilot => {
                        v.push(port("14", -60.0, 0.0, Pilot));
                        v.push(port("12", 60.0, 0.0, Pilot));
                    }
                    Actuation::PushButton | Actuation::Toggle => {}
                }
                v
            }
            ComponentKind::SingleActingCylinder { .. } => {
                vec![port("A", -30.0, 20.0, Working)]
            }
            ComponentKind::DoubleActingCylinder { .. } => vec![
                port("A", -30.0, 20.0, Working),
                port("B", 30.0, 20.0, Working),
            ],
            ComponentKind::OneWayFlowControl { .. }
            | ComponentKind::Throttle { .. }
            | ComponentKind::CheckValve => vec![
                port("1", 0.0, 30.0, Working),
                port("2", 0.0, -30.0, Working),
            ],
            ComponentKind::ShuttleValve | ComponentKind::TwoPressureValve => vec![
                port("1", -30.0, 0.0, Pilot),
                port("1", 30.0, 0.0, Pilot),
                port("2", 0.0, -20.0, Working),
            ],
            ComponentKind::PressureGauge => vec![port("", 0.0, 20.0, Gauge)],
            ComponentKind::Junction => vec![port("", 0.0, 0.0, Junction)],
        }
    }

    /// Check parameters from a file, the UI or an agent. Returns the first bad field.
    pub fn validate(&self) -> Result<(), ModelError> {
        fn range(field: &'static str, v: f64, lo: f64, hi: f64) -> Result<(), ModelError> {
            if v.is_finite() && v >= lo && v <= hi {
                Ok(())
            } else {
                Err(ModelError::InvalidValue {
                    field,
                    reason: format!("{v} is outside {lo}..={hi}"),
                })
            }
        }
        match self {
            ComponentKind::AirSupply { pressure_bar } => {
                range("pressure_bar", *pressure_bar, 0.0, 16.0)
            }
            ComponentKind::SingleActingCylinder {
                bore_mm,
                rod_mm,
                stroke_mm,
                load_kg,
                spring_n,
            } => {
                cylinder(*bore_mm, *rod_mm, *stroke_mm, *load_kg)?;
                range("spring_n", *spring_n, 0.0, 10_000.0)
            }
            ComponentKind::DoubleActingCylinder {
                bore_mm,
                rod_mm,
                stroke_mm,
                load_kg,
            } => cylinder(*bore_mm, *rod_mm, *stroke_mm, *load_kg),
            ComponentKind::OneWayFlowControl { opening_pct }
            | ComponentKind::Throttle { opening_pct } => {
                range("opening_pct", *opening_pct, 0.0, 100.0)
            }
            ComponentKind::Valve32 { .. }
            | ComponentKind::Valve52 { .. }
            | ComponentKind::CheckValve
            | ComponentKind::ShuttleValve
            | ComponentKind::TwoPressureValve
            | ComponentKind::PressureGauge
            | ComponentKind::Junction => Ok(()),
        }
    }
}

fn cylinder(bore_mm: f64, rod_mm: f64, stroke_mm: f64, load_kg: f64) -> Result<(), ModelError> {
    let ok = |v: f64, lo: f64, hi: f64| v.is_finite() && v >= lo && v <= hi;
    if !ok(bore_mm, 2.0, 500.0) {
        return Err(ModelError::InvalidValue {
            field: "bore_mm",
            reason: format!("{bore_mm} is outside 2..=500"),
        });
    }
    if !ok(rod_mm, 1.0, bore_mm - 1.0) {
        return Err(ModelError::InvalidValue {
            field: "rod_mm",
            reason: format!("{rod_mm} must be at least 1 and smaller than the bore"),
        });
    }
    if !ok(stroke_mm, 1.0, 3000.0) {
        return Err(ModelError::InvalidValue {
            field: "stroke_mm",
            reason: format!("{stroke_mm} is outside 1..=3000"),
        });
    }
    if !ok(load_kg, 0.0, 10_000.0) {
        return Err(ModelError::InvalidValue {
            field: "load_kg",
            reason: format!("{load_kg} is outside 0..=10000"),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_defaults_are_valid_and_port_names_follow_iso() {
        for entry in ComponentKind::library() {
            assert_eq!(entry.kind.validate(), Ok(()), "{}", entry.name);
            assert!(!entry.kind.ports().is_empty(), "{}", entry.name);
        }
        let v = ComponentKind::Valve52 {
            actuation: Actuation::DoublePilot,
        };
        let names: Vec<_> = v.ports().iter().map(|p| p.name).collect();
        assert_eq!(names, ["1", "2", "3", "4", "5", "14", "12"]);
    }

    #[test]
    fn working_ports_face_up_or_down_and_pilots_sideways() {
        let v = ComponentKind::Valve52 {
            actuation: Actuation::DoublePilot,
        };
        let f: Vec<_> = v.ports().iter().map(|p| p.facing()).collect();
        assert_eq!(f[1], Point::new(0.0, -1.0), "2 faces up");
        assert_eq!(f[2], Point::new(0.0, 1.0), "3 faces down");
        assert_eq!(f[5], Point::new(-1.0, 0.0), "14 faces left");
        let c = ComponentKind::DoubleActingCylinder {
            bore_mm: 20.0,
            rod_mm: 8.0,
            stroke_mm: 100.0,
            load_kg: 0.5,
        };
        assert_eq!(c.ports()[0].facing(), Point::new(0.0, 1.0), "A faces down");
    }

    #[test]
    fn hostile_parameters_are_rejected() {
        let bad = [
            ComponentKind::AirSupply {
                pressure_bar: f64::NAN,
            },
            ComponentKind::AirSupply { pressure_bar: -1.0 },
            ComponentKind::DoubleActingCylinder {
                bore_mm: 20.0,
                rod_mm: 25.0,
                stroke_mm: 100.0,
                load_kg: 1.0,
            },
            ComponentKind::Throttle {
                opening_pct: f64::INFINITY,
            },
        ];
        for k in bad {
            assert!(k.validate().is_err(), "{k:?}");
        }
    }
}
