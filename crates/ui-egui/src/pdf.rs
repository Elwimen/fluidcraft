//! Shapes to PDF. The printout's pages are drawn with egui (the same drawing as the sheet
//! and the preview); this turns the shapes of each page into a PDF page.
//!
//! Text is set in the interface's own faces (IBM Plex Sans and Mono, SIL OFL), carried in the
//! PDF as Type 3 fonts: the outlines of just the characters used, taken at the weight egui
//! draws, with a ToUnicode map so the text can still be searched and copied. Each character
//! sits where egui laid it out, so paper matches the preview. Without font data the PDF
//! falls back to the standard Helvetica and Courier.

use std::collections::BTreeSet;
use std::sync::Arc;

use egui::epaint::{ClippedShape, ColorMode};
use egui::{Color32, Pos2, Rect, Shape, Vec2};
use pdf_writer::types::{SystemInfo, UnicodeCmap};
use pdf_writer::{Content, Finish, Name, Pdf, Rect as PdfRect, Ref, Str};
use skrifa::MetadataProvider;
use skrifa::instance::Size;
use skrifa::outline::{DrawSettings, OutlinePen};

/// One page: its size in points and what is drawn on it (y down, as in egui).
pub(crate) struct PdfPage {
    pub size: Vec2,
    pub shapes: Vec<ClippedShape>,
}

const SANS: Name<'static> = Name(b"F1");
const MONO: Name<'static> = Name(b"F2");

/// A face to carry in the PDF: the font file and the variation it is drawn at.
#[derive(Clone)]
pub(crate) struct Face {
    pub bytes: Arc<dyn AsRef<[u8]> + Send + Sync>,
    pub index: u32,
    pub coords: Vec<(skrifa::Tag, f32)>,
}

/// The faces egui sets proportional and monospace text in.
#[derive(Clone, Default)]
pub(crate) struct Faces {
    pub sans: Option<Face>,
    pub mono: Option<Face>,
}

impl Faces {
    /// The first face of each family in `ctx`'s fonts.
    pub(crate) fn of(ctx: &egui::Context) -> Self {
        let defs = ctx.fonts(|f| f.definitions().clone());
        let face = |family: egui::FontFamily| {
            let name = defs.families.get(&family)?.first()?;
            let data = defs.font_data.get(name)?;
            Some(Face {
                bytes: data.font.clone(),
                index: data.index,
                coords: data.tweak.coords.as_ref().to_vec(),
            })
        };
        Faces {
            sans: face(egui::FontFamily::Proportional),
            mono: face(egui::FontFamily::Monospace),
        }
    }
}

/// The pages as a PDF file.
pub(crate) fn write(pages: &[PdfPage], title: &str, faces: &Faces) -> Vec<u8> {
    let mut pdf = Pdf::new();
    let catalog = Ref::new(1);
    let tree = Ref::new(2);
    let sans = Ref::new(3);
    let mono = Ref::new(4);
    let info = Ref::new(5);
    let first = 6;
    let page_ids: Vec<Ref> = (0..pages.len())
        .map(|i| Ref::new(first + 2 * i32::try_from(i).unwrap_or(0)))
        .collect();
    // Further objects (glyph procedures, cmaps) after the pages.
    let mut next = first + 2 * i32::try_from(pages.len()).unwrap_or(0);
    pdf.catalog(catalog).pages(tree);
    pdf.pages(tree)
        .kids(page_ids.iter().copied())
        .count(i32::try_from(pages.len()).unwrap_or(0));
    let (used_sans, used_mono) = used_codes(pages);
    for (id, face, used, fallback) in [
        (sans, &faces.sans, &used_sans, b"Helvetica".as_slice()),
        (mono, &faces.mono, &used_mono, b"Courier".as_slice()),
    ] {
        let embedded = face
            .as_ref()
            .is_some_and(|f| type3_font(&mut pdf, id, f, used, &mut next));
        if !embedded {
            pdf.type1_font(id)
                .base_font(Name(fallback))
                .encoding_predefined(Name(b"WinAnsiEncoding"));
        }
    }
    let title_bytes = win_ansi(title);
    pdf.document_info(info)
        .title(pdf_writer::TextStr(&String::from_utf8_lossy(&title_bytes)))
        .creator(pdf_writer::TextStr("FluidCraft"));
    for (page, id) in pages.iter().zip(&page_ids) {
        let content_id = Ref::new(id.get() + 1);
        let mut c = Content::new();
        // egui's y runs down: flip once for the whole page.
        c.transform([1.0, 0.0, 0.0, -1.0, 0.0, page.size.y]);
        let full = Rect::from_min_size(Pos2::ZERO, page.size);
        for clipped in &page.shapes {
            let clip = clipped.clip_rect;
            let clipping = !clip.contains_rect(full);
            if clipping {
                c.save_state();
                c.rect(clip.min.x, clip.min.y, clip.width(), clip.height());
                c.clip_nonzero();
                c.end_path();
            }
            shape(&mut c, &clipped.shape);
            if clipping {
                c.restore_state();
            }
        }
        let data = c.finish();
        let mut p = pdf.page(*id);
        p.parent(tree)
            .media_box(PdfRect::new(0.0, 0.0, page.size.x, page.size.y))
            .contents(content_id);
        let mut res = p.resources();
        let mut fonts = res.fonts();
        fonts.pair(SANS, sans);
        fonts.pair(MONO, mono);
        fonts.finish();
        res.finish();
        p.finish();
        pdf.stream(content_id, &data);
    }
    pdf.finish()
}

/// A colour with its transparency blended onto white paper.
fn rgb(c: Color32) -> Option<(f32, f32, f32)> {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    if a == 0 {
        return None;
    }
    let a = f32::from(a) / 255.0;
    let mix = |v: u8| (f32::from(v) / 255.0) * a + (1.0 - a);
    Some((mix(r), mix(g), mix(b)))
}

fn set_stroke(c: &mut Content, width: f32, color: Color32) -> bool {
    match rgb(color) {
        Some((r, g, b)) if width > 0.0 => {
            c.set_stroke_rgb(r, g, b);
            c.set_line_width(width);
            true
        }
        _ => false,
    }
}

fn set_fill(c: &mut Content, color: Color32) -> bool {
    match rgb(color) {
        Some((r, g, b)) => {
            c.set_fill_rgb(r, g, b);
            true
        }
        None => false,
    }
}

fn paint(c: &mut Content, fill: bool, stroke: bool) {
    match (fill, stroke) {
        (true, true) => {
            c.fill_nonzero_and_stroke();
        }
        (true, false) => {
            c.fill_nonzero();
        }
        (false, true) => {
            c.stroke();
        }
        (false, false) => {
            c.end_path();
        }
    }
}

fn solid(mode: &ColorMode) -> Color32 {
    match mode {
        ColorMode::Solid(c) => *c,
        ColorMode::UV(_) => Color32::TRANSPARENT,
    }
}

/// An ellipse as four Bézier quarters (k: the usual circle constant).
fn ellipse(c: &mut Content, centre: Pos2, rx: f32, ry: f32) {
    let k = 0.552_284_8;
    let (x, y) = (centre.x, centre.y);
    c.move_to(x + rx, y);
    c.cubic_to(x + rx, y + k * ry, x + k * rx, y + ry, x, y + ry);
    c.cubic_to(x - k * rx, y + ry, x - rx, y + k * ry, x - rx, y);
    c.cubic_to(x - rx, y - k * ry, x - k * rx, y - ry, x, y - ry);
    c.cubic_to(x + k * rx, y - ry, x + rx, y - k * ry, x + rx, y);
    c.close_path();
}

fn shape(c: &mut Content, s: &Shape) {
    match s {
        Shape::Vec(list) => list.iter().for_each(|s| shape(c, s)),
        Shape::LineSegment { points, stroke } => {
            if set_stroke(c, stroke.width, stroke.color) {
                c.move_to(points[0].x, points[0].y);
                c.line_to(points[1].x, points[1].y);
                c.stroke();
            }
        }
        Shape::Path(p) => {
            let (Some(first), rest) = (p.points.first(), p.points.get(1..).unwrap_or_default())
            else {
                return;
            };
            let fill = p.closed && set_fill(c, p.fill);
            let stroke = set_stroke(c, p.stroke.width, solid(&p.stroke.color));
            if !fill && !stroke {
                return;
            }
            c.move_to(first.x, first.y);
            for q in rest {
                c.line_to(q.x, q.y);
            }
            if p.closed {
                c.close_path();
            }
            paint(c, fill, stroke);
        }
        Shape::Circle(e) => {
            let fill = set_fill(c, e.fill);
            let stroke = set_stroke(c, e.stroke.width, e.stroke.color);
            if fill || stroke {
                ellipse(c, e.center, e.radius, e.radius);
                paint(c, fill, stroke);
            }
        }
        Shape::Ellipse(e) => {
            let fill = set_fill(c, e.fill);
            let stroke = set_stroke(c, e.stroke.width, e.stroke.color);
            if fill || stroke {
                ellipse(c, e.center, e.radius.x, e.radius.y);
                paint(c, fill, stroke);
            }
        }
        Shape::Rect(r) => {
            let fill = set_fill(c, r.fill);
            let stroke = set_stroke(c, r.stroke.width, r.stroke.color);
            if fill || stroke {
                c.rect(r.rect.min.x, r.rect.min.y, r.rect.width(), r.rect.height());
                paint(c, fill, stroke);
            }
        }
        Shape::Text(t) => text(c, t),
        Shape::QuadraticBezier(b) => {
            let [p0, p1, p2] = b.points;
            let fill = b.closed && set_fill(c, b.fill);
            let stroke = set_stroke(c, b.stroke.width, solid(&b.stroke.color));
            if fill || stroke {
                // As a cubic: control points two thirds of the way to the quadratic one.
                let c1 = p0 + (p1 - p0) * (2.0 / 3.0);
                let c2 = p2 + (p1 - p2) * (2.0 / 3.0);
                c.move_to(p0.x, p0.y);
                c.cubic_to(c1.x, c1.y, c2.x, c2.y, p2.x, p2.y);
                paint(c, fill, stroke);
            }
        }
        Shape::CubicBezier(b) => {
            let [p0, p1, p2, p3] = b.points;
            let fill = b.closed && set_fill(c, b.fill);
            let stroke = set_stroke(c, b.stroke.width, solid(&b.stroke.color));
            if fill || stroke {
                c.move_to(p0.x, p0.y);
                c.cubic_to(p1.x, p1.y, p2.x, p2.y, p3.x, p3.y);
                paint(c, fill, stroke);
            }
        }
        // Meshes, bands and callbacks are not used by the printout.
        Shape::Noop | Shape::Mesh(_) | Shape::Band(_) | Shape::Callback(_) => {}
    }
}

fn text(c: &mut Content, t: &egui::epaint::TextShape) {
    let job = &t.galley.job;
    for row in &t.galley.rows {
        for g in &row.row.glyphs {
            if g.chr.is_whitespace() {
                continue;
            }
            // The printout writes single-format text: the first section is the one.
            let section = job.sections.first();
            let (size, color, mono) = section.map_or((10.0, t.fallback_color, false), |s| {
                (
                    s.format.font_id.size,
                    s.format.color,
                    matches!(s.format.font_id.family, egui::FontFamily::Monospace),
                )
            });
            let color = t
                .override_text_color
                .unwrap_or(if color == Color32::PLACEHOLDER {
                    t.fallback_color
                } else {
                    color
                });
            let Some((r, gr, b)) = rgb(color) else {
                continue;
            };
            let byte = win_ansi(&g.chr.to_string());
            let x = t.pos.x + row.pos.x + g.pos.x;
            let y = t.pos.y + row.pos.y + g.pos.y;
            c.set_fill_rgb(r, gr, b);
            c.begin_text();
            c.set_font(if mono { MONO } else { SANS }, size);
            // The page is flipped; flip the text back upright.
            c.set_text_matrix([1.0, 0.0, 0.0, -1.0, x, y]);
            c.show(Str(&byte));
            c.end_text();
        }
    }
}

/// The WinAnsi codes the pages' text uses, for the sans and the monospace face.
fn used_codes(pages: &[PdfPage]) -> (BTreeSet<u8>, BTreeSet<u8>) {
    fn walk(s: &Shape, sans: &mut BTreeSet<u8>, mono: &mut BTreeSet<u8>) {
        match s {
            Shape::Vec(list) => list.iter().for_each(|s| walk(s, sans, mono)),
            Shape::Text(t) => {
                let is_mono = t.galley.job.sections.first().is_some_and(|s| {
                    matches!(s.format.font_id.family, egui::FontFamily::Monospace)
                });
                let set = if is_mono { mono } else { sans };
                for row in &t.galley.rows {
                    for g in &row.row.glyphs {
                        if !g.chr.is_whitespace() {
                            set.extend(win_ansi(&g.chr.to_string()));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let (mut sans, mut mono) = (BTreeSet::new(), BTreeSet::new());
    for p in pages {
        for c in &p.shapes {
            walk(&c.shape, &mut sans, &mut mono);
        }
    }
    (sans, mono)
}

/// A glyph outline as PDF path operators, in 1000 units per em, with its bounds.
struct GlyphPen {
    ops: Content,
    lo: (f32, f32),
    hi: (f32, f32),
    /// The current point (quadratic curves are raised to cubic from it).
    at: (f32, f32),
    start: (f32, f32),
}

impl GlyphPen {
    fn see(&mut self, x: f32, y: f32) {
        self.lo = (self.lo.0.min(x), self.lo.1.min(y));
        self.hi = (self.hi.0.max(x), self.hi.1.max(y));
    }
}

impl OutlinePen for GlyphPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.see(x, y);
        self.ops.move_to(x, y);
        self.at = (x, y);
        self.start = (x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.see(x, y);
        self.ops.line_to(x, y);
        self.at = (x, y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        // The same curve as a cubic: control points 2/3 of the way to the quadratic one.
        let (x0, y0) = self.at;
        let c1 = (x0 + 2.0 / 3.0 * (cx - x0), y0 + 2.0 / 3.0 * (cy - y0));
        let c2 = (x + 2.0 / 3.0 * (cx - x), y + 2.0 / 3.0 * (cy - y));
        self.see(cx, cy);
        self.see(x, y);
        self.ops.cubic_to(c1.0, c1.1, c2.0, c2.1, x, y);
        self.at = (x, y);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.see(cx0, cy0);
        self.see(cx1, cy1);
        self.see(x, y);
        self.ops.cubic_to(cx0, cy0, cx1, cy1, x, y);
        self.at = (x, y);
    }
    fn close(&mut self) {
        self.ops.close_path();
        self.at = self.start;
    }
}

/// Write `face` as a Type 3 font with the glyphs for `used` (WinAnsi codes). False when the
/// face cannot be read; the caller then uses a standard font.
fn type3_font(pdf: &mut Pdf, id: Ref, face: &Face, used: &BTreeSet<u8>, next: &mut i32) -> bool {
    let Ok(font) = skrifa::FontRef::from_index(face.bytes.as_ref().as_ref(), face.index) else {
        return false;
    };
    let location = font.axes().location(face.coords.iter().copied());
    let size = Size::new(1000.0);
    let outlines = font.outline_glyphs();
    let charmap = font.charmap();
    let metrics = font.glyph_metrics(size, &location);
    let (Some(&first), Some(&last)) = (used.first(), used.last()) else {
        // No text in this face: still a valid (empty) font.
        pdf.type1_font(id)
            .base_font(Name(b"Helvetica"))
            .encoding_predefined(Name(b"WinAnsiEncoding"));
        return true;
    };
    let mut procs: Vec<(String, Ref)> = Vec::new();
    let mut widths = vec![0.0_f32; usize::from(last - first) + 1];
    let mut bbox = (0.0_f32, -250.0_f32, 1000.0_f32, 1000.0_f32);
    let mut cmap = UnicodeCmap::new(
        Name(b"Custom"),
        SystemInfo {
            registry: Str(b"Adobe"),
            ordering: Str(b"UCS"),
            supplement: 0,
        },
    );
    for &code in used {
        let ch = from_win_ansi(code);
        let Some(gid) = charmap.map(ch) else {
            continue;
        };
        let Some(glyph) = outlines.get(gid) else {
            continue;
        };
        let advance = metrics.advance_width(gid).unwrap_or(500.0);
        let mut pen = GlyphPen {
            ops: Content::new(),
            lo: (f32::INFINITY, f32::INFINITY),
            hi: (f32::NEG_INFINITY, f32::NEG_INFINITY),
            at: (0.0, 0.0),
            start: (0.0, 0.0),
        };
        if glyph
            .draw(DrawSettings::unhinted(size, &location), &mut pen)
            .is_err()
        {
            continue;
        }
        let (lo, hi) = if pen.lo.0.is_finite() {
            (pen.lo, pen.hi)
        } else {
            ((0.0, 0.0), (0.0, 0.0))
        };
        bbox = (
            bbox.0.min(lo.0),
            bbox.1.min(lo.1),
            bbox.2.max(hi.0),
            bbox.3.max(hi.1),
        );
        let mut glyph_ops = Content::new();
        glyph_ops.start_shape_glyph(advance, lo.0, lo.1, hi.0, hi.1);
        let mut data = glyph_ops.finish().to_vec();
        // Operators need a separator between the two parts.
        data.push(b'\n');
        data.extend_from_slice(&pen.ops.finish());
        data.push(b'\n');
        data.extend_from_slice(b"f\n");
        let proc_id = Ref::new(*next);
        *next += 1;
        pdf.stream(proc_id, &data);
        procs.push((format!("g{code}"), proc_id));
        if let Some(w) = widths.get_mut(usize::from(code - first)) {
            *w = advance;
        }
        cmap.pair(code, ch);
    }
    let cmap_id = Ref::new(*next);
    *next += 1;
    let cmap_data = cmap.finish();
    pdf.cmap(cmap_id, &cmap_data);
    let mut t3 = pdf.type3_font(id);
    t3.bbox(PdfRect::new(bbox.0, bbox.1, bbox.2, bbox.3))
        .matrix([0.001, 0.0, 0.0, 0.001, 0.0, 0.0])
        .first_char(first)
        .last_char(last)
        .widths(widths)
        .to_unicode(cmap_id);
    {
        let mut char_procs = t3.char_procs();
        for (name, r) in &procs {
            char_procs.pair(Name(name.as_bytes()), *r);
        }
    }
    {
        let mut enc = t3.encoding_custom();
        let mut diffs = enc.differences();
        for (name, _) in &procs {
            if let Some(code) = name.strip_prefix('g').and_then(|c| c.parse::<u8>().ok()) {
                diffs.consecutive(code, [Name(name.as_bytes())]);
            }
        }
    }
    t3.resources();
    true
}

/// The character a WinAnsi code stands for (the inverse of [`win_ansi`]).
fn from_win_ansi(code: u8) -> char {
    match code {
        0x80 => '€',
        0x82 => '‚',
        0x85 => '…',
        0x91 => '‘',
        0x92 => '’',
        0x93 => '“',
        0x94 => '”',
        0x95 => '•',
        0x96 => '–',
        0x97 => '—',
        0x99 => '™',
        c => char::from(c),
    }
}

/// Text in the standard fonts' WinAnsi encoding; characters it lacks become close
/// stand-ins or "?".
pub(crate) fn win_ansi(s: &str) -> Vec<u8> {
    s.chars()
        .map(|ch| match ch {
            ' '..='~' => ch as u8,
            '\u{a0}'..='\u{ff}' => ch as u32 as u8,
            '€' => 0x80,
            '‚' => 0x82,
            '…' => 0x85,
            '‘' => 0x91,
            '’' => 0x92,
            '“' => 0x93,
            '”' => 0x94,
            '•' => 0x95,
            '–' | '−' => 0x96,
            '—' => 0x97,
            '™' => 0x99,
            '→' | '≥' | '›' => b'>',
            '←' | '≤' | '‹' => b'<',
            '⟳' => b'R',
            '∫' => b'S',
            _ => b'?',
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_well_formed_pdf() {
        let shapes = vec![
            ClippedShape {
                clip_rect: Rect::EVERYTHING,
                transform_after_tessellation: Default::default(),
                shape: Shape::line_segment(
                    [Pos2::new(10.0, 10.0), Pos2::new(100.0, 100.0)],
                    egui::Stroke::new(1.0, Color32::BLACK),
                ),
            },
            ClippedShape {
                clip_rect: Rect::EVERYTHING,
                transform_after_tessellation: Default::default(),
                shape: Shape::circle_stroke(
                    Pos2::new(50.0, 50.0),
                    20.0,
                    egui::Stroke::new(1.0, Color32::BLACK),
                ),
            },
        ];
        let bytes = write(
            &[PdfPage {
                size: Vec2::new(595.0, 842.0),
                shapes,
            }],
            "Test (1)",
            &Faces::default(),
        );
        assert!(bytes.starts_with(b"%PDF-"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Helvetica") && text.contains("%%EOF"));
    }

    #[test]
    fn text_maps_to_win_ansi() {
        assert_eq!(win_ansi("A1 2.5 bar"), b"A1 2.5 bar".to_vec());
        assert_eq!(win_ansi("°"), vec![0xb0]);
        assert_eq!(win_ansi("≥1"), b">1".to_vec());
        assert_eq!(win_ansi("漢"), b"?".to_vec());
    }
}
