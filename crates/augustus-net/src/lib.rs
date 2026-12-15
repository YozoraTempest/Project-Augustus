// SPDX-License-Identifier: GPL-3.0-only

pub mod identity;
pub mod lobby;
pub mod relay;
pub mod v4;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
