// SPDX-License-Identifier: GPL-3.0-only

use rustls::{ClientConnection, ServerConnection, StreamOwned};
use std::{
    io::{self, Read, Write},
    net::TcpStream,
};

pub enum StreamTransport {
    Plain(TcpStream),
    TlsClient(Box<StreamOwned<ClientConnection, TcpStream>>),
    TlsServer(Box<StreamOwned<ServerConnection, TcpStream>>),
}
impl From<TcpStream> for StreamTransport {
    fn from(s: TcpStream) -> Self {
        Self::Plain(s)
    }
}
impl StreamTransport {
    pub(crate) fn socket(&self) -> &TcpStream {
        match self {
            Self::Plain(s) => s,
            Self::TlsClient(s) => &s.sock,
            Self::TlsServer(s) => &s.sock,
        }
    }
}
impl Read for StreamTransport {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.read(b),
            Self::TlsClient(s) => s.read(b),
            Self::TlsServer(s) => s.read(b),
        }
    }
}
impl Write for StreamTransport {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(s) => s.write(b),
            Self::TlsClient(s) => s.write(b),
            Self::TlsServer(s) => s.write(b),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(s) => s.flush(),
            Self::TlsClient(s) => s.flush(),
            Self::TlsServer(s) => s.flush(),
        }
    }
}
