// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use augustus_core::sync::AuthoritativeDelta;
use augustus_net::v4::{
    codec::{self, WireDictionary},
    wire::{BaselineChunk, Frame},
};
use std::{
    io::{self, Read, Write},
    net::Shutdown,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
};

pub struct Trace {
    frames: mpsc::Receiver<Frame>,
    bytes: Arc<AtomicU64>,
}
pub struct Packet {
    pub base: Option<Vec<u8>>,
    pub delta: AuthoritativeDelta,
    pub bytes: usize,
}

// Relay on loopback, retaining the actual compressed payload before it reaches ShadowClient.
pub fn tap(mut upstream: TcpStream, record: bool) -> Result<(TcpStream, Trace)> {
    let (tx, rx) = mpsc::channel();
    let bytes = Arc::new(AtomicU64::new(0));
    let trace = Trace {
        frames: rx,
        bytes: bytes.clone(),
    };
    if !record {
        return Ok((upstream, trace));
    }
    let (client, mut downstream) = sockets()?;
    upstream.set_nodelay(true)?;
    downstream.set_nodelay(true)?;
    let mut responses = downstream.try_clone()?;
    let mut server = upstream.try_clone()?;
    thread::spawn(move || {
        let _ = io::copy(&mut responses, &mut server);
        let _ = server.shutdown(Shutdown::Both);
    });
    thread::spawn(move || {
        let mut encoded = Vec::new();
        loop {
            // Count the whole server stream, including control and framing.
            let mut input = (&mut upstream).take(u64::MAX);
            let Ok(f) = Frame::read(&mut input) else {
                break;
            };
            bytes.fetch_add(u64::MAX - input.limit(), Ordering::Relaxed);
            // Publish the frame before the client can observe it and request the trace.
            encoded.clear();
            if f.write(&mut encoded).is_err() {
                break;
            }
            if matches!(f, Frame::StateDelta { .. } | Frame::BaselineChunk(_))
                && tx.send(f).is_err()
            {
                break;
            }
            if downstream.write_all(&encoded).is_err() {
                break;
            }
        }
        let _ = downstream.shutdown(Shutdown::Both);
    });
    Ok((client, trace))
}
impl Trace {
    pub fn wire_bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }
    pub fn packets(&self, world: &World) -> Result<Vec<Packet>> {
        let dict = WireDictionary::new(world)?;
        let mut data = vec![];
        let mut packets = vec![];
        for frame in self.frames.try_iter() {
            match frame {
                Frame::BaselineChunk(BaselineChunk::Begin { .. }) => data.clear(),
                Frame::BaselineChunk(BaselineChunk::Chunk(bytes)) => data.extend(bytes),
                Frame::BaselineChunk(BaselineChunk::End) => {
                    let b = codec::decode_baseline(&dict, &data)?;
                    packets.push(Packet {
                        bytes: data.len(),
                        base: Some(b.states),
                        delta: b.initial,
                    });
                }
                Frame::StateDelta { data, .. } => packets.push(Packet {
                    base: None,
                    bytes: data.len(),
                    delta: codec::decode_delta(&dict, &data)?,
                }),
                _ => unreachable!(),
            }
        }
        Ok(packets)
    }
}
