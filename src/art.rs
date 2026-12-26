use gh0st_app::{gfx::Image, Cx, Timer, Watch};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::net::SocketAddr;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::{Duration, Instant};

pub use crate::http::MAX_BYTES;
pub const SIZE: usize = 84;
const ART_TIMEOUT: Duration = Duration::from_secs(4);

pub fn covers(item: &Value) -> Vec<String> {
    let art = &item["art"];
    let mut urls = Vec::new();
    for field in [
        &art["poster"],
        &art["thumb"],
        &item["thumbnail"],
        &art["fanart"],
        &item["fanart"],
    ] {
        if let Some(s) = field.as_str().filter(|s| usable(s)) {
            if !urls.iter().any(|u| u == s) {
                urls.push(s.to_owned());
            }
        }
    }
    urls
}

fn usable(url: &str) -> bool {
    !url.is_empty() && url.len() <= 4096 && !url.starts_with("image://Default")
}

pub(crate) fn encode(s: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn image_path(url: &str) -> String {
    let image = if url.starts_with("image://") {
        encode(url)
    } else {
        encode(&format!("image://{}/", encode(url)))
    };
    format!("/image/{image}")
}

// Ask Kodi to resize only when the original exceeds a local limit or
// fails to decode. Every cover candidate shares the same deadline.
fn thumbnail(
    addr: SocketAddr,
    url: &str,
    exe: &Path,
    deadline: Instant,
    stale: &AtomicBool,
) -> Option<Image> {
    let live = || !stale.load(Ordering::Relaxed) && Instant::now() < deadline;
    let mut path = image_path(url);
    for resize in [false, true] {
        if resize {
            let size = SIZE * 2;
            path.push_str(&format!("?width={size}&height={size}"));
        }
        let data = match crate::http::get(addr, &path, deadline, live) {
            Ok(data) if live() => data,
            Err(crate::http::Error::Oversize) => continue,
            _ => return None,
        };
        match isolated(exe, &data, deadline) {
            Ok(image) => return Some(image),
            Err(e) if e.kind() == ErrorKind::InvalidData => continue,
            Err(_) => return None,
        }
    }
    None
}

// A decoder panic must not abort the remote. Use the same executable in
// helper mode, with an anonymous socket and only the image bytes as input.
fn isolated(exe: &Path, bytes: &[u8], deadline: Instant) -> io::Result<Image> {
    let (mut socket, peer) = UnixStream::pair()?;
    let deadline = deadline.min(Instant::now() + Duration::from_secs(2));
    let remaining = || {
        deadline
            .checked_duration_since(Instant::now())
            .ok_or(ErrorKind::TimedOut)
    };
    socket.set_write_timeout(Some(remaining()?))?;
    let mut child = Command::new(exe)
        .arg("--decode-art")
        .stdin(Stdio::from(OwnedFd::from(peer.try_clone()?)))
        .stdout(Stdio::from(OwnedFd::from(peer)))
        .stderr(Stdio::null())
        .spawn()?;
    let mut data = Vec::new();
    let result = socket
        .write_all(bytes)
        .and_then(|_| socket.shutdown(std::net::Shutdown::Write))
        .and_then(|_| {
            socket.set_read_timeout(Some(remaining()?))?;
            socket
                .take((SIZE * SIZE * 3 + 3) as u64)
                .read_to_end(&mut data)
        });
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    remaining()?;
    if !status.success() || data.len() < 2 {
        return Err(ErrorKind::InvalidData.into());
    }
    let (w, h) = (data[0] as usize, data[1] as usize);
    if w == 0 || h == 0 || w > SIZE || h > SIZE || data.len() != 2 + w * h * 3 {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut img = Image {
        w: w as i32,
        h: h as i32,
        px: Vec::with_capacity(w * h),
        alpha: Vec::with_capacity(w * h),
    };
    for pixel in data[2..].as_chunks::<3>().0 {
        img.px.push(u16::from_le_bytes([pixel[0], pixel[1]]));
        img.alpha.push(pixel[2]);
    }
    img.round(4);
    Ok(img)
}

#[derive(Clone, PartialEq)]
struct Request {
    addr: SocketAddr,
    urls: Vec<String>,
}

struct Work {
    _signal: UnixStream,
    watch: Watch,
    result: Receiver<Option<Image>>,
    request: Request,
    stale: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Art {
    pub helper: Option<PathBuf>,
    wanted: Option<Request>,
    delay: Option<Timer>,
    work: Option<Work>,
    cache: VecDeque<(Request, Option<Image>)>,
}

impl Art {
    pub fn clear(&mut self, cx: &mut Cx) {
        self.cache.clear();
        self.want(None, &[], cx);
    }

    pub fn image(&self) -> Option<&Image> {
        let target = self.wanted.as_ref()?;
        self.cache.iter().find(|(k, _)| k == target)?.1.as_ref()
    }

    pub fn want(&mut self, addr: Option<SocketAddr>, urls: &[String], cx: &mut Cx) {
        let target = addr
            .filter(|_| urls.first().is_some_and(|s| usable(s)))
            .map(|addr| Request {
                addr,
                urls: urls.to_vec(),
            });
        if target == self.wanted {
            return;
        }
        // A superseded worker can finish its current read, but must not
        // contact the old server for fallback artwork or publish its result.
        if let Some(w) = &self.work {
            w.stale.store(true, Ordering::Relaxed);
        }
        self.cache.retain(|(_, image)| image.is_some());
        self.wanted = target;
        if let Some(t) = self.delay.take() {
            cx.cancel(t);
        }
        if self.wanted.is_some() {
            self.delay = Some(cx.after(160));
        }
    }

    pub fn timer(&mut self, t: Timer, cx: &mut Cx) {
        if self.delay == Some(t) {
            self.delay = None;
            self.start(cx);
        }
    }

    fn start(&mut self, cx: &mut Cx) {
        let Some(req) = self.wanted.clone() else {
            return;
        };
        if self.work.is_some() || self.delay.is_some() || self.cache.iter().any(|(k, _)| *k == req)
        {
            return;
        }
        let Some(exe) = self.helper.clone().or_else(|| std::env::current_exe().ok()) else {
            return;
        };
        let Ok((signal, done)) = UnixStream::pair() else {
            return;
        };
        let (tx, result) = channel();
        let request = req.clone();
        let stale = Arc::new(AtomicBool::new(false));
        let cancelled = stale.clone();
        if std::thread::Builder::new()
            .spawn(move || {
                let deadline = Instant::now() + ART_TIMEOUT;
                let image = req
                    .urls
                    .iter()
                    .find_map(|url| thumbnail(req.addr, url, &exe, deadline, &cancelled));
                let _ = tx.send(image);
                drop(done);
            })
            .is_ok()
        {
            self.work = Some(Work {
                watch: cx.watch(signal.as_raw_fd()),
                _signal: signal,
                result,
                request,
                stale,
            });
        }
    }

    pub fn ready(&mut self, w: Watch, cx: &mut Cx) -> bool {
        if !self.work.as_ref().is_some_and(|job| job.watch == w) {
            return false;
        }
        cx.unwatch(w);
        if let Some(job) = self.work.take().filter(|j| {
            !j.stale.load(Ordering::Relaxed) && Some(&j.request) == self.wanted.as_ref()
        }) {
            self.cache
                .push_front((job.request, job.result.try_recv().ok().flatten()));
            self.cache.truncate(8);
            cx.redraw();
        }
        self.start(cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::net::{Ipv4Addr, TcpListener};

    #[test]
    fn raw_and_image_urls_are_encoded_exactly_once_per_layer() {
        assert_eq!(image_path("https://a.invalid/č x?y=%"),"/image/image%3A%2F%2Fhttps%253A%252F%252Fa.invalid%252F%25C4%258D%2520x%253Fy%253D%2525%2F");
        assert_eq!(
            image_path("image://a%20b/"),
            "/image/image%3A%2F%2Fa%2520b%2F"
        );
        assert_eq!(
            covers(
                &json!({"art":{"poster":"p","thumb":"t","fanart":"f","icon":"image://DefaultVideo.png/"},"thumbnail":"t"})
            ),
            ["p", "t", "f"]
        );
        assert!(covers(&json!({"thumbnail":"image://DefaultVideo.png/"})).is_empty());
    }

    fn server(data: &'static [u8], trickle: bool) -> Option<Vec<u8>> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        let job = std::thread::spawn(move || {
            let (mut client, _) = listener.accept().unwrap();
            let mut request = [0; 512];
            let _ = client.read(&mut request);
            client.write_all(data).unwrap();
            if trickle {
                for _ in 0..50 {
                    std::thread::sleep(Duration::from_millis(10));
                    if client.write_all(b"x").is_err() {
                        break;
                    }
                }
            }
        });
        let result = crate::http::get(
            addr,
            &image_path("test"),
            Instant::now() + Duration::from_millis(150),
            || true,
        )
        .ok();
        job.join().unwrap();
        result
    }

    #[test]
    fn http_rejects_missing_auth_redirect_and_large_or_incomplete_responses() {
        for data in [
            &b"HTTP/1.1 404 Missing\r\nContent-Length: 1\r\n\r\nx"[..],
            b"HTTP/1.1 401 Auth\r\nContent-Length: 1\r\n\r\nx",
            b"HTTP/1.1 302 Moved\r\nLocation: /other\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 1048577\r\n\r\n",
            b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nx",
            b"HTTP/1.1 200 OK\r\n\r\n",
        ] {
            assert!(server(data, false).is_none());
        }
        assert_eq!(
            server(b"HTTP/1.1 200 OK\r\ncontent-length: 3\r\n\r\nabc", false).unwrap(),
            b"abc"
        );
    }

    #[test]
    fn stalled_original_never_requests_a_resize() {
        // Leave the connection in the accept queue until the deadline.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let image = thumbnail(
            listener.local_addr().unwrap(),
            "image://test/",
            Path::new("unused"),
            Instant::now() + Duration::from_millis(150),
            &AtomicBool::new(false),
        );
        assert!(image.is_none());
        let (mut original, _) = listener.accept().unwrap();
        let mut request = String::new();
        original.read_to_string(&mut request).unwrap();
        assert!(request.starts_with("GET /image/image%3A%2F%2Ftest%2F HTTP/1.1"));
        assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
    }

    #[test]
    fn trickle_cannot_extend_http_deadline() {
        let start = Instant::now();
        assert!(server(b"HTTP/1.1 200 OK\r\nContent-Length: 40\r\n\r\n", true).is_none());
        assert!(start.elapsed() < Duration::from_millis(450));
    }
}
