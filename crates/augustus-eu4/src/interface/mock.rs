// SPDX-License-Identifier: GPL-3.0-only

//! Read-only metadata for UI controls that have no bound simulation feature yet.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnboundSlot {
    pub control_name: &'static str,
    pub feature_milestone: &'static str,
}

const UNBOUND_SLOTS: &[UnboundSlot] = &[
    UnboundSlot {
        control_name: "text_ADM",
        feature_milestone: "M1",
    },
    UnboundSlot {
        control_name: "text_DIP",
        feature_milestone: "M1",
    },
    UnboundSlot {
        control_name: "text_MIL",
        feature_milestone: "M1",
    },
    UnboundSlot {
        control_name: "text_stability",
        feature_milestone: "M1",
    },
    UnboundSlot {
        control_name: "text_prestige",
        feature_milestone: "M1",
    },
];

pub fn unbound_slots() -> &'static [UnboundSlot] {
    UNBOUND_SLOTS
}

/// Compatibility export for augustus-godot during WP-03.
pub fn gui_placeholders() -> &'static [(&'static str, &'static str)] {
    &[]
}

pub fn gui_placeholder(_name: &str) -> Option<&'static str> {
    None
}

#[cfg(test)]
mod tests {
    use super::{gui_placeholder, gui_placeholders, unbound_slots};

    #[test]
    fn exposes_metadata_without_business_values() {
        assert!(!unbound_slots().is_empty());
        assert_eq!(gui_placeholders(), &[]);
        assert_eq!(gui_placeholder("text_ADM"), None);
    }
}
