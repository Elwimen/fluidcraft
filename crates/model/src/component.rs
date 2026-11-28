//! Component kinds, their parameters and their port layouts.
//!
//! Symbols follow the ISO 1219-1 conventions (a public standard). Port layouts here are the
//! single source of truth: the renderer draws each symbol around these positions and the
//! simulator uses the same port indices.

use serde::{Deserialize, Serialize};

use crate::electric::ContactOperation;
use crate::valve::{MAX_MARK_LABEL, ValveSpec, Ways};
use crate::{ModelError, Point};

/// What a port is for. Used by the simulator and to decorate unconnected ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortRole {
    Supply,
    Working,
    Exhaust,
    Pilot,
    Gauge,
    Junction,
    /// Electrical terminal (24 V control circuit).
    Electric,
}

/// Which kind of line a port takes. Junctions take either, but one line network never
/// mixes air and electricity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Domain {
    Pneumatic,
    Electric,
    Any,
}

impl PortRole {
    pub fn domain(self) -> Domain {
        match self {
            PortRole::Electric => Domain::Electric,
            PortRole::Junction => Domain::Any,
            PortRole::Supply
            | PortRole::Working
            | PortRole::Exhaust
            | PortRole::Pilot
            | PortRole::Gauge => Domain::Pneumatic,
        }
    }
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

pub const MAX_MARKS: usize = 8;

/// A named position on a cylinder's stroke. Roller valves with the same label are operated
/// while the rod is at this position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    pub label: String,
    pub position_mm: f64,
}

/// A component and its parameters. Units are in the field names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ComponentKind {
    AirSupply {
        pressure_bar: f64,
    },
    Valve(ValveSpec),
    SingleActingCylinder {
        bore_mm: f64,
        rod_mm: f64,
        stroke_mm: f64,
        load_kg: f64,
        spring_n: f64,
        #[serde(default)]
        marks: Vec<Mark>,
    },
    DoubleActingCylinder {
        bore_mm: f64,
        rod_mm: f64,
        stroke_mm: f64,
        load_kg: f64,
        #[serde(default)]
        marks: Vec<Mark>,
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
    /// Air reservoir (tank): a volume with two ports.
    Reservoir {
        volume_l: f64,
    },
    /// A long or capillary line: distributed resistance and volume.
    Tube {
        length_m: f64,
        inner_diameter_mm: f64,
    },
    /// +24 V rail of the control circuit.
    ElectricSupply,
    /// 0 V rail of the control circuit.
    ElectricGround,
    /// A switch contact; what operates it is in `operation`.
    Contact {
        #[serde(default)]
        normally_closed: bool,
        operation: ContactOperation,
    },
    /// Pressure switch: closes (or opens) a contact above `threshold_bar` at its air port.
    PressureSwitch {
        #[serde(default)]
        normally_closed: bool,
        threshold_bar: f64,
    },
    /// Relay coil; its contacts refer to the component label (K1 …). With delays it is a
    /// timer relay.
    RelayCoil {
        #[serde(default)]
        on_delay_s: f64,
        #[serde(default)]
        off_delay_s: f64,
    },
    /// Valve solenoid coil; valve actuators refer to its component label (Y1 …).
    SolenoidCoil,
    /// Indicator lamp.
    Lamp,
}

/// One entry in the component library palette.
pub struct LibraryEntry {
    pub category: &'static str,
    pub name: &'static str,
    pub kind: ComponentKind,
}

impl ComponentKind {
    pub fn single_acting(stroke_mm: f64) -> Self {
        ComponentKind::SingleActingCylinder {
            bore_mm: 20.0,
            rod_mm: 8.0,
            stroke_mm,
            load_kg: 0.5,
            spring_n: 15.0,
            marks: Vec::new(),
        }
    }

    pub fn double_acting(stroke_mm: f64) -> Self {
        ComponentKind::DoubleActingCylinder {
            bore_mm: 20.0,
            rod_mm: 8.0,
            stroke_mm,
            load_kg: 0.5,
            marks: Vec::new(),
        }
    }

    /// The default library, grouped by category, in palette order.
    pub fn library() -> Vec<LibraryEntry> {
        let e = |category, name, kind| LibraryEntry {
            category,
            name,
            kind,
        };
        let valve = |name, spec| e("Directional valves", name, ComponentKind::Valve(spec));
        let mut centred = ValveSpec::new(
            Ways::W53,
            vec![
                crate::valve::Actuator::Lever,
                crate::valve::Actuator::Spring,
            ],
            vec![
                crate::valve::Actuator::Lever,
                crate::valve::Actuator::Spring,
            ],
        );
        centred.centre = crate::valve::Centre::Closed;
        vec![
            e(
                "Supply",
                "Compressed air supply",
                ComponentKind::AirSupply { pressure_bar: 6.0 },
            ),
            valve("2/2-way, pushbutton", ValveSpec::push_button(Ways::W22)),
            valve("3/2-way, pushbutton", ValveSpec::push_button(Ways::W32)),
            valve(
                "3/2-way, lever with detent",
                ValveSpec::lever_detent(Ways::W32),
            ),
            valve("3/2-way, roller", ValveSpec::roller(Ways::W32, "")),
            valve("3/2-way, pilot", ValveSpec::pilot(Ways::W32)),
            valve("4/2-way, pushbutton", ValveSpec::push_button(Ways::W42)),
            valve(
                "5/2-way, lever with detent",
                ValveSpec::lever_detent(Ways::W52),
            ),
            valve("5/2-way, pilot", ValveSpec::pilot(Ways::W52)),
            valve("5/2-way, double pilot", ValveSpec::double_pilot(Ways::W52)),
            valve("5/3-way, levers, closed centre", centred),
            valve("3/2-way, solenoid", ValveSpec::solenoid(Ways::W32, "Y1")),
            valve("5/2-way, solenoid", ValveSpec::solenoid(Ways::W52, "Y1")),
            valve(
                "5/2-way, double solenoid",
                ValveSpec::new(
                    Ways::W52,
                    vec![crate::valve::Actuator::Solenoid { label: "Y1".into() }],
                    vec![crate::valve::Actuator::Solenoid { label: "Y2".into() }],
                ),
            ),
            e(
                "Actuators",
                "Single-acting cylinder",
                ComponentKind::single_acting(50.0),
            ),
            e(
                "Actuators",
                "Double-acting cylinder",
                ComponentKind::double_acting(100.0),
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
            e(
                "Supply",
                "Air reservoir",
                ComponentKind::Reservoir { volume_l: 0.4 },
            ),
            e("Measuring", "Pressure gauge", ComponentKind::PressureGauge),
            e("Lines", "Junction", ComponentKind::Junction),
            e(
                "Lines",
                "Tube (long / capillary)",
                ComponentKind::Tube {
                    length_m: 5.0,
                    inner_diameter_mm: 2.0,
                },
            ),
            e("Electrical", "+24 V", ComponentKind::ElectricSupply),
            e("Electrical", "0 V", ComponentKind::ElectricGround),
            e(
                "Electrical",
                "Pushbutton (NO)",
                ComponentKind::Contact {
                    normally_closed: false,
                    operation: ContactOperation::PushButton,
                },
            ),
            e(
                "Electrical",
                "Pushbutton (NC)",
                ComponentKind::Contact {
                    normally_closed: true,
                    operation: ContactOperation::PushButton,
                },
            ),
            e(
                "Electrical",
                "Latching switch",
                ComponentKind::Contact {
                    normally_closed: false,
                    operation: ContactOperation::Latching,
                },
            ),
            e(
                "Electrical",
                "Relay",
                ComponentKind::RelayCoil {
                    on_delay_s: 0.0,
                    off_delay_s: 0.0,
                },
            ),
            e(
                "Electrical",
                "Relay contact (NO)",
                ComponentKind::Contact {
                    normally_closed: false,
                    operation: ContactOperation::Relay { label: "K1".into() },
                },
            ),
            e(
                "Electrical",
                "Relay contact (NC)",
                ComponentKind::Contact {
                    normally_closed: true,
                    operation: ContactOperation::Relay { label: "K1".into() },
                },
            ),
            e(
                "Electrical",
                "Timer relay (on delay)",
                ComponentKind::RelayCoil {
                    on_delay_s: 1.0,
                    off_delay_s: 0.0,
                },
            ),
            e(
                "Electrical",
                "Limit switch",
                ComponentKind::Contact {
                    normally_closed: false,
                    operation: ContactOperation::Limit {
                        mark: String::new(),
                    },
                },
            ),
            e(
                "Electrical",
                "Pressure switch",
                ComponentKind::PressureSwitch {
                    normally_closed: false,
                    threshold_bar: 4.0,
                },
            ),
            e("Electrical", "Valve solenoid", ComponentKind::SolenoidCoil),
            e("Electrical", "Indicator lamp", ComponentKind::Lamp),
        ]
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            ComponentKind::AirSupply { .. } => "Compressed air supply",
            ComponentKind::Valve(v) => v.display_name(),
            ComponentKind::SingleActingCylinder { .. } => "Single-acting cylinder",
            ComponentKind::DoubleActingCylinder { .. } => "Double-acting cylinder",
            ComponentKind::OneWayFlowControl { .. } => "One-way flow control",
            ComponentKind::Throttle { .. } => "Throttle",
            ComponentKind::CheckValve => "Check valve",
            ComponentKind::ShuttleValve => "Shuttle valve",
            ComponentKind::TwoPressureValve => "Two-pressure valve",
            ComponentKind::PressureGauge => "Pressure gauge",
            ComponentKind::Junction => "Junction",
            ComponentKind::Reservoir { .. } => "Air reservoir",
            ComponentKind::Tube { .. } => "Tube",
            ComponentKind::ElectricSupply => "+24 V",
            ComponentKind::ElectricGround => "0 V",
            ComponentKind::Contact { operation, .. } => operation.label(),
            ComponentKind::PressureSwitch { .. } => "Pressure switch",
            ComponentKind::RelayCoil {
                on_delay_s,
                off_delay_s,
            } => {
                if *on_delay_s > 0.0 || *off_delay_s > 0.0 {
                    "Timer relay"
                } else {
                    "Relay"
                }
            }
            ComponentKind::SolenoidCoil => "Valve solenoid",
            ComponentKind::Lamp => "Indicator lamp",
        }
    }

    /// Prefix for automatic labels (`1V1`-style numbering is a later milestone).
    pub fn label_prefix(&self) -> &'static str {
        match self {
            ComponentKind::AirSupply { .. } => "P",
            ComponentKind::Valve(_)
            | ComponentKind::OneWayFlowControl { .. }
            | ComponentKind::Throttle { .. }
            | ComponentKind::CheckValve
            | ComponentKind::ShuttleValve
            | ComponentKind::TwoPressureValve => "V",
            ComponentKind::SingleActingCylinder { .. }
            | ComponentKind::DoubleActingCylinder { .. } => "A",
            ComponentKind::PressureGauge => "G",
            ComponentKind::Junction
            | ComponentKind::Tube { .. }
            | ComponentKind::ElectricSupply
            | ComponentKind::ElectricGround => "",
            ComponentKind::Reservoir { .. } => "Z",
            ComponentKind::Contact { .. } => "S",
            ComponentKind::PressureSwitch { .. } => "B",
            ComponentKind::RelayCoil { .. } => "K",
            ComponentKind::SolenoidCoil => "Y",
            ComponentKind::Lamp => "H",
        }
    }

    /// Whether this is part of the electrical control circuit.
    pub fn is_electrical(&self) -> bool {
        matches!(
            self,
            ComponentKind::ElectricSupply
                | ComponentKind::ElectricGround
                | ComponentKind::Contact { .. }
                | ComponentKind::PressureSwitch { .. }
                | ComponentKind::RelayCoil { .. }
                | ComponentKind::SolenoidCoil
                | ComponentKind::Lamp
        )
    }

    /// Stroke and marks of a cylinder.
    pub fn cylinder_marks(&self) -> Option<(f64, &[Mark])> {
        match self {
            ComponentKind::SingleActingCylinder {
                stroke_mm, marks, ..
            }
            | ComponentKind::DoubleActingCylinder {
                stroke_mm, marks, ..
            } => Some((*stroke_mm, marks)),
            _ => None,
        }
    }

    /// Port layout before rotation. Indices are stable: lines refer to ports by index.
    pub fn ports(&self) -> Vec<PortDef> {
        use PortRole::{Electric, Gauge, Junction, Pilot, Supply, Working};
        match self {
            ComponentKind::AirSupply { .. } => vec![port("1", 0.0, -20.0, Supply)],
            ComponentKind::Valve(v) => v.ports(),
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
            ComponentKind::Reservoir { .. } => vec![
                port("1", 0.0, 20.0, Working),
                port("2", 0.0, -20.0, Working),
            ],
            ComponentKind::Tube { .. } => vec![
                port("1", 0.0, 30.0, Working),
                port("2", 0.0, -30.0, Working),
            ],
            ComponentKind::ElectricSupply => vec![port("+", 0.0, 10.0, Electric)],
            ComponentKind::ElectricGround => vec![port("0V", 0.0, -10.0, Electric)],
            ComponentKind::Contact {
                normally_closed, ..
            }
            | ComponentKind::PressureSwitch {
                normally_closed, ..
            } => {
                let (a, b) = if *normally_closed {
                    ("11", "12")
                } else {
                    ("13", "14")
                };
                let mut v = vec![port(a, 0.0, -20.0, Electric), port(b, 0.0, 20.0, Electric)];
                if matches!(self, ComponentKind::PressureSwitch { .. }) {
                    v.push(port("P", -40.0, 0.0, Gauge));
                }
                v
            }
            ComponentKind::RelayCoil { .. } | ComponentKind::SolenoidCoil => vec![
                port("A1", 0.0, -20.0, Electric),
                port("A2", 0.0, 20.0, Electric),
            ],
            ComponentKind::Lamp => vec![
                port("X1", 0.0, -20.0, Electric),
                port("X2", 0.0, 20.0, Electric),
            ],
        }
    }

    /// Check parameters from a file, the UI or an agent. Returns the first bad field.
    pub fn validate(&self) -> Result<(), ModelError> {
        match self {
            ComponentKind::AirSupply { pressure_bar } => {
                range("pressure_bar", *pressure_bar, 0.0, 16.0)
            }
            ComponentKind::Valve(v) => v.validate(),
            ComponentKind::SingleActingCylinder {
                bore_mm,
                rod_mm,
                stroke_mm,
                load_kg,
                spring_n,
                marks,
            } => {
                cylinder(*bore_mm, *rod_mm, *stroke_mm, *load_kg)?;
                validate_marks(marks, *stroke_mm)?;
                range("spring_n", *spring_n, 0.0, 10_000.0)
            }
            ComponentKind::DoubleActingCylinder {
                bore_mm,
                rod_mm,
                stroke_mm,
                load_kg,
                marks,
            } => {
                cylinder(*bore_mm, *rod_mm, *stroke_mm, *load_kg)?;
                validate_marks(marks, *stroke_mm)
            }
            ComponentKind::OneWayFlowControl { opening_pct }
            | ComponentKind::Throttle { opening_pct } => {
                range("opening_pct", *opening_pct, 0.0, 100.0)
            }
            ComponentKind::Reservoir { volume_l } => range("volume_l", *volume_l, 0.001, 10_000.0),
            ComponentKind::Tube {
                length_m,
                inner_diameter_mm,
            } => {
                range("length_m", *length_m, 0.01, 1000.0)?;
                range("inner_diameter_mm", *inner_diameter_mm, 0.1, 100.0)
            }
            ComponentKind::Contact { operation, .. } => operation.validate(),
            ComponentKind::PressureSwitch { threshold_bar, .. } => {
                range("threshold_bar", *threshold_bar, 0.05, 16.0)
            }
            ComponentKind::RelayCoil {
                on_delay_s,
                off_delay_s,
            } => {
                range("on_delay_s", *on_delay_s, 0.0, 3600.0)?;
                range("off_delay_s", *off_delay_s, 0.0, 3600.0)
            }
            ComponentKind::CheckValve
            | ComponentKind::ShuttleValve
            | ComponentKind::TwoPressureValve
            | ComponentKind::PressureGauge
            | ComponentKind::Junction
            | ComponentKind::ElectricSupply
            | ComponentKind::ElectricGround
            | ComponentKind::SolenoidCoil
            | ComponentKind::Lamp => Ok(()),
        }
    }
}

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

fn validate_marks(marks: &[Mark], stroke_mm: f64) -> Result<(), ModelError> {
    if marks.len() > MAX_MARKS {
        return Err(ModelError::InvalidValue {
            field: "marks",
            reason: format!("at most {MAX_MARKS} marks per cylinder"),
        });
    }
    for m in marks {
        if m.label.chars().count() > MAX_MARK_LABEL {
            return Err(ModelError::InvalidValue {
                field: "marks",
                reason: "mark labels are at most 16 characters".into(),
            });
        }
        range("position_mm", m.position_mm, 0.0, stroke_mm)?;
    }
    Ok(())
}

fn cylinder(bore_mm: f64, rod_mm: f64, stroke_mm: f64, load_kg: f64) -> Result<(), ModelError> {
    range("bore_mm", bore_mm, 2.0, 500.0)?;
    if !(rod_mm.is_finite() && rod_mm >= 1.0 && rod_mm <= bore_mm - 1.0) {
        return Err(ModelError::InvalidValue {
            field: "rod_mm",
            reason: format!("{rod_mm} must be at least 1 and smaller than the bore"),
        });
    }
    range("stroke_mm", stroke_mm, 1.0, 3000.0)?;
    range("load_kg", load_kg, 0.0, 10_000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_defaults_are_valid() {
        for entry in ComponentKind::library() {
            assert_eq!(entry.kind.validate(), Ok(()), "{}", entry.name);
            assert!(!entry.kind.ports().is_empty(), "{}", entry.name);
        }
    }

    #[test]
    fn working_ports_face_up_or_down_and_pilots_sideways() {
        let v = ComponentKind::Valve(ValveSpec::double_pilot(Ways::W52));
        let f: Vec<_> = v.ports().iter().map(|p| p.facing()).collect();
        assert_eq!(f[1], Point::new(0.0, -1.0), "2 faces up");
        assert_eq!(f[2], Point::new(0.0, 1.0), "3 faces down");
        assert_eq!(f[5], Point::new(-1.0, 0.0), "14 faces left");
        let c = ComponentKind::double_acting(100.0);
        assert_eq!(c.ports()[0].facing(), Point::new(0.0, 1.0), "A faces down");
    }

    #[test]
    fn hostile_parameters_are_rejected() {
        let mut marks_outside = ComponentKind::double_acting(100.0);
        if let ComponentKind::DoubleActingCylinder { marks, .. } = &mut marks_outside {
            marks.push(Mark {
                label: "a1".into(),
                position_mm: 150.0,
            });
        }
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
                marks: Vec::new(),
            },
            ComponentKind::Throttle {
                opening_pct: f64::INFINITY,
            },
            marks_outside,
        ];
        for k in bad {
            assert!(k.validate().is_err(), "{k:?}");
        }
    }
}
