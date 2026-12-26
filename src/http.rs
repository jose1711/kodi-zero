//! Shared, bounded HTTP transport to the connected Kodi peer. No DNS,
//! redirects, authentication, retries or direct requests to add-on URLs.
use crate::protocol::Call;
use gh0st_app::{Cx, Watch};
use serde_json::Value;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

pub const MAX_BYTES: usize = 1024 * 1024;
const HEADER: usize = 8192;
const MAX_WORKERS: usize = 4;
const HTTP_HELP: &str = "Enable HTTP control in Kodi and check the HTTP port";

#[derive(Debug, PartialEq)]
pub enum Error {
    NoConnection,
    Http,
    Framing,
    Oversize,
    Invalid,
}

impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Self::Http
    }
}

impl Error {
    pub fn message(&self) -> &'static str {
        match self {
            Self::NoConnection | Self::Http => HTTP_HELP,
            Self::Framing => "HTTP reply needs Content-Length. Check the Kodi HTTP port",
            Self::Oversize => "Kodi HTTP reply exceeds 1 MiB",
            Self::Invalid => "Invalid Kodi HTTP reply. Check the HTTP port",
        }
    }
}

fn length(header: &[u8]) -> Result<usize, Error> {
    let mut lines = std::str::from_utf8(header)
        .map_err(|_| Error::Http)?
        .lines();
    if lines.next().and_then(|line| line.split_whitespace().nth(1)) != Some("200") {
        return Err(Error::Http);
    }
    let mut len = None;
    for line in lines {
        let (key, value) = line.split_once(':').ok_or(Error::Framing)?;
        if key.eq_ignore_ascii_case("transfer-encoding") {
            return Err(Error::Framing);
        }
        if key.eq_ignore_ascii_case("content-length") {
            if len.is_some() {
                return Err(Error::Framing);
            }
            len = Some(value.trim().parse::<usize>().map_err(|_| Error::Framing)?);
        }
    }
    match len {
        Some(n) if n > MAX_BYTES => Err(Error::Oversize),
        Some(n) if n > 0 => Ok(n),
        _ => Err(Error::Framing),
    }
}

pub fn get(
    addr: SocketAddr,
    path: &str,
    deadline: Instant,
    live: impl Fn() -> bool,
) -> Result<Vec<u8>, Error> {
    request(addr, path, None, deadline, live)
}

fn request(
    addr: SocketAddr,
    path: &str,
    body: Option<&[u8]>,
    deadline: Instant,
    live: impl Fn() -> bool,
) -> Result<Vec<u8>, Error> {
    let left = || {
        deadline
            .checked_duration_since(Instant::now())
            .ok_or(Error::Http)
    };
    if !live() {
        return Err(Error::Http);
    }
    // Only this step can permit a favourite to use its TCP fallback.
    let mut stream = TcpStream::connect_timeout(&addr, left()?.min(Duration::from_secs(3)))
        .map_err(|_| Error::NoConnection)?;
    let start = match body {
        Some(data) => format!(
            "POST {path} HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
            data.len()
        ),
        None => format!("GET {path} HTTP/1.1\r\n"),
    };
    let header = format!("{start}Host: {addr}\r\nConnection: close\r\n\r\n");
    for mut bytes in [header.as_bytes(), body.unwrap_or_default()] {
        while !bytes.is_empty() {
            // A switch or Esc may have occurred during connect.
            if !live() {
                return Err(Error::Http);
            }
            stream.set_write_timeout(Some(left()?))?;
            let n = stream.write(bytes)?;
            if n == 0 {
                return Err(Error::Http);
            }
            bytes = &bytes[n..];
        }
    }
    let mut data = Vec::new();
    let mut buf = [0; 8192];
    let mut expected = None;
    loop {
        stream.set_read_timeout(Some(left()?))?;
        let n = stream.read(&mut buf)?;
        if n == 0 {
            return Err(Error::Http);
        }
        let start = data.len().saturating_sub(3);
        data.extend_from_slice(&buf[..n]);
        if expected.is_none() {
            if let Some(end) = data[start..].windows(4).position(|w| w == b"\r\n\r\n") {
                let end = start + end;
                if end > HEADER {
                    return Err(Error::Http);
                }
                expected = Some(length(&data[..end])?);
                data.drain(..end + 4);
            } else if data.len() > HEADER {
                return Err(Error::Http);
            }
        }
        if let Some(len) = expected {
            if data.len() >= len {
                data.truncate(len);
                return Ok(data);
            }
        }
    }
}

fn post(addr: SocketAddr, id: u64, mut req: Value, live: Weak<UnixStream>) -> Result<Value, Error> {
    req["id"] = id.into();
    let deadline = Instant::now() + Duration::from_secs(90);
    let bytes = request(
        addr,
        "/jsonrpc",
        Some(req.to_string().as_bytes()),
        deadline,
        || live.strong_count() > 0,
    )?;
    if live.strong_count() == 0 {
        return Err(Error::Http);
    }
    let mut value: Value = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
    if value["id"].as_u64() != Some(id) {
        return Err(Error::Invalid);
    }
    if value.get("error").is_some() {
        // Never propagate messages containing add-on URLs.
        return Ok(Value::Null);
    }
    value
        .get_mut("result")
        .map(Value::take)
        .ok_or(Error::Invalid)
}

struct Job {
    call: Call,
    fallback: Option<Value>,
    watch: Watch,
    _signal: Arc<UnixStream>,
    result: Receiver<Result<Value, Error>>,
    running: Weak<()>,
}

pub struct Reply {
    pub call: Call,
    pub result: Result<Value, Error>,
    pub fallback: Option<Value>,
}

#[derive(Default)]
pub struct Jobs {
    active: Vec<Job>,
    serial: u64,
    workers: Arc<()>,
}

impl Jobs {
    pub fn launching(&self) -> bool {
        self.active.iter().any(|j| j.call.launch())
    }

    pub fn start(
        &mut self,
        addr: SocketAddr,
        call: Call,
        req: Value,
        cx: &mut Cx,
    ) -> io::Result<()> {
        // One owner plus one reference per worker, even after Esc or a
        // change of instance. Cancelled workers cannot publish to a new job.
        if Arc::strong_count(&self.workers) > MAX_WORKERS
            || self.active.iter().any(|j| j.call == call)
        {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let (signal, done) = UnixStream::pair()?;
        let signal = Arc::new(signal);
        let live = Arc::downgrade(&signal);
        let (tx, result) = channel();
        let fallback = (call == Call::Launch).then(|| req.clone());
        self.serial = self.serial.wrapping_add(1);
        let id = self.serial;
        let slot = self.workers.clone();
        let lifetime = Arc::new(());
        let running = Arc::downgrade(&lifetime);
        std::thread::Builder::new().spawn(move || {
            let _ = tx.send(post(addr, id, req, live));
            drop((lifetime, slot, done));
        })?;
        self.active.push(Job {
            call,
            fallback,
            watch: cx.watch(signal.as_raw_fd()),
            _signal: signal,
            result,
            running,
        });
        Ok(())
    }

    pub fn finish(&mut self, watch: Watch, cx: &mut Cx) -> Option<Reply> {
        let i = self.active.iter().position(|j| j.watch == watch)?;
        let job = self.active.swap_remove(i);
        cx.unwatch(watch);
        Some(Reply {
            call: job.call,
            fallback: job.fallback,
            result: job.result.try_recv().unwrap_or(Err(Error::Http)),
        })
    }

    pub fn cancel_folder(&mut self, cx: &mut Cx) -> Option<Weak<()>> {
        let i = self.active.iter().position(|j| j.call == Call::Directory)?;
        let job = self.active.swap_remove(i);
        cx.unwatch(job.watch);
        Some(job.running)
    }

    pub fn clear(&mut self, cx: &mut Cx) {
        for job in self.active.drain(..) {
            cx.unwatch(job.watch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, TcpListener};

    #[test]
    fn stalled_post_hits_the_deadline_without_permitting_tcp_fallback() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut first = [0; 4];
            socket.read_exact(&mut first).unwrap();
            assert_eq!(&first, b"POST");
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 42\r\n\r\n{")
                .unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            // The client must end the connection while this reply is incomplete.
            socket.read_to_end(&mut Vec::new()).unwrap();
        });
        let result = request(
            addr,
            "/jsonrpc",
            Some(b"{}"),
            Instant::now() + Duration::from_millis(150),
            || true,
        );
        assert_eq!(result, Err(Error::Http));
        server.join().unwrap();
    }
}
