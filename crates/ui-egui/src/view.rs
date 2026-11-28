//! Sheet ↔ screen transform.

use egui::{Pos2, Vec2, pos2, vec2};
use fluidcraft_model::Point;

pub const MIN_ZOOM: f32 = 0.25;
pub const MAX_ZOOM: f32 = 6.0;

#[derive(Clone, Copy, Debug)]
pub struct View {
    /// Screen offset of the sheet origin from the canvas' top-left corner.
    pub pan: Vec2,
    pub zoom: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            pan: vec2(40.0, 40.0),
            zoom: 1.5,
        }
    }
}

/// A [`View`] bound to the canvas rectangle of this frame.
#[derive(Clone, Copy, Debug)]
pub struct Xf {
    pub origin: Pos2,
    pub zoom: f32,
}

impl Xf {
    pub fn new(canvas_min: Pos2, view: View) -> Self {
        Self {
            origin: canvas_min + view.pan,
            zoom: view.zoom,
        }
    }

    pub fn to_screen(self, p: Point) -> Pos2 {
        self.origin + vec2(p.x, p.y) * self.zoom
    }

    pub fn to_sheet(self, p: Pos2) -> Point {
        let z = if self.zoom > 0.0 { self.zoom } else { 1.0 };
        let d = (p - self.origin) / z;
        Point::new(d.x, d.y)
    }
}

impl View {
    /// Zoom by `factor` keeping the sheet point under `anchor` (screen) fixed.
    pub fn zoom_about(&mut self, canvas_min: Pos2, anchor: Pos2, factor: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let new_zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let xf = Xf::new(canvas_min, *self);
        let sheet = xf.to_sheet(anchor);
        self.zoom = new_zoom;
        let after = Xf::new(canvas_min, *self).to_screen(sheet);
        self.pan += anchor - after;
    }

    /// Fit the sheet rectangle `min..max` into a canvas of `size`.
    pub fn fit(&mut self, min: Point, max: Point, size: Vec2) {
        let w = (max.x - min.x).max(1.0);
        let h = (max.y - min.y).max(1.0);
        let zoom = ((size.x - 80.0) / w)
            .min((size.y - 80.0) / h)
            .clamp(MIN_ZOOM, 2.5);
        self.zoom = zoom;
        let centre = pos2((min.x + max.x) / 2.0, (min.y + max.y) / 2.0);
        self.pan = size / 2.0 - centre.to_vec2() * zoom;
    }
}
