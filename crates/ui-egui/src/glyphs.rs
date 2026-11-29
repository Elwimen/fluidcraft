//! FluidCraft's code-drawn glyphs for the UI kit (original artwork): window caption marks, the
//! cross, pin, path separator, badge, transport marks and the brand mark. The kit draws nothing
//! for these until a host installs its own; SolidCraft's are part of its look and not used.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Ui, pos2, vec2};
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::icons::glyphs::{self, Glyphs};
use solidcraft_ui_kit::window_chrome::Caption;

/// Minimize (a bar), maximize (a square), restore (two squares) and close (a cross), 10 pt.
fn caption(ui: &Ui, c: Caption, maximized: bool, at: Pos2, s: Stroke) {
    let p = ui.painter();
    let h = 5.0;
    match c {
        Caption::Minimize => {
            p.line_segment([pos2(at.x - h, at.y), pos2(at.x + h, at.y)], s);
        }
        Caption::Maximize if maximized => {
            let back = Rect::from_min_size(pos2(at.x - h + 2.0, at.y - h), vec2(8.0, 8.0));
            let front = Rect::from_min_size(pos2(at.x - h, at.y - h + 2.0), vec2(8.0, 8.0));
            p.line_segment([back.left_top(), back.right_top()], s);
            p.line_segment([back.right_top(), back.right_bottom()], s);
            p.rect_stroke(front, 0.0, s, egui::StrokeKind::Middle);
        }
        Caption::Maximize => {
            p.rect_stroke(
                Rect::from_center_size(at, vec2(2.0 * h, 2.0 * h)),
                0.0,
                s,
                egui::StrokeKind::Middle,
            );
        }
        Caption::Close => cross(p, Rect::from_center_size(at, vec2(2.0 * h, 2.0 * h)), s),
    }
}

fn cross(p: &Painter, r: Rect, s: Stroke) {
    p.line_segment([r.left_top(), r.right_bottom()], s);
    p.line_segment([r.right_top(), r.left_bottom()], s);
}

fn transport(p: &Painter, c: Pos2, what: &str, col: Color32) {
    let tri = |dir: f32, dx: f32| {
        Shape::convex_polygon(
            vec![
                pos2(c.x + dx - 4.0 * dir, c.y - 5.0),
                pos2(c.x + dx + 4.0 * dir, c.y),
                pos2(c.x + dx - 4.0 * dir, c.y + 5.0),
            ],
            col,
            Stroke::NONE,
        )
    };
    let bar = |dx: f32| {
        p.line_segment(
            [pos2(c.x + dx, c.y - 5.0), pos2(c.x + dx, c.y + 5.0)],
            Stroke::new(1.6, col),
        );
    };
    match what {
        "first" => {
            bar(-5.0);
            p.add(tri(-1.0, 1.0));
        }
        "back" => {
            p.add(tri(-1.0, 0.0));
        }
        "forward" | "play" => {
            p.add(tri(1.0, 0.0));
        }
        "pause" => {
            bar(-2.5);
            bar(2.5);
        }
        _ => {
            p.add(tri(1.0, -1.0));
            bar(5.0);
        }
    }
}

fn badge(p: &Painter, r: Rect, _name: &str, col: Color32) {
    // A small padlock-like mark: a body and a shackle.
    let body = Rect::from_min_max(pos2(r.left(), r.center().y), r.right_bottom());
    p.rect_filled(body, 1.0, col);
    p.circle_stroke(
        pos2(r.center().x, r.center().y),
        r.width() * 0.3,
        Stroke::new(1.2, col),
    );
}

fn pin(p: &Painter, r: Rect, on: bool, col: Color32) {
    let head = pos2(r.center().x, r.top() + r.height() * 0.35);
    let radius = r.width() * 0.25;
    if on {
        p.circle_filled(head, radius, col);
    } else {
        p.circle_stroke(head, radius, Stroke::new(1.2, col));
    }
    p.line_segment(
        [pos2(head.x, head.y + radius), pos2(head.x, r.bottom())],
        Stroke::new(1.2, col),
    );
}

fn breadcrumb(p: &Painter, c: Pos2, col: Color32) {
    let s = Stroke::new(1.2, col);
    p.line_segment([pos2(c.x - 2.0, c.y - 4.0), pos2(c.x + 2.0, c.y)], s);
    p.line_segment([pos2(c.x + 2.0, c.y), pos2(c.x - 2.0, c.y + 4.0)], s);
}

#[allow(clippy::too_many_arguments)]
fn axis_tip(
    p: &Painter,
    _c: Pos2,
    _name: &str,
    _d: [f64; 3],
    at: Pos2,
    _depth: f64,
    hovered: bool,
    t: Tokens,
    scale: f32,
) {
    // FluidCraft has no 3D view; a plain dot keeps the kit's compass usable if ever shown.
    let col = if hovered { t.accent } else { t.text_dim };
    p.circle_filled(at, 3.0 * scale, col);
}

fn pointer(p: &Painter, at: Pos2) {
    let t = Tokens::get();
    p.add(Shape::convex_polygon(
        vec![
            at,
            pos2(at.x + 4.0, at.y + 12.0),
            pos2(at.x + 10.0, at.y + 8.0),
        ],
        t.accent,
        Stroke::new(1.0, t.on_accent),
    ));
}

/// FluidCraft's mark (a cylinder with its piston) in one ink, `height` tall.
pub fn brand_mark(p: &Painter, c: Pos2, height: f32, ink: Color32) {
    let k = height / 12.0;
    let body = Rect::from_center_size(c, vec2(20.0 * k, 12.0 * k));
    let s = Stroke::new(1.8 * k, ink);
    p.rect_stroke(body, 2.0 * k, s, egui::StrokeKind::Middle);
    p.rect_filled(
        Rect::from_min_size(
            pos2(body.left() + 6.0 * k, body.top() + 1.5 * k),
            vec2(3.0 * k, body.height() - 3.0 * k),
        ),
        0.5,
        ink,
    );
    p.line_segment(
        [
            pos2(body.left() + 9.0 * k, c.y),
            pos2(body.right() + 5.0 * k, c.y),
        ],
        s,
    );
}

static GLYPHS: Glyphs = Glyphs {
    transport,
    caption,
    badge,
    pin,
    cross,
    breadcrumb,
    axis_tip,
    axis_radius: 6.0,
    pointer,
    brand_mark,
};

/// Make these the kit's glyphs, once per process.
pub fn install() {
    glyphs::install(&GLYPHS);
}
