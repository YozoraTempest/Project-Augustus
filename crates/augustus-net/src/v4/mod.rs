// SPDX-License-Identifier: GPL-3.0-only

//! Authority-driven TCP session. Only the authority advances the calendar.
//! Call poll regularly even while paused. Both endpoints use the same immutable
//! opening bookmark, also when the authority restores a later save.
pub mod client;
pub mod coalesce;
pub mod codec;
pub mod link;
pub mod room;
pub mod transport;
pub use transport::StreamTransport;
pub mod wire;
pub use client::ShadowClient;
pub use link::V4Link;
pub use room::AuthorityRoom;
use std::io;
pub use wire::TCP_PROTOCOL_VERSION_V4;
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid v4 packet")
}
