//! Where the component library is: a docked side panel, a floating window over the sheet, or
//! the top (the default): a Library tab in the ribbon with one button per category, each opening a gallery
//! of that category's components.

use egui::{Id, Pos2, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use fluidcraft_model::Medium;
use serde::{Deserialize, Serialize};
use solidcraft_theme::Tokens;
use solidcraft_ui_kit as kit;

use crate::{FluidApp, Theme, symbols};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LibraryPlace {
    /// Docked at the left of the sheet.
    Side,
    /// A window over the sheet, moved and sized at will.
    Floating,
    /// A Library tab in the ribbon, between Circuit and Simulate.
    #[default]
    Top,
}

impl LibraryPlace {
    pub fn label(self) -> &'static str {
        match self {
            LibraryPlace::Side => "Side panel",
            LibraryPlace::Floating => "Floating",
            LibraryPlace::Top => "Top",
        }
    }
}

/// The open category gallery: which category, under which button, opened this frame.
#[derive(Clone, Debug)]
pub struct Gallery {
    pub category: &'static str,
    pub anchor: Rect,
    pub fresh: bool,
}

/// Width of one category button in the top strip.
const CATEGORY_WIDTH: f32 = 84.0;
/// Width of one component in a gallery.
const TILE_WIDTH: f32 = 260.0;

impl FluidApp {
    /// Put the library somewhere else.
    pub(crate) fn set_library_place(&mut self, place: LibraryPlace) {
        self.library_place = place;
        self.show_library = true;
        self.library_gallery = None;
        if place == LibraryPlace::Top {
            self.ribbon_tab = crate::chrome::Tab::Library;
        } else if self.ribbon_tab == crate::chrome::Tab::Library {
            self.ribbon_tab = crate::chrome::Tab::Circuit;
        }
    }

    /// The library's categories for the current medium, in order.
    fn library_categories(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = Vec::new();
        for e in crate::panels::library_view(self.library_medium, self.library_electrical, "") {
            if !out.contains(&e.category) {
                out.push(e.category);
            }
        }
        out
    }

    /// The Library tab's row: the medium switch, then a button per category.
    pub(crate) fn library_strip(&mut self, ui: &mut Ui, row: Rect, theme: &Theme) {
        let t = Tokens::get();
        let mut child =
            ui.new_child(UiBuilder::new().max_rect(row.shrink2(vec2(t.space_6, t.space_4))));
        let hydraulic = self.library_medium == Medium::Hydraulic;
        egui::ScrollArea::horizontal()
            .id_salt("library_strip")
            .show(&mut child, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(104.0);
                        for m in [Medium::Pneumatic, Medium::Hydraulic] {
                            if ui
                                .selectable_label(
                                    !self.library_electrical && self.library_medium == m,
                                    m.label(),
                                )
                                .clicked()
                            {
                                self.library_medium = m;
                                self.library_electrical = false;
                                self.library_gallery = None;
                            }
                        }
                        if ui
                            .selectable_label(self.library_electrical, "Electrical")
                            .on_hover_text("24 V and analog parts, the same for air and oil")
                            .clicked()
                        {
                            self.library_electrical = true;
                            self.library_gallery = None;
                        }
                        ui.label(egui::RichText::new("Library").small().color(t.text_dim));
                    });
                    ui.separator();
                    for category in self.library_categories() {
                        self.category_button(ui, category, hydraulic, theme);
                    }
                });
            });
    }

    fn category_button(
        &mut self,
        ui: &mut Ui,
        category: &'static str,
        hydraulic: bool,
        theme: &Theme,
    ) {
        let t = Tokens::get();
        let height = ui.available_height().clamp(60.0, 80.0);
        let (rect, response) = ui.allocate_exact_size(vec2(CATEGORY_WIDTH, height), Sense::click());
        let open = self
            .library_gallery
            .as_ref()
            .is_some_and(|g| g.category == category);
        let painter = ui.painter_at(rect);
        if open {
            painter.rect_filled(rect, t.radius_sm, t.accent_soft);
        } else if response.hovered() {
            painter.rect_filled(rect, t.radius_sm, t.hover);
        }
        let first = crate::panels::library_view(self.library_medium, self.library_electrical, "")
            .into_iter()
            .find(|e| e.category == category);
        if let Some(e) = &first {
            let icon =
                Rect::from_min_size(rect.min + vec2(8.0, 2.0), vec2(rect.width() - 16.0, 36.0));
            symbols::preview(&painter, icon, &e.kind, theme.symbol, hydraulic);
        }
        let label = painter.layout(
            category.to_string(),
            egui::FontId::proportional(t.font_small),
            t.text,
            rect.width() - 6.0,
        );
        let at = pos2(rect.center().x - label.size().x / 2.0, rect.top() + 40.0);
        painter.galley(at, label, t.text);
        kit::ribbon::dropdown_arrow(
            &painter,
            pos2(rect.center().x, rect.bottom() - 6.0),
            t.text_dim,
        );
        let response = response.on_hover_text(format!("{category}: pick a component"));
        if response.clicked() {
            self.library_gallery = if open {
                None
            } else {
                Some(Gallery {
                    category,
                    anchor: rect,
                    fresh: true,
                })
            };
        }
    }

    /// The open category's gallery, over everything.
    pub(crate) fn library_gallery_popup(&mut self, ctx: &egui::Context, theme: &Theme) {
        let Some(gallery) = self.library_gallery.clone() else {
            return;
        };
        if self.library_place != LibraryPlace::Top || self.sim.is_some() {
            self.library_gallery = None;
            return;
        }
        let entries: Vec<_> =
            crate::panels::library_view(self.library_medium, self.library_electrical, "")
                .into_iter()
                .filter(|e| e.category == gallery.category)
                .collect();
        let hydraulic = self.library_medium == Medium::Hydraulic;
        let columns = if entries.len() > 8 { 2 } else { 1 };
        let mut picked = false;
        let screen = ctx.content_rect();
        let width = columns as f32 * (TILE_WIDTH + 6.0) + 16.0;
        let x = gallery
            .anchor
            .left()
            .min(screen.right() - width)
            .max(screen.left());
        let shown = kit::Container::new(ctx, kit::Surface::Popup)
            .area(gallery_id())
            .fixed_pos(Pos2::new(x, gallery.anchor.bottom() + 2.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                kit::Container::popup_frame(&ctx.global_style()).show(ui, |ui| {
                    ui.set_min_width(width - 16.0);
                    ui.label(egui::RichText::new(gallery.category).strong());
                    egui::ScrollArea::vertical()
                        .max_height(
                            (screen.height() - gallery.anchor.bottom() - 40.0).clamp(160.0, 520.0),
                        )
                        .show(ui, |ui| {
                            egui::Grid::new("library_gallery")
                                .num_columns(columns)
                                .spacing(vec2(6.0, 2.0))
                                .show(ui, |ui| {
                                    for (i, entry) in entries.iter().enumerate() {
                                        picked |= self
                                            .library_tile(ui, entry, TILE_WIDTH, hydraulic, theme);
                                        if (i + 1) % columns == 0 {
                                            ui.end_row();
                                        }
                                    }
                                });
                        });
                })
            });
        if let Some(g) = &mut self.library_gallery {
            g.fresh = false;
        }
        let outside = !gallery.fresh
            && ctx.input(|i| i.pointer.any_click())
            && !shown.response.contains_pointer()
            && !ctx
                .pointer_hover_pos()
                .is_some_and(|p| gallery.anchor.contains(p));
        if picked || outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.library_gallery = None;
        }
    }

    /// The library as a window over the sheet.
    pub(crate) fn floating_library(&mut self, ctx: &egui::Context, theme: &Theme) {
        if self.library_place != LibraryPlace::Floating || !self.show_library {
            return;
        }
        let mut open = true;
        kit::Container::new(ctx, kit::Surface::Panel)
            .window("Library")
            .id(floating_id())
            .default_pos([240.0, 170.0])
            .default_size([270.0, 560.0])
            .resizable(true)
            .collapsible(true)
            .open(&mut open)
            .show(ctx, |ui| self.library(ui, theme));
        if !open {
            self.show_library = false;
        }
    }
}

/// The gallery's and the floating window's ids.
fn gallery_id() -> Id {
    Id::unique("fluidcraft_library_gallery")
}

fn floating_id() -> Id {
    Id::unique("fluidcraft_floating_library")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_the_library_switches_the_ribbon_tab() {
        let mut app = FluidApp::new();
        // The library starts as a ribbon tab: Circuit, Library, Simulate, View.
        assert_eq!(app.library_place, LibraryPlace::Top);
        assert_eq!(
            app.ribbon_tabs(),
            [
                crate::chrome::Tab::Circuit,
                crate::chrome::Tab::Library,
                crate::chrome::Tab::Simulate,
                crate::chrome::Tab::View
            ]
        );
        app.set_library_place(LibraryPlace::Top);
        assert_eq!(app.ribbon_tab, crate::chrome::Tab::Library);
        assert!(app.library_categories().len() > 5);
        app.set_library_place(LibraryPlace::Floating);
        assert_eq!(app.ribbon_tab, crate::chrome::Tab::Circuit);
        assert!(app.show_library);
    }
}
