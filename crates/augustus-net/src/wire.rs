// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    Result,
    identity::{Identity, Reject},
    proof::Proof,
    recovery::RecoveryPoint,
    transport::{Input, Verification},
};
use augustus_core::lockstep::{SealedFrame, StateFingerprint};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    io::{self, Read, Write},
    net::{Shutdown, TcpStream},
};

pub const MAX_MESSAGE: usize = 64 * 1024 * 1024;
pub const TCP_PROTOCOL_VERSION: u32 = 3;
const MAX_HELLO: usize = 64 * 1024;
const PLAN: &str = "plan";

#[derive(Serialize, Deserialize)]
pub struct Hello {
    pub identity: Identity,
    pub confirmed: u64,
    pub spectator: bool,
    pub room_id: Option<u64>,
}

impl Hello {
    pub fn validate(
        &self,
        game: &crate::transport::Game,
        spectator: bool,
        room: Option<u64>,
    ) -> Result<()> {
        game.identity.check(&self.identity)?;
        if self.spectator != spectator
            || (self.room_id != room && (self.room_id.is_some() || game.host.last_frame() != 0))
        {
            return Err(Reject::new("wrong_session", vec![]).into());
        }
        if self.confirmed > game.host.last_frame() {
            return Err(Reject::new("invalid_confirmation", vec![]).into());
        }
        Ok(())
    }

    pub fn send(&self, stream: &mut TcpStream) -> Result<()> {
        write_message(
            stream,
            &serde_json::json!({"Hello":{
                "transport":TCP_PROTOCOL_VERSION,"kind":PLAN,"identity":self.identity,
                "confirmed":self.confirmed,"spectator":self.spectator,"room_id":self.room_id
            }}),
        )?;
        Ok(())
    }

    pub fn receive(stream: &mut TcpStream) -> Result<Self> {
        let mut packet: serde_json::Value = read_limited(stream, MAX_HELLO)?;
        let hello = packet
            .get_mut("Hello")
            .ok_or_else(|| Reject::new("expected_hello", vec![]))?
            .take();
        // v2 only advertised the transport inside Identity and had no schema.
        let transport = hello
            .get("transport")
            .or_else(|| hello["identity"].get("transport"));
        if transport.and_then(|v| v.as_u64()) != Some(TCP_PROTOCOL_VERSION.into()) {
            return Err(Reject::new("unsupported_transport", vec!["upgrade_to_v3".into()]).into());
        }
        if hello["kind"] != PLAN {
            return Err(Reject::new("unsupported_capability", vec![PLAN.into()]).into());
        }
        serde_json::from_value(hello).map_err(|_| Reject::new("invalid_hello", vec![]).into())
    }
}

#[derive(Serialize, Deserialize)]
pub enum Request {
    Step { confirmed: u64, inputs: Vec<Input> },
    Recover { confirmed: u64, frame: u64 },
    Done { confirmed: u64 },
}

#[derive(Serialize, Deserialize)]
pub enum Response {
    Rejected(#[serde(deserialize_with = "read_rejection")] Reject),
    Checkpoint {
        point: Box<RecoveryPoint>,
        through: u64,
        verification: Verification,
    },
    Frame {
        sealed: SealedFrame,
        proof: Proof,
    },
    Current {
        state: StateFingerprint,
        done: bool,
    },
}

// Older hosts reply to an incompatible Hello with a plain string. Never
// display the remote text or allow a legacy connection into the session.
fn read_rejection<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<Reject, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    if value.is_string() {
        return Ok(Reject::new(
            "unsupported_transport",
            vec!["upgrade_to_v3".into()],
        ));
    }
    serde_json::from_value(value).map_err(serde::de::Error::custom)
}

pub fn response(stream: &mut TcpStream) -> Result<Response> {
    let response = read_message(stream)?;
    match response {
        Response::Rejected(reason) => Err(reason.into()),
        other => Ok(other),
    }
}

pub fn receive_frame(stream: &mut TcpStream, expected: u64) -> Result<(SealedFrame, Proof)> {
    match response(stream)? {
        Response::Frame { sealed, proof } if sealed.number == expected => Ok((sealed, proof)),
        _ => Err(invalid(format!("expected frame {expected}")).into()),
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub fn read_message<T: DeserializeOwned>(stream: &mut TcpStream) -> io::Result<T> {
    read_limited(stream, MAX_MESSAGE)
}

fn read_limited<T: DeserializeOwned>(stream: &mut TcpStream, limit: usize) -> io::Result<T> {
    let result = decode(stream, limit);
    if result.is_err() {
        // A partial header or body cannot be resumed as the next packet.
        let _ = stream.shutdown(Shutdown::Both);
    }
    result
}

fn decode<T: DeserializeOwned>(reader: &mut impl Read, limit: usize) -> io::Result<T> {
    let mut header = [0; 4];
    reader.read_exact(&mut header)?;
    let length = u32::from_be_bytes(header) as usize;
    if !(1..=limit).contains(&length) {
        return Err(invalid(format!("invalid_length {length}")));
    }
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(|error| invalid(error.to_string()))
}

pub fn write_message(writer: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(message).map_err(|error| invalid(error.to_string()))?;
    if !(1..=MAX_MESSAGE).contains(&bytes.len()) {
        return Err(invalid(format!("invalid_length {}", bytes.len())));
    }
    writer.write_all(&(bytes.len() as u32).to_be_bytes())?;
    writer.write_all(&bytes)
}
