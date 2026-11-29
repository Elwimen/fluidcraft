//! Where the properties panel is: docked at the right or the left of the sheet, or a
//! floating window over it.

use serde::{Deserialize, Serialize};
use solidcraft_ui_kit as kit;

use crate::FluidApp;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PropertiesPlace {
    /// Docked at the right of the sheet.
    #[default]
    Right,
    /// Docked at the left (beside the library when that is docked too).
    Left,
    /// A window over the sheet, moved and sized at will.
    Floating,
}

impl PropertiesPlace {
    pub const ALL: [PropertiesPlace; 3] = [
        PropertiesPlace::Right,
        PropertiesPlace::Left,
        PropertiesPlace::Floating,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PropertiesPlace::Right => "Right",
            PropertiesPlace::Left => "Left",
            PropertiesPlace::Floating => "Floating",
        }
    }

    /// The command id of the View menu item and ribbon button.
    pub fn action(self) -> &'static str {
        match self {
            PropertiesPlace::Right => "properties_right",
            PropertiesPlace::Left => "properties_left",
            PropertiesPlace::Floating => "properties_floating",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            PropertiesPlace::Right => "dock_right",
            PropertiesPlace::Left => "dock_side",
            PropertiesPlace::Floating => "dock_float",
        }
    }

    pub fn from_action(action: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.action() == action)
    }
}

impl FluidApp {
    /// The properties panel as a window over the sheet.
    pub(crate) fn floating_properties(&mut self, ctx: &egui::Context) {
        if self.properties_place != PropertiesPlace::Floating {
            return;
        }
        let mut open = true;
        kit::Container::new(ctx, kit::Surface::Panel)
            .window("Properties")
            .id(egui::Id::unique("fluidcraft_floating_properties"))
            .default_pos([ctx.content_rect().right() - 330.0, 170.0])
            .default_size([300.0, 520.0])
            .resizable(true)
            .collapsible(true)
            .open(&mut open)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| self.properties(ui));
            });
        if !open {
            // Closing the window docks it back rather than losing it.
            self.properties_place = PropertiesPlace::Right;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn actions_round_trip() {
        for p in PropertiesPlace::ALL {
            assert_eq!(PropertiesPlace::from_action(p.action()), Some(p));
        }
        assert_eq!(PropertiesPlace::from_action("library_side"), None);
    }
}
