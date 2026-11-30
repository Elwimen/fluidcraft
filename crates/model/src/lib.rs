//! FluidCraft circuit model: components, their ports, the lines between ports, and the
//! commands that edit a circuit. No GUI and no simulation code lives here.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unimplemented,
    clippy::todo,
    clippy::unreachable
)]
#![forbid(unsafe_code)]

pub mod command;
pub mod component;
pub mod document;
pub mod electric;
pub mod examples;
pub mod geom;
pub mod linekind;
pub mod media;
pub mod valve;

pub use command::{Clip, Command, Editor};
pub use component::{
    ComponentKind, Conditioning, CylinderOptions, Domain, LibraryEntry, Mark, PortDef, PortRole,
};
pub use document::{Component, ComponentId, Document, Line, LineId, Medium, PortRef};
pub use electric::{ContactOperation, ProximitySensor};
pub use geom::Point;
pub use linekind::LineKind;
pub use media::Media;
pub use valve::{Actuator, Centre, Exhaust, ValveSpec, Ways};

/// Errors from editing or loading a circuit. Every edit is validated; none of these panic.
#[derive(Debug, thiserror::Error, PartialEq)]
pub enum ModelError {
    #[error("no component with id {0}")]
    NoComponent(u64),
    #[error("no line with id {0}")]
    NoLine(u64),
    #[error("component {component} has no port {port}")]
    NoPort { component: u64, port: usize },
    #[error("a line cannot connect a port to itself")]
    SelfConnection,
    #[error("these two ports are already connected")]
    DuplicateLine,
    #[error("a line cannot join air ports, 24 V terminals and analog signals")]
    MixedDomains,
    #[error(
        "a line cannot join air and oil: put an air-oil tank or a pressure intensifier between them"
    )]
    MixedMedia,
    #[error("invalid value for {field}: {reason}")]
    InvalidValue { field: &'static str, reason: String },
    #[error("circuit too large: {0}")]
    TooLarge(&'static str),
    #[error("cannot read circuit file: {0}")]
    Parse(String),
    #[error("unsupported circuit format version {0}")]
    UnsupportedFormat(u32),
    #[error("nothing to undo")]
    NothingToUndo,
    #[error("nothing to redo")]
    NothingToRedo,
}
