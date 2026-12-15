// SPDX-License-Identifier: GPL-3.0-only

use super::{ConnectEndpoint, protocol::*};
use crate::v4::StreamTransport;
use std::{
    io,
    net::{Shutdown, TcpStream},
    path::Path,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

pub struct RelayHost {
    code: String,
    uri: String,
    socket: TcpStream,
    incoming: mpsc::Receiver<StreamTransport>,
}
impl RelayHost {
    pub fn register(endpoint: ConnectEndpoint, tls_ca: Option<&Path>) -> io::Result<Self> {
        let ConnectEndpoint::Relay {
            host,
            port,
            tls,
            code: None,
        } = &endpoint
        else {
            return Err(invalid());
        };
        let mut stream = endpoint.dial(tls_ca)?;
        let mut host_secret = [0; 32];
        getrandom::fill(&mut host_secret).map_err(|e| io::Error::other(e.to_string()))?;
        Packet::RegisterRoom {
            protocol: VERSION,
            host_secret,
        }
        .send(&mut stream)?;
        let Packet::RoomRegistered { code } = Packet::receive(&mut stream, HANDSHAKE)? else {
            return Err(invalid());
        };
        let code = normalize(&code)?;
        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host.clone()
        };
        let uri = format!(
            "relay{}://{host}:{port}/{code}",
            if *tls { "s" } else { "" }
        );
        let socket = stream.socket().try_clone()?;
        let (tx, incoming) = mpsc::sync_channel(64);
        let ca = tls_ca.map(Path::to_owned);
        let room = code.clone();
        thread::Builder::new()
            .name("relay-host".into())
            .spawn(move || -> io::Result<()> {
                let accept = |conn_id| -> io::Result<StreamTransport> {
                    let mut peer = endpoint.dial(ca.as_deref())?;
                    Packet::AcceptClient {
                        protocol: VERSION,
                        code: room.clone(),
                        host_secret,
                        conn_id,
                    }
                    .send(&mut peer)?;
                    match Packet::receive(&mut peer, HANDSHAKE)? {
                        Packet::Paired { conn_id: id } if id == conn_id => Ok(peer),
                        _ => Err(invalid()),
                    }
                };
                let mut last = Instant::now();
                let mut pending = None;
                loop {
                    if last.elapsed() >= KEEPALIVE {
                        Packet::Keepalive.send(&mut stream)?;
                        last = Instant::now();
                    }
                    // Backpressure before accepting another peer. The control
                    // socket remains writable for keepalives during a stall.
                    if let Some(peer) = pending.take() {
                        match tx.try_send(peer) {
                            Ok(()) => {}
                            Err(mpsc::TrySendError::Disconnected(_)) => return Ok(()),
                            Err(mpsc::TrySendError::Full(peer)) => {
                                pending = Some(peer);
                                thread::sleep(Duration::from_millis(10));
                                continue;
                            }
                        }
                    }
                    match control(&mut stream, Duration::from_secs(1))? {
                        Some(Packet::IncomingClient { conn_id }) => {
                            if let Ok(peer) = accept(conn_id) {
                                pending = Some(peer);
                            }
                        }
                        Some(_) => return Err(invalid()),
                        None => {}
                    }
                }
            })?;
        Ok(Self {
            code,
            uri,
            socket,
            incoming,
        })
    }
    pub fn code(&self) -> &str {
        &self.code
    }
    pub fn join_uri(&self) -> &str {
        &self.uri
    }
    pub fn try_accept(&self) -> io::Result<Option<StreamTransport>> {
        match self.incoming.try_recv() {
            Ok(s) => Ok(Some(s)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(_) => Err(io::Error::other("relay control channel lost")),
        }
    }
}
impl Drop for RelayHost {
    fn drop(&mut self) {
        let _ = self.socket.shutdown(Shutdown::Both);
    }
}
