// SPDX-License-Identifier: GPL-3.0-only

//! The caller only touches bounded channels. Blocking socket ownership is
//! confined to the two I/O threads. A baseline is one writer queue entry.
use super::{codec::MAX_BASELINE, wire::*};
use std::{
    io,
    net::{Shutdown, TcpStream},
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

pub type Wake = Arc<dyn Fn() + Send + Sync>;
const HEARTBEAT: Duration = Duration::from_secs(2);
const TIMEOUT: Duration = Duration::from_secs(10);
enum Out {
    Packet(Frame),
    Baseline(u64, ClockState, Vec<u8>),
    Finish,
}
pub struct V4Link {
    stream: Option<TcpStream>,
    tx: SyncSender<Out>,
    rx: Receiver<Frame>,
}
fn write_loop(s: &mut TcpStream, rx: Receiver<Out>) -> io::Result<()> {
    let mut ping = Instant::now();
    let mut seq = 0;
    loop {
        if ping.elapsed() >= HEARTBEAT {
            seq += 1;
            Frame::from(Message::Ping(seq)).write(&mut *s)?;
            ping = Instant::now();
        }
        match rx.recv_timeout(HEARTBEAT.saturating_sub(ping.elapsed())) {
            Ok(Out::Packet(f)) => f.write(&mut *s)?,
            Ok(Out::Baseline(server_tick, clock, data)) => {
                Frame::BaselineChunk(BaselineChunk::Begin {
                    server_tick,
                    clock,
                    total: data.len(),
                })
                .write(&mut *s)?;
                for b in data.chunks(CHUNK) {
                    Frame::BaselineChunk(BaselineChunk::Chunk(b.to_vec())).write(&mut *s)?;
                }
                Frame::BaselineChunk(BaselineChunk::End).write(&mut *s)?;
            }
            Ok(Out::Finish) => return Frame::from(Message::Done).write(&mut *s),
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}
impl V4Link {
    pub fn new(s: TcpStream, server: bool) -> io::Result<Self> {
        Self::with_wake(s, server, Arc::new(|| {}))
    }
    pub fn with_wake(s: TcpStream, server: bool, wake: Wake) -> io::Result<Self> {
        s.set_nonblocking(false)?;
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(TIMEOUT))?;
        s.set_write_timeout(Some(TIMEOUT))?;
        let (mut reader, mut writer) = (s.try_clone()?, s.try_clone()?);
        let (tx, out) = mpsc::sync_channel(64);
        let (input, rx) = mpsc::sync_channel(128);
        let pong = tx.clone();
        thread::Builder::new()
            .name("v4-writer".into())
            .spawn(move || {
                let _ = write_loop(&mut writer, out);
                let _ = writer.shutdown(Shutdown::Both);
            })?;
        thread::Builder::new()
            .name("v4-reader".into())
            .spawn(move || {
                while let Ok(f) = Frame::read(&mut reader) {
                    if let Frame::Control(m) = &f {
                        match **m {
                            Message::Ping(n) => {
                                if pong.try_send(Out::Packet(Message::Pong(n).into())).is_err() {
                                    break;
                                }
                                continue;
                            }
                            Message::Pong(_) => continue,
                            _ => {}
                        }
                    } else if server {
                        break;
                    }
                    let done = matches!(&f,Frame::Control(m) if matches!(**m,Message::Done));
                    if input.send(f).is_err() {
                        break;
                    }
                    wake();
                    if done {
                        break;
                    }
                }
                drop(input);
                wake();
            })?;
        Ok(Self {
            stream: Some(s),
            tx,
            rx,
        })
    }
    pub fn poll(&self) -> io::Result<Option<Frame>> {
        match self.rx.try_recv() {
            Ok(f) => Ok(Some(f)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(_) => Err(io::Error::other("lost")),
        }
    }
    fn enqueue(&self, v: Out) -> io::Result<()> {
        self.tx
            .try_send(v)
            .map_err(|_| io::Error::other("v4 writer unavailable"))
    }
    pub fn send(&self, f: impl Into<Frame>) -> io::Result<()> {
        self.enqueue(Out::Packet(f.into()))
    }
    pub fn baseline(&self, tick: u64, c: ClockState, data: Vec<u8>) -> io::Result<()> {
        if data.len() > MAX_BASELINE {
            return Err(super::invalid());
        }
        self.enqueue(Out::Baseline(tick, c, data))
    }
    /// Queue an orderly close after all previously submitted frames.
    pub fn finish(mut self) {
        if self.enqueue(Out::Finish).is_ok() {
            self.stream.take();
        }
    }
}
impl Drop for V4Link {
    fn drop(&mut self) {
        if let Some(s) = &self.stream {
            let _ = s.shutdown(Shutdown::Both);
        }
    }
}
