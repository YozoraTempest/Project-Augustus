// SPDX-License-Identifier: GPL-3.0-only

use crate::v4::StreamTransport;
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read, Write},
    time::{Duration, Instant},
};

pub const VERSION: u8 = 1;
pub const HANDSHAKE: Duration = Duration::from_secs(5);
pub const KEEPALIVE: Duration = Duration::from_secs(15);
pub const ALPHABET: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const MAX: usize = 1024;

pub fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid relay request or response",
    )
}
pub fn normalize(code: &str) -> io::Result<String> {
    let code = code.to_ascii_uppercase();
    if code.len() != 6 || !code.bytes().all(|c| ALPHABET.contains(&c)) {
        return Err(invalid());
    }
    Ok(code)
}

#[derive(Serialize, Deserialize)]
pub enum Packet {
    RegisterRoom {
        protocol: u8,
        host_secret: [u8; 32],
    },
    RoomRegistered {
        code: String,
    },
    JoinRoom {
        protocol: u8,
        code: String,
    },
    IncomingClient {
        conn_id: u64,
    },
    AcceptClient {
        protocol: u8,
        code: String,
        host_secret: [u8; 32],
        conn_id: u64,
    },
    Paired {
        conn_id: u64,
    },
    Keepalive,
}
impl Packet {
    pub fn send(&self, s: &mut StreamTransport) -> io::Result<()> {
        let data = serde_json::to_vec(self)?;
        if data.len() > MAX {
            return Err(invalid());
        }
        s.write_all(&(data.len() as u16).to_be_bytes())?;
        s.write_all(&data)?;
        s.flush()
    }
    pub fn receive(s: &mut StreamTransport, timeout: Duration) -> io::Result<Self> {
        Self::read_frame(s, timeout, None)
    }
    fn read_frame(
        s: &mut StreamTransport,
        timeout: Duration,
        first: Option<u8>,
    ) -> io::Result<Self> {
        let start = Instant::now();
        let mut buf = [0; MAX];
        let mut read = |mut bytes: &mut [u8]| -> io::Result<()> {
            while !bytes.is_empty() {
                let left = timeout
                    .checked_sub(start.elapsed())
                    .ok_or(io::ErrorKind::TimedOut)?;
                s.socket().set_read_timeout(Some(left))?;
                let n = s.read(bytes)?;
                if n == 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                bytes = &mut bytes[n..];
            }
            Ok(())
        };
        if let Some(first) = first {
            buf[0] = first;
            read(&mut buf[1..2])?;
        } else {
            read(&mut buf[..2])?;
        }
        let len = u16::from_be_bytes([buf[0], buf[1]]) as usize;
        if !(1..=MAX).contains(&len) {
            return Err(invalid());
        }
        read(&mut buf[..len])?;
        Ok(serde_json::from_slice(&buf[..len])?)
    }
}

// Read the first byte with a short timeout to allow concurrent control work,
// then complete the remaining bounded frame without losing partial data.
pub fn control(s: &mut StreamTransport, period: Duration) -> io::Result<Option<Packet>> {
    s.socket().set_read_timeout(Some(period))?;
    let mut header = [0; 2];
    match s.read(&mut header[..1]) {
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) =>
        {
            return Ok(None);
        }
        Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
        r => {
            r?;
        }
    }
    Packet::read_frame(s, HANDSHAKE, Some(header[0])).map(Some)
}
