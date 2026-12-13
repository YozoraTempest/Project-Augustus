// SPDX-License-Identifier: GPL-3.0-only

pub mod identity;
pub mod proof;
pub mod recovery;
pub mod transport;
pub mod wire;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
