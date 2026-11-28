//! Electrical control components: what operates a contact.
//!
//! The electrical layer is 24 V DC ladder logic. Relays, valve solenoids and contacts are
//! linked by label, as on a wiring diagram: a contact operated by relay `K1` follows the
//! relay coil labelled `K1`; a valve actuator `Solenoid { label: "Y1" }` follows the
//! solenoid coil labelled `Y1`.

use serde::{Deserialize, Serialize};

use crate::ModelError;
use crate::valve::MAX_MARK_LABEL;

/// What switches a contact.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ContactOperation {
    /// Momentary pushbutton: actuated while held.
    PushButton,
    /// Latching (detent) switch: each click toggles it.
    Latching,
    /// Contact of the relay with this label.
    Relay { label: String },
    /// Limit switch, operated while a cylinder rod is at the mark with this label.
    Limit { mark: String },
}

impl ContactOperation {
    pub fn label(&self) -> &'static str {
        match self {
            ContactOperation::PushButton => "Pushbutton",
            ContactOperation::Latching => "Latching switch",
            ContactOperation::Relay { .. } => "Relay contact",
            ContactOperation::Limit { .. } => "Limit switch",
        }
    }

    pub fn choices() -> [ContactOperation; 4] {
        [
            ContactOperation::PushButton,
            ContactOperation::Latching,
            ContactOperation::Relay {
                label: String::new(),
            },
            ContactOperation::Limit {
                mark: String::new(),
            },
        ]
    }

    pub fn is_manual(&self) -> bool {
        matches!(
            self,
            ContactOperation::PushButton | ContactOperation::Latching
        )
    }

    /// The relay label or mark this contact refers to, if any.
    pub fn reference(&self) -> Option<&str> {
        match self {
            ContactOperation::Relay { label } => Some(label),
            ContactOperation::Limit { mark } => Some(mark),
            ContactOperation::PushButton | ContactOperation::Latching => None,
        }
    }

    pub fn validate(&self) -> Result<(), ModelError> {
        match self.reference() {
            Some(r) if r.chars().count() > MAX_MARK_LABEL => Err(ModelError::InvalidValue {
                field: "operation",
                reason: "labels are at most 16 characters".into(),
            }),
            _ => Ok(()),
        }
    }
}
