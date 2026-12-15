// SPDX-License-Identifier: GPL-3.0-only

use super::protocol::*;
use crate::v4::StreamTransport;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned, pki_types::ServerName};
use std::{
    fs::File,
    io::{self, BufReader},
    net::{Ipv6Addr, TcpStream, ToSocketAddrs},
    path::Path,
    str::FromStr,
    sync::Arc,
};

#[derive(Debug, Clone)]
pub enum ConnectEndpoint {
    Direct {
        host: String,
        port: u16,
    },
    Relay {
        host: String,
        port: u16,
        code: Option<String>,
        tls: bool,
    },
}
impl FromStr for ConnectEndpoint {
    type Err = io::Error;
    fn from_str(text: &str) -> io::Result<Self> {
        let (tls, addr) = match text.split_once("://") {
            Some(("relay", s)) => (Some(false), s),
            Some(("relays", s)) => (Some(true), s),
            None => (None, text),
            _ => return Err(invalid()),
        };
        let (addr, code) = match addr.split_once('/') {
            Some((a, c)) if tls.is_some() => (a, Some(normalize(c)?)),
            Some(_) => return Err(invalid()),
            None => (addr, None),
        };
        let (host, port) = addr.rsplit_once(':').ok_or_else(invalid)?;
        let port = port.parse::<u16>().map_err(|_| invalid())?;
        if port == 0 {
            return Err(invalid());
        }
        let host = if let Some(ip) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            ip.parse::<Ipv6Addr>().map_err(|_| invalid())?.to_string()
        } else {
            if host.contains(':') || ServerName::try_from(host).is_err() {
                return Err(invalid());
            }
            host.to_string()
        };
        Ok(match tls {
            None => Self::Direct { host, port },
            Some(tls) => Self::Relay {
                host,
                port,
                tls,
                code,
            },
        })
    }
}
impl ConnectEndpoint {
    pub(super) fn dial(&self, ca: Option<&Path>) -> io::Result<StreamTransport> {
        let (host, port, tls) = match self {
            Self::Direct { host, port } => (host, *port, false),
            Self::Relay {
                host, port, tls, ..
            } => (host, *port, *tls),
        };
        if !tls && ca.is_some() {
            return Err(io::Error::other("TLS CA requires relays://"));
        }
        let mut result = Err(io::Error::other("no address"));
        for addr in (host.as_str(), port).to_socket_addrs()? {
            result = TcpStream::connect_timeout(&addr, HANDSHAKE);
            if result.is_ok() {
                break;
            }
        }
        let s = result?;
        if matches!(self, Self::Direct { .. }) {
            return Ok(s.into());
        }
        s.set_nodelay(true)?;
        s.set_write_timeout(Some(HANDSHAKE))?;
        s.set_read_timeout(Some(HANDSHAKE))?;
        if !tls {
            return Ok(s.into());
        }
        let mut roots = RootCertStore::empty();
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        if let Some(path) = ca {
            let mut reader = BufReader::new(File::open(path)?);
            let before = roots.len();
            for cert in rustls_pemfile::certs(&mut reader) {
                roots.add(cert?).map_err(io::Error::other)?;
            }
            if roots.len() == before {
                return Err(invalid());
            }
        }
        let config = ClientConfig::builder_with_provider(super::provider())
            .with_safe_default_protocol_versions()
            .map_err(io::Error::other)?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let name = ServerName::try_from(host.clone()).map_err(|_| invalid())?;
        let conn = ClientConnection::new(Arc::new(config), name).map_err(io::Error::other)?;
        Ok(StreamTransport::TlsClient(Box::new(StreamOwned::new(
            conn, s,
        ))))
    }
    pub fn connect(&self, tls_ca: Option<&Path>) -> io::Result<StreamTransport> {
        let mut s = self.dial(tls_ca)?;
        if let Self::Relay { code, .. } = self {
            Packet::JoinRoom {
                protocol: VERSION,
                code: normalize(code.as_deref().ok_or_else(invalid)?)?,
            }
            .send(&mut s)?;
            if !matches!(
                Packet::receive(&mut s, HANDSHAKE * 3)?,
                Packet::Paired { .. }
            ) {
                return Err(invalid());
            }
        }
        Ok(s)
    }
}
