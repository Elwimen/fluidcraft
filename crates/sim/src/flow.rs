//! ISO 6358 flow through a restriction.

use crate::{Edge, Node, R_AIR, T_AIR};

/// Density of air at standard reference atmosphere (ANR), kg/m³.
pub const RHO_ANR: f64 = 1.185;
const T_ANR: f64 = 293.15;
/// Above this pressure ratio the curve is replaced by a straight line to zero, which keeps
/// the slope finite as the pressures equalise.
const R_LINEAR: f64 = 0.995;
/// Share of the equalising mass an edge may move in one step. Keeps explicit
/// integration stable for small volumes behind large conductances.
const STEP_CAP: f64 = 0.45;

/// Mass flow (kg/s) from `p_up` to `p_down` through conductance `c` (m³/(s·Pa)) with
/// critical pressure ratio `b`. Zero when `p_down >= p_up`.
pub fn mass_flow(c: f64, b: f64, p_up: f64, p_down: f64) -> f64 {
    if !(c > 0.0 && p_up > p_down && p_up > 0.0) {
        return 0.0;
    }
    let b = b.clamp(0.0, 0.99);
    let r = (p_down / p_up).max(0.0);
    let shape = |r: f64| {
        if r <= b {
            1.0
        } else {
            let x = (r - b) / (1.0 - b);
            (1.0 - x * x).max(0.0).sqrt()
        }
    };
    let f = if r > R_LINEAR {
        shape(R_LINEAR) * (1.0 - r) / (1.0 - R_LINEAR)
    } else {
        shape(r)
    };
    c * RHO_ANR * p_up * (T_ANR / T_AIR).sqrt() * f
}

/// Signed mass flow a → b for one step, limited so it cannot overshoot equal pressure.
pub(crate) fn edge_flow(e: &Edge, na: &Node, nb: &Node, dt: f64) -> f64 {
    if e.c <= 0.0 {
        return 0.0;
    }
    let (q, dp) = match (e.laminar, e.check) {
        (Some(k), _) => {
            let q = k * (na.p * na.p - nb.p * nb.p);
            // A short or wide tube passes no more than its bore would as an orifice.
            let cap = if q >= 0.0 {
                mass_flow(e.c, e.b_crit, na.p, nb.p)
            } else {
                mass_flow(e.c, e.b_crit, nb.p, na.p)
            };
            (q.clamp(-cap, cap), na.p - nb.p)
        }
        (None, check) => match check {
            Some(crack) => {
                let pa = na.p - crack;
                (mass_flow(e.c, e.b_crit, pa, nb.p), (pa - nb.p).max(0.0))
            }
            None => {
                if na.p >= nb.p {
                    (mass_flow(e.c, e.b_crit, na.p, nb.p), na.p - nb.p)
                } else {
                    (-mass_flow(e.c, e.b_crit, nb.p, na.p), na.p - nb.p)
                }
            }
        },
    };
    let inv = |n: &Node| if n.fixed { 0.0 } else { 1.0 / n.v };
    let k = R_AIR * T_AIR * (inv(na) + inv(nb));
    if k <= 0.0 || dt <= 0.0 {
        return q;
    }
    let limit = STEP_CAP * dp.abs() / k / dt;
    q.clamp(-limit, limit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_is_choked_below_the_critical_ratio_and_zero_at_equal_pressure() {
        let c = 1.0e-8;
        let choked = mass_flow(c, 0.3, 7.0e5, 1.0e5);
        let also_choked = mass_flow(c, 0.3, 7.0e5, 2.0e5);
        assert!((choked - also_choked).abs() < 1e-12);
        // 1 dm³/(s·bar) at 7 bar abs: 7 dm³/s ANR ≈ 8.3 g/s
        assert!((choked - 8.3e-3).abs() < 2e-4, "{choked}");
        assert_eq!(mass_flow(c, 0.3, 5.0e5, 5.0e5), 0.0);
        assert_eq!(mass_flow(c, 0.3, 4.0e5, 5.0e5), 0.0);
        let near = mass_flow(c, 0.3, 5.0e5, 4.99e5);
        let further = mass_flow(c, 0.3, 5.0e5, 4.9e5);
        assert!(near > 0.0 && near < further);
    }

    #[test]
    fn hostile_numbers_give_zero_not_nan() {
        for (c, p1, p2) in [
            (f64::NAN, 5e5, 1e5),
            (1e-8, f64::NAN, 1e5),
            (-1.0, 5e5, 1e5),
            (1e-8, -5.0, -10.0),
        ] {
            let q = mass_flow(c, 0.3, p1, p2);
            assert!(q.is_finite(), "{c} {p1} {p2}");
        }
    }
}
