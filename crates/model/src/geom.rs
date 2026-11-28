use serde::{Deserialize, Serialize};

/// Sheet coordinate. One unit is one pixel at 100 % zoom; the grid pitch is [`GRID`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// Grid pitch in sheet units. Ports sit on grid points when the component does.
pub const GRID: f32 = 10.0;

/// Largest coordinate accepted from files, the UI or agents.
pub const MAX_COORD: f32 = 100_000.0;

impl Point {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn is_valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.x.abs() <= MAX_COORD
            && self.y.abs() <= MAX_COORD
    }

    /// Rotate by `quarter_turns` × 90° clockwise (screen coordinates, y down).
    pub fn rotated(self, quarter_turns: u8) -> Self {
        match quarter_turns % 4 {
            1 => Self::new(-self.y, self.x),
            2 => Self::new(-self.x, -self.y),
            3 => Self::new(self.y, -self.x),
            _ => self,
        }
    }

    pub fn snapped(self) -> Self {
        Self::new(
            (self.x / GRID).round() * GRID,
            (self.y / GRID).round() * GRID,
        )
    }

    #[allow(clippy::should_implement_trait)] // used as a method; no operator overloading
    pub fn add(self, o: Self) -> Self {
        Self::new(self.x + o.x, self.y + o.y)
    }

    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y)
    }

    pub fn distance(self, o: Self) -> f32 {
        let d = self.sub(o);
        (d.x * d.x + d.y * d.y).sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_is_clockwise_on_screen() {
        let p = Point::new(1.0, 0.0);
        assert_eq!(p.rotated(1), Point::new(0.0, 1.0));
        assert_eq!(p.rotated(2), Point::new(-1.0, 0.0));
        assert_eq!(p.rotated(3), Point::new(0.0, -1.0));
        assert_eq!(p.rotated(4), p);
    }

    #[test]
    fn non_finite_points_are_invalid() {
        assert!(!Point::new(f32::NAN, 0.0).is_valid());
        assert!(!Point::new(0.0, f32::INFINITY).is_valid());
        assert!(!Point::new(MAX_COORD * 2.0, 0.0).is_valid());
        assert!(Point::new(10.0, -20.0).is_valid());
    }
}
