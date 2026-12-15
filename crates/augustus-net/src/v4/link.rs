// SPDX-License-Identifier: GPL-3.0-only

//! The caller only touches bounded channels. Blocking socket ownership is
//! confined to I/O threads. A baseline is one writer queue entry.
use super::{StreamTransport, codec::MAX_BASELINE, wire::*};
use std::{
    io::{self, Read, Write},
    net::{Shutdown, TcpStream},
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError, TrySendError},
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
fn send_out(s: &mut impl Write, item: Out) -> io::Result<bool> {
    match item {
        Out::Packet(f) => f.write(&mut *s)?,
        Out::Baseline(server_tick, clock, data) => {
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
        Out::Finish => {
            Frame::from(Message::Done).write(&mut *s)?;
            return Ok(false);
        }
    }
    Ok(true)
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
            Ok(item) => {
                if !send_out(s, item)? {
                    return Ok(());
                }
            }
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}
impl V4Link {
    pub fn new(s: impl Into<StreamTransport>, server: bool) -> io::Result<Self> {
        Self::with_wake(s, server, Arc::new(|| {}))
    }
    pub fn with_wake(s: impl Into<StreamTransport>, server: bool, wake: Wake) -> io::Result<Self> {
        let stream = s.into();
        let s = stream.socket();
        s.set_nonblocking(false)?;
        s.set_nodelay(true)?;
        s.set_read_timeout(Some(TIMEOUT))?;
        s.set_write_timeout(Some(TIMEOUT))?;
        let (tx, out) = mpsc::sync_channel(64);
        let (input, rx) = mpsc::sync_channel(128);
        let StreamTransport::Plain(s) = stream else {
            s.set_read_timeout(Some(TLS_POLL))?;
            let handle = s.try_clone()?;
            thread::Builder::new()
                .name("v4-tls-io".into())
                .spawn(move || {
                    let mut io = TlsIo {
                        stream,
                        out,
                        last_read: Instant::now(),
                        ping: Instant::now(),
                        seq: 0,
                    };
                    let _ = io.run(server, input, &wake);
                    let _ = io.stream.socket().shutdown(Shutdown::Both);
                    wake();
                })?;
            return Ok(Self {
                stream: Some(handle),
                tx,
                rx,
            });
        };
        let (mut reader, mut writer) = (s.try_clone()?, s.try_clone()?);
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

// Retry inside Read so read_exact retains both partial headers and payloads.
// Only this thread may advance the TLS connection's record state.
struct TlsIo {
    stream: StreamTransport,
    out: Receiver<Out>,
    last_read: Instant,
    ping: Instant,
    seq: u64,
}
const TLS_POLL: Duration = Duration::from_millis(5);

impl TlsIo {
    fn write_pending(&mut self) -> io::Result<bool> {
        if self.ping.elapsed() >= HEARTBEAT {
            self.seq += 1;
            Frame::from(Message::Ping(self.seq)).write(&mut self.stream)?;
            self.ping = Instant::now();
        }
        while let Ok(item) = self.out.try_recv() {
            if !send_out(&mut self.stream, item)? {
                self.stream.flush()?;
                return Ok(false);
            }
        }
        self.stream.flush()?;
        Ok(true)
    }

    fn run(&mut self, server: bool, input: SyncSender<Frame>, wake: &Wake) -> io::Result<()> {
        loop {
            let f = Frame::read(&mut *self)?;
            if let Frame::Control(m) = &f {
                match **m {
                    Message::Ping(n) => {
                        Frame::from(Message::Pong(n)).write(&mut self.stream)?;
                        self.stream.flush()?;
                        continue;
                    }
                    Message::Pong(_) => continue,
                    _ => {}
                }
            } else if server {
                return Err(super::invalid());
            }
            let done = matches!(&f,Frame::Control(m) if matches!(**m,Message::Done));
            let mut pending = f;
            loop {
                match input.try_send(pending) {
                    Ok(()) => break,
                    Err(TrySendError::Disconnected(_)) => return Ok(()),
                    Err(TrySendError::Full(frame)) => {
                        // Keep one undelivered frame. The caller sets the read
                        // pace, but the reverse direction must keep moving.
                        pending = frame;
                        if !self.write_pending()? {
                            return Ok(());
                        }
                        thread::sleep(TLS_POLL);
                        // A local read pause is not remote inactivity.
                        self.last_read = Instant::now();
                    }
                }
            }
            wake();
            if done {
                return Ok(());
            }
        }
    }
}
impl Read for TlsIo {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            if self.last_read.elapsed() >= TIMEOUT {
                return Err(io::ErrorKind::TimedOut.into());
            }
            if !self.write_pending()? {
                return Ok(0);
            }
            match self.stream.read(buf) {
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    continue;
                }
                Ok(n) => {
                    self.last_read = Instant::now();
                    return Ok(n);
                }
                Err(e) => return Err(e),
            }
        }
    }
}
