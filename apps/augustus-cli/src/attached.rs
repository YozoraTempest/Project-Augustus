// SPDX-License-Identifier: GPL-3.0-only

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::Path,
    time::Duration,
};

use serde::Deserialize;
use serde_json::{Value, json};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const REPLY_TIMEOUT: Duration = Duration::from_secs(65);
const MAX_RESPONSE: u64 = 64 * 1024 * 1024;

#[derive(Clone, Deserialize)]
pub(crate) struct AttachedGame {
    port: u16,
    token: String,
}

impl AttachedGame {
    pub fn discover(debug_dir: &Path) -> Result<Self, String> {
        let file = fs::read(debug_dir.join("ipc.json")).map_err(|error| error.to_string())?;
        let game: Self = serde_json::from_slice(&file).map_err(|error| error.to_string())?;
        if game.port == 0
            || game.token.len() != 64
            || !game.token.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("Invalid Godot IPC discovery file".to_owned());
        }
        Ok(game)
    }

    pub fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        self.request(method, params)
            .map_err(|error| error.to_string())
    }

    fn request(&self, method: &str, params: Value) -> Result<Value, Box<dyn std::error::Error>> {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let mut stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)?;
        stream.set_read_timeout(Some(REPLY_TIMEOUT))?;
        stream.set_write_timeout(Some(CONNECT_TIMEOUT))?;
        let body = json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}).to_string();
        write!(
            stream,
            "POST / HTTP/1.1\r\nHost: localhost:{}\r\nX-Augustus-Token: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            self.port,
            self.token,
            body.len()
        )?;
        let mut response = BufReader::new(stream).take(MAX_RESPONSE);
        let mut status = String::new();
        response.read_line(&mut status)?;
        if status.split_ascii_whitespace().nth(1) != Some("200") {
            return Err(format!("Godot IPC returned {}", status.trim()).into());
        }
        let mut length = None;
        loop {
            let mut header = String::new();
            if response.read_line(&mut header)? == 0 {
                return Err("Incomplete Godot IPC response".into());
            }
            if header == "\r\n" {
                break;
            }
            if let Some((key, value)) = header.split_once(':')
                && key.eq_ignore_ascii_case("Content-Length")
            {
                length = Some(value.trim().parse::<usize>()?);
            }
        }
        let length = length
            .filter(|&length| length as u64 <= response.limit())
            .ok_or("Invalid Godot IPC content length")?;
        let mut body = vec![0; length];
        response.read_exact(&mut body)?;
        let rpc: Value = serde_json::from_slice(&body)?;
        if rpc["jsonrpc"] != "2.0" || rpc["id"] != 1 {
            return Err("Unmatched Godot IPC response".into());
        }
        rpc.get("result")
            .filter(|value| value["ok"].is_boolean())
            .cloned()
            .ok_or_else(|| {
                rpc["error"]["message"]
                    .as_str()
                    .unwrap_or("Invalid Godot IPC result")
                    .to_owned()
                    .into()
            })
    }
}
