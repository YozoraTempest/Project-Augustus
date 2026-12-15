// SPDX-License-Identifier: GPL-3.0-only

use super::protocol::*;
use crate::v4::StreamTransport;
use rustls::{ServerConfig, ServerConnection, StreamOwned};
use std::{
    collections::HashMap,
    io::{self, Read, Write},
    net::{IpAddr, Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;

/// Limits for a single listener. Source quotas count simultaneous rooms
/// per client IP (including hosts sharing the same NAT address).
pub struct RelayLimits {
    pub max_rooms: usize,
    pub max_rooms_per_source: usize,
    pub max_peers_per_room: usize,
    pub pending_timeout: Duration,
    pub idle_timeout: Duration,
}
impl Default for RelayLimits {
    fn default() -> Self {
        Self {
            max_rooms: 128,
            max_rooms_per_source: 8,
            max_peers_per_room: 32,
            pending_timeout: Duration::from_secs(10),
            idle_timeout: Duration::from_secs(3600),
        }
    }
}
struct Room {
    source: IpAddr,
    secret: [u8; 32],
    notify: mpsc::SyncSender<u64>,
    peers: HashMap<u64, Peer>,
}
struct Peer {
    pending: Option<mpsc::SyncSender<StreamTransport>>,
    closed: Arc<AtomicBool>,
}
impl Drop for Peer {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}
pub struct RelayServer {
    rooms: Mutex<HashMap<String, Room>>,
    limits: RelayLimits,
    tls: Option<Arc<ServerConfig>>,
}
impl RelayServer {
    pub fn new(limits: RelayLimits, tls: Option<Arc<ServerConfig>>) -> Self {
        Self {
            rooms: Mutex::default(),
            limits,
            tls,
        }
    }
    pub fn run(self, listener: TcpListener, stop: Arc<AtomicBool>) -> io::Result<()> {
        listener.set_nonblocking(true)?;
        let server = &self;
        let handshakes = Arc::new(());
        thread::scope(|scope| {
            let mut workers: Vec<(TcpStream, thread::ScopedJoinHandle<io::Result<()>>)> =
                Vec::new();
            let result = (|| {
                while !stop.load(Ordering::Relaxed) {
                    workers.retain(|(_, worker)| !worker.is_finished());
                    match listener.accept() {
                        Ok((s, _)) => {
                            // Bound unauthenticated readers separately from active rooms.
                            if Arc::strong_count(&handshakes) > 128 {
                                continue;
                            }
                            let permit = handshakes.clone();
                            let socket = s.try_clone()?;
                            let worker = thread::Builder::new()
                                .name("relay-peer".into())
                                .spawn_scoped(scope, move || server.handle(s, permit))?;
                            workers.push((socket, worker));
                        }
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(5))
                        }
                        Err(e) => return Err(e),
                    }
                }
                Ok(())
            })();
            // Interrupt handshakes and control reads, release pending joins
            // and forwarding pairs, then let the scope join every handler.
            for (socket, _) in &workers {
                let _ = socket.shutdown(Shutdown::Both);
            }
            server.rooms.lock().unwrap().clear();
            result
        })
    }
    fn handle(&self, s: TcpStream, permit: Arc<()>) -> io::Result<()> {
        s.set_nonblocking(false)?;
        s.set_nodelay(true)?;
        s.set_write_timeout(Some(HANDSHAKE))?;
        let mut stream = if let Some(config) = &self.tls {
            let conn = ServerConnection::new(config.clone()).map_err(io::Error::other)?;
            StreamTransport::TlsServer(Box::new(StreamOwned::new(conn, s)))
        } else {
            s.into()
        };
        let packet = Packet::receive(&mut stream, HANDSHAKE)?;
        drop(permit);
        match packet {
            Packet::RegisterRoom {
                protocol: VERSION,
                host_secret,
            } => self.register(stream, host_secret),
            Packet::JoinRoom {
                protocol: VERSION,
                code,
            } => self.join(stream, normalize(&code)?),
            Packet::AcceptClient {
                protocol: VERSION,
                code,
                conn_id,
                host_secret,
            } => {
                let mut rooms = self.rooms.lock().unwrap();
                let room = rooms.get_mut(&normalize(&code)?).ok_or_else(invalid)?;
                if !bool::from(room.secret.ct_eq(&host_secret)) {
                    return Err(invalid());
                }
                let tx = room
                    .peers
                    .get_mut(&conn_id)
                    .and_then(|p| p.pending.take())
                    .ok_or_else(invalid)?;
                tx.send(stream).map_err(|_| invalid())
            }
            _ => Err(invalid()),
        }
    }
    fn register(&self, mut s: StreamTransport, secret: [u8; 32]) -> io::Result<()> {
        let source = s.socket().peer_addr()?.ip().to_canonical();
        let (notify, rx) = mpsc::sync_channel(self.limits.max_peers_per_room);
        let code = {
            let mut rooms = self.rooms.lock().unwrap();
            if rooms.len() >= self.limits.max_rooms
                || rooms.values().filter(|room| room.source == source).count()
                    >= self.limits.max_rooms_per_source
            {
                return Err(invalid());
            }
            let code = loop {
                let mut code = String::new();
                while code.len() < 6 {
                    let n = getrandom::u32().map_err(|e| io::Error::other(e.to_string()))? as usize;
                    if let Some(&b) = ALPHABET.get(n & 31) {
                        code.push(b as char);
                    }
                }
                if !rooms.contains_key(&code) {
                    break code;
                }
            };
            rooms.insert(
                code.clone(),
                Room {
                    source,
                    secret,
                    notify,
                    peers: HashMap::new(),
                },
            );
            code
        };
        let result = (|| {
            Packet::RoomRegistered { code: code.clone() }.send(&mut s)?;
            let mut last = Instant::now();
            loop {
                for conn_id in rx.try_iter() {
                    Packet::IncomingClient { conn_id }.send(&mut s)?;
                }
                match control(&mut s, Duration::from_millis(25))? {
                    Some(Packet::Keepalive) => last = Instant::now(),
                    Some(_) => return Err(invalid()),
                    None if last.elapsed() >= self.limits.idle_timeout => return Ok(()),
                    None => {}
                }
            }
        })();
        self.rooms.lock().unwrap().remove(&code);
        result
    }
    fn join(&self, mut client: StreamTransport, code: String) -> io::Result<()> {
        let conn_id = getrandom::u64().map_err(|e| io::Error::other(e.to_string()))?;
        let (tx, rx) = mpsc::sync_channel(1);
        let closed = Arc::new(AtomicBool::new(false));
        {
            let mut rooms = self.rooms.lock().unwrap();
            let room = rooms.get_mut(&code).ok_or_else(invalid)?;
            if room.peers.len() >= self.limits.max_peers_per_room
                || room.peers.contains_key(&conn_id)
            {
                return Err(invalid());
            }
            room.notify.try_send(conn_id).map_err(|_| invalid())?;
            room.peers.insert(
                conn_id,
                Peer {
                    pending: Some(tx),
                    closed: closed.clone(),
                },
            );
        }
        let result = (|| {
            let mut host = rx
                .recv_timeout(self.limits.pending_timeout)
                .map_err(|_| invalid())?;
            Packet::Paired { conn_id }.send(&mut host)?;
            Packet::Paired { conn_id }.send(&mut client)?;
            forward(host, client, self.limits.idle_timeout, &closed)
        })();
        if let Some(room) = self.rooms.lock().unwrap().get_mut(&code) {
            room.peers.remove(&conn_id);
        }
        result
    }
}

// Blocking reads must never hold the TLS lock. Each direction has its own
// thread, while record processing and writes share one state per endpoint.
struct Pipe {
    socket: TcpStream,
    tls: Option<Mutex<ServerConnection>>,
}
impl Pipe {
    fn new(s: StreamTransport, timeout: Duration) -> io::Result<Self> {
        let (socket, tls) = match s {
            StreamTransport::Plain(s) => (s, None),
            StreamTransport::TlsServer(s) => {
                let (conn, s) = s.into_parts();
                (s, Some(Mutex::new(conn)))
            }
            _ => return Err(invalid()),
        };
        // On Windows a shutdown on a cloned socket may leave an already
        // blocking recv asleep until its read deadline.
        socket.set_read_timeout(Some(timeout.min(Duration::from_millis(250))))?;
        socket.set_write_timeout(Some(timeout.min(Duration::from_secs(10))))?;
        Ok(Self { socket, tls })
    }
    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        if let Some(tls) = &self.tls {
            let mut conn = tls.lock().unwrap();
            conn.writer().write_all(bytes)?;
            return self.flush(&mut conn);
        }
        (&self.socket).write_all(bytes)
    }
    fn flush(&self, conn: &mut ServerConnection) -> io::Result<()> {
        while conn.wants_write() {
            if conn.write_tls(&mut &self.socket)? == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
        }
        Ok(())
    }
    fn copy_to(&self, to: &Self, idle: Duration, closed: &AtomicBool) -> io::Result<()> {
        let mut buf = [0; 16384];
        let mut last = Instant::now();
        while !closed.load(Ordering::Relaxed) {
            if let Some(tls) = &self.tls {
                let result = tls.lock().unwrap().reader().read(&mut buf);
                match result {
                    Ok(0) => return Ok(()),
                    Ok(n) => {
                        to.write(&buf[..n])?;
                        continue;
                    }
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                    Err(e) => return Err(e),
                }
            }
            let n = match (&self.socket).read(&mut buf) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) && last.elapsed() < idle =>
                {
                    continue;
                }
                result => result?,
            };
            last = Instant::now();
            if n == 0 {
                return Ok(());
            }
            if let Some(tls) = &self.tls {
                let mut data = &buf[..n];
                let mut conn = tls.lock().unwrap();
                while !data.is_empty() {
                    if conn.read_tls(&mut data)? == 0 {
                        return Err(invalid());
                    }
                    conn.process_new_packets().map_err(io::Error::other)?;
                    self.flush(&mut conn)?;
                }
            } else {
                to.write(&buf[..n])?;
            }
        }
        Ok(())
    }
    fn pump(&self, to: &Self, idle: Duration, closed: &AtomicBool) {
        let _ = self.copy_to(to, idle, closed);
        closed.store(true, Ordering::Relaxed);
        for end in [self, to] {
            let _ = end.socket.shutdown(Shutdown::Both);
        }
    }
}
fn forward(
    a: StreamTransport,
    b: StreamTransport,
    idle: Duration,
    closed: &AtomicBool,
) -> io::Result<()> {
    let a = Pipe::new(a, idle)?;
    let b = Pipe::new(b, idle)?;
    thread::scope(|scope| {
        thread::Builder::new()
            .name("relay-reverse".into())
            .spawn_scoped(scope, || b.pump(&a, idle, closed))?;
        a.pump(&b, idle, closed);
        Ok(())
    })
}
