//! Printing: the circuit as a self-contained HTML page (vector schematic, optional state
//! diagram, parts list and connections) that opens the browser's print dialog. The host
//! opens the page (desktop: the default browser; web: a new tab); "Save as PDF" in the print
//! dialog gives a PDF.
//!
//! The schematic is drawn by the same code as the sheet, into a separate egui context whose
//! shapes are turned into SVG, so the printout matches the screen symbol for symbol.

use std::fmt::Write as _;

use egui::{Color32, Pos2, Rect, Shape, vec2};
use fluidcraft_model::{Component, ComponentKind, Point};

use crate::Drag;
use crate::canvas::Hit;
use crate::view::Xf;
use crate::{FluidApp, Selection, Theme};

/// Paper size of the printout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Paper {
    #[default]
    A4,
    A3,
}

/// What goes on the printout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrintOptions {
    pub diagram: bool,
    pub parts: bool,
    pub connections: bool,
    pub paper: Paper,
    pub landscape: bool,
}

impl Default for PrintOptions {
    fn default() -> Self {
        Self {
            diagram: true,
            parts: true,
            connections: false,
            paper: Paper::A4,
            landscape: true,
        }
    }
}

/// Free space around the schematic, sheet units.
const MARGIN: f32 = 40.0;
/// Largest schematic drawn, sheet units (a bound on the work, not a real limit).
const MAX_EXTENT: f32 = 20_000.0;

impl FluidApp {
    /// The printout as one HTML page.
    pub(crate) fn print_html(&mut self, opts: &PrintOptions) -> String {
        let title = if self.editor.doc.title.trim().is_empty() {
            self.doc_name.clone().unwrap_or_else(|| "Untitled".into())
        } else {
            self.editor.doc.title.clone()
        };
        let file = self
            .doc_name
            .clone()
            .unwrap_or_else(|| "(not saved)".into());
        let schematic = self.schematic_svg();
        let history = self
            .sim
            .as_ref()
            .map(|s| s.sim.history().clone())
            .or_else(|| self.last_history.clone());
        let (w, h) = match (opts.paper, opts.landscape) {
            (Paper::A4, true) => ("297mm", "210mm"),
            (Paper::A4, false) => ("210mm", "297mm"),
            (Paper::A3, true) => ("420mm", "297mm"),
            (Paper::A3, false) => ("297mm", "420mm"),
        };
        let paper = match opts.paper {
            Paper::A4 => "A4",
            Paper::A3 => "A3",
        };
        let orientation = if opts.landscape {
            "landscape"
        } else {
            "portrait"
        };
        let doc = &self.editor.doc;
        let media = doc.media();
        let mut html = String::new();
        let _ = write!(
            html,
            r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>{t}</title>
<style>
@page {{ size: {paper} {orientation}; margin: 10mm; }}
* {{ box-sizing: border-box; }}
body {{ margin: 0; font: 10pt "IBM Plex Sans", "Helvetica Neue", Arial, sans-serif; color: #1e232a; }}
.sheet {{ width: calc({w} - 20mm); min-height: calc({h} - 20mm); display: flex; flex-direction: column; page-break-after: always; }}
.sheet:last-child {{ page-break-after: auto; }}
.drawing {{ height: calc({h} - 20mm - 24mm); display: flex; align-items: center; justify-content: center; border: 0.4mm solid #1e232a; padding: 4mm; }}
.drawing svg {{ width: 100%; height: 100%; }}
h2 + .drawing {{ height: calc({h} - 20mm - 12mm); }}
table.block {{ width: 100%; border-collapse: collapse; margin-top: 2mm; }}
table.block td {{ border: 0.3mm solid #1e232a; padding: 1mm 2mm; vertical-align: top; }}
table.block .k {{ font-size: 7pt; color: #555f6b; display: block; }}
h2 {{ font-size: 13pt; margin: 0 0 3mm; }}
table.list {{ width: 100%; border-collapse: collapse; font-size: 9pt; }}
table.list th, table.list td {{ border-bottom: 0.2mm solid #c8cdd3; padding: 1mm 2mm; text-align: left; vertical-align: top; }}
table.list th {{ border-bottom: 0.4mm solid #1e232a; }}
.mono {{ font-family: "IBM Plex Mono", Menlo, Consolas, monospace; }}
@media screen {{ body {{ background: #e9ecef; }} .sheet {{ background: white; margin: 8mm auto; padding: 10mm; width: {w}; min-height: {h}; box-shadow: 0 1mm 4mm rgba(0,0,0,.2); }} }}
</style></head><body>"#,
            t = esc(&title),
        );
        // Page 1: the schematic with a title block.
        let parts_n = doc
            .components
            .iter()
            .filter(|c| c.kind != ComponentKind::Junction)
            .count();
        let medium = if media.is_mixed() {
            "Pneumatic and hydraulic"
        } else if media.main() == fluidcraft_model::Medium::Hydraulic {
            "Hydraulic"
        } else {
            "Pneumatic"
        };
        let _ = write!(
            html,
            r#"<section class="sheet"><div class="drawing">{schematic}</div>
<table class="block"><tr>
<td style="width:40%"><span class="k">Title</span><b>{title}</b></td>
<td><span class="k">File</span>{file}</td>
<td><span class="k">Medium</span>{medium}</td>
<td><span class="k">Parts / lines</span>{parts_n} / {lines}</td>
<td><span class="k">Printed</span>{date}</td>
<td><span class="k">Drawn with</span>FluidCraft</td>
</tr></table></section>"#,
            title = esc(&title),
            file = esc(&file),
            lines = doc.lines.len(),
            date = today(),
        );
        if opts.diagram
            && let Some(h) = &history
            && let Some(svg) = self.diagram_svg(h)
        {
            let _ = write!(
                html,
                r#"<section class="sheet"><h2>State diagram</h2><div class="drawing">{svg}</div></section>"#
            );
        }
        if opts.parts {
            html += r#"<section class="sheet"><h2>Parts list</h2>"#;
            html += &self.parts_table(&media);
            html += "</section>";
        }
        if opts.connections {
            html += r#"<section class="sheet"><h2>Connections</h2>"#;
            html += &self.connections_table();
            html += "</section>";
        }
        html += "<script>window.addEventListener('load', () => setTimeout(() => window.print(), 300));</script></body></html>";
        html
    }

    /// Where the schematic is, with its lines and annotations, in sheet units.
    fn print_bounds(&self) -> Option<(Point, Point)> {
        let mut lo = Point::new(f32::INFINITY, f32::INFINITY);
        let mut hi = Point::new(f32::NEG_INFINITY, f32::NEG_INFINITY);
        let mut add = |p: Point| {
            lo = Point::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = Point::new(hi.x.max(p.x), hi.y.max(p.y));
        };
        for c in &self.editor.doc.components {
            let (bmin, bmax) = crate::symbols::bounds(&c.kind);
            for corner in [
                bmin,
                bmax,
                Point::new(bmin.x, bmax.y),
                Point::new(bmax.x, bmin.y),
            ] {
                add(c.pos.add(corner.rotated(c.rotation)));
            }
            // Its label sits above it.
            add(c
                .pos
                .add(Point::new(bmin.x, bmin.y - 14.0).rotated(c.rotation)));
        }
        for l in &self.editor.doc.lines {
            if let Some(pts) = self.base_route(l) {
                pts.iter().for_each(|p| add(*p));
            }
        }
        if self.show_current_paths {
            let cp = fluidcraft_model::electric::CurrentPaths::of(&self.editor.doc);
            if let Some(x) = cp.paths.first().map(|p| p.x) {
                // Path numbers above, contact tables below.
                add(Point::new(x, cp.top - 40.0));
                add(Point::new(x, cp.bottom + 80.0));
            }
        }
        (lo.x.is_finite() && hi.x.is_finite()).then_some((lo, hi))
    }

    /// The schematic as SVG, drawn by the sheet's own code in print colours.
    fn schematic_svg(&mut self) -> String {
        let Some((lo, hi)) = self.print_bounds() else {
            return r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 20"><text x="0" y="14">Empty circuit</text></svg>"#.into();
        };
        let w = (hi.x - lo.x + 2.0 * MARGIN).clamp(1.0, MAX_EXTENT);
        let h = (hi.y - lo.y + 2.0 * MARGIN).clamp(1.0, MAX_EXTENT);
        // Draw the circuit as it is, not as it is being edited or simulated.
        let sim = self.sim.take();
        let selection = std::mem::replace(&mut self.selection, Selection::None);
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        self.printing = true;
        let theme = Theme::print();
        let ctx = egui::Context::default();
        crate::chrome::install(&ctx, false);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h))),
            ..Default::default()
        };
        let xf = Xf {
            origin: Pos2::new(MARGIN - lo.x, MARGIN - lo.y),
            zoom: 1.0,
        };
        let mut out = ctx.run_ui(input, |ui| {
            let painter = ui.painter().clone();
            self.draw_lines(&painter, &xf, &theme, Hit::Empty);
            self.draw_components(&painter, &xf, &theme, Hit::Empty);
            if self.show_current_paths {
                self.draw_current_paths(&painter, &xf, &theme);
            }
        });
        out.textures_delta.clear();
        self.printing = false;
        self.sim = sim;
        self.selection = selection;
        self.drag = drag;
        let mut svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w:.0} {h:.0}" preserveAspectRatio="xMidYMid meet" font-family="IBM Plex Sans, Helvetica Neue, Arial, sans-serif" stroke-linecap="round" stroke-linejoin="round">"#
        );
        for clipped in &out.shapes {
            shape_svg(&clipped.shape, &mut svg);
        }
        svg += "</svg>";
        svg
    }

    /// The state diagram: one band per recorded component, over time.
    fn diagram_svg(&self, history: &fluidcraft_sim::History) -> Option<String> {
        use fluidcraft_sim::TraceKind;
        let (Some(&t0), Some(&t1)) = (history.times.first(), history.times.last()) else {
            return None;
        };
        if history.traces.is_empty() || t1 <= t0 {
            return None;
        }
        let (label_w, plot_w, band, gap) = (140.0_f32, 860.0_f32, 34.0_f32, 10.0_f32);
        let n = history.traces.len().min(60);
        let height = 30.0 + n as f32 * (band + gap) + 20.0;
        let width = label_w + plot_w + 20.0;
        let x_of = |t: f32| label_w + (t - t0) / (t1 - t0) * plot_w;
        let mut svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" preserveAspectRatio="xMidYMid meet" font-family="IBM Plex Sans, Helvetica Neue, Arial, sans-serif" font-size="11">"##
        );
        // Time axis: a tick per second (or per tenth for short runs).
        let span = t1 - t0;
        let step = if span > 20.0 {
            5.0
        } else if span > 2.0 {
            1.0
        } else {
            0.1
        };
        let mut t = (t0 / step).ceil() * step;
        let mut ticks = 0;
        while t <= t1 && ticks < 200 {
            let x = x_of(t);
            let _ = write!(
                svg,
                r##"<line x1="{x:.1}" y1="20" x2="{x:.1}" y2="{:.1}" stroke="#dde1e6" stroke-width="0.6"/><text x="{x:.1}" y="14" text-anchor="middle" fill="#555f6b">{t:.1} s</text>"##,
                height - 20.0
            );
            t += step;
            ticks += 1;
        }
        let doc = &self.editor.doc;
        for (i, trace) in history.traces.iter().take(n).enumerate() {
            let top = 30.0 + i as f32 * (band + gap);
            let name = doc
                .component(trace.id)
                .map(|c| {
                    if c.label.is_empty() {
                        c.kind.display_name().to_string()
                    } else {
                        format!("{} {}", c.label, c.kind.display_name())
                    }
                })
                .unwrap_or_default();
            let (lo, hi) = match trace.kind {
                TraceKind::Cylinder | TraceKind::Binary => (0.0, 1.0),
                TraceKind::Valve {
                    three_position: true,
                } => (-1.0, 1.0),
                TraceKind::Valve { .. } => (0.0, 1.0),
                TraceKind::Voltage => (-10.0, 10.0),
                _ => {
                    let max = trace.values.iter().fold(0.0_f32, |m, v| m.max(*v));
                    let min = trace.values.iter().fold(0.0_f32, |m, v| m.min(*v));
                    (min, if max > min { max } else { min + 1.0 })
                }
            };
            let y_of = |v: f32| top + band - (v - lo) / (hi - lo) * band;
            let unit = trace.kind.unit();
            let _ = write!(
                svg,
                r##"<text x="0" y="{:.1}" fill="#1e232a">{}</text><text x="0" y="{:.1}" fill="#555f6b" font-size="9">{}</text><line x1="{label_w}" y1="{:.1}" x2="{:.1}" y2="{:.1}" stroke="#c8cdd3" stroke-width="0.6"/>"##,
                top + band / 2.0,
                esc(&name),
                top + band / 2.0 + 12.0,
                esc(&format!("{lo:.3} … {hi:.3} {unit}")),
                top + band,
                label_w + plot_w,
                top + band
            );
            let stepped = matches!(trace.kind, TraceKind::Binary | TraceKind::Count);
            let mut pts = String::new();
            let mut last: Option<f32> = None;
            // At most ~2 points per drawn unit of width.
            let stride = (trace.values.len() / 1800).max(1);
            for (k, (time, v)) in history
                .times
                .iter()
                .zip(&trace.values)
                .enumerate()
                .filter(|(k, _)| k % stride == 0)
                .map(|(_, p)| p)
                .enumerate()
            {
                let _ = k;
                let (x, y) = (x_of(*time), y_of(*v));
                if stepped && let Some(ly) = last {
                    let _ = write!(pts, "{x:.1},{ly:.1} ");
                }
                let _ = write!(pts, "{x:.1},{y:.1} ");
                last = Some(y);
            }
            let _ = write!(
                svg,
                r##"<polyline points="{pts}" fill="none" stroke="#1d5fb8" stroke-width="1.4"/>"##
            );
        }
        svg += "</svg>";
        Some(svg)
    }

    /// Every component with its label, kind, medium and main settings.
    fn parts_table(&self, media: &fluidcraft_model::Media) -> String {
        let mut rows: Vec<&Component> = self
            .editor
            .doc
            .components
            .iter()
            .filter(|c| {
                !matches!(
                    c.kind,
                    ComponentKind::Junction
                        | ComponentKind::ElectricSupply
                        | ComponentKind::ElectricGround
                )
            })
            .collect();
        rows.sort_by_key(|c| natural(&c.label));
        let mut html = String::from(
            r#"<table class="list"><tr><th>Label</th><th>Component</th><th>Medium</th><th>Settings</th></tr>"#,
        );
        for c in rows {
            let medium = match media.of_component(c.id) {
                Some(fluidcraft_model::Medium::Hydraulic) => "oil",
                Some(fluidcraft_model::Medium::Pneumatic) => "air",
                None if c.kind.is_electrical() => "24 V",
                None => "",
            };
            let _ = write!(
                html,
                "<tr><td><b>{}</b></td><td>{}</td><td>{medium}</td><td>{}</td></tr>",
                esc(&c.label),
                esc(c.kind.display_name()),
                esc(&settings(&c.kind)),
            );
        }
        html += "</table>";
        html
    }

    /// Every line: which port it joins to which.
    fn connections_table(&self) -> String {
        let doc = &self.editor.doc;
        let end = |p: fluidcraft_model::PortRef| {
            doc.component(p.component)
                .map(|c| {
                    let who = if c.label.is_empty() {
                        c.kind.display_name().to_string()
                    } else {
                        c.label.clone()
                    };
                    let port = c.kind.ports().get(p.port).map_or("", |d| d.name);
                    if port.is_empty() {
                        who
                    } else {
                        format!("{who} : {port}")
                    }
                })
                .unwrap_or_default()
        };
        let mut rows: Vec<(String, String)> =
            doc.lines.iter().map(|l| (end(l.a), end(l.b))).collect();
        rows.sort();
        let mut html = String::from(r#"<table class="list"><tr><th>From</th><th>To</th></tr>"#);
        for (a, b) in rows {
            let _ = write!(
                html,
                r#"<tr><td class="mono">{}</td><td class="mono">{}</td></tr>"#,
                esc(&a),
                esc(&b)
            );
        }
        html += "</table>";
        html
    }
}

impl FluidApp {
    /// The Print dialog: what to put on the printout, then the page for the host to open.
    pub(crate) fn print_dialog(&mut self, ctx: &egui::Context) -> Option<crate::FileAction> {
        if !self.print_open {
            return None;
        }
        use solidcraft_ui_kit as kit;
        let has_history = self.sim.is_some() || self.last_history.is_some();
        let mut opts = self.print_options;
        let mut open = true;
        let mut go = false;
        let mut cancel = false;
        kit::Container::new(ctx, kit::Surface::Panel)
            .window("Print")
            .id(egui::Id::unique("fluidcraft_print"))
            .default_pos([ctx.content_rect().center().x - 160.0, 140.0])
            .default_size([320.0, 300.0])
            .resizable(false)
            .collapsible(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label("The schematic with a title block, and optionally:");
                ui.add_space(4.0);
                ui.add_enabled_ui(has_history, |ui| {
                    crate::widgets::toggle(ui, &mut opts.diagram, "State diagram");
                })
                .response
                .on_disabled_hover_text("Run a simulation first: the diagram is its record.");
                crate::widgets::toggle(ui, &mut opts.parts, "Parts list with settings");
                crate::widgets::toggle(ui, &mut opts.connections, "Connections (port to port)");
                ui.add_space(6.0);
                crate::widgets::choice_row(
                    ui,
                    &mut opts.paper,
                    &[(Paper::A4, "A4"), (Paper::A3, "A3")],
                );
                crate::widgets::choice_row(
                    ui,
                    &mut opts.landscape,
                    &[(true, "Landscape"), (false, "Portrait")],
                );
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(
                        "Opens in your browser with its print dialog; choose Save as PDF there \
                         for a PDF.",
                    )
                    .small()
                    .weak(),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    go = ui.button("Print…").clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        self.print_options = opts;
        if !open || cancel {
            self.print_open = false;
            return None;
        }
        if !go {
            return None;
        }
        self.print_open = false;
        let opts = PrintOptions {
            diagram: opts.diagram && has_history,
            ..opts
        };
        let html = self.print_html(&opts);
        let stem = self
            .doc_name
            .as_deref()
            .map(|n| n.trim_end_matches(".json").trim_end_matches(".fluidcraft"))
            .unwrap_or("circuit");
        let stem: String = stem
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .take(60)
            .collect();
        self.status = "Print page opened in your browser.".into();
        Some(crate::FileAction::Print {
            file_name: format!("{stem}-print.html"),
            html,
        })
    }
}

/// A component's settings in words, from its parameters (units from the field names).
fn settings(kind: &ComponentKind) -> String {
    if let ComponentKind::Valve(v) = kind {
        let side = |list: &[fluidcraft_model::Actuator]| {
            list.iter()
                .map(|a| match a {
                    fluidcraft_model::Actuator::Solenoid { label } if !label.is_empty() => {
                        format!("solenoid {label}")
                    }
                    fluidcraft_model::Actuator::Roller { mark } if !mark.is_empty() => {
                        format!("roller {mark}")
                    }
                    other => other.label().to_lowercase(),
                })
                .collect::<Vec<_>>()
                .join(" + ")
        };
        let mut s = format!("{}, {:.0} l/min", v.ways.label(), v.flow_l_min);
        if !v.left.is_empty() {
            let _ = write!(s, "; left: {}", side(&v.left));
        }
        if !v.right.is_empty() {
            let _ = write!(s, "; right: {}", side(&v.right));
        }
        if v.detent {
            s += "; detent";
        }
        return s;
    }
    if let ComponentKind::Contact {
        normally_closed,
        operation,
    } = kind
    {
        let what = operation.label().to_lowercase();
        return match operation.reference() {
            Some(r) if !r.is_empty() => {
                format!("{}, {what} {r}", if *normally_closed { "NC" } else { "NO" })
            }
            _ => format!("{}, {what}", if *normally_closed { "NC" } else { "NO" }),
        };
    }
    let Ok(serde_json::Value::Object(map)) = serde_json::to_value(kind) else {
        return String::new();
    };
    let mut parts = Vec::new();
    for (k, v) in &map {
        if k == "type" {
            continue;
        }
        let text = match v {
            serde_json::Value::Number(n) => {
                let x = n.as_f64().unwrap_or(0.0);
                let (name, unit) = unit_of(k);
                if unit.is_empty() {
                    format!("{name} {}", trim(x))
                } else {
                    format!("{name} {} {unit}", trim(x))
                }
            }
            serde_json::Value::Bool(true) => k.replace('_', " "),
            serde_json::Value::String(s) if !s.is_empty() => format!("{} {s}", k.replace('_', " ")),
            serde_json::Value::Array(a) if !a.is_empty() && k == "marks" => {
                let marks: Vec<String> = a
                    .iter()
                    .filter_map(|m| {
                        Some(format!(
                            "{} @ {} mm",
                            m.get("label")?.as_str()?,
                            trim(m.get("position_mm")?.as_f64()?)
                        ))
                    })
                    .collect();
                format!("marks {}", marks.join(", "))
            }
            serde_json::Value::Object(o) if k == "operation" => o
                .iter()
                .filter(|(_, v)| v.as_str().is_some_and(|s| !s.is_empty()))
                .map(|(k, v)| format!("{k} {}", v.as_str().unwrap_or_default()))
                .chain(
                    o.get("type")
                        .and_then(|t| t.as_str())
                        .map(|t| t.to_lowercase()),
                )
                .collect::<Vec<_>>()
                .join(", "),
            _ => continue,
        };
        if !text.is_empty() {
            parts.push(text);
        }
    }
    parts.join("; ")
}

/// Field name and unit from a parameter name like `stroke_mm` or `flow_l_min`.
fn unit_of(field: &str) -> (String, &'static str) {
    const UNITS: [(&str, &str); 12] = [
        ("_l_min", "l/min"),
        ("_kgcm2", "kg·cm²"),
        ("_cm3", "cm³"),
        ("_deg", "°"),
        ("_mm", "mm"),
        ("_bar", "bar"),
        ("_kg", "kg"),
        ("_pct", "%"),
        ("_nm", "N·m"),
        ("_n", "N"),
        ("_s", "s"),
        ("_v", "V"),
    ];
    for (suffix, unit) in UNITS {
        if let Some(name) = field.strip_suffix(suffix) {
            return (name.replace('_', " "), unit);
        }
    }
    if let Some(name) = field.strip_suffix("_l") {
        return (name.replace('_', " "), "l");
    }
    (field.replace('_', " "), "")
}

fn trim(x: f64) -> String {
    let s = format!("{x:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Sort key that puts A2 before A10.
fn natural(s: &str) -> (String, u64, String) {
    let digits: String = s
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let head: String = s.chars().take_while(|c| !c.is_ascii_digit()).collect();
    let tail: String = s
        .chars()
        .skip(head.chars().count() + digits.chars().count())
        .collect();
    (head, digits.parse().unwrap_or(0), tail)
}

/// Today's date (UTC) as YYYY-MM-DD, where the platform has a clock.
fn today() -> String {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let days = (secs / 86_400) as i64;
        // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        format!("{y:04}-{m:02}-{d:02}")
    }
    #[cfg(target_arch = "wasm32")]
    {
        String::new()
    }
}

/// Escape text for HTML and SVG.
pub(crate) fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn color(c: Color32) -> Option<String> {
    if c.a() == 0 {
        return None;
    }
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Some(if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("rgba({r},{g},{b},{:.3})", f32::from(a) / 255.0)
    })
}

fn stroke_attr(width: f32, c: Color32) -> String {
    match color(c) {
        Some(col) if width > 0.0 => format!(r#" stroke="{col}" stroke-width="{width:.2}""#),
        _ => r#" stroke="none""#.into(),
    }
}

fn fill_attr(c: Color32) -> String {
    match color(c) {
        Some(col) => format!(r#" fill="{col}""#),
        None => r#" fill="none""#.into(),
    }
}

/// One egui shape as SVG.
fn shape_svg(shape: &Shape, out: &mut String) {
    match shape {
        Shape::Vec(list) => list.iter().for_each(|s| shape_svg(s, out)),
        Shape::LineSegment { points, stroke } => {
            let _ = write!(
                out,
                r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}"{}/>"#,
                points[0].x,
                points[0].y,
                points[1].x,
                points[1].y,
                stroke_attr(stroke.width, stroke.color)
            );
        }
        Shape::Path(p) => {
            let pts: Vec<String> = p
                .points
                .iter()
                .map(|q| format!("{:.2},{:.2}", q.x, q.y))
                .collect();
            let stroke_color = match p.stroke.color {
                egui::epaint::ColorMode::Solid(c) => c,
                egui::epaint::ColorMode::UV(_) => Color32::TRANSPARENT,
            };
            let tag = if p.closed { "polygon" } else { "polyline" };
            let fill = if p.closed {
                fill_attr(p.fill)
            } else {
                r#" fill="none""#.into()
            };
            let _ = write!(
                out,
                r#"<{tag} points="{}"{fill}{}/>"#,
                pts.join(" "),
                stroke_attr(p.stroke.width, stroke_color)
            );
        }
        Shape::Circle(c) => {
            let _ = write!(
                out,
                r#"<circle cx="{:.2}" cy="{:.2}" r="{:.2}"{}{}/>"#,
                c.center.x,
                c.center.y,
                c.radius,
                fill_attr(c.fill),
                stroke_attr(c.stroke.width, c.stroke.color)
            );
        }
        Shape::Ellipse(e) => {
            let _ = write!(
                out,
                r#"<ellipse cx="{:.2}" cy="{:.2}" rx="{:.2}" ry="{:.2}"{}{}/>"#,
                e.center.x,
                e.center.y,
                e.radius.x,
                e.radius.y,
                fill_attr(e.fill),
                stroke_attr(e.stroke.width, e.stroke.color)
            );
        }
        Shape::Rect(r) => {
            let radius = f32::from(r.corner_radius.nw);
            let _ = write!(
                out,
                r#"<rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" rx="{radius:.1}"{}{}/>"#,
                r.rect.min.x,
                r.rect.min.y,
                r.rect.width(),
                r.rect.height(),
                fill_attr(r.fill),
                stroke_attr(r.stroke.width, r.stroke.color)
            );
        }
        Shape::Text(t) => {
            let section = t.galley.job.sections.first();
            let size = section.map_or(10.0, |s| s.format.font_id.size);
            let col = t
                .override_text_color
                .or_else(|| section.map(|s| s.format.color))
                .unwrap_or(t.fallback_color);
            let col = if col == Color32::PLACEHOLDER {
                t.fallback_color
            } else {
                col
            };
            let Some(fill) = color(col) else {
                return;
            };
            for row in &t.galley.rows {
                let (Some(first), Some(last)) = (row.row.glyphs.first(), row.row.glyphs.last())
                else {
                    continue;
                };
                let text: String = row.row.glyphs.iter().map(|g| g.chr).collect();
                if text.trim().is_empty() {
                    continue;
                }
                let x = t.pos.x + row.pos.x + first.pos.x;
                let y = t.pos.y + row.pos.y + first.pos.y;
                let width = last.pos.x + last.advance_width - first.pos.x;
                let _ = write!(
                    out,
                    r#"<text x="{x:.2}" y="{y:.2}" font-size="{size:.2}" fill="{fill}" textLength="{width:.2}" lengthAdjust="spacingAndGlyphs">{}</text>"#,
                    esc(&text)
                );
            }
        }
        Shape::QuadraticBezier(b) => {
            let [p0, p1, p2] = b.points;
            let stroke_color = match b.stroke.color {
                egui::epaint::ColorMode::Solid(c) => c,
                egui::epaint::ColorMode::UV(_) => Color32::TRANSPARENT,
            };
            let _ = write!(
                out,
                r#"<path d="M{:.2},{:.2} Q{:.2},{:.2} {:.2},{:.2}"{}{}/>"#,
                p0.x,
                p0.y,
                p1.x,
                p1.y,
                p2.x,
                p2.y,
                if b.closed {
                    fill_attr(b.fill)
                } else {
                    r#" fill="none""#.into()
                },
                stroke_attr(b.stroke.width, stroke_color)
            );
        }
        Shape::CubicBezier(b) => {
            let [p0, p1, p2, p3] = b.points;
            let stroke_color = match b.stroke.color {
                egui::epaint::ColorMode::Solid(c) => c,
                egui::epaint::ColorMode::UV(_) => Color32::TRANSPARENT,
            };
            let _ = write!(
                out,
                r#"<path d="M{:.2},{:.2} C{:.2},{:.2} {:.2},{:.2} {:.2},{:.2}"{}{}/>"#,
                p0.x,
                p0.y,
                p1.x,
                p1.y,
                p2.x,
                p2.y,
                p3.x,
                p3.y,
                if b.closed {
                    fill_attr(b.fill)
                } else {
                    r#" fill="none""#.into()
                },
                stroke_attr(b.stroke.width, stroke_color)
            );
        }
        // Meshes (gradients), bands and callbacks are not used by the circuit drawing.
        Shape::Noop | Shape::Mesh(_) | Shape::Band(_) | Shape::Callback(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_prints_a_complete_page() {
        for (name, doc) in fluidcraft_model::examples::all() {
            let mut app = FluidApp::new();
            app.load(doc, Some(name.into()));
            app.refresh_routes();
            let html = app.print_html(&PrintOptions {
                connections: true,
                ..PrintOptions::default()
            });
            assert!(html.starts_with("<!doctype html>"), "{name}");
            assert!(html.contains("<svg") && html.contains("</svg>"), "{name}");
            assert!(
                html.contains("Parts list") && html.contains("Connections"),
                "{name}"
            );
            assert!(
                html.matches("<polyline").count() + html.matches("<line").count() > 0,
                "{name}"
            );
            // Every labelled component appears in the parts list.
            for c in &app.editor.doc.components {
                if !c.label.is_empty()
                    && !matches!(
                        c.kind,
                        ComponentKind::Junction
                            | ComponentKind::ElectricSupply
                            | ComponentKind::ElectricGround
                    )
                {
                    assert!(
                        html.contains(&format!("<b>{}</b>", esc(&c.label))),
                        "{name}: {}",
                        c.label
                    );
                }
            }
            assert!(!app.printing, "printing state restored");
        }
    }

    #[test]
    fn hostile_text_is_escaped() {
        let mut app = FluidApp::new();
        app.editor.doc.title = "<script>alert(1)</script> & \"x\"".into();
        let html = app.print_html(&PrintOptions::default());
        assert!(!html.contains("<script>alert"));
        assert!(html.contains("&lt;script&gt;"));
    }

    #[test]
    fn settings_read_units_from_the_field_names() {
        let s = settings(&ComponentKind::double_acting(200.0));
        assert!(s.contains("stroke 200 mm"), "{s}");
        assert_eq!(unit_of("flow_l_min"), ("flow".into(), "l/min"));
        assert!(natural("A2") < natural("A10"));
    }
}

#[cfg(test)]
mod sample {
    use super::*;

    /// `FLUIDCRAFT_PRINT_OUT=page.html cargo test -p fluidcraft-ui-egui print_sample -- --ignored`
    #[test]
    #[ignore = "writes a sample page"]
    fn print_sample() {
        let Ok(out) = std::env::var("FLUIDCRAFT_PRINT_OUT") else {
            return;
        };
        let (name, doc) = fluidcraft_model::examples::all()
            .into_iter()
            .find(|(n, _)| n.contains("start / stop"))
            .expect("example");
        let mut app = FluidApp::new();
        app.load(doc, Some(format!("{name}.fluidcraft.json")));
        app.refresh_routes();
        app.start_simulation();
        if let Some(s) = app.sim.as_mut() {
            let start = s
                .sim
                .view(fluidcraft_model::ComponentId(0))
                .eq(&fluidcraft_sim::PartView::None);
            let _ = start;
            s.sim.advance(0.3);
        }
        app.stop_simulation();
        let html = app.print_html(&PrintOptions {
            connections: true,
            ..PrintOptions::default()
        });
        std::fs::write(out, html).expect("write");
    }
}
