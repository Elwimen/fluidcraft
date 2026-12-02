//! Printing: the circuit on paper pages (schematic with a title block, state diagram, parts
//! list, connections), shown in a print preview and sent to a printer or saved as a PDF.
//!
//! One routine draws a page into any rectangle: the preview draws it small on screen, the
//! PDF writer (`pdf.rs`) captures it at paper size. The schematic on the page is the sheet's
//! own drawing in print colours, so paper matches the screen symbol for symbol.

use std::fmt::Write as _;

use egui::{Align2, Color32, FontId, Pos2, Rect, Stroke, Ui, pos2, vec2};
use fluidcraft_model::{Component, ComponentKind, Point};

use crate::canvas::Hit;
use crate::view::Xf;
use crate::{Drag, FluidApp, Selection, Theme};

/// Paper size of the printout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Paper {
    #[default]
    A4,
    A3,
}

/// What goes on the printout and where it goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrintOptions {
    pub diagram: bool,
    pub parts: bool,
    pub connections: bool,
    pub paper: Paper,
    pub landscape: bool,
    /// Printer to send to (`None`: the system's default).
    pub printer: Option<String>,
    pub copies: u32,
}

impl Default for PrintOptions {
    fn default() -> Self {
        Self {
            diagram: true,
            parts: true,
            connections: false,
            paper: Paper::A4,
            landscape: true,
            printer: None,
            copies: 1,
        }
    }
}

/// Points per millimetre (PDF units).
const MM: f32 = 72.0 / 25.4;
const MARGIN: f32 = 10.0 * MM;
const TITLE_BLOCK: f32 = 34.0;
const HEADING: f32 = 28.0;
const FOOTER: f32 = 14.0;
/// Sheet units around the schematic inside its frame.
const SHEET_MARGIN: f32 = 30.0;
/// Largest schematic drawn, sheet units (a bound on the work, not a real limit).
const MAX_EXTENT: f32 = 50_000.0;
const MAX_COPIES: u32 = 99;

/// One page of the printout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PageKind {
    Schematic,
    /// Rows `from..to` of the state diagram.
    Diagram {
        from: usize,
        to: usize,
    },
    Parts {
        from: usize,
        to: usize,
    },
    Connections {
        from: usize,
        to: usize,
    },
}

/// A row of the parts list.
struct PartRow {
    label: String,
    name: String,
    medium: &'static str,
    settings: String,
    height: f32,
}

/// Everything the pages show, worked out once per layout.
pub(crate) struct Layout {
    pub size: egui::Vec2,
    pub pages: Vec<PageKind>,
    title: String,
    file: String,
    medium: &'static str,
    counts: (usize, usize),
    date: String,
    parts: Vec<PartRow>,
    connections: Vec<(String, String)>,
    /// Diagram rows: component, kind, values; times shared.
    traces: Vec<fluidcraft_sim::Trace>,
    times: Vec<f32>,
    bounds: Option<(Point, Point)>,
}

impl Paper {
    /// Width and height in points, portrait.
    fn size(self) -> (f32, f32) {
        match self {
            Paper::A4 => (210.0 * MM, 297.0 * MM),
            Paper::A3 => (297.0 * MM, 420.0 * MM),
        }
    }
}

/// Parts-list columns, as fractions of the content width.
const PART_COLUMNS: [f32; 4] = [0.0, 0.10, 0.34, 0.42];
const TABLE_FONT: f32 = 8.0;
const ROW: f32 = 14.0;

impl FluidApp {
    /// Lay the printout out on pages. Needs a context with the fonts (to measure text).
    pub(crate) fn print_layout(&self, ctx: &egui::Context, opts: &PrintOptions) -> Layout {
        let (pw, ph) = opts.paper.size();
        let size = if opts.landscape {
            vec2(ph, pw)
        } else {
            vec2(pw, ph)
        };
        let doc = &self.editor.doc;
        let media = doc.media();
        let title = if doc.title.trim().is_empty() {
            self.doc_name.clone().unwrap_or_else(|| "Untitled".into())
        } else {
            doc.title.clone()
        };
        let medium = if media.is_mixed() {
            "Pneumatic and hydraulic"
        } else if media.main() == fluidcraft_model::Medium::Hydraulic {
            "Hydraulic"
        } else {
            "Pneumatic"
        };
        let content_w = size.x - 2.0 * MARGIN;
        let content_h = size.y - 2.0 * MARGIN - HEADING - FOOTER;
        let mut pages = vec![PageKind::Schematic];
        // State diagram: the rows shown in the diagram panel, 30 pt or more each.
        let history = self
            .sim
            .as_ref()
            .map(|s| s.sim.history().clone())
            .or_else(|| self.last_history.clone());
        let (traces, times) = match &history {
            Some(h) if opts.diagram && h.times.len() > 1 => (
                h.traces
                    .iter()
                    .filter(|t| self.row_visible(t))
                    .cloned()
                    .collect::<Vec<_>>(),
                h.times.clone(),
            ),
            _ => (Vec::new(), Vec::new()),
        };
        let per_page = ((content_h - 16.0) / 30.0).floor().max(1.0) as usize;
        let mut i = 0;
        while i < traces.len() {
            let to = (i + per_page).min(traces.len());
            pages.push(PageKind::Diagram { from: i, to });
            i = to;
        }
        // Parts list, rows as tall as their wrapped settings.
        let mut parts: Vec<PartRow> = Vec::new();
        if opts.parts {
            let mut comps: Vec<&Component> = doc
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
            comps.sort_by_key(|c| natural(&c.label));
            let settings_w = content_w * (1.0 - PART_COLUMNS[3]) - 8.0;
            for c in comps {
                let settings = settings(&c.kind);
                let h = ctx.fonts_mut(|f| {
                    f.layout(
                        settings.clone(),
                        FontId::proportional(TABLE_FONT),
                        Color32::BLACK,
                        settings_w,
                    )
                    .size()
                    .y
                });
                parts.push(PartRow {
                    label: c.label.clone(),
                    name: c.kind.display_name().to_string(),
                    medium: match media.of_component(c.id) {
                        Some(fluidcraft_model::Medium::Hydraulic) => "oil",
                        Some(fluidcraft_model::Medium::Pneumatic) => "air",
                        None if c.kind.is_electrical() => "24 V",
                        None => "",
                    },
                    settings,
                    height: (h + 5.0).max(ROW),
                });
            }
            paginate(
                &mut pages,
                parts.iter().map(|r| r.height),
                content_h - ROW,
                |from, to| PageKind::Parts { from, to },
            );
        }
        let mut connections = Vec::new();
        if opts.connections {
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
            connections = doc.lines.iter().map(|l| (end(l.a), end(l.b))).collect();
            connections.sort();
            paginate(
                &mut pages,
                connections.iter().map(|_| ROW),
                content_h - ROW,
                |from, to| PageKind::Connections { from, to },
            );
        }
        Layout {
            size,
            pages,
            title,
            file: self
                .doc_name
                .clone()
                .unwrap_or_else(|| "(not saved)".into()),
            medium,
            counts: (
                doc.components
                    .iter()
                    .filter(|c| c.kind != ComponentKind::Junction)
                    .count(),
                doc.lines.len(),
            ),
            date: today(),
            parts,
            connections,
            traces,
            times,
            bounds: self.print_bounds(),
        }
    }

    /// Draw page `index` of `layout` into `rect` (any size: the page is scaled to it).
    pub(crate) fn draw_page(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        layout: &Layout,
        index: usize,
    ) {
        let s = rect.width() / layout.size.x.max(1.0);
        let at = |x: f32, y: f32| rect.min + vec2(x, y) * s;
        let font = |size: f32| FontId::proportional(size * s);
        let ink = Color32::from_rgb(0x1e, 0x23, 0x2a);
        let dim = Color32::from_rgb(0x55, 0x5f, 0x6b);
        let rule = Color32::from_rgb(0xc8, 0xcd, 0xd3);
        painter.rect_filled(rect, 0.0, Color32::WHITE);
        let Some(page) = layout.pages.get(index) else {
            return;
        };
        let (w, h) = (layout.size.x, layout.size.y);
        let n = layout.pages.len();
        let footer = |painter: &egui::Painter| {
            painter.text(
                at(w - MARGIN, h - MARGIN),
                Align2::RIGHT_BOTTOM,
                format!("{}   ·   page {} of {n}", layout.title, index + 1),
                font(7.0),
                dim,
            );
        };
        let heading = |painter: &egui::Painter, text: &str| {
            painter.text(
                at(MARGIN, MARGIN),
                Align2::LEFT_TOP,
                text,
                FontId::proportional(13.0 * s),
                ink,
            );
        };
        match *page {
            PageKind::Schematic => {
                let frame = Rect::from_min_max(
                    at(MARGIN, MARGIN),
                    at(w - MARGIN, h - MARGIN - TITLE_BLOCK - 4.0),
                );
                painter.rect_stroke(
                    frame,
                    0.0,
                    Stroke::new((1.0 * s).max(0.5), ink),
                    egui::StrokeKind::Inside,
                );
                if let Some((lo, hi)) = layout.bounds {
                    let bw = (hi.x - lo.x + 2.0 * SHEET_MARGIN).clamp(1.0, MAX_EXTENT);
                    let bh = (hi.y - lo.y + 2.0 * SHEET_MARGIN).clamp(1.0, MAX_EXTENT);
                    let inner = frame.shrink(6.0 * s);
                    let zoom = (inner.width() / bw).min(inner.height() / bh);
                    let centre = Point::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0);
                    let xf = Xf {
                        origin: inner.center() - vec2(centre.x, centre.y) * zoom,
                        zoom,
                    };
                    let clipped = painter.with_clip_rect(frame.intersect(painter.clip_rect()));
                    let theme = Theme::print();
                    self.draw_lines(&clipped, &xf, &theme, Hit::Empty);
                    self.draw_components(&clipped, &xf, &theme, Hit::Empty);
                    if self.show_current_paths {
                        self.draw_current_paths(&clipped, &xf, &theme);
                    }
                } else {
                    painter.text(
                        frame.center(),
                        Align2::CENTER_CENTER,
                        "Empty circuit",
                        font(12.0),
                        dim,
                    );
                }
                // Title block.
                let top = h - MARGIN - TITLE_BLOCK;
                let cells: [(&str, String, f32); 6] = [
                    ("Title", layout.title.clone(), 0.36),
                    ("File", layout.file.clone(), 0.26),
                    ("Medium", layout.medium.to_string(), 0.12),
                    (
                        "Parts / lines",
                        format!("{} / {}", layout.counts.0, layout.counts.1),
                        0.09,
                    ),
                    ("Printed", layout.date.clone(), 0.09),
                    ("Sheet", format!("1 of {n}"), 0.08),
                ];
                let mut x = MARGIN;
                let total = w - 2.0 * MARGIN;
                for (key, value, frac) in cells {
                    let cw = total * frac;
                    let cell = Rect::from_min_max(at(x, top), at(x + cw, h - MARGIN));
                    painter.rect_stroke(
                        cell,
                        0.0,
                        Stroke::new((0.8 * s).max(0.5), ink),
                        egui::StrokeKind::Inside,
                    );
                    painter.text(
                        at(x + 4.0, top + 3.0),
                        Align2::LEFT_TOP,
                        key,
                        font(6.5),
                        dim,
                    );
                    let clip =
                        painter.with_clip_rect(cell.shrink(1.0).intersect(painter.clip_rect()));
                    clip.text(
                        at(x + 4.0, top + 13.0),
                        Align2::LEFT_TOP,
                        value,
                        font(10.0),
                        ink,
                    );
                    x += cw;
                }
            }
            PageKind::Diagram { from, to } => {
                heading(painter, "State diagram");
                footer(painter);
                let (Some(&t0), Some(&t1)) = (layout.times.first(), layout.times.last()) else {
                    return;
                };
                let span = (t1 - t0).max(1e-3);
                let label_w = 120.0;
                let left = MARGIN + label_w;
                let right = w - MARGIN;
                let top = MARGIN + HEADING + 14.0;
                let rows = to.saturating_sub(from).max(1);
                let avail = h - MARGIN - FOOTER - top;
                let band = (avail / rows as f32).min(60.0);
                let x_of = |t: f32| left + (t - t0) / span * (right - left);
                // Time ticks.
                let step = if span > 20.0 {
                    5.0
                } else if span > 2.0 {
                    1.0
                } else {
                    0.1
                };
                let mut t = (t0 / step).ceil() * step;
                let mut guard = 0;
                while t <= t1 && guard < 200 {
                    let x = x_of(t);
                    painter.line_segment(
                        [at(x, top), at(x, top + band * rows as f32)],
                        Stroke::new(0.5 * s, rule),
                    );
                    painter.text(
                        at(x, top - 3.0),
                        Align2::CENTER_BOTTOM,
                        format!("{t:.1} s"),
                        font(7.0),
                        dim,
                    );
                    t += step;
                    guard += 1;
                }
                for (k, trace) in layout
                    .traces
                    .get(from..to)
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                {
                    let y0 = top + k as f32 * band;
                    let (lo, hi) = trace_range(trace);
                    let name = self.component_name(trace.id);
                    painter.text(
                        at(MARGIN, y0 + band / 2.0),
                        Align2::LEFT_BOTTOM,
                        name,
                        font(8.5),
                        ink,
                    );
                    painter.text(
                        at(MARGIN, y0 + band / 2.0 + 1.0),
                        Align2::LEFT_TOP,
                        format!(
                            "{} … {} {}",
                            trim(f64::from(lo)),
                            trim(f64::from(hi)),
                            trace.kind.unit()
                        ),
                        font(6.5),
                        dim,
                    );
                    painter.line_segment(
                        [at(left, y0 + band - 3.0), at(right, y0 + band - 3.0)],
                        Stroke::new(0.5 * s, rule),
                    );
                    let y_of =
                        |v: f32| y0 + band - 3.0 - (v - lo) / (hi - lo).max(1e-6) * (band - 8.0);
                    let stepped = matches!(
                        trace.kind,
                        fluidcraft_sim::TraceKind::Binary | fluidcraft_sim::TraceKind::Count
                    );
                    let stride = (trace.values.len() / 1500).max(1);
                    let mut pts: Vec<Pos2> = Vec::new();
                    for (time, v) in layout.times.iter().zip(&trace.values).step_by(stride) {
                        let p = at(x_of(*time), y_of(v.clamp(lo, hi)));
                        if stepped && let Some(prev) = pts.last().copied() {
                            pts.push(pos2(p.x, prev.y));
                        }
                        pts.push(p);
                    }
                    if pts.len() >= 2 {
                        painter.add(egui::Shape::line(
                            pts,
                            Stroke::new(1.2 * s, Color32::from_rgb(0x1d, 0x5f, 0xb8)),
                        ));
                    }
                }
            }
            PageKind::Parts { from, to } => {
                heading(painter, "Parts list");
                footer(painter);
                let cw = w - 2.0 * MARGIN;
                let col = |i: usize| MARGIN + cw * PART_COLUMNS.get(i).copied().unwrap_or(0.0);
                let mut y = MARGIN + HEADING;
                for (i, head) in ["Label", "Component", "Medium", "Settings"]
                    .iter()
                    .enumerate()
                {
                    painter.text(at(col(i) + 2.0, y), Align2::LEFT_TOP, *head, font(8.0), ink);
                }
                y += ROW - 2.0;
                painter.line_segment(
                    [at(MARGIN, y), at(w - MARGIN, y)],
                    Stroke::new(0.9 * s, ink),
                );
                let wrap = (cw * (1.0 - PART_COLUMNS[3]) - 8.0) * s;
                for row in layout.parts.get(from..to).unwrap_or_default() {
                    painter.text(
                        at(col(0) + 2.0, y + 3.0),
                        Align2::LEFT_TOP,
                        &row.label,
                        FontId::proportional(TABLE_FONT * s),
                        ink,
                    );
                    painter.text(
                        at(col(1) + 2.0, y + 3.0),
                        Align2::LEFT_TOP,
                        &row.name,
                        font(TABLE_FONT),
                        ink,
                    );
                    painter.text(
                        at(col(2) + 2.0, y + 3.0),
                        Align2::LEFT_TOP,
                        row.medium,
                        font(TABLE_FONT),
                        dim,
                    );
                    let galley =
                        painter.layout(row.settings.clone(), font(TABLE_FONT), ink, wrap.max(10.0));
                    painter.galley(at(col(3) + 2.0, y + 3.0), galley, ink);
                    y += row.height;
                    painter.line_segment(
                        [at(MARGIN, y), at(w - MARGIN, y)],
                        Stroke::new(0.4 * s, rule),
                    );
                }
            }
            PageKind::Connections { from, to } => {
                heading(painter, "Connections");
                footer(painter);
                let mid = w / 2.0;
                let mut y = MARGIN + HEADING;
                painter.text(
                    at(MARGIN + 2.0, y),
                    Align2::LEFT_TOP,
                    "From",
                    font(8.0),
                    ink,
                );
                painter.text(at(mid + 2.0, y), Align2::LEFT_TOP, "To", font(8.0), ink);
                y += ROW - 2.0;
                painter.line_segment(
                    [at(MARGIN, y), at(w - MARGIN, y)],
                    Stroke::new(0.9 * s, ink),
                );
                for (a, b) in layout.connections.get(from..to).unwrap_or_default() {
                    painter.text(
                        at(MARGIN + 2.0, y + 3.0),
                        Align2::LEFT_TOP,
                        a,
                        FontId::monospace(TABLE_FONT * s),
                        ink,
                    );
                    painter.text(
                        at(mid + 2.0, y + 3.0),
                        Align2::LEFT_TOP,
                        b,
                        FontId::monospace(TABLE_FONT * s),
                        ink,
                    );
                    y += ROW;
                    painter.line_segment(
                        [at(MARGIN, y), at(w - MARGIN, y)],
                        Stroke::new(0.4 * s, rule),
                    );
                }
            }
        }
    }

    /// Run `f` with the circuit shown as it is: no simulation colours, selection or drag
    /// on the sheet, no editing marks.
    fn as_printed<R>(&mut self, f: impl FnOnce(&Self) -> R) -> R {
        let sim = self.sim.take();
        let selection = std::mem::replace(&mut self.selection, Selection::None);
        let drag = std::mem::replace(&mut self.drag, Drag::None);
        self.printing = true;
        // The layout still sees the simulation's history through `last_history`.
        let saved_history = self.last_history.clone();
        if let Some(s) = &sim {
            self.last_history = Some(s.sim.history().clone());
        }
        let r = f(self);
        self.last_history = saved_history;
        self.printing = false;
        self.sim = sim;
        self.selection = selection;
        self.drag = drag;
        r
    }

    /// The printout as a PDF file.
    pub(crate) fn print_pdf(&mut self, opts: &PrintOptions) -> Vec<u8> {
        let opts = opts.clone();
        let ctx = egui::Context::default();
        crate::chrome::install(&ctx, false);
        let mut pages = Vec::new();
        let mut title = String::new();
        self.as_printed(|app| {
            let mut index = 0;
            loop {
                let mut count = 0;
                let mut size = vec2(1.0, 1.0);
                // The layout needs the fonts, so it is made inside the pass.
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(
                            Pos2::ZERO,
                            vec2(1200.0 * MM, 1200.0 * MM),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        let layout = app.print_layout(ui.ctx(), &opts);
                        count = layout.pages.len();
                        size = layout.size;
                        title = layout.title.clone();
                        let rect = Rect::from_min_size(Pos2::ZERO, layout.size);
                        let painter = ui.painter().with_clip_rect(rect);
                        app.draw_page(&painter, rect, &layout, index);
                    },
                );
                out.textures_delta.clear();
                pages.push(crate::pdf::PdfPage {
                    size,
                    shapes: out.shapes,
                });
                index += 1;
                if index >= count || index > 500 {
                    break;
                }
            }
        });
        let faces = crate::pdf::Faces::of(&ctx);
        crate::pdf::write(&pages, &title, &faces)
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

    /// The print preview: the pages as they will come out, the options beside them, and
    /// Print / Save as PDF.
    pub(crate) fn print_dialog(&mut self, ctx: &egui::Context) -> Option<crate::FileAction> {
        if !self.print_open {
            return None;
        }
        use solidcraft_ui_kit as kit;
        let has_history = self.sim.is_some() || self.last_history.is_some();
        let mut opts = self.print_options.clone();
        let printers = self.printers.clone();
        let mut page = self.print_page;
        let mut open = true;
        let (mut print, mut save, mut close) = (false, false, false);
        let screen = ctx.content_rect();
        kit::Container::new(ctx, kit::Surface::Panel)
            .window("Print preview")
            .id(egui::Id::unique("fluidcraft_print_preview"))
            .default_pos([screen.left() + 60.0, screen.top() + 60.0])
            .default_size([
                (screen.width() - 120.0).min(1100.0),
                (screen.height() - 120.0).min(720.0),
            ])
            .resizable(true)
            .collapsible(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(230.0);
                        print_options(ui, &mut opts, has_history, &printers);
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            print = ui
                                .button(if printers.is_empty() {
                                    "Print…"
                                } else {
                                    "Print"
                                })
                                .on_hover_text(if printers.is_empty() {
                                    "Opens the PDF for printing"
                                } else {
                                    "Sends the pages to the printer"
                                })
                                .clicked();
                            save = ui.button("Save as PDF…").clicked();
                        });
                        close = ui.button("Close").clicked();
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        self.preview_pages(ui, &opts, &mut page);
                    });
                });
            });
        self.print_options = opts.clone();
        self.print_page = page;
        if !open || close {
            self.print_open = false;
            return None;
        }
        if !(print || save) {
            return None;
        }
        let bytes = self.print_pdf(&opts);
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
        if save {
            return Some(crate::FileAction::SavePdf {
                file_name: format!("{stem}.pdf"),
                bytes,
            });
        }
        self.status = "Sent to the printer.".into();
        Some(crate::FileAction::PrintPdf {
            file_name: format!("{stem}.pdf"),
            bytes,
            printer: opts.printer.clone(),
            copies: opts.copies.clamp(1, MAX_COPIES),
        })
    }

    /// The preview pane: page navigation and the current page, scaled to fit.
    fn preview_pages(&mut self, ui: &mut Ui, opts: &PrintOptions, page: &mut usize) {
        let ctx = ui.ctx().clone();
        let layout = self.as_printed(|app| app.print_layout(&ctx, opts));
        let n = layout.pages.len().max(1);
        *page = (*page).min(n - 1);
        ui.horizontal(|ui| {
            let back = ui.add_enabled_ui(*page > 0, |ui| {
                crate::widgets::icon_button(ui, "chevron_left", "").on_hover_text("Previous page")
            });
            if back.inner.clicked() {
                *page -= 1;
            }
            ui.label(format!("Page {} of {n}", *page + 1));
            let next = ui.add_enabled_ui(*page + 1 < n, |ui| {
                crate::widgets::icon_button(ui, "chevron_right", "").on_hover_text("Next page")
            });
            if next.inner.clicked() {
                *page += 1;
            }
            ui.label(
                egui::RichText::new(match layout.pages.get(*page) {
                    Some(PageKind::Schematic) => "Schematic",
                    Some(PageKind::Diagram { .. }) => "State diagram",
                    Some(PageKind::Parts { .. }) => "Parts list",
                    Some(PageKind::Connections { .. }) => "Connections",
                    None => "",
                })
                .weak(),
            );
        });
        let avail = ui.available_rect_before_wrap();
        let aspect = layout.size.x / layout.size.y.max(1.0);
        let mut w = (avail.width() - 16.0).max(80.0);
        let mut h = w / aspect;
        if h > avail.height() - 16.0 {
            h = (avail.height() - 16.0).max(60.0);
            w = h * aspect;
        }
        let (rect, _) = ui.allocate_exact_size(vec2(w + 16.0, h + 16.0), egui::Sense::hover());
        let paper = Rect::from_center_size(rect.center(), vec2(w, h));
        let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
        painter.rect_filled(
            paper.translate(vec2(2.0, 3.0)),
            0.0,
            Color32::from_black_alpha(60),
        );
        let index = *page;
        self.as_printed(|app| {
            app.draw_page(
                &painter.with_clip_rect(paper.intersect(painter.clip_rect())),
                paper,
                &layout,
                index,
            )
        });
    }
}

/// The options column of the preview.
fn print_options(ui: &mut Ui, opts: &mut PrintOptions, has_history: bool, printers: &[String]) {
    ui.label(egui::RichText::new("Include").strong());
    ui.label(
        egui::RichText::new("The schematic with a title block, and:")
            .small()
            .weak(),
    );
    ui.add_enabled_ui(has_history, |ui| {
        crate::widgets::toggle(ui, &mut opts.diagram, "State diagram");
    })
    .response
    .on_disabled_hover_text("Run a simulation first: the diagram is its record.");
    crate::widgets::toggle(ui, &mut opts.parts, "Parts list with settings");
    crate::widgets::toggle(ui, &mut opts.connections, "Connections");
    ui.add_space(8.0);
    ui.label(egui::RichText::new("Paper").strong());
    crate::widgets::choice_row(ui, &mut opts.paper, &[(Paper::A4, "A4"), (Paper::A3, "A3")]);
    crate::widgets::choice_row(
        ui,
        &mut opts.landscape,
        &[(true, "Landscape"), (false, "Portrait")],
    );
    ui.add_space(8.0);
    ui.label(egui::RichText::new("Printer").strong());
    if printers.is_empty() {
        ui.label(
            egui::RichText::new(
                "No printers found here: Print opens the PDF so you can print it from your \
                 PDF viewer or browser.",
            )
            .small()
            .weak(),
        );
    } else {
        let shown = opts
            .printer
            .clone()
            .unwrap_or_else(|| "System default".into());
        egui::ComboBox::from_id_salt("print_printer")
            .selected_text(shown)
            .width(210.0)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(opts.printer.is_none(), "System default")
                    .clicked()
                {
                    opts.printer = None;
                }
                for p in printers {
                    let on = opts.printer.as_deref() == Some(p.as_str());
                    if ui.selectable_label(on, p).clicked() {
                        opts.printer = Some(p.clone());
                    }
                }
            });
        ui.horizontal(|ui| {
            ui.label("Copies");
            ui.add(egui::DragValue::new(&mut opts.copies).range(1..=MAX_COPIES));
        });
    }
}

/// Split rows of the given heights into pages of at most `room` points each.
fn paginate(
    pages: &mut Vec<PageKind>,
    heights: impl Iterator<Item = f32>,
    room: f32,
    page: impl Fn(usize, usize) -> PageKind,
) {
    let mut from = 0;
    let mut used = 0.0;
    let mut count = 0;
    for (i, h) in heights.enumerate() {
        if used + h > room && i > from {
            pages.push(page(from, i));
            from = i;
            used = 0.0;
        }
        used += h;
        count = i + 1;
    }
    if count > from {
        pages.push(page(from, count));
    }
}

/// The value range a diagram row is drawn over.
fn trace_range(trace: &fluidcraft_sim::Trace) -> (f32, f32) {
    use fluidcraft_sim::TraceKind;
    match trace.kind {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_lays_out_and_prints_a_pdf() {
        for (name, doc) in fluidcraft_model::examples::all() {
            let mut app = FluidApp::new();
            app.load(doc, Some(name.into()));
            app.refresh_routes();
            let opts = PrintOptions {
                connections: true,
                ..PrintOptions::default()
            };
            let pdf = app.print_pdf(&opts);
            assert!(pdf.starts_with(b"%PDF-"), "{name}");
            let text = String::from_utf8_lossy(&pdf);
            assert!(
                text.contains("/Type3"),
                "{name}: the interface face is embedded"
            );
            assert!(
                text.contains("/ToUnicode"),
                "{name}: its text stays searchable"
            );
            // Schematic, parts list and connections, at least.
            let pages =
                text.matches("/Type /Page\n").count() + text.matches("/Type /Page ").count();
            assert!(
                pages >= 3 || text.matches("/MediaBox").count() >= 3,
                "{name}: {pages} pages"
            );
            assert!(!app.printing, "printing state restored");
        }
    }

    #[test]
    fn long_lists_continue_on_more_pages() {
        let mut pages = Vec::new();
        paginate(
            &mut pages,
            std::iter::repeat_n(14.0, 100),
            140.0,
            |from, to| PageKind::Parts { from, to },
        );
        assert_eq!(pages.len(), 10);
        assert_eq!(pages.first(), Some(&PageKind::Parts { from: 0, to: 10 }));
        assert_eq!(pages.last(), Some(&PageKind::Parts { from: 90, to: 100 }));
        // A row taller than a page still gets a page of its own.
        let mut pages = Vec::new();
        paginate(&mut pages, [500.0, 10.0].into_iter(), 100.0, |from, to| {
            PageKind::Parts { from, to }
        });
        assert_eq!(
            pages,
            vec![
                PageKind::Parts { from: 0, to: 1 },
                PageKind::Parts { from: 1, to: 2 }
            ]
        );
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

    /// `FLUIDCRAFT_PDF_OUT=out.pdf cargo test -p fluidcraft-ui-egui pdf_sample -- --ignored`
    #[test]
    #[ignore = "writes a sample PDF"]
    fn pdf_sample() {
        let Ok(out) = std::env::var("FLUIDCRAFT_PDF_OUT") else {
            return;
        };
        let wanted =
            std::env::var("FLUIDCRAFT_PDF_EXAMPLE").unwrap_or_else(|_| "start / stop".into());
        let (name, doc) = fluidcraft_model::examples::all()
            .into_iter()
            .find(|(n, _)| n.contains(wanted.as_str()))
            .expect("example");
        let start = doc
            .components
            .iter()
            .find(|c| c.label == "S1")
            .map_or(fluidcraft_model::ComponentId(0), |c| c.id);
        let mut app = FluidApp::new();
        app.load(doc, Some(format!("{name}.fluidcraft.json")));
        app.refresh_routes();
        app.start_simulation();
        if let Some(s) = app.sim.as_mut() {
            s.sim.advance(0.3);
            s.sim.set_pressed(start, true, true);
            s.sim.advance(0.2);
            s.sim.set_pressed(start, true, false);
            for _ in 0..30 {
                s.sim.advance(0.1);
            }
        }
        app.stop_simulation();
        let pdf = app.print_pdf(&PrintOptions {
            connections: true,
            ..PrintOptions::default()
        });
        std::fs::write(out, pdf).expect("write");
    }
}
