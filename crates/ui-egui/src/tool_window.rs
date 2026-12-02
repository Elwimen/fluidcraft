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
        let mut in_use = false;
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
            debug_log_input(ui, self.title);
            in_use = ui.input(|i| i.pointer.has_pointer() || i.focused || i.pointer.any_down());
            if integrated {
                let action = title_bar(ui, self.title);
                if let Some(a) = action
                    && debug_windows()
                {
                    eprintln!("[{}] caption button: {}", self.title, a.name());
                }
                match action {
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
                claim_press_taken_by_os(ui.ctx());
            }
        });
        // This window runs inside the main window's frame: while it is in use keep that one
        // drawing, or a press here waits for its next repaint, and a resize or move handed to
        // the OS after the button is up is refused (Wayland).
        if in_use {
            ctx.request_repaint();
        }
        open
    }
}

/// Where the kit notes a press it handed to the OS for a window move or resize
/// (`window_chrome::hand_press_to_os`), for `release_press_taken_by_os` to release on the next
/// frame. The kit keeps the id private; `the_kit_press_marker_is_where_we_look` checks it.
fn kit_press_marker() -> Id {
    Id::unique("titlebar-press-taken-by-os")
}

/// Our note of such a press: the window it was in, and where.
fn press_marker() -> Id {
    Id::unique("fluidcraft-tool-window-press-taken-by-os")
}

/// After a tool window's frame: a press it handed to the OS (moving or resizing it) is that
/// window's to release. The OS keeps the button's release, so egui would think it still held
/// and the next press would only end that drag: moves and resizes worked every other time.
/// The main window's raw-input hook releases presses, but eframe calls it for the main
/// window only, where it would release this one in the wrong window.
fn claim_press_taken_by_os(ctx: &egui::Context) {
    let window = ctx.viewport_id();
    ctx.data_mut(|d| {
        if let Some(pos) = d.remove_temp::<egui::Pos2>(kit_press_marker()) {
            d.insert_temp(press_marker(), (window, pos));
        }
    });
}

/// Releases a press handed to the OS in a tool window, at the start of that window's next
/// frame, as `window_chrome::release_press_taken_by_os` does for the main window.
pub(crate) struct ReleaseAfterOsGrab;

impl egui::Plugin for ReleaseAfterOsGrab {
    fn debug_name(&self) -> &'static str {
        "fluidcraft::ReleaseAfterOsGrab"
    }

    fn input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let ours = ctx.data_mut(|d| {
            let noted = d.get_temp::<(ViewportId, egui::Pos2)>(press_marker());
            match noted {
                Some((window, pos)) if window == input.viewport_id => {
                    d.remove_temp::<(ViewportId, egui::Pos2)>(press_marker());
                    Some(pos)
                }
                _ => None,
            }
        });
        if let Some(pos) = ours {
            let release = egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: ctx.input(|i| i.modifiers),
            };
            input.events.insert(0, release);
        }
    }
}

/// `FC_DEBUG_WINDOWS` is set: tool windows log their pointer presses and caption buttons to
/// stderr, to see where a move, resize or maximize gets lost.
fn debug_windows() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("FC_DEBUG_WINDOWS").is_some())
}

fn debug_log_input(ui: &Ui, title: &str) {
    if !debug_windows() {
        return;
    }
    // Copy out under the input lock, print after it: calling back into the context while
    // `input` holds its lock deadlocks (egui's lock is not re-entrant).
    let (presses, size, maximized) = ui.input(|i| {
        let presses: Vec<(egui::Pos2, bool)> = i
            .events
            .iter()
            .filter_map(|e| match e {
                egui::Event::PointerButton { pos, pressed, .. } => Some((*pos, *pressed)),
                _ => None,
            })
            .collect();
        (presses, i.content_rect().size(), i.viewport().maximized)
    });
    if presses.is_empty() {
        return;
    }
    let frame = ui.ctx().cumulative_frame_nr();
    for (pos, pressed) in presses {
        eprintln!(
            "[{title}] frame {frame} {} at {pos:?} in {size:?}, maximized {maximized:?}",
            if pressed { "press" } else { "release" },
        );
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

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(ctx: &egui::Context, input: egui::RawInput, f: impl FnMut(&mut Ui)) {
        let mut out = ctx.run_ui(input, f);
        out.textures_delta.clear();
    }

    /// The kit still notes a press it hands to the OS where `claim_press_taken_by_os` looks.
    #[test]
    fn the_kit_press_marker_is_where_we_look() {
        let ctx = egui::Context::default();
        let at = egui::pos2(40.0, 10.0);
        let input = || egui::RawInput {
            events: vec![egui::Event::PointerMoved(at)],
            ..Default::default()
        };
        pass(&ctx, input(), |_| {});
        pass(&ctx, input(), |ui| {
            kit::window_chrome::hand_press_to_os(ui.ctx(), egui::ViewportCommand::StartDrag);
        });
        assert_eq!(
            ctx.data(|d| d.get_temp::<egui::Pos2>(kit_press_marker())),
            Some(at)
        );
    }

    /// A claimed press is released in its own window's next input, not in another's.
    #[test]
    fn a_claimed_press_is_released_in_its_own_window_only() {
        let ctx = egui::Context::default();
        let tool = ViewportId::from_hash_of("tool");
        let at = egui::pos2(5.0, 6.0);
        ctx.data_mut(|d| d.insert_temp(press_marker(), (tool, at)));
        let mut hook = ReleaseAfterOsGrab;
        let mut main = egui::RawInput::default();
        egui::Plugin::input_hook(&mut hook, &ctx, &mut main);
        assert!(main.events.is_empty(), "not the main window's press");
        let mut input = egui::RawInput {
            viewport_id: tool,
            ..Default::default()
        };
        egui::Plugin::input_hook(&mut hook, &ctx, &mut input);
        assert!(matches!(
            input.events.first(),
            Some(egui::Event::PointerButton { pressed: false, pos, .. }) if *pos == at
        ));
        let mut again = egui::RawInput {
            viewport_id: tool,
            ..Default::default()
        };
        egui::Plugin::input_hook(&mut hook, &ctx, &mut again);
        assert!(again.events.is_empty(), "released once");
    }
}
