// SPDX-License-Identifier: GPL-3.0-only

//! Loopback transport. The listener only parses HTTP and queues work.

use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

const MAX_HEADER: u64 = 8 * 1024;
const MAX_BODY: usize = 1024 * 1024;
const QUEUE_SIZE: usize = 16;
const IO_TIMEOUT: Duration = Duration::from_secs(2);
const REPLY_TIMEOUT: Duration = Duration::from_secs(60);

pub(crate) struct Request {
    pub method: String,
    pub params: Value,
    pub reply: SyncSender<Value>,
}

pub(crate) struct DebugIpcServer {
    pub requests: Receiver<Request>,
    saves: PathBuf,
    shutdown: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    discovery: PathBuf,
    discovery_content: Vec<u8>,
}

impl DebugIpcServer {
    pub fn start(directory: &Path) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        listener.set_nonblocking(true)?;
        let token: String = random_token()?
            .into_iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let discovery = directory.join("ipc.json");
        let saves = directory.join("saves");
        fs::create_dir_all(&saves)?;
        if saves.canonicalize()?.parent() != Some(directory.canonicalize()?.as_path()) {
            return Err(io::Error::other(
                "IPC saves directory must be inside the debug directory",
            ));
        }
        let discovery_content = json!({"pid": std::process::id(), "port": listener.local_addr()?.port(),
            "token": token, "started_at": SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()})
            .to_string().into_bytes();
        let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
        temporary.write_all(&discovery_content)?;
        temporary.persist(&discovery)?;
        let (send, requests) = mpsc::sync_channel(QUEUE_SIZE);
        let shutdown = Arc::new(AtomicBool::new(false));
        let stop = shutdown.clone();
        let thread = thread::spawn(move || listen(listener, &token, &send, &stop));
        Ok(Self {
            requests,
            saves,
            shutdown,
            thread: Some(thread),
            discovery,
            discovery_content,
        })
    }
    pub fn save_path(&self, name: &str) -> Option<PathBuf> {
        let (stem, extension) = name.rsplit_once('.')?;
        if stem.is_empty()
            || stem.len() > 120
            || !stem
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
            || !matches!(extension, "augustus" | "json")
        {
            return None;
        }
        let path = self.saves.join(name);
        let canonical = self.saves.canonicalize().ok()?;
        if canonical.parent()
            != self
                .saves
                .parent()
                .and_then(|parent| parent.canonicalize().ok())
                .as_deref()
        {
            return None;
        }
        match fs::symlink_metadata(&path) {
            Ok(metadata)
                if metadata.is_file()
                    && path
                        .canonicalize()
                        .is_ok_and(|path| path.parent() == Some(&canonical)) =>
            {
                Some(path)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Some(path),
            _ => None,
        }
    }
}

impl Drop for DebugIpcServer {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if fs::read(&self.discovery).is_ok_and(|contents| contents == self.discovery_content) {
            let _ = fs::remove_file(&self.discovery);
        }
    }
}

fn listen(listener: TcpListener, token: &str, send: &SyncSender<Request>, stop: &Arc<AtomicBool>) {
    let mut clients: Vec<JoinHandle<()>> = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        let mut index = 0;
        while index < clients.len() {
            if clients[index].is_finished() {
                let _ = clients.swap_remove(index).join();
            } else {
                index += 1;
            }
        }
        match listener.accept() {
            Ok((mut stream, _)) if clients.len() < QUEUE_SIZE => {
                let (token, send, stop) = (token.to_owned(), send.clone(), stop.clone());
                clients.push(thread::spawn(move || {
                    let _ = serve(&mut stream, &token, &send, &stop);
                }));
            }
            Ok((stream, _)) => drop(stream),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(1))
            }
            Err(_) => break,
        }
    }
    for client in clients {
        let _ = client.join();
    }
}

fn serve(
    stream: &mut TcpStream,
    token: &str,
    queue: &SyncSender<Request>,
    stop: &AtomicBool,
) -> io::Result<()> {
    // Windows can inherit the listener's nonblocking mode on accepted sockets.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut reader = BufReader::new(&mut *stream);
    let mut headers = Vec::new();
    let mut limited = (&mut reader).take(MAX_HEADER);
    let started = Instant::now();
    loop {
        let count = limited.read_until(b'\n', &mut headers)?;
        if count == 0 || started.elapsed() > IO_TIMEOUT {
            return reject(reader, "400 Bad Request");
        }
        if headers.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    let headers = std::str::from_utf8(&headers).unwrap_or_default();
    let mut lines = headers.split("\r\n");
    let mut request_line = lines.next().unwrap_or_default().split_ascii_whitespace();
    let header = |name: &str| {
        let mut values = lines
            .clone()
            .filter_map(|line| line.split_once(':'))
            .filter(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim());
        values.next().filter(|_| values.next().is_none())
    };
    if header("X-Augustus-Token") != Some(token) {
        return reject(reader, "401 Unauthorized");
    }
    if request_line.next() != Some("POST") {
        return reject(reader, "405 Method Not Allowed");
    }
    if request_line.next() != Some("/") || request_line.next() != Some("HTTP/1.1") {
        return reject(reader, "400 Bad Request");
    }
    let Some(length) = header("Content-Length").and_then(|value| value.parse::<usize>().ok())
    else {
        return reject(reader, "411 Length Required");
    };
    if length > MAX_BODY {
        return reject(reader, "413 Content Too Large");
    }
    let mut body = Vec::with_capacity(length);
    let mut limited = (&mut reader).take(length as u64);
    let started = Instant::now();
    while limited.limit() > 0 && started.elapsed() < IO_TIMEOUT {
        let mut buffer = [0; 8192];
        let count = limited.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        body.extend_from_slice(&buffer[..count]);
    }
    let rpc: Value = match (body.len() == length)
        .then(|| serde_json::from_slice(&body))
        .transpose()
    {
        Ok(Some(rpc)) => rpc,
        _ => {
            return write_http(
                reader,
                "200 OK",
                &rpc_error(Value::Null, -32700, "Parse error"),
            );
        }
    };
    let id = rpc.get("id").cloned().unwrap_or_default();
    let method = rpc.get("method").and_then(Value::as_str);
    let params = rpc.get("params").cloned().unwrap_or_else(|| json!({}));
    let Some(method) = method.filter(|_| {
        rpc["jsonrpc"] == "2.0" && (id.is_string() || id.is_number()) && params.is_object()
    }) else {
        return write_http(
            reader,
            "200 OK",
            &rpc_error(Value::Null, -32600, "Invalid request"),
        );
    };
    let (reply, response) = mpsc::sync_channel(1);
    if queue
        .try_send(Request {
            method: method.to_owned(),
            params,
            reply,
        })
        .is_err()
    {
        return write_http(
            reader,
            "200 OK",
            &rpc_error(id, -32000, "Game request queue is full"),
        );
    }
    let started = Instant::now();
    while !stop.load(Ordering::Relaxed) && started.elapsed() < REPLY_TIMEOUT {
        match response.recv_timeout(Duration::from_millis(25)) {
            Ok(result) => {
                return write_http(
                    reader,
                    "200 OK",
                    &json!({"jsonrpc":"2.0", "id":id, "result":result}),
                );
            }
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    write_http(
        reader,
        "200 OK",
        &rpc_error(id, -32000, "Game did not reply"),
    )
}

fn reject(reader: BufReader<&mut TcpStream>, status: &str) -> io::Result<()> {
    write_http(reader, status, &Value::Null)
}

fn write_http(mut reader: BufReader<&mut TcpStream>, status: &str, body: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(body)?;
    let stream = reader.get_mut();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        bytes.len()
    )?;
    stream.write_all(&bytes)?;
    // Closing a socket with unread request bytes can reset the connection before
    // the client reads the response. Finish sending first, then drain briefly.
    reader.get_ref().shutdown(Shutdown::Write)?;
    reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(100)))?;
    let mut buffer = [0; 8192];
    let deadline = Instant::now() + Duration::from_millis(100);
    while Instant::now() < deadline {
        if !reader.read(&mut buffer).is_ok_and(|count| count != 0) {
            break;
        }
    }
    Ok(())
}

fn rpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0", "id":id, "error":{"code":code, "message":message}})
}

#[cfg(unix)]
fn random_token() -> io::Result<[u8; 32]> {
    let mut bytes = [0; 32];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[cfg(windows)]
fn random_token() -> io::Result<[u8; 32]> {
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(
            algorithm: *mut std::ffi::c_void,
            buffer: *mut u8,
            length: u32,
            flags: u32,
        ) -> i32;
    }
    const BCRYPT_USE_SYSTEM_PREFERRED_RNG: u32 = 2;
    let mut bytes = [0; 32];
    // SAFETY: The system provider expects a null handle and writes exactly the supplied buffer length.
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status == 0 {
        Ok(bytes)
    } else {
        Err(io::Error::other(format!("BCryptGenRandom: {status:#x}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authenticated_loopback_reaches_the_game_queue_and_cleans_up() {
        let directory = tempfile::tempdir().unwrap();
        let dir = directory.path();
        let server = DebugIpcServer::start(dir).unwrap();
        let discovery: Value =
            serde_json::from_slice(&fs::read(dir.join("ipc.json")).unwrap()).unwrap();
        assert_eq!(discovery["pid"], std::process::id());
        assert!(discovery["started_at"].is_u64());
        let token = discovery["token"].as_str().unwrap().to_owned();
        assert_eq!(token.len(), 64);
        let port = u16::try_from(discovery["port"].as_u64().unwrap()).unwrap();
        let call = move |path: &str, token: Option<&str>| {
            let mut connection = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            connection.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
            let body = r#"{"jsonrpc":"2.0","id":7,"method":"debug_exec","params":{"line":"help"}}"#;
            write!(
                connection,
                "POST {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n",
                body.len()
            )
            .unwrap();
            if let Some(token) = token {
                write!(connection, "X-Augustus-Token: {token}\r\n").unwrap();
            }
            write!(connection, "\r\n").unwrap();
            if token != Some("wrong") {
                if path == "/" && token.is_some() {
                    // The request body can arrive after the server starts reading.
                    thread::sleep(Duration::from_millis(25));
                }
                connection.write_all(body.as_bytes()).unwrap();
            }
            let mut response = String::new();
            connection.read_to_string(&mut response).unwrap();
            response
        };
        assert!(call("/", None).starts_with("HTTP/1.1 401"));
        assert!(call("/", Some("wrong")).starts_with("HTTP/1.1 401"));
        assert!(call("/invalid", Some(&token)).starts_with("HTTP/1.1 400"));
        let client = thread::spawn(move || call("/", Some(&token)));
        let request = server.requests.recv_timeout(IO_TIMEOUT).unwrap();
        assert_eq!(request.method, "debug_exec");
        assert_eq!(request.params["line"], "help");
        request.reply.send(json!({"ok":true})).unwrap();
        let response = client.join().unwrap();
        let reply: Value =
            serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(reply, json!({"jsonrpc":"2.0","id":7,"result":{"ok":true}}));
        drop(server);
        assert!(!dir.join("ipc.json").exists());
    }
}
