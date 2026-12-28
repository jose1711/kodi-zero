//! Shared, bounded HTTP transport to the connected Kodi peer. No DNS,
//! redirects, retries or direct requests to add-on URLs. A login goes only
//! to that peer, as basic authentication.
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
/// The web server of the connected Kodi, with the login it asks for.
#[derive(Clone, PartialEq)]
pub struct Peer {
    pub addr: SocketAddr,
    pub auth: Option<Arc<str>>,
}

impl From<SocketAddr> for Peer {
    fn from(addr: SocketAddr) -> Self {
        Self { addr, auth: None }
    }
}

/// The value of the Authorization header.
pub fn basic(user: &str, password: &str) -> Arc<str> {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::from("Basic ");
    for part in format!("{user}:{password}").as_bytes().chunks(3) {
        let bits = (0..3).fold(0, |n, i| {
            n << 8 | u32::from(part.get(i).copied().unwrap_or(0))
        });
        for i in 0..4 {
            out.push(if i <= part.len() {
                DIGITS[(bits >> (18 - 6 * i) & 63) as usize].into()
            } else {
                '='
            });
        }
    }
    out.into()
}

const HTTP_HELP: &str = "Enable HTTP control in Kodi and check the HTTP port";

#[derive(Debug, PartialEq)]
pub enum Error {
    NoConnection,
    Http,
    Framing,
    Oversize,
    Invalid,
    Missing,
    Login,
    Denied,
    IgnoredRange,
    BadRange,
    /// Kodi's own words. Only for custom commands.
    Refused(String),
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
            Self::Missing => "Kodi log not found (404)",
            Self::Login => "Kodi wants a login. Check HTTP user and password in P",
            Self::Denied => "Kodi does not share the log. Its folder has to be in a media source",
            Self::IgnoredRange => "Kodi ignored the range request",
            Self::BadRange => "Invalid log range",
            Self::Refused(_) => "Kodi rejected the command",
            Self::Invalid => "Invalid Kodi HTTP reply. Check the HTTP port",
        }
    }
}

/// What Kodi says about a custom command that it did not take.
pub fn refusal(error: &Value) -> String {
    let why = error["message"].as_str().unwrap_or("Command rejected");
    let mut why: String = why.chars().take(80).collect();
    // Which value is wrong, and in what way.
    let stack = &error["data"]["stack"];
    let inner = &stack["property"];
    let reason = inner["message"].as_str().or(stack["message"].as_str());
    if let Some(reason) = reason {
        let name = inner["name"].as_str().or(stack["name"].as_str());
        let name = name.map_or(String::new(), |n| format!("{n}: "));
        why.extend(format!(" {name}{reason}").chars().take(120));
    }
    format!("Kodi: {why}")
}

pub const TAIL: usize = 128 * 1024;

struct Body {
    bytes: Vec<u8>,
    partial: bool,
}

fn asks_login<'a>(mut lines: impl Iterator<Item = &'a str>) -> bool {
    lines.any(|line| {
        line.split_once(':')
            .is_some_and(|(key, _)| key.eq_ignore_ascii_case("www-authenticate"))
    })
}

fn length(header: &[u8], tail: bool) -> Result<(usize, bool), Error> {
    let mut lines = std::str::from_utf8(header)
        .map_err(|_| Error::Http)?
        .lines();
    let status = lines.next().and_then(|line| line.split_whitespace().nth(1));
    match (tail, status) {
        (true, Some("404")) => return Err(Error::Missing),
        // Kodi also says 401 for a file outside its media sources, but asks for
        // a login only when that is what it wants.
        (true, Some("401")) if !asks_login(lines.clone()) => return Err(Error::Denied),
        (_, Some("401")) => return Err(Error::Login),
        (true, Some("403")) => return Err(Error::Denied),
        (true, Some("200")) => return Err(Error::IgnoredRange),
        (true, Some("206" | "416")) | (false, Some("200")) => {}
        _ => return Err(Error::Http),
    }
    let mut len = None;
    let mut range = None;
    for line in lines {
        let (key, value) = line.split_once(':').ok_or(Error::Framing)?;
        if key.eq_ignore_ascii_case("transfer-encoding") {
            return Err(Error::Framing);
        }
        if tail
            && key.eq_ignore_ascii_case("content-range")
            && range.replace(value.trim()).is_some()
        {
            return Err(Error::BadRange);
        }
        if key.eq_ignore_ascii_case("content-length") {
            if len.is_some() {
                return Err(Error::Framing);
            }
            len = Some(value.trim().parse::<usize>().map_err(|_| Error::Framing)?);
        }
    }
    if tail {
        let span = range
            .and_then(|r| r.strip_prefix("bytes "))
            .ok_or(Error::BadRange)?;
        if status == Some("416") {
            return if span == "*/0" {
                Ok((0, false))
            } else {
                Err(Error::BadRange)
            };
        }
        let (bounds, total) = span.split_once('/').ok_or(Error::BadRange)?;
        let (first, last) = bounds.split_once('-').ok_or(Error::BadRange)?;
        let number = |s: &str| s.parse::<u64>().map_err(|_| Error::BadRange);
        let (first, last, total) = (number(first)?, number(last)?, number(total)?);
        if last.checked_add(1) != Some(total) || first > last || total - first > TAIL as u64 {
            return Err(Error::BadRange);
        }
        let n = (total - first) as usize;
        if len.is_some_and(|declared| declared != n) {
            return Err(Error::BadRange);
        }
        return Ok((n, first != 0));
    }
    match len {
        Some(n) if n > MAX_BYTES => Err(Error::Oversize),
        Some(n) if n > 0 => Ok((n, false)),
        _ => Err(Error::Framing),
    }
}

pub fn get(
    peer: &Peer,
    path: &str,
    deadline: Instant,
    live: impl Fn() -> bool,
) -> Result<Vec<u8>, Error> {
    request(peer, path, None, deadline, live)
}

fn request(
    peer: &Peer,
    path: &str,
    body: Option<&[u8]>,
    deadline: Instant,
    live: impl Fn() -> bool,
) -> Result<Vec<u8>, Error> {
    transfer(peer, path, body, false, deadline, live).map(|body| body.bytes)
}

/// When Kodi's file was saved, as Kodi writes it. Also a reply without the
/// file itself, which Kodi gives while it writes the file, tells that.
pub fn modified(
    peer: &Peer,
    path: &str,
    deadline: Instant,
    live: impl Fn() -> bool,
) -> Result<Option<String>, Error> {
    let left = || {
        deadline
            .checked_duration_since(Instant::now())
            .filter(|_| live())
            .ok_or(Error::Http)
    };
    let mut stream = TcpStream::connect_timeout(&peer.addr, left()?.min(Duration::from_secs(3)))
        .map_err(|_| Error::NoConnection)?;
    stream.set_write_timeout(Some(left()?))?;
    let auth = peer.auth.as_ref();
    let auth = auth.map_or(String::new(), |a| format!("Authorization: {a}\r\n"));
    let addr = peer.addr;
    stream.write_all(
        format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\n{auth}Connection: close\r\n\r\n")
            .as_bytes(),
    )?;
    let mut data = Vec::new();
    let mut buf = [0; 1024];
    let end = loop {
        if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
            break end;
        }
        stream.set_read_timeout(Some(left()?))?;
        let n = stream.read(&mut buf)?;
        if n == 0 || data.len() > HEADER {
            return Err(Error::Http);
        }
        data.extend_from_slice(&buf[..n]);
    };
    let header = String::from_utf8_lossy(&data[..end]);
    let mut lines = header.lines();
    if lines.next().and_then(|l| l.split_whitespace().nth(1)) == Some("401") {
        return Err(Error::Login);
    }
    Ok(lines
        .filter_map(|l| l.split_once(':'))
        .find(|(key, _)| key.eq_ignore_ascii_case("last-modified"))
        .map(|(_, value)| value.trim().to_owned()))
}

pub fn log_tail(
    peer: &Peer,
    path: &str,
    deadline: Instant,
    live: impl Fn() -> bool,
) -> Result<(Vec<u8>, bool), Error> {
    let path = format!("/vfs/{}", crate::art::encode(path));
    transfer(peer, &path, None, true, deadline, live).map(|b| (b.bytes, b.partial))
}

fn transfer(
    peer: &Peer,
    path: &str,
    body: Option<&[u8]>,
    tail: bool,
    deadline: Instant,
    live: impl Fn() -> bool,
) -> Result<Body, Error> {
    let left = || {
        deadline
            .checked_duration_since(Instant::now())
            .ok_or(Error::Http)
    };
    if !live() {
        return Err(Error::Http);
    }
    // Only this step can permit a launch to use its TCP fallback.
    let mut stream = TcpStream::connect_timeout(&peer.addr, left()?.min(Duration::from_secs(3)))
        .map_err(|_| Error::NoConnection)?;
    let start = match body {
        Some(data) => format!(
            "POST {path} HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
            data.len()
        ),
        None if tail => format!("GET {path} HTTP/1.1\r\nRange: bytes=-{TAIL}\r\n"),
        None => format!("GET {path} HTTP/1.1\r\n"),
    };
    let auth = peer.auth.as_ref();
    let auth = auth.map_or(String::new(), |a| format!("Authorization: {a}\r\n"));
    let addr = peer.addr;
    let header = format!("{start}Host: {addr}\r\n{auth}Connection: close\r\n\r\n");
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
        if tail && !live() {
            return Err(Error::Http);
        }
        // Release a partially received log promptly after Esc.
        let timeout = if tail {
            left()?.min(Duration::from_millis(200))
        } else {
            left()?
        };
        stream.set_read_timeout(Some(timeout))?;
        let limit = expected.map_or(buf.len(), |(len, _): (usize, bool)| {
            (len - data.len()).min(buf.len())
        });
        let n = match stream.read(&mut buf[..limit]) {
            Err(e)
                if tail
                    && matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
            {
                continue
            }
            result => result?,
        };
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
                expected = Some(length(&data[..end], tail)?);
                data.drain(..end + 4);
            } else if data.len() > HEADER {
                return Err(Error::Http);
            }
        }
        if let Some((len, partial)) = expected {
            if data.len() >= len {
                data.truncate(len);
                return Ok(Body {
                    bytes: data,
                    partial,
                });
            }
        }
    }
}

fn post(
    peer: &Peer,
    id: u64,
    mut req: Value,
    explain: bool,
    live: Weak<UnixStream>,
) -> Result<Value, Error> {
    req["id"] = id.into();
    let deadline = Instant::now() + Duration::from_secs(90);
    ask(peer, &req, explain, deadline, || live.strong_count() > 0)
}

/// One JSON-RPC request. It must carry a numeric "id".
pub fn ask(
    peer: &Peer,
    req: &Value,
    explain: bool,
    deadline: Instant,
    live: impl Fn() -> bool,
) -> Result<Value, Error> {
    let id = req["id"].as_u64();
    let body = req.to_string();
    let bytes = request(peer, "/jsonrpc", Some(body.as_bytes()), deadline, &live)?;
    if !live() {
        return Err(Error::Http);
    }
    let mut value: Value = serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?;
    if id.is_none() || value["id"].as_u64() != id {
        return Err(Error::Invalid);
    }
    if value.get("error").is_some() {
        if explain {
            return Err(Error::Refused(refusal(&value["error"])));
        }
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
    worker: Worker<Result<Value, Error>>,
}

pub struct Worker<T> {
    pub watch: Watch,
    _signal: Arc<UnixStream>,
    pub result: Receiver<T>,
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

    pub fn custom(&self) -> bool {
        self.active.iter().any(|j| j.call.custom())
    }

    pub fn start(&mut self, peer: Peer, call: Call, req: Value, cx: &mut Cx) -> io::Result<()> {
        // Two custom commands are two different things.
        if call != Call::Custom && self.active.iter().any(|j| j.call == call) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let fallback =
            (call.custom() || matches!(call, Call::Launch | Call::OpenFile)).then(|| req.clone());
        self.serial = self.serial.wrapping_add(1);
        let id = self.serial;
        let worker = self.spawn(cx, move |live| post(&peer, id, req, call.custom(), live))?;
        self.active.push(Job {
            call,
            fallback,
            worker,
        });
        Ok(())
    }

    pub fn spawn<T: Send + 'static>(
        &self,
        cx: &mut Cx,
        run: impl FnOnce(Weak<UnixStream>) -> T + Send + 'static,
    ) -> io::Result<Worker<T>> {
        // Count cancelled jobs too until their threads actually return.
        if Arc::strong_count(&self.workers) > MAX_WORKERS {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let (signal, done) = UnixStream::pair()?;
        let signal = Arc::new(signal);
        let live = Arc::downgrade(&signal);
        let (tx, result) = channel();
        let slot = self.workers.clone();
        let lifetime = Arc::new(());
        let running = Arc::downgrade(&lifetime);
        std::thread::Builder::new().spawn(move || {
            let _ = tx.send(run(live));
            drop((lifetime, slot, done));
        })?;
        Ok(Worker {
            watch: cx.watch(signal.as_raw_fd()),
            _signal: signal,
            result,
            running,
        })
    }

    pub fn finish(&mut self, watch: Watch, cx: &mut Cx) -> Option<Reply> {
        let i = self.active.iter().position(|j| j.worker.watch == watch)?;
        let job = self.active.swap_remove(i);
        cx.unwatch(watch);
        Some(Reply {
            call: job.call,
            fallback: job.fallback,
            result: job.worker.result.try_recv().unwrap_or(Err(Error::Http)),
        })
    }

    pub fn cancel(&mut self, call: Call, cx: &mut Cx) -> Option<Weak<()>> {
        let i = self.active.iter().position(|j| j.call == call)?;
        let job = self.active.swap_remove(i);
        cx.unwatch(job.worker.watch);
        Some(job.worker.running)
    }

    pub fn clear(&mut self, cx: &mut Cx) {
        for job in self.active.drain(..) {
            cx.unwatch(job.worker.watch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_names_the_wrong_value() {
        let mut e = serde_json::json!({"code":-32602,"message":"Invalid params."});
        assert_eq!(refusal(&e), "Kodi: Invalid params.");
        e["data"]["stack"] = serde_json::json!({"name":"playerid","message":"Invalid type"});
        assert_eq!(refusal(&e), "Kodi: Invalid params. playerid: Invalid type");
        e["data"]["stack"]["property"]["message"] = "Not in the list".into();
        assert_eq!(
            refusal(&e),
            "Kodi: Invalid params. playerid: Not in the list"
        );
    }
    use std::net::{Ipv4Addr, TcpListener};

    #[test]
    fn accept_only_a_bounded_range_at_the_end() {
        let span = |r: &str| {
            length(
                format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {r}").as_bytes(),
                true,
            )
        };
        assert_eq!(span("50-131121/131122"), Ok((TAIL, true)));
        assert_eq!(span("0-3/4"), Ok((4, false)));
        for range in [
            "50-131122/131123",
            "0-1/4",
            "3-1/2",
            "*/3",
            "1-18446744073709551615/0",
        ] {
            assert_eq!(span(range), Err(Error::BadRange));
        }
        assert_eq!(
            length(
                b"HTTP/1.1 206 Partial\r\nContent-Range: bytes 0-3/4\r\nContent-Length: 400",
                true
            ),
            Err(Error::BadRange)
        );
        assert_eq!(length(b"HTTP/1.1 403 Forbidden", true), Err(Error::Denied));
        let plain = b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0";
        let asks = b"HTTP/1.1 401 Unauthorized\r\nwww-authenticate: Basic realm=\"Kodi\"";
        assert_eq!(length(plain, false), Err(Error::Login));
        assert_eq!(length(plain, true), Err(Error::Denied));
        for tail in [false, true] {
            assert_eq!(length(asks, tail), Err(Error::Login));
        }
    }

    #[test]
    fn a_login_is_encoded_as_in_rfc_7617() {
        for (user, password, expected) in [
            (
                "Aladdin",
                "open sesame",
                "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==",
            ),
            ("test", "123\u{a3}", "Basic dGVzdDoxMjPCow=="),
            ("kodi", "a", "Basic a29kaTph"),
            ("kodi", "ab?~", "Basic a29kaTphYj9+"),
        ] {
            assert_eq!(&*basic(user, password), expected);
        }
    }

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
            &addr.into(),
            "/jsonrpc",
            Some(b"{}"),
            Instant::now() + Duration::from_millis(150),
            || true,
        );
        assert_eq!(result, Err(Error::Http));
        server.join().unwrap();
    }
}
