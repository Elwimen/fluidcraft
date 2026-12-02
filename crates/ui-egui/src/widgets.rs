//! Graphical controls for the properties panel: cards, toggles, slider rows, a pressure dial,
//! a cylinder stroke bar with draggable marks and a valve picture with clickable sides.

use egui::{Pos2, Rect, Response, Sense, Stroke, Ui, pos2, vec2};
use fluidcraft_model::component::MAX_MARKS;
use fluidcraft_model::{ComponentKind, Mark, ValveSpec};

use crate::symbols;

/// Side of the pressure dial.
const DIAL: f32 = 46.0;

/// A titled card around a group of settings.
pub(crate) fn card<R>(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let visuals = ui.visuals().clone();
    egui::Frame::new()
        .fill(visuals.faint_bg_color)
        .stroke(Stroke::new(
            1.0,
            visuals.widgets.noninteractive.bg_stroke.color,
        ))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !title.is_empty() {
                ui.label(
                    egui::RichText::new(title.to_uppercase())
                        .small()
                        .strong()
                        .color(visuals.weak_text_color()),
                );
                ui.add_space(2.0);
            }
            add(ui)
        })
        .inner
}

/// An on/off switch with its label; `changed()` on the response when flipped.
pub(crate) fn toggle(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    let height = ui.spacing().interact_size.y;
    let switch = vec2(height * 1.7, height * 0.9);
    // Long labels wrap within the panel rather than widening it.
    let wrap = (ui.available_width() - switch.x - 8.0).max(40.0);
    let galley = ui.painter().layout(
        text.to_owned(),
        egui::TextStyle::Body.resolve(ui.style()),
        ui.visuals().text_color(),
        wrap,
    );
    let size = vec2(
        switch.x + 8.0 + galley.size().x,
        height.max(galley.size().y),
    );
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool_responsive(response.id, *on);
        let track =
            Rect::from_min_size(pos2(rect.left(), rect.center().y - switch.y / 2.0), switch);
        let v = ui.visuals();
        // Explicit colours: panel fills can be transparent, so the track must not use them.
        let off = v
            .weak_text_color()
            .gamma_multiply(if response.hovered() { 0.55 } else { 0.4 });
        let fill = if *on { v.selection.bg_fill } else { off };
        let knob = v.panel_fill.to_opaque();
        let r = track.height() / 2.0;
        ui.painter().rect_filled(track, r, fill);
        let x = egui::lerp((track.left() + r)..=(track.right() - r), t);
        ui.painter()
            .circle_filled(pos2(x, track.center().y), r * 0.74, knob);
        ui.painter().galley(
            pos2(track.right() + 8.0, rect.center().y - galley.size().y / 2.0),
            galley,
            ui.visuals().text_color(),
        );
    }
    response
}

/// A labelled slider with its value and unit. Wide ranges get a logarithmic scale; pressures
/// get a dial beside it.
pub(crate) fn number_row(
    ui: &mut Ui,
    label: &str,
    v: &mut f64,
    range: std::ops::RangeInclusive<f64>,
    suffix: &str,
) -> bool {
    let (lo, hi) = (*range.start(), *range.end());
    let wide = if lo > 0.0 {
        hi / lo > 200.0
    } else {
        hi > 200.0
    };
    // The label on its own line, the slider across the full width under it (a pressure
    // dial to the left of both): readable in a narrow panel.
    let body = |ui: &mut Ui, v: &mut f64| {
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(label).small());
            // The value box first, from the right, then the slider gets exactly the rest:
            // never wider than the panel, so the panel cannot grow with its content.
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let typed = ui
                        .add(
                            egui::DragValue::new(v)
                                .range(range.clone())
                                .speed((hi - lo).abs() / 300.0)
                                .max_decimals(2)
                                .suffix(suffix),
                        )
                        .changed();
                    ui.spacing_mut().slider_width = (ui.available_width() - 2.0).max(20.0);
                    // A rail that shows on light panels too.
                    ui.visuals_mut().widgets.inactive.bg_fill = rail(ui);
                    let slid = ui
                        .add(
                            egui::Slider::new(v, range.clone())
                                .logarithmic(wide)
                                .show_value(false)
                                .handle_shape(egui::style::HandleShape::Circle)
                                .trailing_fill(true),
                        )
                        .changed();
                    typed || slid
                })
                .inner
            })
            .inner
        })
        .inner
    };
    if suffix.trim() == "bar" {
        ui.horizontal(|ui| {
            let turned = dial(ui, v, lo..=hi).changed();
            body(ui, v) || turned
        })
        .inner
    } else {
        body(ui, v)
    }
}

/// A pressure dial: a 270° scale with a needle. Drag up or down to change the value, or click
/// a point on the scale.
pub(crate) fn dial(ui: &mut Ui, v: &mut f64, range: std::ops::RangeInclusive<f64>) -> Response {
    let (lo, hi) = (*range.start(), *range.end());
    let span = (hi - lo).max(1e-9);
    let (rect, mut response) = ui.allocate_exact_size(vec2(DIAL, DIAL), Sense::click_and_drag());
    let centre = rect.center();
    let radius = DIAL / 2.0 - 4.0;
    // Angles in radians, measured clockwise from straight up: -135° .. +135°.
    let angle_of = |value: f64| ((value - lo) / span).clamp(0.0, 1.0) as f32 * 270.0 - 135.0;
    let point = |deg: f32, r: f32| {
        let a = deg.to_radians();
        centre + vec2(a.sin(), -a.cos()) * r
    };
    let before = *v;
    if response.dragged() {
        let dy = ui.input(|i| i.pointer.delta().y);
        *v = (*v - f64::from(dy) * span / 150.0).clamp(lo, hi);
    } else if response.clicked()
        && let Some(p) = response.interact_pointer_pos()
    {
        let d = p - centre;
        let deg = d.x.atan2(-d.y).to_degrees();
        if deg.abs() <= 135.0 {
            *v = lo + span * f64::from((deg + 135.0) / 270.0);
        }
    }
    if *v != before {
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let visuals = ui.visuals();
        let track = rail(ui);
        let accent = visuals.selection.bg_fill;
        let arc = |from: f32, to: f32| -> Vec<Pos2> {
            let n = 24;
            (0..=n)
                .map(|i| point(from + (to - from) * i as f32 / n as f32, radius))
                .collect()
        };
        let painter = ui.painter();
        painter.add(egui::Shape::line(
            arc(-135.0, 135.0),
            Stroke::new(4.0, track),
        ));
        painter.add(egui::Shape::line(
            arc(-135.0, angle_of(*v)),
            Stroke::new(4.0, accent),
        ));
        let tip = point(angle_of(*v), radius - 6.0);
        let ink = visuals.text_color();
        painter.line_segment([centre, tip], Stroke::new(1.6, ink));
        painter.circle_filled(centre, 2.5, ink);
    }
    response.on_hover_text("Drag up or down, or click the scale")
}

/// A big picture of a component, centred in the full width.
pub(crate) fn picture(ui: &mut Ui, kind: &ComponentKind, height: f32, hydraulic: bool) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    symbols::preview(
        ui.painter(),
        rect,
        kind,
        ui.visuals().text_color(),
        hydraulic,
    );
    rect
}

/// Which side of a valve the picture editor works on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ValveSide {
    #[default]
    Left,
    Right,
}

/// The valve drawn large; clicking its left or right half picks that side. Returns the side
/// to edit (kept per panel in egui memory).
pub(crate) fn valve_picture(ui: &mut Ui, spec: &ValveSpec, hydraulic: bool) -> ValveSide {
    let id = ui.scope_id().with("valve_side");
    let mut side: ValveSide = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let rect = picture(ui, &ComponentKind::Valve(spec.clone()), 96.0, hydraulic);
    let response = ui.interact(rect, id.with("click"), Sense::click());
    let half = |s: ValveSide| match s {
        ValveSide::Left => Rect::from_min_max(rect.min, pos2(rect.center().x, rect.max.y)),
        ValveSide::Right => Rect::from_min_max(pos2(rect.center().x, rect.min.y), rect.max),
    };
    if response.clicked()
        && let Some(p) = response.interact_pointer_pos()
    {
        side = if p.x < rect.center().x {
            ValveSide::Left
        } else {
            ValveSide::Right
        };
        ui.data_mut(|d| d.insert_temp(id, side));
    }
    let accent = ui.visuals().selection.bg_fill;
    ui.painter()
        .rect_filled(half(side).shrink(1.0), 6.0, accent.gamma_multiply(0.22));
    ui.painter().rect_stroke(
        half(side).shrink(1.0),
        6.0,
        Stroke::new(1.5, accent),
        egui::StrokeKind::Inside,
    );
    if let Some(p) = response.hover_pos() {
        let hovered = if p.x < rect.center().x {
            ValveSide::Left
        } else {
            ValveSide::Right
        };
        if hovered != side {
            ui.painter()
                .rect_filled(half(hovered).shrink(1.0), 6.0, accent.gamma_multiply(0.12));
        }
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand);
    side
}

/// The cylinder's stroke as a bar with its marks: drag a mark along it, click the bar to
/// add one there. Returns true if anything changed.
pub(crate) fn stroke_bar(ui: &mut Ui, marks: &mut Vec<Mark>, stroke_mm: f64, prefix: &str) -> bool {
    let mut changed = false;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::click());
    let left = rect.left() + 10.0;
    let right = rect.right() - 10.0;
    let width = (right - left).max(1.0);
    let bar = Rect::from_min_max(
        pos2(left, rect.top() + 22.0),
        pos2(right, rect.top() + 32.0),
    );
    let stroke = stroke_mm.max(1e-6);
    let x_of = |mm: f64| left + width * (mm / stroke).clamp(0.0, 1.0) as f32;
    let mm_of = |x: f32| {
        (f64::from((x - left) / width) * stroke)
            .clamp(0.0, stroke)
            .round()
    };
    let visuals = ui.visuals().clone();
    let accent = visuals.selection.bg_fill;
    let ink = visuals.text_color();
    let dim = visuals.weak_text_color();
    // Marks first, so a press on a mark drags it instead of adding one.
    let mut on_mark = false;
    for (i, m) in marks.iter_mut().enumerate() {
        let x = x_of(m.position_mm);
        let grip = Rect::from_center_size(pos2(x, bar.top() - 7.0), vec2(16.0, 18.0));
        let r = ui.interact(grip, ui.scope_id().with(("mark", i)), Sense::drag());
        if r.hovered() || r.dragged() {
            on_mark = true;
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if r.dragged()
            && let Some(p) = r.interact_pointer_pos()
        {
            let mm = mm_of(p.x);
            if mm != m.position_mm {
                m.position_mm = mm;
                changed = true;
            }
        }
    }
    if response.clicked()
        && !on_mark
        && marks.len() < MAX_MARKS
        && let Some(p) = response.interact_pointer_pos()
    {
        marks.push(Mark {
            label: format!("{prefix}{}", marks.len() + 1),
            position_mm: mm_of(p.x),
        });
        changed = true;
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(bar, 3.0, rail(ui));
        painter.rect_stroke(
            bar,
            3.0,
            Stroke::new(1.0, visuals.widgets.noninteractive.bg_stroke.color),
            egui::StrokeKind::Inside,
        );
        let font = egui::FontId::proportional(10.0);
        painter.text(
            pos2(left, bar.bottom() + 3.0),
            egui::Align2::LEFT_TOP,
            "0",
            font.clone(),
            dim,
        );
        painter.text(
            pos2(right, bar.bottom() + 3.0),
            egui::Align2::RIGHT_TOP,
            format!("{stroke_mm:.0} mm"),
            font.clone(),
            dim,
        );
        for m in marks.iter() {
            let x = x_of(m.position_mm);
            let tip = pos2(x, bar.top());
            painter.add(egui::Shape::convex_polygon(
                vec![tip, tip + vec2(-5.0, -8.0), tip + vec2(5.0, -8.0)],
                accent,
                Stroke::new(1.0, ink),
            ));
            painter.line_segment([tip, pos2(x, bar.bottom())], Stroke::new(1.0, ink));
            painter.text(
                tip + vec2(0.0, -10.0),
                egui::Align2::CENTER_BOTTOM,
                &m.label,
                font.clone(),
                ink,
            );
        }
        if response.hovered() && !on_mark && marks.len() < MAX_MARKS {
            painter.text(
                pos2(rect.center().x, bar.bottom() + 3.0),
                egui::Align2::CENTER_TOP,
                "click to add a mark",
                font,
                dim,
            );
        }
    }
    changed
}

/// A row of buttons, one per choice, the chosen one highlighted. Returns true when changed.
pub(crate) fn choice_row<T: PartialEq + Copy>(
    ui: &mut Ui,
    value: &mut T,
    choices: &[(T, &str)],
) -> bool {
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (choice, text) in choices {
            if ui.selectable_label(*value == *choice, *text).clicked() && *value != *choice {
                *value = *choice;
                changed = true;
            }
        }
    });
    changed
}

/// The colour of an unfilled slider rail, scale or bar: visible on light and dark panels.
fn rail(ui: &Ui) -> egui::Color32 {
    ui.visuals().weak_text_color().gamma_multiply(0.3)
}

/// A button showing one of FluidCraft's icons, then `label` (may be empty). Icons are
/// painted, not typed: the UI font has no glyphs for symbols such as ⟳.
pub(crate) fn icon_button(ui: &mut Ui, icon: &str, label: &str) -> egui::Response {
    let h = ui.spacing().interact_size.y;
    let side = (h - 6.0).max(8.0);
    // Room for the icon: spaces before the label (a bare icon gets a square button).
    let text = if label.is_empty() {
        String::new()
    } else {
        format!("      {label}")
    };
    let response = ui.add(egui::Button::new(text).min_size(egui::vec2(h, h)));
    let left = if label.is_empty() {
        response.rect.center().x - side / 2.0
    } else {
        response.rect.left() + 4.0
    };
    let at = egui::Rect::from_min_size(
        egui::pos2(left, response.rect.center().y - side / 2.0),
        egui::vec2(side, side),
    );
    let ink = ui.style().interact(&response).text_color();
    solidcraft_ui_kit::icons::paint_ink(ui.painter(), at, icon, ink);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lay `add` out in a column `width` wide for a few frames; return the widest it got.
    fn widest(width: f32, mut add: impl FnMut(&mut Ui)) -> f32 {
        let ctx = egui::Context::default();
        let mut widest: f32 = 0.0;
        for _ in 0..5 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(width, 560.0));
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                card(&mut child, "Parameters", |ui| add(ui));
                widest = widest.max(child.min_rect().width());
            });
            // Nothing renders here: drop the frame's texture changes.
            out.textures_delta.clear();
        }
        widest
    }

    #[test]
    fn rows_never_ask_for_more_than_the_panel_width() {
        for width in [180.0, 240.0, 320.0] {
            let used = widest(width, |ui| {
                let mut flow = 10_000.0;
                number_row(ui, "Nominal flow", &mut flow, 1.0..=50_000.0, " l/min");
                let mut p = 6.0;
                number_row(ui, "Pressure", &mut p, 0.0..=700.0, " bar");
                let mut on = true;
                toggle(
                    ui,
                    &mut on,
                    "Rodless (linear drive with carriage), a long label",
                );
                let mut marks = vec![Mark {
                    label: "a1".into(),
                    position_mm: 50.0,
                }];
                stroke_bar(ui, &mut marks, 200.0, "A1");
            });
            assert!(
                used <= width + 0.5,
                "{used} wide in a {width} panel: the panel would grow"
            );
        }
    }
}
