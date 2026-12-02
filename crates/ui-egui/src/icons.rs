//! FluidCraft's interface icons for the shared UI kit (original artwork, see ATTRIBUTION.md).
//!
//! The kit draws icons by name from an installed set. FluidCraft installs this small set of its
//! own: plain line drawings on a 64-unit grid in `currentColor` (the `line` role), plus the
//! names the kit itself asks for (close, chevrons, plus, zoom, copy, fit, home). SolidCraft's
//! icon artwork is not used: it is under SolidCraft's brand licence.

use solidcraft_ui_kit::icons::{self, IconData, IconSet};

/// A master: a 64 × 64 drawing of round-capped strokes in the line colour.
macro_rules! master {
    ($id:literal, $($d:literal),+ $(,)?) => {
        (
            $id,
            "flat",
            concat!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">"#,
                $(r#"<path d=""#, $d, r#"" fill="none" stroke="currentColor" stroke-width="5" stroke-linecap="round" stroke-linejoin="round"/>"#,)+
                "</svg>"
            ),
        )
    };
}

/// A master with a filled shape (play, stop) and optional strokes.
macro_rules! solid {
    ($id:literal, $fill:literal $(, $d:literal)* $(,)?) => {
        (
            $id,
            "flat",
            concat!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">"#,
                r#"<path d=""#, $fill, r#"" fill="currentColor"/>"#,
                $(r#"<path d=""#, $d, r#"" fill="none" stroke="currentColor" stroke-width="5" stroke-linecap="round" stroke-linejoin="round"/>"#,)*
                "</svg>"
            ),
        )
    };
}

const MASTERS: &[(&str, &str, &str)] = &[
    // Asked for by the kit itself.
    master!("close", "M18 18L46 46M46 18L18 46"),
    master!("plus", "M32 14L32 50M14 32L50 32"),
    master!("chevron", "M20 26L32 38L44 26"),
    master!("chevron_right", "M26 20L38 32L26 44"),
    master!("chevron_left", "M38 20L26 32L38 44"),
    master!("zoom", "M28 12A16 16 0 1 0 28.01 12M40 40L52 52"),
    master!("copy", "M22 22L50 22L50 52L22 52ZM14 42L14 12L42 12"),
    master!(
        "fit",
        "M12 24L12 12L24 12M40 12L52 12L52 24M52 40L52 52L40 52M24 52L12 52L12 40"
    ),
    master!(
        "home",
        "M10 32L32 12L54 32M18 26L18 52L46 52L46 26M28 52L28 38L36 38L36 52"
    ),
    // The application bar.
    master!(
        "new",
        "M16 8L38 8L50 20L50 56L16 56ZM38 8L38 20L50 20M33 30L33 46M25 38L41 38"
    ),
    master!(
        "open",
        "M8 18L8 52L50 52L56 28L18 28L8 52M8 18L22 18L28 24L46 24L46 28"
    ),
    master!(
        "save",
        "M12 12L44 12L52 20L52 52L12 52ZM20 12L20 24L40 24L40 12M20 52L20 36L44 36L44 52"
    ),
    master!(
        "undo",
        "M22 16L12 26L22 36M12 26L40 26A12 12 0 0 1 40 50L24 50"
    ),
    master!(
        "redo",
        "M42 16L52 26L42 36M52 26L24 26A12 12 0 0 0 24 50L40 50"
    ),
    master!(
        "help",
        "M32 8A24 24 0 1 0 32.01 8M24 25A8 8 0 1 1 34 33L32 36L32 39M32 47L32 47.5"
    ),
    master!(
        "settings",
        "M32 22A10 10 0 1 0 32.01 22M32 6L32 14M32 50L32 58M6 32L14 32M50 32L58 32M13.6 13.6L19.3 19.3M44.7 44.7L50.4 50.4M13.6 50.4L19.3 44.7M44.7 19.3L50.4 13.6"
    ),
    master!(
        "bug",
        "M22 26A10 12 0 0 1 42 26L42 42A10 12 0 0 1 22 42ZM32 26L32 52M22 34L12 30M42 34L52 30M22 44L12 48M42 44L52 48M26 18L22 10M38 18L42 10"
    ),
    // Simulation.
    solid!("start", "M20 12L52 32L20 52Z"),
    master!("pause", "M24 14L24 50M40 14L40 50"),
    solid!("step", "M14 14L40 32L14 50Z", "M48 14L48 50"),
    solid!("stop", "M16 16L48 16L48 48L16 48Z"),
    master!("reset", "M48 18A20 20 0 1 0 52 36M48 8L48 18L38 18"),
    // Editing.
    master!("rotate", "M50 30A18 18 0 1 1 40 15M40 6L40 16L50 16"),
    master!("line", "M12 52L12 30L52 30L52 12M8 52L16 52M48 12L56 12"),
    master!(
        "junction",
        "M8 32L56 32M32 32L32 56M32 32A5 5 0 1 0 32.01 32"
    ),
    master!(
        "tidy",
        "M10 50L10 32L54 32L54 14M6 18L14 10M18 22L26 14M38 54L46 46M50 54L58 46"
    ),
    master!(
        "delete",
        "M12 18L52 18M24 18L24 10L40 10L40 18M18 18L20 54L44 54L46 18M28 28L28 46M36 28L36 46"
    ),
    master!(
        "cut",
        "M20 44A8 8 0 1 0 20.01 44M44 44A8 8 0 1 0 44.01 44M24 38L46 8M40 38L18 8"
    ),
    master!(
        "paste",
        "M18 12L46 12L46 56L18 56ZM26 8L38 8L38 16L26 16ZM26 30L38 30M26 40L38 40"
    ),
    master!(
        "duplicate",
        "M10 10L36 10L36 36L10 36ZM28 28L54 28L54 54L28 54ZM41 35L41 47M35 41L47 41"
    ),
    master!(
        "print",
        "M18 26L18 8L46 8L46 26M12 26L52 26L52 46L12 46ZM18 38L46 38L46 56L18 56Z"
    ),
    master!("select_all", "M10 10L54 10L54 54L10 54ZM20 32L28 40L44 24"),
    // View.
    master!(
        "ports",
        "M12 32L24 32M40 32L52 32M30 32A6 6 0 1 0 30.01 32M14 18L14 12M18 12L18 18"
    ),
    master!(
        "paths",
        "M10 12L54 12M10 52L54 52M20 12L20 52M44 12L44 22M38 22L50 22L50 34L38 34ZM44 34L44 52"
    ),
    master!(
        "diagram",
        "M8 52L56 52M8 52L8 12M14 44L24 44L28 24L44 24L48 44L56 44"
    ),
    master!(
        "library",
        "M10 12L26 12L26 28L10 28ZM38 12L54 12L54 28L38 28ZM10 36L26 36L26 52L10 52ZM38 36L54 36L54 52L38 52Z"
    ),
    master!(
        "theme",
        "M32 10A22 22 0 1 0 32.01 10M32 10A22 22 0 0 1 32 54"
    ),
    // Supplies, for the examples menu: air (hollow triangle) and oil (filled).
    master!("air", "M32 8A24 24 0 1 0 32.01 8M32 18L44 40L20 40Z"),
    solid!("oil", "M32 18L44 40L20 40Z", "M32 8A24 24 0 1 0 32.01 8"),
    // Where the library is: docked at the side, floating, at the top.
    master!("dock_side", "M8 12L56 12L56 52L8 52ZM22 12L22 52"),
    master!("dock_right", "M8 12L56 12L56 52L8 52ZM42 12L42 52"),
    master!(
        "dock_float",
        "M8 12L56 12L56 52L8 52ZM18 22L38 22L38 44L18 44Z"
    ),
    master!("dock_top", "M8 12L56 12L56 52L8 52ZM8 24L56 24"),
    master!("dock_bottom", "M8 12L56 12L56 52L8 52ZM8 40L56 40"),
    // A window of its own: a second window stepping out of the first.
    master!(
        "dock_window",
        "M6 22L38 22L38 54L6 54ZM24 22L24 10L58 10L58 42L38 42M24 16L58 16"
    ),
    // A speech bubble: the Assistant.
    master!(
        "assistant",
        "M10 14L54 14L54 42L28 42L16 52L18 42L10 42Z",
        "M20 24L44 24M20 32L36 32"
    ),
    master!(
        "examples",
        "M14 10L50 10L50 54L14 54ZM22 20L42 20M22 30L42 30M22 40L34 40"
    ),
];

/// The roles: `line` is `currentColor`; `active-3` is the kit's accent stroke.
const ROLE_NAMES: &[&str] = &["line", "active-3", "guide"];
const ROLE_SOURCE_HEX: &[&str] = &["#2b3440", "#1f6fd1", "#8a96a3"];
const LIGHT: &[[u8; 3]] = &[[0x2b, 0x34, 0x40], [0x1f, 0x6f, 0xd1], [0x8a, 0x96, 0xa3]];
const DARK: &[[u8; 3]] = &[[0xdb, 0xe2, 0xea], [0x6a, 0xa8, 0xff], [0x7d, 0x88, 0x94]];

pub const DATA: IconData = IconData {
    role_names: ROLE_NAMES,
    role_source_hex: ROLE_SOURCE_HEX,
    palette: [LIGHT, DARK],
    accent_names: &[],
    accents: &[],
    accent_variants: &[],
    masters: MASTERS,
    // Names the UI kit asks for itself: the app bar's report button draws "bug_report".
    aliases: &[("bug_report", "bug", "")],
    icon_accents: &[],
    danger_accent: "",
};

pub static SET: IconSet = IconSet::new(DATA);

/// FluidCraft has artwork for `name` (a master, or an alias of one): anything else draws the
/// kit's placeholder.
#[cfg(test)]
pub fn has(name: &str) -> bool {
    let target = DATA
        .aliases
        .iter()
        .find(|(alias, _, _)| *alias == name)
        .map_or(name, |(_, master, _)| *master);
    MASTERS.iter().any(|(id, _, _)| *id == target)
}

/// Make FluidCraft's icons the kit's set, once per process.
pub fn install() {
    icons::install(&SET);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_master_parses_and_ids_are_unique() {
        let mut ids: Vec<&str> = MASTERS.iter().map(|(id, _, _)| *id).collect();
        for (id, _, src) in MASTERS {
            assert!(SET.parse(src).is_ok(), "{id}: {:?}", SET.parse(src).err());
        }
        ids.sort_unstable();
        let n = ids.len();
        ids.dedup();
        assert_eq!(ids.len(), n, "duplicate icon ids");
    }

    #[test]
    fn the_icons_the_kit_draws_by_name_resolve() {
        // The report-a-bug button (app bar) and the rotate buttons (properties).
        for name in ["bug_report", "rotate", "help", "settings", "assistant"] {
            assert!(has(name), "{name} has no master");
        }
    }
}
