//! A small Markdown view for the Assistant's answers: headings, paragraphs, bullet and numbered
//! lists, fenced code blocks, and inline `code`, **bold** and *italic*. Anything else shows as
//! plain text. Bounded: very long answers are cut by the conversation before they get here.

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId, RichText, Ui};
use solidcraft_theme::Tokens;

/// One block of an answer.
#[derive(Debug, PartialEq)]
enum Block<'a> {
    Heading(usize, &'a str),
    Paragraph(String),
    Item { marker: String, text: &'a str },
    Code(String),
    Rule,
}

fn blocks(text: &str) -> Vec<Block<'_>> {
    let mut out = Vec::new();
    let mut paragraph = String::new();
    let mut code: Option<String> = None;
    let flush = |p: &mut String, out: &mut Vec<Block<'_>>| {
        if !p.trim().is_empty() {
            out.push(Block::Paragraph(p.trim().to_string()));
        }
        p.clear();
    };
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            match code.take() {
                Some(c) => out.push(Block::Code(c.trim_end().to_string())),
                None => {
                    flush(&mut paragraph, &mut out);
                    code = Some(String::new());
                }
            }
            continue;
        }
        if let Some(c) = &mut code {
            c.push_str(line);
            c.push('\n');
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut paragraph, &mut out);
            continue;
        }
        let hashes = trimmed.chars().take_while(|c| *c == '#').count();
        if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
            flush(&mut paragraph, &mut out);
            out.push(Block::Heading(hashes, trimmed[hashes..].trim()));
            continue;
        }
        if matches!(trimmed, "---" | "***" | "___") {
            flush(&mut paragraph, &mut out);
            out.push(Block::Rule);
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            flush(&mut paragraph, &mut out);
            out.push(Block::Item {
                marker: "•".into(),
                text: rest,
            });
            continue;
        }
        let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && digits < 4 && trimmed[digits..].starts_with(". ") {
            flush(&mut paragraph, &mut out);
            out.push(Block::Item {
                marker: format!("{}.", &trimmed[..digits]),
                text: &trimmed[digits + 2..],
            });
            continue;
        }
        if !paragraph.is_empty() {
            paragraph.push(' ');
        }
        paragraph.push_str(trimmed);
    }
    if let Some(c) = code {
        out.push(Block::Code(c.trim_end().to_string()));
    }
    flush(&mut paragraph, &mut out);
    out
}

/// A line with inline `code`, **bold** and *italic* as a layout job.
fn inline(text: &str, size: f32, ink: Color32, code_bg: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut rest = text;
    let (mut bold, mut italic) = (false, false);
    let push = |job: &mut LayoutJob, s: &str, bold: bool, italic: bool, code: bool| {
        if s.is_empty() {
            return;
        }
        let font = if code {
            FontId::monospace(size * 0.92)
        } else if bold {
            solidcraft_ui_kit::type_face::semibold(size)
        } else {
            FontId::proportional(size)
        };
        job.append(
            s,
            0.0,
            TextFormat {
                font_id: font,
                color: ink,
                italics: italic,
                background: if code { code_bg } else { Color32::TRANSPARENT },
                ..Default::default()
            },
        );
    };
    while !rest.is_empty() {
        let next = rest.find(['`', '*']).unwrap_or(rest.len());
        push(&mut job, &rest[..next], bold, italic, false);
        rest = &rest[next..];
        if let Some(after) = rest.strip_prefix('`') {
            match after.find('`') {
                Some(end) => {
                    push(&mut job, &after[..end], bold, italic, true);
                    rest = &after[end + 1..];
                }
                None => {
                    push(&mut job, rest, bold, italic, false);
                    rest = "";
                }
            }
        } else if let Some(after) = rest.strip_prefix("**") {
            bold = !bold;
            rest = after;
        } else if let Some(after) = rest.strip_prefix('*') {
            italic = !italic;
            rest = after;
        }
    }
    job
}

/// Show `text` as Markdown.
pub fn show(ui: &mut Ui, text: &str) {
    let t = Tokens::get();
    let size = t.font_body;
    for block in blocks(text) {
        match block {
            Block::Heading(level, h) => {
                let s = if level <= 2 {
                    t.font_heading
                } else {
                    t.font_label
                };
                ui.label(
                    RichText::new(h)
                        .font(solidcraft_ui_kit::type_face::semibold(s))
                        .color(t.text),
                );
            }
            Block::Paragraph(p) => {
                ui.add(egui::Label::new(inline(&p, size, t.text, t.panel_header)).wrap());
            }
            Block::Item { marker, text } => {
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(marker).color(t.text_dim));
                    ui.add(egui::Label::new(inline(text, size, t.text, t.panel_header)).wrap());
                });
            }
            Block::Code(code) => {
                egui::Frame::new()
                    .fill(t.panel_header)
                    .corner_radius(t.radius_sm)
                    .inner_margin(egui::Margin::same(t.space_4 as i8))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(code).monospace().color(t.text)).wrap(),
                        );
                    });
            }
            Block::Rule => {
                ui.separator();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_recognised() {
        let b = blocks(
            "# Title\nSome *text*\nwrapped.\n\n- one\n2. two\n```\nlet x = 1;\n```\n---\nend",
        );
        assert_eq!(b[0], Block::Heading(1, "Title"));
        assert_eq!(b[1], Block::Paragraph("Some *text* wrapped.".into()));
        assert_eq!(
            b[2],
            Block::Item {
                marker: "•".into(),
                text: "one"
            }
        );
        assert_eq!(
            b[3],
            Block::Item {
                marker: "2.".into(),
                text: "two"
            }
        );
        assert_eq!(b[4], Block::Code("let x = 1;".into()));
        assert_eq!(b[5], Block::Rule);
        assert_eq!(b[6], Block::Paragraph("end".into()));
    }

    #[test]
    fn inline_marks_split_the_text_and_never_panic() {
        let job = inline("a **b** `c` *d* e", 12.0, Color32::WHITE, Color32::BLACK);
        assert_eq!(job.text, "a b c d e");
        for odd in ["**", "`", "*", "`unclosed", "***x***", "é`ü`ö"] {
            let _ = inline(odd, 12.0, Color32::WHITE, Color32::BLACK);
        }
        let _ = blocks("```\nnever closed");
    }
}
