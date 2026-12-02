//! Built-in example circuits (original FluidCraft content). They are ordinary circuit files
//! in the repository's `examples/` folder (`pneumatics/`, `hydraulics/`, `control/`), compiled
//! in so the app, the command line, agents and the browser build all have them; open, edit
//! and save one like any other circuit. The component overview is generated from the
//! library instead, so it always shows every part.

use crate::{Command, ComponentKind, Document, Point, command::Outcome};

/// Where an example belongs: its folder under `examples/` and its heading in the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Pneumatics,
    Hydraulics,
    /// Controllers and signal blocks, with air or oil.
    Control,
    /// The generated component overview.
    Reference,
}

impl Category {
    pub const ALL: [Category; 4] = [
        Category::Pneumatics,
        Category::Hydraulics,
        Category::Control,
        Category::Reference,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Pneumatics => "Pneumatics",
            Category::Hydraulics => "Hydraulics",
            Category::Control => "Control",
            Category::Reference => "Reference",
        }
    }

    /// The folder under `examples/`, and the name in tools and files.
    pub fn id(self) -> &'static str {
        match self {
            Category::Pneumatics => "pneumatics",
            Category::Hydraulics => "hydraulics",
            Category::Control => "control",
            Category::Reference => "reference",
        }
    }
}

/// The example files: category, name, file text.
const FILES: &[(Category, &str, &str)] = &[
    (
        Category::Pneumatics,
        "Single-acting cylinder",
        include_str!("../../../examples/pneumatics/single-acting-cylinder.fluidcraft.json"),
    ),
    (
        Category::Pneumatics,
        "Speed control",
        include_str!("../../../examples/pneumatics/speed-control.fluidcraft.json"),
    ),
    (
        Category::Pneumatics,
        "Memory valve",
        include_str!("../../../examples/pneumatics/memory-valve.fluidcraft.json"),
    ),
    (
        Category::Pneumatics,
        "AND / OR logic",
        include_str!("../../../examples/pneumatics/and-or-logic.fluidcraft.json"),
    ),
    (
        Category::Pneumatics,
        "Automatic reciprocation",
        include_str!("../../../examples/pneumatics/automatic-reciprocation.fluidcraft.json"),
    ),
    (
        Category::Pneumatics,
        "Electro-pneumatic start / stop",
        include_str!("../../../examples/pneumatics/electro-pneumatic-start-stop.fluidcraft.json"),
    ),
    (
        Category::Pneumatics,
        "Time delay with a reservoir",
        include_str!("../../../examples/pneumatics/time-delay-with-a-reservoir.fluidcraft.json"),
    ),
    (
        Category::Pneumatics,
        "Vacuum gripper",
        include_str!("../../../examples/pneumatics/vacuum-gripper.fluidcraft.json"),
    ),
    (
        Category::Hydraulics,
        "Hydraulic cylinder",
        include_str!("../../../examples/hydraulics/hydraulic-cylinder.fluidcraft.json"),
    ),
    (
        Category::Hydraulics,
        "Hydraulic motor",
        include_str!("../../../examples/hydraulics/hydraulic-motor.fluidcraft.json"),
    ),
    (
        Category::Hydraulics,
        "Counterbalance valve",
        include_str!("../../../examples/hydraulics/counterbalance-valve.fluidcraft.json"),
    ),
    (
        Category::Hydraulics,
        "Regenerative circuit",
        include_str!("../../../examples/hydraulics/regenerative-circuit.fluidcraft.json"),
    ),
    (
        Category::Hydraulics,
        "Pressure-compensated pump",
        include_str!("../../../examples/hydraulics/pressure-compensated-pump.fluidcraft.json"),
    ),
    (
        Category::Hydraulics,
        "Air-over-oil feed",
        include_str!("../../../examples/hydraulics/air-over-oil-feed.fluidcraft.json"),
    ),
    (
        Category::Hydraulics,
        "Pressure intensifier",
        include_str!("../../../examples/hydraulics/pressure-intensifier.fluidcraft.json"),
    ),
    (
        Category::Control,
        "Closed-loop position control",
        include_str!("../../../examples/control/closed-loop-position-control.fluidcraft.json"),
    ),
    (
        Category::Control,
        "Two-point pressure control",
        include_str!("../../../examples/control/two-point-pressure-control.fluidcraft.json"),
    ),
    (
        Category::Control,
        "Three-point position control",
        include_str!("../../../examples/control/three-point-position-control.fluidcraft.json"),
    ),
    (
        Category::Control,
        "Accumulator charging",
        include_str!("../../../examples/control/accumulator-charging.fluidcraft.json"),
    ),
    (
        Category::Control,
        "PID with setpoint ramp",
        include_str!("../../../examples/control/pid-with-setpoint-ramp.fluidcraft.json"),
    ),
    (
        Category::Control,
        "Soft pressure build-up",
        include_str!("../../../examples/control/soft-pressure-build-up.fluidcraft.json"),
    ),
];

/// One example.
pub struct Example {
    pub category: Category,
    pub name: &'static str,
    pub doc: Document,
}

/// Every example, grouped by category in menu order. A file that does not load is left out
/// (a test makes sure none does that).
pub fn catalog() -> Vec<Example> {
    let mut v: Vec<Example> = FILES
        .iter()
        .filter_map(|(category, name, text)| {
            Document::from_json(text).ok().map(|doc| Example {
                category: *category,
                name,
                doc,
            })
        })
        .collect();
    v.push(Example {
        category: Category::Reference,
        name: "Component overview",
        doc: overview(),
    });
    v
}

/// Every example as (name, circuit), in menu order.
pub fn all() -> Vec<(&'static str, Document)> {
    catalog().into_iter().map(|e| (e.name, e.doc)).collect()
}

/// Every library component on one sheet, by category.
fn overview() -> Document {
    let mut doc = Document::default();
    doc.title = "Component overview".into();
    let (mut x, mut y) = (0.0_f32, 0.0_f32);
    let mut category = "";
    for entry in ComponentKind::library() {
        if entry.category != category {
            category = entry.category;
            x = 0.0;
            y += if y == 0.0 { 60.0 } else { 140.0 };
        } else if x >= 900.0 {
            x = 0.0;
            y += 120.0;
        }
        if let Ok(Outcome::Component(id)) = doc.apply(Command::AddComponent {
            kind: entry.kind,
            pos: Point::new(x + 80.0, y),
            rotation: 0,
        }) {
            let _ = doc.apply(Command::SetLabel {
                id,
                label: entry.name.into(),
            });
        }
        x += 170.0;
    }
    doc
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_example_file_loads_and_is_valid() {
        for (_, name, text) in FILES {
            let doc = Document::from_json(text).unwrap_or_else(|e| panic!("{name}: {e}"));
            for c in &doc.components {
                assert_eq!(c.kind.validate(), Ok(()), "{name}: {}", c.label);
            }
        }
        assert_eq!(
            catalog().len(),
            FILES.len() + 1,
            "every file, and the overview"
        );
    }

    #[test]
    fn every_file_in_the_examples_folders_is_listed_in_its_category() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
        let mut on_disk = Vec::new();
        for category in Category::ALL {
            let Ok(dir) = std::fs::read_dir(root.join(category.id())) else {
                continue;
            };
            for entry in dir.flatten() {
                let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
                on_disk.push((category, text));
            }
        }
        assert_eq!(on_disk.len(), FILES.len(), "a file is missing from FILES");
        for (category, text) in &on_disk {
            assert!(
                FILES.iter().any(|(c, _, t)| c == category && t == text),
                "a file in examples/{}/ is not listed under it",
                category.id()
            );
        }
    }

    #[test]
    fn names_are_unique() {
        let mut names: Vec<&str> = catalog().iter().map(|e| e.name).collect();
        names.sort_unstable();
        let n = names.len();
        names.dedup();
        assert_eq!(names.len(), n);
    }
}
