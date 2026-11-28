//! The configurable directional valve: way type, internal routing per position, actuators
//! on each side, detent, and what each open exhaust port is fitted with.
//!
//! Positions are named after the side that selects them: box **a** is selected by the left
//! actuators (signal 14 / 12 on a 3/2), box **b** by the right ones; a 3-position valve has a
//! centre box **c** between them. At rest box b (2-position) or c (3-position) sits under
//! the ports.

use serde::{Deserialize, Serialize};

use crate::component::{PortDef, PortRole};
use crate::{ModelError, Point};

pub const MAX_ACTUATORS_PER_SIDE: usize = 3;
pub const MAX_MARK_LABEL: usize = 16;
/// Width of one actuator slot beside the valve body, sheet units.
pub const SLOT: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ways {
    W22,
    W32,
    W42,
    W52,
    W53,
    /// 4/3-way, the usual hydraulic directional valve (P, T, A, B).
    W43,
}

impl Ways {
    pub const ALL: [Ways; 6] = [
        Ways::W22,
        Ways::W32,
        Ways::W42,
        Ways::W43,
        Ways::W52,
        Ways::W53,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Ways::W22 => "2/2-way",
            Ways::W32 => "3/2-way",
            Ways::W42 => "4/2-way",
            Ways::W52 => "5/2-way",
            Ways::W53 => "5/3-way",
            Ways::W43 => "4/3-way",
        }
    }

    pub fn positions(self) -> usize {
        if matches!(self, Ways::W53 | Ways::W43) {
            3
        } else {
            2
        }
    }

    /// Width of one position box.
    pub fn box_width(self) -> f32 {
        match self {
            Ways::W22 | Ways::W32 | Ways::W42 | Ways::W43 => 30.0,
            Ways::W52 | Ways::W53 => 40.0,
        }
    }

    pub fn has_normally_open(self) -> bool {
        matches!(self, Ways::W22 | Ways::W32)
    }
}

/// Routing of the centre position of a 5/3 valve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Centre {
    /// All ports blocked: the cylinder stops and holds.
    #[default]
    Closed,
    /// Working ports to exhaust: the cylinder can be moved by hand.
    Exhausted,
    /// Supply to both working ports.
    Pressurised,
    /// Supply straight to tank, working ports blocked: the pump idles at low pressure.
    Tandem,
    /// Everything connected.
    Open,
}

impl Centre {
    pub const ALL: [Centre; 5] = [
        Centre::Closed,
        Centre::Exhausted,
        Centre::Pressurised,
        Centre::Tandem,
        Centre::Open,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Centre::Closed => "Closed centre",
            Centre::Exhausted => "Exhausted (float) centre",
            Centre::Pressurised => "Pressurised centre",
            Centre::Tandem => "Tandem centre (P to T)",
            Centre::Open => "Open centre",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Actuator {
    PushButton,
    Lever,
    /// Operated by a cylinder rod at the mark with this label.
    Roller {
        mark: String,
    },
    Pilot,
    Spring,
    /// Electrically operated by the solenoid coil with this label (Y1 …).
    Solenoid {
        label: String,
    },
}

impl Actuator {
    pub fn label(&self) -> &'static str {
        match self {
            Actuator::PushButton => "Pushbutton",
            Actuator::Lever => "Lever",
            Actuator::Roller { .. } => "Roller",
            Actuator::Pilot => "Pneumatic pilot",
            Actuator::Spring => "Spring",
            Actuator::Solenoid { .. } => "Solenoid",
        }
    }

    pub fn is_manual(&self) -> bool {
        matches!(self, Actuator::PushButton | Actuator::Lever)
    }

    /// The choices offered in the configurator.
    pub fn choices() -> [Actuator; 6] {
        [
            Actuator::PushButton,
            Actuator::Lever,
            Actuator::Roller {
                mark: String::new(),
            },
            Actuator::Pilot,
            Actuator::Spring,
            Actuator::Solenoid { label: "Y1".into() },
        ]
    }
}

/// What an exhaust port with no line attached is fitted with.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(tag = "type")]
pub enum Exhaust {
    /// Open straight to atmosphere.
    #[default]
    Plain,
    /// Silencer: quieter, slightly restricts the flow.
    Silencer,
    /// Adjustable exhaust throttle (damped): sets the speed of whatever exhausts here.
    Throttled { opening_pct: f64 },
    /// Blanking plug: nothing gets out.
    Plugged,
}

impl Exhaust {
    pub fn label(&self) -> &'static str {
        match self {
            Exhaust::Plain => "Plain",
            Exhaust::Silencer => "Silencer",
            Exhaust::Throttled { .. } => "Throttled",
            Exhaust::Plugged => "Plugged",
        }
    }

    pub fn choices() -> [Exhaust; 4] {
        [
            Exhaust::Plain,
            Exhaust::Silencer,
            Exhaust::Throttled { opening_pct: 30.0 },
            Exhaust::Plugged,
        ]
    }
}

/// Flow paths and blocked ports inside one position box, by port index.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct BoxPaths {
    /// `(from, to)`: the arrow points at `to`.
    pub flows: Vec<(usize, usize)>,
    pub blocked: Vec<usize>,
}

/// Horizontal geometry of a valve symbol, sheet units before rotation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub box_width: f32,
    /// Left edge of box a and right edge of box b at rest.
    pub left_edge: f32,
    pub right_edge: f32,
    /// How far the body moves left / right when switched.
    pub travel_left: f32,
    pub travel_right: f32,
    pub left_pilot_x: f32,
    pub right_pilot_x: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ValveSpec {
    pub ways: Ways,
    /// 2/2 and 3/2 only: open from 1 to 2 at rest.
    #[serde(default)]
    pub normally_open: bool,
    /// 5/3 only.
    #[serde(default)]
    pub centre: Centre,
    #[serde(default)]
    pub left: Vec<Actuator>,
    #[serde(default)]
    pub right: Vec<Actuator>,
    /// Manual actuators latch: a click switches and the valve stays there.
    #[serde(default)]
    pub detent: bool,
    /// One entry per exhaust port, in port order (3, then 5). Missing entries are plain.
    #[serde(default)]
    pub exhausts: Vec<Exhaust>,
    /// Standard nominal flow, l/min (ANR) at 6 bar inlet and 1 bar pressure drop.
    #[serde(default = "default_flow")]
    pub flow_l_min: f64,
    /// Gauge pressure at which a pilot signal switches the valve, bar. Set it higher and a
    /// pilot valve becomes a pressure sequence valve.
    #[serde(default = "default_pilot_bar")]
    pub pilot_bar: f64,
}

pub const DEFAULT_FLOW_L_MIN: f64 = 200.0;
pub const DEFAULT_PILOT_BAR: f64 = 1.8;

fn default_flow() -> f64 {
    DEFAULT_FLOW_L_MIN
}

fn default_pilot_bar() -> f64 {
    DEFAULT_PILOT_BAR
}

fn port(name: &'static str, x: f32, y: f32, role: PortRole) -> PortDef {
    PortDef {
        name,
        offset: Point::new(x, y),
        role,
    }
}

impl ValveSpec {
    pub fn new(ways: Ways, left: Vec<Actuator>, right: Vec<Actuator>) -> Self {
        Self {
            ways,
            normally_open: false,
            centre: Centre::Closed,
            left,
            right,
            detent: false,
            exhausts: Vec::new(),
            flow_l_min: DEFAULT_FLOW_L_MIN,
            pilot_bar: DEFAULT_PILOT_BAR,
        }
    }

    /// 3/2 pressure sequence valve: switches when the pilot reaches `bar`.
    pub fn sequence(bar: f64) -> Self {
        let mut v = Self::pilot(Ways::W32);
        v.pilot_bar = bar;
        v
    }

    pub fn push_button(ways: Ways) -> Self {
        Self::new(ways, vec![Actuator::PushButton], vec![Actuator::Spring])
    }

    pub fn lever_detent(ways: Ways) -> Self {
        let mut v = Self::new(ways, vec![Actuator::Lever], Vec::new());
        v.detent = true;
        v
    }

    pub fn roller(ways: Ways, mark: &str) -> Self {
        Self::new(
            ways,
            vec![Actuator::Roller { mark: mark.into() }],
            vec![Actuator::Spring],
        )
    }

    pub fn solenoid(ways: Ways, label: &str) -> Self {
        Self::new(
            ways,
            vec![Actuator::Solenoid {
                label: label.into(),
            }],
            vec![Actuator::Spring],
        )
    }

    pub fn pilot(ways: Ways) -> Self {
        Self::new(ways, vec![Actuator::Pilot], vec![Actuator::Spring])
    }

    pub fn double_pilot(ways: Ways) -> Self {
        Self::new(ways, vec![Actuator::Pilot], vec![Actuator::Pilot])
    }

    pub fn has_left_pilot(&self) -> bool {
        self.left.contains(&Actuator::Pilot)
    }

    pub fn has_right_pilot(&self) -> bool {
        self.right.contains(&Actuator::Pilot)
    }

    pub fn layout(&self) -> Layout {
        let w = self.ways.box_width();
        let three = self.ways.positions() == 3;
        let left_edge = -w;
        let right_edge = if three { 2.0 * w } else { w };
        let travel_left = if three { w } else { 0.0 };
        let travel_right = w;
        let n_left = self.left.len() as f32;
        let n_right = self.right.len() as f32;
        Layout {
            box_width: w,
            left_edge,
            right_edge,
            travel_left,
            travel_right,
            left_pilot_x: left_edge - travel_left - SLOT * n_left - SLOT,
            right_pilot_x: right_edge + travel_right + SLOT * n_right + SLOT,
        }
    }

    /// Ports 1..5 (as the way type has them), then the left pilot, then the right pilot.
    pub fn ports(&self) -> Vec<PortDef> {
        use PortRole::{Exhaust as Ex, Pilot, Supply, Working};
        let mut v = match self.ways {
            Ways::W22 => vec![
                port("1", 10.0, 20.0, Supply),
                port("2", 10.0, -20.0, Working),
            ],
            Ways::W32 => vec![
                port("1", 10.0, 20.0, Supply),
                port("2", 10.0, -20.0, Working),
                port("3", 20.0, 20.0, Ex),
            ],
            Ways::W42 | Ways::W43 => vec![
                port("1", 10.0, 20.0, Supply),
                port("2", 20.0, -20.0, Working),
                port("3", 20.0, 20.0, Ex),
                port("4", 10.0, -20.0, Working),
            ],
            Ways::W52 | Ways::W53 => vec![
                port("1", 20.0, 20.0, Supply),
                port("2", 30.0, -20.0, Working),
                port("3", 30.0, 20.0, Ex),
                port("4", 10.0, -20.0, Working),
                port("5", 10.0, 20.0, Ex),
            ],
        };
        let lay = self.layout();
        let small = self.ways.has_normally_open();
        if self.has_left_pilot() {
            let name = match (small, self.normally_open) {
                (true, false) => "12",
                (true, true) => "10",
                (false, _) => "14",
            };
            v.push(port(name, lay.left_pilot_x, 0.0, Pilot));
        }
        if self.has_right_pilot() {
            let name = match (small, self.normally_open) {
                (true, false) => "10",
                (true, true) => "12",
                (false, _) => "12",
            };
            v.push(port(name, lay.right_pilot_x, 0.0, Pilot));
        }
        v
    }

    /// Boxes from left to right: a, (c,) b.
    pub fn boxes(&self) -> Vec<BoxPaths> {
        let b = |flows: &[(usize, usize)], blocked: &[usize]| BoxPaths {
            flows: flows.to_vec(),
            blocked: blocked.to_vec(),
        };
        let swap = |mut v: Vec<BoxPaths>| {
            if self.normally_open {
                v.reverse();
            }
            v
        };
        match self.ways {
            Ways::W22 => swap(vec![b(&[(0, 1)], &[]), b(&[], &[0, 1])]),
            Ways::W32 => swap(vec![b(&[(0, 1)], &[2]), b(&[(1, 2)], &[0])]),
            Ways::W42 => vec![b(&[(0, 3), (1, 2)], &[]), b(&[(0, 1), (3, 2)], &[])],
            Ways::W52 => vec![b(&[(0, 3), (1, 2)], &[4]), b(&[(0, 1), (3, 4)], &[2])],
            Ways::W43 => {
                // Ports: 0 = 1 (P), 1 = 2 (B), 2 = 3 (T), 3 = 4 (A).
                let centre = match self.centre {
                    Centre::Closed => b(&[], &[0, 1, 2, 3]),
                    Centre::Exhausted => b(&[(1, 2), (3, 2)], &[0]),
                    Centre::Pressurised => b(&[(0, 1), (0, 3)], &[2]),
                    Centre::Tandem => b(&[(0, 2)], &[1, 3]),
                    Centre::Open => b(&[(0, 1), (0, 3), (0, 2)], &[]),
                };
                vec![b(&[(0, 3), (1, 2)], &[]), centre, b(&[(0, 1), (3, 2)], &[])]
            }
            Ways::W53 => {
                let centre = match self.centre {
                    Centre::Closed => b(&[], &[0, 1, 2, 3, 4]),
                    Centre::Exhausted => b(&[(1, 2), (3, 4)], &[0]),
                    Centre::Pressurised => b(&[(0, 1), (0, 3)], &[2, 4]),
                    Centre::Tandem => b(&[(0, 2)], &[1, 3, 4]),
                    Centre::Open => b(&[(0, 1), (0, 3), (1, 2), (3, 4)], &[]),
                };
                vec![
                    b(&[(0, 3), (1, 2)], &[4]),
                    centre,
                    b(&[(0, 1), (3, 4)], &[2]),
                ]
            }
        }
    }

    /// Fitting of the exhaust port with index `port`, or `None` if it is not an exhaust.
    pub fn exhaust_for(&self, port: usize) -> Option<Exhaust> {
        let ports = self.ports();
        let def = ports.get(port)?;
        if def.role != PortRole::Exhaust {
            return None;
        }
        let nth = ports
            .iter()
            .take(port)
            .filter(|p| p.role == PortRole::Exhaust)
            .count();
        Some(self.exhausts.get(nth).copied().unwrap_or_default())
    }

    pub fn exhaust_port_count(&self) -> usize {
        self.ports()
            .iter()
            .filter(|p| p.role == PortRole::Exhaust)
            .count()
    }

    pub fn display_name(&self) -> &'static str {
        match self.ways {
            Ways::W22 => "2/2-way valve",
            Ways::W32 => "3/2-way valve",
            Ways::W42 => "4/2-way valve",
            Ways::W52 => "5/2-way valve",
            Ways::W53 => "5/3-way valve",
            Ways::W43 => "4/3-way valve",
        }
    }

    pub fn validate(&self) -> Result<(), ModelError> {
        let bad = |field: &'static str, reason: &str| {
            Err(ModelError::InvalidValue {
                field,
                reason: reason.into(),
            })
        };
        if !(self.flow_l_min.is_finite() && (1.0..=50_000.0).contains(&self.flow_l_min)) {
            return bad("flow_l_min", "nominal flow must be 1..=50000 l/min");
        }
        if !(self.pilot_bar.is_finite() && (0.2..=400.0).contains(&self.pilot_bar)) {
            return bad(
                "pilot_bar",
                "pilot switching pressure must be 0.2..=400 bar",
            );
        }
        for side in [&self.left, &self.right] {
            if side.len() > MAX_ACTUATORS_PER_SIDE {
                return bad("actuators", "at most 3 per side");
            }
            if side.iter().filter(|a| **a == Actuator::Pilot).count() > 1 {
                return bad("actuators", "one pilot per side");
            }
            for a in side {
                if let Actuator::Roller { mark: label } | Actuator::Solenoid { label } = a
                    && label.chars().count() > MAX_MARK_LABEL
                {
                    return bad("mark", "roller mark labels are at most 16 characters");
                }
            }
        }
        if self.exhausts.len() > 2 {
            return bad("exhausts", "a valve has at most two exhaust ports");
        }
        for e in &self.exhausts {
            if let Exhaust::Throttled { opening_pct } = e
                && !(opening_pct.is_finite() && (0.0..=100.0).contains(opening_pct))
            {
                return bad("opening_pct", "must be 0..=100");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_names_follow_iso() {
        let names = |v: &ValveSpec| v.ports().iter().map(|p| p.name).collect::<Vec<_>>();
        assert_eq!(
            names(&ValveSpec::double_pilot(Ways::W52)),
            ["1", "2", "3", "4", "5", "14", "12"]
        );
        assert_eq!(names(&ValveSpec::pilot(Ways::W32)), ["1", "2", "3", "12"]);
        let mut no = ValveSpec::pilot(Ways::W32);
        no.normally_open = true;
        assert_eq!(names(&no), ["1", "2", "3", "10"]);
        assert_eq!(names(&ValveSpec::push_button(Ways::W22)), ["1", "2"]);
    }

    #[test]
    fn pilot_ports_clear_the_moving_body() {
        for ways in Ways::ALL {
            let v = ValveSpec::double_pilot(ways);
            let lay = v.layout();
            assert!(lay.left_pilot_x < lay.left_edge - lay.travel_left - SLOT);
            assert!(lay.right_pilot_x > lay.right_edge + lay.travel_right + SLOT);
            assert_eq!(lay.left_pilot_x % 10.0, 0.0, "on grid");
            assert_eq!(lay.right_pilot_x % 10.0, 0.0, "on grid");
            assert_eq!(v.boxes().len(), ways.positions());
        }
    }

    #[test]
    fn exhaust_fittings_map_to_exhaust_ports_in_order() {
        let mut v = ValveSpec::lever_detent(Ways::W52);
        v.exhausts = vec![Exhaust::Silencer, Exhaust::Plugged];
        assert_eq!(v.exhaust_for(2), Some(Exhaust::Silencer)); // port 3
        assert_eq!(v.exhaust_for(4), Some(Exhaust::Plugged)); // port 5
        assert_eq!(v.exhaust_for(0), None);
        let plain = ValveSpec::lever_detent(Ways::W52);
        assert_eq!(plain.exhaust_for(4), Some(Exhaust::Plain));
    }

    #[test]
    fn hostile_specs_are_rejected() {
        let mut v = ValveSpec::push_button(Ways::W32);
        v.left = vec![Actuator::Pilot, Actuator::Pilot];
        assert!(v.validate().is_err());
        let mut v = ValveSpec::push_button(Ways::W32);
        v.exhausts = vec![Exhaust::Throttled {
            opening_pct: f64::NAN,
        }];
        assert!(v.validate().is_err());
        let mut v = ValveSpec::push_button(Ways::W32);
        v.left = vec![Actuator::Lever; 4];
        assert!(v.validate().is_err());
    }
}
