use crate::fanart::{Background, HEIGHT, WIDTH};
use gh0st_app::{gfx::Image, Cx, Timer, Watch};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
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

use crate::http::Peer;
pub use crate::http::MAX_BYTES;
pub const SIZE: usize = 84;
const ART_TIMEOUT: Duration = Duration::from_secs(4);

// A PVR icon identifies the station, while thumbnail normally identifies
// the current programme. Keep the two requests independent across updates.
pub fn logos(item: &Value) -> Vec<String> {
    if item["type"] != "channel" {
        return Vec::new();
    }
    sources(&[&item["art"]["icon"], &item["icon"]])
}

// Compare the inner URL, decoding only Kodi's image wrapper. Escapes in
// the underlying path or query must remain intact and case-sensitive.
fn source_bytes(url: &str) -> impl Iterator<Item = u8> + '_ {
    let inner = url
        .strip_prefix("image://")
        .and_then(|s| s.strip_suffix('/'));
    let mut bytes = inner.unwrap_or(url).as_bytes();
    std::iter::from_fn(move || {
        if let (Some(_), [b'%', a, b, rest @ ..]) = (inner, bytes) {
            if let (Some(hi), Some(lo)) = ((*a as char).to_digit(16), (*b as char).to_digit(16)) {
                bytes = rest;
                return Some((hi * 16 + lo) as u8);
            }
        }
        let (&first, rest) = bytes.split_first()?;
        bytes = rest;
        Some(first)
    })
}

fn without_logos(fields: &[&Value], logos: &[String]) -> Vec<String> {
    let mut urls = sources(fields);
    urls.retain(|url| {
        !logos
            .iter()
            .any(|icon| icon == url || source_bytes(icon).eq(source_bytes(url)))
    });
    urls
}

pub fn covers(item: &Value, logos: &[String]) -> Vec<String> {
    let art = &item["art"];
    if item["type"] == "channel" {
        return without_logos(&[&item["thumbnail"], &art["thumb"]], logos);
    }
    sources(&[
        &art["poster"],
        &art["thumb"],
        &item["thumbnail"],
        &art["fanart"],
        &item["fanart"],
    ])
}

pub fn backgrounds(item: &Value, logos: &[String]) -> Vec<String> {
    let art = &item["art"];
    if item["type"] == "channel" {
        return without_logos(
            &[
                &art["fanart"],
                &item["fanart"],
                &item["thumbnail"],
                &art["thumb"],
                &item["thumb"],
                &art["poster"],
                &item["poster"],
            ],
            logos,
        );
    }
    sources(&[
        &art["fanart"],
        &item["fanart"],
        &art["thumb"],
        &item["thumb"],
        &item["thumbnail"],
        &art["poster"],
        &item["poster"],
    ])
}

fn sources(fields: &[&Value]) -> Vec<String> {
    let mut urls = Vec::new();
    for field in fields {
        if let Some(s) = field.as_str().filter(|s| usable(s)) {
            if !urls.iter().any(|u| u == s) {
                urls.push(s.to_owned());
            }
        }
    }
    urls
}

pub(crate) fn usable(url: &str) -> bool {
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

pub(crate) fn image_path(url: &str) -> String {
    let image = if url.starts_with("image://") {
        encode(url)
    } else {
        encode(&format!("image://{}/", encode(url)))
    };
    format!("/image/{image}")
}

pub trait Artwork: Sized + Send + 'static {
    /// Number of images allowed to survive a change of selection.
    const HISTORY: usize;
    const DELAY: u64;
    fn load(
        peer: &Peer,
        url: &str,
        exe: &Path,
        deadline: Instant,
        stale: &AtomicBool,
    ) -> Option<Self>;
}

impl Artwork for Background {
    const HISTORY: usize = 0;
    // Give the cover a head start, but never wait for its response.
    const DELAY: u64 = 400;

    fn load(
        peer: &Peer,
        url: &str,
        exe: &Path,
        deadline: Instant,
        stale: &AtomicBool,
    ) -> Option<Self> {
        let live = || !stale.load(Ordering::Relaxed) && Instant::now() < deadline;
        let path = format!("{}?width={WIDTH}", image_path(url));
        let bytes = crate::http::get(peer, &path, deadline, live).ok()?;
        if !live() {
            return None;
        }
        let size = WIDTH * HEIGHT * 2;
        let data = isolated(exe, "--decode-fanart", &bytes, deadline, size).ok()?;
        (data.len() == size).then(|| {
            Background(
                data.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|p| u16::from_le_bytes(*p))
                    .collect(),
            )
        })
    }
}

impl Artwork for Image {
    const HISTORY: usize = 8;
    const DELAY: u64 = 160;

    // Ask Kodi to resize only when the original exceeds a local limit or
    // fails to decode. Every cover candidate shares the same deadline.
    fn load(
        peer: &Peer,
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
            let data = match crate::http::get(peer, &path, deadline, live) {
                Ok(data) if live() => data,
                Err(crate::http::Error::Oversize) => continue,
                _ => return None,
            };
            match isolated(exe, "--decode-art", &data, deadline, SIZE * SIZE * 3 + 2)
                .and_then(preview)
            {
                Ok(image) => return Some(image),
                Err(e) if e.kind() == ErrorKind::InvalidData => continue,
                Err(_) => return None,
            }
        }
        None
    }
}

// A decoder panic must not abort the remote. Use the same executable in
// helper mode, with an anonymous socket and only the image bytes as input.
pub(crate) fn isolated(
    exe: &Path,
    mode: &str,
    bytes: &[u8],
    deadline: Instant,
    limit: usize,
) -> io::Result<Vec<u8>> {
    let (mut socket, peer) = UnixStream::pair()?;
    let deadline = deadline.min(Instant::now() + Duration::from_secs(2));
    let remaining = || {
        deadline
            .checked_duration_since(Instant::now())
            .ok_or(ErrorKind::TimedOut)
    };
    socket.set_write_timeout(Some(remaining()?))?;
    let mut child = Command::new(exe)
        .arg(mode)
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
            socket.take((limit + 1) as u64).read_to_end(&mut data)
        });
    if result.is_err() {
        let _ = child.kill();
    }
    // gh0st-app also reaps children on SIGCHLD. If it won the race,
    // wait() has no status left. Both readers validate the exact frame
    // length before using any pixels, including in that case.
    let status = child.wait();
    result?;
    remaining()?;
    if status.is_ok_and(|s| !s.success()) || data.is_empty() || data.len() > limit {
        return Err(ErrorKind::InvalidData.into());
    }
    Ok(data)
}

fn preview(data: Vec<u8>) -> io::Result<Image> {
    if data.len() < 2 {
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
    peer: Peer,
    urls: Vec<String>,
}

struct Work<T> {
    _signal: UnixStream,
    watch: Watch,
    result: Receiver<Option<T>>,
    request: Request,
    stale: Arc<AtomicBool>,
}

pub struct Art<T> {
    pub helper: Option<PathBuf>,
    wanted: Option<Request>,
    delay: Option<Timer>,
    work: Option<Work<T>>,
    cache: VecDeque<(Request, Option<T>)>,
}

impl<T> Default for Art<T> {
    fn default() -> Self {
        Self {
            helper: None,
            wanted: None,
            delay: None,
            work: None,
            cache: VecDeque::new(),
        }
    }
}

impl<T: Artwork> Art<T> {
    pub fn clear(&mut self, cx: &mut Cx) {
        self.cache.clear();
        self.want(None, &[], cx);
    }

    pub fn failed(&self) -> bool {
        self.wanted.as_ref().is_some_and(|target| {
            self.cache
                .iter()
                .any(|(key, value)| key == target && value.is_none())
        })
    }

    pub fn image(&self) -> Option<&T> {
        let target = self.wanted.as_ref()?;
        self.cache.iter().find(|(k, _)| k == target)?.1.as_ref()
    }

    pub fn want(&mut self, peer: Option<Peer>, urls: &[String], cx: &mut Cx) {
        let peer = peer.filter(|_| urls.first().is_some_and(|s| usable(s)));
        match (&self.wanted, &peer) {
            (None, None) => return,
            (Some(req), Some(peer)) if req.peer == *peer && req.urls == urls => return,
            _ => {}
        }
        // A superseded worker can finish its current read, but must not
        // contact the old server for fallback artwork or publish its result.
        if let Some(w) = &self.work {
            w.stale.store(true, Ordering::Relaxed);
        }
        self.cache.truncate(T::HISTORY);
        self.cache.retain(|(_, image)| image.is_some());
        self.wanted = peer.map(|peer| Request {
            peer,
            urls: urls.to_vec(),
        });
        if let Some(t) = self.delay.take() {
            cx.cancel(t);
        }
        if self.wanted.is_some() {
            self.delay = Some(cx.after(T::DELAY));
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
                    .find_map(|url| T::load(&req.peer, url, &exe, deadline, &cancelled));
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
            let image = job.result.try_recv().ok().flatten();
            if image.is_some() {
                cx.redraw();
            }
            self.cache.push_front((job.request, image));
            self.cache.truncate(T::HISTORY.max(1));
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
        assert_eq!(image_path("https://a.invalid/é x?y=%"),"/image/image%3A%2F%2Fhttps%253A%252F%252Fa.invalid%252F%25C3%25A9%2520x%253Fy%253D%2525%2F");
        assert_eq!(
            image_path("image://a%20b/"),
            "/image/image%3A%2F%2Fa%2520b%2F"
        );
        assert_eq!(
            covers(
                &json!({"art":{"poster":"p","thumb":"t","fanart":"f","icon":"image://DefaultVideo.png/"},"thumbnail":"t"}),
                &[]
            ),
            ["p", "t", "f"]
        );
        assert!(covers(&json!({"thumbnail":"image://DefaultVideo.png/"}), &[]).is_empty());
    }

    #[test]
    fn background_order_skips_defaults_and_duplicates() {
        let item = json!({
            "art":{"fanart":"first","thumb":"third","poster":"last","icon":"unused"},
            "fanart":"second","thumbnail":"fourth"
        });
        assert_eq!(
            backgrounds(&item, &[]),
            ["first", "second", "third", "fourth", "last"]
        );
        assert_eq!(
            backgrounds(
                &json!({"art":{"fanart":"image://DefaultVideo.png/", "thumb":"a","poster":"a"}, "thumbnail":"a"}),
                &[]
            ),
            ["a"]
        );
        assert!(backgrounds(&Value::Null, &[]).is_empty());
    }

    #[test]
    fn station_and_movie_have_different_picture_priorities() {
        let mut item = json!({"type":"channel",
            "art":{"icon":"mark","thumb":"alternate","fanart":"first","poster":"poster"},
            "icon":"other-mark","fanart":"second","thumbnail":"http://demo.invalid/show.jpg"
        });
        let icons = logos(&item);
        assert_eq!(icons, ["mark", "other-mark"]);
        assert_eq!(
            covers(&item, &icons),
            ["http://demo.invalid/show.jpg", "alternate"]
        );
        assert_eq!(
            backgrounds(&item, &icons),
            [
                "first",
                "second",
                "http://demo.invalid/show.jpg",
                "alternate",
                "poster"
            ]
        );
        item["type"] = json!("movie");
        assert!(logos(&item).is_empty());
        assert_eq!(
            covers(&item, &[]),
            [
                "poster",
                "alternate",
                "http://demo.invalid/show.jpg",
                "first",
                "second"
            ]
        );
        assert_eq!(
            backgrounds(&item, &[]),
            [
                "first",
                "second",
                "alternate",
                "http://demo.invalid/show.jpg",
                "poster"
            ]
        );
    }

    #[test]
    fn station_icon_is_never_used_as_background_even_when_wrapped() {
        for item in [
            json!({"type":"channel","art":{"icon":"mark","thumb":"mark"}}),
            json!({"type":"channel","art":{"icon":"mark","thumb":"mark"},"thumbnail":"mark"}),
            json!({"type":"channel","icon":"station","fanart":"station","art":{"poster":"station"}}),
            json!({"type":"channel","icon":"http://demo.invalid/logo","thumbnail":"image://http%3A%2F%2Fdemo.invalid%2Flogo/"}),
            json!({"type":"channel","art":{"icon":"image://http%3a%2f%2fdemo.invalid%2flogo/"},"thumbnail":"http://demo.invalid/logo"}),
        ] {
            let icons = logos(&item);
            assert_eq!(icons.len(), 1);
            assert!(covers(&item, &icons).is_empty());
            assert!(backgrounds(&item, &icons).is_empty());
        }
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
            &addr.into(),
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
        let image = Image::load(
            &listener.local_addr().unwrap().into(),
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
