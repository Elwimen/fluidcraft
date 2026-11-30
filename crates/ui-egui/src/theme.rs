//! Colour tokens. Every colour the editor paints comes from here.

use egui::Color32;

#[derive(Clone, Copy)]
pub struct Theme {
    pub sheet: Color32,
    pub grid: Color32,
    pub symbol: Color32,
    pub symbol_dim: Color32,
    pub selected: Color32,
    pub hover: Color32,
    pub port: Color32,
    pub port_open: Color32,
    pub line_idle: Color32,
    pub line_live: Color32,
    /// Lines under vacuum.
    pub line_vacuum: Color32,
    /// Oil lines: at rest, and at full pressure (amber-brown, apart from air's blue-grey).
    pub line_oil: Color32,
    pub line_oil_live: Color32,
    pub text: Color32,
    pub text_dim: Color32,
    pub warn: Color32,
    pub ghost: Color32,
    /// Electrical wire, dead / at +24 V.
    pub wire_idle: Color32,
    pub wire_live: Color32,
    /// Fill of an energized coil and of a lit lamp.
    pub energized: Color32,
    pub lamp_on: Color32,
}

impl Theme {
    /// The sheet's colours for the light or dark theme. Generic roles (text, dimmed text,
    /// warnings) follow the UI kit's tokens; the circuit's own colours (lines, selection,
    /// symbols) are FluidCraft's: selection stays orange, apart from blue pressure.
    pub fn new(dark: bool) -> Self {
        let t = solidcraft_theme::Tokens::get();
        let mut theme = Self::circuit(dark);
        theme.text = t.text;
        theme.text_dim = t.text_dim;
        theme.warn = t.warning;
        theme
    }

    /// For paper: the light sheet colours on white, with fixed text colours (the UI kit's
    /// may be the dark theme's).
    pub fn print() -> Self {
        let mut theme = Self::circuit(false);
        theme.sheet = Color32::WHITE;
        theme.text = Color32::from_rgb(0x1e, 0x23, 0x2a);
        theme.text_dim = Color32::from_rgb(0x55, 0x5f, 0x6b);
        theme.warn = Color32::from_rgb(0xb0, 0x4a, 0x10);
        theme
    }

    fn circuit(dark: bool) -> Self {
        if dark {
            Self {
                sheet: Color32::from_rgb(0x1b, 0x1e, 0x23),
                grid: Color32::from_rgb(0x2c, 0x31, 0x38),
                symbol: Color32::from_rgb(0xd8, 0xdc, 0xe2),
                symbol_dim: Color32::from_rgb(0x8a, 0x93, 0x9e),
                selected: Color32::from_rgb(0xf2, 0xa5, 0x16),
                hover: Color32::from_rgb(0x7f, 0xd1, 0xae),
                port: Color32::from_rgb(0x9a, 0xa3, 0xad),
                port_open: Color32::from_rgb(0xe0, 0x6c, 0x5a),
                line_idle: Color32::from_rgb(0x6c, 0x7a, 0x8a),
                line_live: Color32::from_rgb(0x4e, 0xa1, 0xff),
                line_vacuum: Color32::from_rgb(0x3f, 0xc1, 0x8c),
                line_oil: Color32::from_rgb(0xb0, 0x86, 0x4a),
                line_oil_live: Color32::from_rgb(0xff, 0x8a, 0x3d),
                text: Color32::from_rgb(0xd8, 0xdc, 0xe2),
                text_dim: Color32::from_rgb(0x8a, 0x93, 0x9e),
                warn: Color32::from_rgb(0xf0, 0x8a, 0x4b),
                ghost: Color32::from_rgba_unmultiplied(0xd8, 0xdc, 0xe2, 0x70),
                wire_idle: Color32::from_rgb(0x8c, 0x84, 0x7a),
                wire_live: Color32::from_rgb(0xf0, 0x55, 0x4a),
                energized: Color32::from_rgba_unmultiplied(0xf0, 0x55, 0x4a, 0x60),
                lamp_on: Color32::from_rgb(0xff, 0xd2, 0x4d),
            }
        } else {
            Self {
                sheet: Color32::from_rgb(0xfb, 0xfb, 0xf9),
                grid: Color32::from_rgb(0xdd, 0xe1, 0xe6),
                symbol: Color32::from_rgb(0x1e, 0x23, 0x2a),
                symbol_dim: Color32::from_rgb(0x6b, 0x74, 0x80),
                selected: Color32::from_rgb(0xc2, 0x6a, 0x00),
                hover: Color32::from_rgb(0x1f, 0x8a, 0x5f),
                port: Color32::from_rgb(0x55, 0x5f, 0x6b),
                port_open: Color32::from_rgb(0xc0, 0x3a, 0x2b),
                line_idle: Color32::from_rgb(0x7d, 0x93, 0xab),
                line_live: Color32::from_rgb(0x15, 0x5e, 0xc8),
                line_vacuum: Color32::from_rgb(0x0f, 0x8a, 0x5a),
                line_oil: Color32::from_rgb(0x9a, 0x6b, 0x2f),
                line_oil_live: Color32::from_rgb(0xc8, 0x4e, 0x0c),
                text: Color32::from_rgb(0x1e, 0x23, 0x2a),
                text_dim: Color32::from_rgb(0x6b, 0x74, 0x80),
                warn: Color32::from_rgb(0xb3, 0x4d, 0x00),
                ghost: Color32::from_rgba_unmultiplied(0x1e, 0x23, 0x2a, 0x60),
                wire_idle: Color32::from_rgb(0x8a, 0x7d, 0x6e),
                wire_live: Color32::from_rgb(0xd0, 0x2b, 0x1f),
                energized: Color32::from_rgba_unmultiplied(0xd0, 0x2b, 0x1f, 0x50),
                lamp_on: Color32::from_rgb(0xf5, 0xb8, 0x00),
            }
        }
    }

    /// Line colour for a gauge pressure in bar: idle at 0, full live colour from `full` bar
    /// (6 for air, 100 for oil).
    /// A line's colour at rest: air blue-grey, oil amber-brown.
    pub fn line_rest(&self, oil: bool) -> Color32 {
        if oil { self.line_oil } else { self.line_idle }
    }

    /// An oil line's colour at `bar` of `full` pressure.
    pub fn oil_pressure(&self, bar: f64, full: f64) -> Color32 {
        if bar < 0.5 {
            return self.line_oil;
        }
        let t = (0.35 + 0.65 * (bar / full.max(1.0))).clamp(0.0, 1.0) as f32;
        lerp(self.line_oil, self.line_oil_live, t)
    }

    pub fn pressure(&self, bar: f64, full: f64) -> Color32 {
        if bar < -0.05 {
            // Vacuum: towards the vacuum colour as it deepens to -0.9 bar.
            let t = (0.35 + 0.65 * (-bar / 0.9)).clamp(0.0, 1.0) as f32;
            return lerp(self.line_idle, self.line_vacuum, t);
        }
        if bar < 0.05 {
            return self.line_idle;
        }
        let t = (0.35 + 0.65 * (bar / full.max(1.0))).clamp(0.0, 1.0) as f32;
        lerp(self.line_idle, self.line_live, t)
    }
}

fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| {
        (x as f32 + (y as f32 - x as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}
