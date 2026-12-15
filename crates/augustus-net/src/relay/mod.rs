// SPDX-License-Identifier: GPL-3.0-only

//! The relay terminates transport TLS and forwards opaque v4 bytes.
//! Use a trusted relay. Plain relay connections are for trusted networks.
mod client;
mod endpoint;
mod protocol;
mod server;
pub use client::RelayHost;
pub use endpoint::ConnectEndpoint;
pub use server::{RelayLimits, RelayServer};

// Keep the synchronous ring backend explicit even when another application
// dependency installs a different global provider.
#[allow(
    deprecated,
    reason = "ring is required for the project's TLS build and does not implement PQ key exchange"
)]
fn provider() -> std::sync::Arc<rustls::crypto::CryptoProvider> {
    rustls::crypto::ring::default_provider().into()
}

pub fn server_config(
    certs: Vec<rustls::pki_types::CertificateDer<'static>>,
    key: rustls::pki_types::PrivateKeyDer<'static>,
) -> Result<rustls::ServerConfig, rustls::Error> {
    rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(certs, key)
}
