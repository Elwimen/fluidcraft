//! Tool windows of their own (the state diagram, the Assistant): an OS window that wears the
//! main window's decoration. With the integrated title bar it gets the same bar: FluidCraft's
//! mark and name, its title in the middle, the drag area (double-click maximizes) and the
//! caption buttons, plus the edge resize zones; otherwise the OS frame, like the main window.
//! Where the platform has no windows of its own (the browser), it is a window over the page.

use egui::{Align2, Id, Margin, Ui, ViewportBuilder, ViewportId, pos2};
use solidcraft_theme::Tokens;
use solidcraft_ui_kit::{self as kit, app_bar, window_chrome::WindowAction};

/// One tool window: how it is keyed, titled and sized.
pub(crate) struct ToolWindow {
    pub key: &'static str,
    pub title: &'static str,
    pub size: [f32; 2],
    pub min_size: [f32; 2],
}

impl ToolWindow {
    /// Show it with `contents` (on the panel colour, with the panels' margin). `integrated`:
    /// the main window draws its own title bar, so this one does too. False once the user has
    /// closed it.
    pub(crate) fn show(
        &self,
        ctx: &egui::Context,
        integrated: bool,
        mut contents: impl FnMut(&mut Ui),
    ) -> bool {
        let mut open = true;
        if ctx.embed_viewports() {
            // No windows of our own here: a window over the page instead.
            kit::Container::new(ctx, kit::Surface::Panel)
                .window(self.title)
                .id(Id::unique(self.key))
                .default_size(self.size)
                .resizable(true)
                .collapsible(true)
                .open(&mut open)
                .show(ctx, |ui| contents(ui));
            return open;
        }
        let builder = ViewportBuilder::default()
            .with_title(format!("{} - FluidCraft", self.title))
            .with_app_id("fluidcraft")
            .with_inner_size(self.size)
            .with_min_inner_size(self.min_size)
            .with_decorations(!integrated);
        ctx.show_viewport_immediate(ViewportId::from_hash_of(self.key), builder, |ui, _| {
            if ui.input(|i| i.viewport().close_requested()) {
                open = false;
            }
            if integrated {
                match title_bar(ui, self.title) {
                    Some(WindowAction::Close) => open = false,
                    Some(other) => other.send(ui.ctx()),
                    None => {}
                }
            }
            let t = Tokens::get();
            let frame = egui::Frame::new()
                .fill(t.panel)
                .inner_margin(Margin::same(t.space_8 as i8));
            egui::CentralPanel::default()
                .frame(frame)
                .show(ui, |ui| contents(ui));
            if integrated {
                kit::window_chrome::resize_zones(ui);
            }
        });
        open
    }
}

/// The bar across the top: as the main window's, with `title` where it shows the document.
fn title_bar(ui: &mut Ui, title: &str) -> Option<WindowAction> {
    let ctx = ui.ctx().clone();
    let container = kit::Container::new(&ctx, kit::Surface::ApplicationBar);
    let panel = container
        .edge("tool_window_bar", kit::Edge::Top)
        .exact_size(app_bar::HEIGHT)
        .resizable(false);
    let t = Tokens::get();
    let frame = container.frame(&ctx, t.app_bar, kit::frame::Side::Left);
    container
        .show_edge(ui, panel, frame, |ui| {
            let bar = ui.max_rect();
            let chrome = kit::window_chrome::TitleBar {
                traffic_lights: false,
                caption_buttons: true,
            };
            chrome.show(ui, bar, |ui, content| {
                let painter = ui.painter();
                crate::chrome::mark(painter, pos2(content.left() + 20.0, content.center().y));
                painter.text(
                    pos2(content.left() + 36.0, content.center().y),
                    Align2::LEFT_CENTER,
                    "FluidCraft",
                    kit::type_face::semibold(t.font_heading),
                    t.app_bar_text,
                );
                painter.text(
                    content.center(),
                    Align2::CENTER_CENTER,
                    title,
                    egui::FontId::proportional(t.font_label),
                    t.text_dim,
                );
            })
        })
        .inner
}
