// SPDX-License-Identifier: GPL-3.0-only

pub mod compute;
pub mod dirty;
pub mod modifier;
pub mod rng;
pub mod save;
pub mod time;
pub mod ui;
pub mod vfs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleDescriptor {
    pub id: &'static str,
    pub schema_namespace: &'static str,
    pub default_start_date: time::GameDate,
}
