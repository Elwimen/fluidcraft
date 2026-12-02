//! Preferences the hosts keep between sessions (eframe storage: a file on the desktop,
//! localStorage in the browser). Stored as JSON; anything unreadable is ignored.

use serde::{Deserialize, Serialize};

use crate::FluidApp;

/// The storage key the hosts save [`FluidApp::preferences`] under.
pub const PREFS_KEY: &str = "fluidcraft.preferences";

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Prefs {
    /// `None`: follow the system theme.
    dark: Option<bool>,
    show_library: Option<bool>,
    show_diagram: Option<bool>,
    show_port_numbers: Option<bool>,
    show_current_paths: Option<bool>,
    sim_speed: Option<f64>,
    agent_control: Option<bool>,
    /// The Assistant's model endpoints (their keys are in the system keychain, not here).
    endpoints: Option<Vec<fluidcraft_agent::assistant::Endpoint>>,
    library_place: Option<crate::library_place::LibraryPlace>,
    library_collapsed: Option<Vec<String>>,
    properties_place: Option<crate::properties_place::PropertiesPlace>,
    diagram_place: Option<crate::diagram::DiagramPlace>,
}

/// Longest preferences text accepted; anything larger is not ours.
const MAX_PREFS: usize = 64 * 1024;

impl FluidApp {
    /// The preferences as JSON, for the host to store.
    pub fn preferences(&self) -> String {
        let p = Prefs {
            dark: self.theme_chosen.then_some(self.dark),
            show_library: Some(self.show_library),
            show_diagram: Some(self.show_diagram),
            show_port_numbers: Some(self.show_port_numbers),
            show_current_paths: Some(self.show_current_paths),
            sim_speed: Some(self.sim_speed),
            agent_control: Some(self.agent_control),
            endpoints: Some(self.assistant.endpoints.clone()),
            library_place: Some(self.library_place),
            library_collapsed: Some(self.library_collapsed.iter().cloned().collect()),
            properties_place: Some(self.properties_place),
            diagram_place: Some(self.diagram_place),
        };
        serde_json::to_string(&p).unwrap_or_default()
    }

    /// Apply stored preferences. Unknown, malformed or out-of-range values are ignored.
    pub fn apply_preferences(&mut self, text: &str) {
        if text.len() > MAX_PREFS {
            return;
        }
        let Ok(p) = serde_json::from_str::<Prefs>(text) else {
            return;
        };
        if let Some(dark) = p.dark {
            self.dark = dark;
            self.theme_chosen = true;
            self.theme_changed = true;
        }
        if let Some(v) = p.show_library {
            self.show_library = v;
        }
        if let Some(v) = p.show_diagram {
            self.show_diagram = v;
        }
        if let Some(v) = p.show_port_numbers {
            self.show_port_numbers = v;
        }
        if let Some(v) = p.show_current_paths {
            self.show_current_paths = v;
        }
        if let Some(v) = p.agent_control {
            self.agent_control = v;
        }
        if let Some(place) = p.library_place {
            // Only where it is: whether it is shown is its own preference.
            self.library_place = place;
            if place == crate::library_place::LibraryPlace::Top {
                self.ribbon_tab = crate::chrome::Tab::Library;
            }
        }
        if let Some(place) = p.properties_place {
            self.properties_place = place;
        }
        if let Some(place) = p.diagram_place {
            self.diagram_place = place;
        }
        if let Some(list) = p.library_collapsed {
            self.library_collapsed = list
                .into_iter()
                .filter(|k| !k.is_empty() && k.len() <= crate::panels::MAX_CATEGORY_KEY)
                .take(crate::panels::MAX_COLLAPSED)
                .collect();
        }
        if let Some(list) = p.endpoints {
            self.assistant.endpoints = list
                .into_iter()
                .filter(|e| e.validate().is_ok() && !e.id.is_empty() && e.id.len() <= 64)
                .take(crate::assistant::MAX_ENDPOINTS)
                .collect();
        }
        if let Some(v) = p.sim_speed
            && v.is_finite()
        {
            self.sim_speed = v.clamp(0.02, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_round_trip_and_hostile_text_is_ignored() {
        let mut a = FluidApp::new();
        a.show_library = false;
        a.library_place = crate::library_place::LibraryPlace::Floating;
        a.sim_speed = 0.25;
        a.library_collapsed.insert("pneumatic/Valves".into());
        a.properties_place = crate::properties_place::PropertiesPlace::Floating;
        a.dark = true;
        a.theme_chosen = true;
        let text = a.preferences();
        let mut b = FluidApp::new();
        b.apply_preferences(&text);
        assert!(!b.show_library && b.dark && b.theme_chosen);
        assert_eq!(
            b.library_place,
            crate::library_place::LibraryPlace::Floating
        );
        assert_eq!(b.sim_speed, 0.25);
        assert!(b.library_collapsed.contains("pneumatic/Valves"));
        assert_eq!(
            b.properties_place,
            crate::properties_place::PropertiesPlace::Floating
        );

        let mut top = FluidApp::new();
        top.set_library_place(crate::library_place::LibraryPlace::Top);
        let mut d = FluidApp::new();
        d.apply_preferences(&top.preferences());
        assert_eq!(d.ribbon_tab, crate::chrome::Tab::Library);

        let mut c = FluidApp::new();
        for bad in [
            "not json",
            r#"{"sim_speed": 1e308, "dark": "yes"}"#,
            r#"{"sim_speed": -5}"#,
        ] {
            c.apply_preferences(bad);
        }
        assert!(c.sim_speed > 0.0 && c.sim_speed <= 1.0);
        c.apply_preferences(&"x".repeat(MAX_PREFS + 1));
        // An unchosen theme keeps following the system.
        assert!(!FluidApp::new().theme_chosen);
    }
}
