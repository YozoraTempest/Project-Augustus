// SPDX-License-Identifier: GPL-3.0-only

pub mod authority;
pub mod identity;
pub mod lobby;
pub mod pacing;
pub mod proof;
pub mod recovery;
pub mod replica;
pub mod room;
pub mod transport;
pub mod v4;
pub mod wire;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
