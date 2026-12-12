// SPDX-License-Identifier: GPL-3.0-only

pub mod content;
pub mod save;
pub mod state;
pub mod ui;

use augustus_engine::{ModuleDescriptor, time::GameDate};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn module_descriptor() -> ModuleDescriptor {
    ModuleDescriptor {
        id: "sample_archipelago",
        schema_namespace: "sample_archipelago",
        default_start_date: GameDate::new(2200, 1, 1).unwrap(),
    }
}
