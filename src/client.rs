use crate::config::{Config, Instance};
use crate::protocol::{route, send_text, Call, Frames, KeyAction};
use crate::state::{active, Gui, Input, Media, Playback, State};
use gh0st_app::{Cx, Timer, Tone, Watch};
use serde_json::Value;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;

// Only resolution and connect can block. Dropping the worker's pipe wakes
// the SDK, even on failure. A cancelled attempt owns no future session.
struct Attempt {
    signal: Arc<UnixStream>,
    result: Receiver<TcpStream>,
}

impl Attempt {
    fn start(cfg: &Instance) -> io::Result<Self> {
        let (signal, done) = UnixStream::pair()?;
        let signal = Arc::new(signal);
        let alive = Arc::downgrade(&signal);
        let (tx, result) = channel();
        let addr = (cfg.host.clone(), cfg.port);
        std::thread::Builder::new().spawn(move || {
            if let Ok(addrs) = addr.to_socket_addrs() {
                for a in addrs.take(4) {
                    // Pause or a host change may have happened during DNS.
                    if alive.strong_count() == 0 {
                        break;
                    }
                    if let Ok(s) = TcpStream::connect_timeout(&a, Duration::from_secs(2)) {
                        let _ = tx.send(s);
                        break;
                    }
                }
            }
            drop(done);
        })?;
        Ok(Self { signal, result })
    }
}

struct Pending {
    id: u64,
    call: Call,
}

struct Session {
    socket: TcpStream,
    frames: Frames,
    pending: Vec<Pending>,
    serial: u64,
    ticks: u8,
    silent_ticks: u8,
    sync_due: bool,
}

impl Session {
    fn send(&mut self, call: Call, mut v: Value) -> io::Result<()> {
        self.serial = self.serial.wrapping_add(1);
        v["id"] = self.serial.into();
        // Nonblocking. A partial write followed by WouldBlock closes this
        // session, so no command ever waits in a retry or output queue.
        self.socket.write_all(v.to_string().as_bytes())?;
        if self.pending.is_empty() {
            self.silent_ticks = 0;
        }
        self.pending.push(Pending {
            id: self.serial,
            call,
        });
        Ok(())
    }

    fn query(&mut self, call: Call) -> io::Result<()> {
        if !self.pending.iter().any(|p| p.call == call) {
            self.send(call, call.query())?;
        }
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        self.query(Call::Gui)?;
        self.query(Call::Players)
    }

    fn waiting(&self) -> bool {
        self.pending.iter().any(|p| p.call != Call::Launch)
    }

    fn tick(&mut self) -> io::Result<()> {
        // Kodi can serialize RPCs behind slow add-ons. Don't queue more polls.
        if self.waiting() {
            self.silent_ticks += 1;
            // A plug-in can keep Player.Open and its first following poll
            // waiting together. Continue accepting keys, never replay Open.
            let grace = if self.pending.iter().any(|p| p.call == Call::Launch) {
                90
            } else {
                10
            };
            if self.silent_ticks >= grace {
                return Err(ErrorKind::TimedOut.into());
            }
            return Ok(());
        }
        self.ticks = (self.ticks + 1) % 4;
        if self.ticks == 0 {
            self.sync()
        } else {
            self.query(Call::Gui)
        }
    }

    fn read(
        &mut self,
        state: &mut State,
        cx: &mut Cx,
        refresh: &mut Option<Timer>,
    ) -> io::Result<()> {
        // Bound each callback as well as each frame. The fd remains readable.
        let mut buf = [0; 8192];
        let mut messages = Vec::new();
        for _ in 0..4 {
            match self.socket.read(&mut buf) {
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(n) => {
                    self.silent_ticks = 0;
                    self.frames.feed(&buf[..n], &mut messages)?;
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => return Err(e),
            }
            for v in messages.drain(..) {
                if let Some(id) = v["id"].as_u64() {
                    let Some(index) = self.pending.iter().position(|p| p.id == id) else {
                        continue;
                    };
                    let call = self.pending.swap_remove(index).call;
                    if v.get("error").is_some() {
                        if call == Call::Launch {
                            cx.toast_tone(Tone::Warning, "Cannot open favourite. Check add-on");
                            cx.redraw();
                        } else if call == Call::Favourites {
                            state.favourites.update(&Value::Null);
                            cx.toast_tone(Tone::Warning, "Cannot load favourites");
                            cx.redraw();
                        } else if matches!(call, Call::Press(_) | Call::Text) {
                            cx.toast_tone(Tone::Warning, "Kodi rejected the command");
                            cx.redraw();
                        } else if call == Call::Gui {
                            return Err(ErrorKind::InvalidData.into());
                        }
                        continue;
                    }
                    self.reply(call, &v["result"], state, cx, refresh)?;
                } else {
                    match v["method"].as_str() {
                        Some("Input.OnInputRequested") => {
                            state.input = Some(Input::from(&v["params"]["data"]));
                            cx.redraw();
                        }
                        Some("Input.OnInputFinished") => {
                            state.input = None;
                            cx.redraw();
                        }
                        Some(m) if m.starts_with("Player.") => schedule(refresh, cx),
                        _ => {}
                    }
                }
            }
        }
        if !self.waiting() && self.sync_due {
            self.sync_due = false;
            self.sync()?;
        }
        Ok(())
    }

    fn reply(
        &mut self,
        call: Call,
        v: &Value,
        state: &mut State,
        cx: &mut Cx,
        refresh: &mut Option<Timer>,
    ) -> io::Result<()> {
        match call {
            Call::Subscribe => {}
            Call::Favourites => {
                state.favourites.update(v);
                cx.redraw();
            }
            Call::Launch => schedule(refresh, cx),
            Call::Gui => {
                if !v.is_object() {
                    return Err(ErrorKind::InvalidData.into());
                }
                let gui = Gui::from(v);
                if !state.online || state.gui != gui {
                    cx.redraw();
                }
                state.gui = gui;
                state.online = true;
            }
            Call::Players => {
                let id = active(v);
                let video = v.as_array().is_some_and(|players| {
                    players.iter().any(|p| {
                        p["type"] == "video" && p["playerid"].as_u64() == id.map(u64::from)
                    })
                });
                if state.player_id() != id
                    || state.player.as_ref().is_some_and(|p| p.video != video)
                {
                    state.player = id.map(Playback::new);
                    if let Some(p) = &mut state.player {
                        p.video = video;
                    }
                    cx.redraw();
                }
                if let Some(id) = id {
                    self.query(Call::Time(id))?;
                    self.query(Call::Item(id))?;
                }
            }
            Call::Time(id) => {
                if let Some(p) = state.player.as_mut().filter(|p| p.id == id) {
                    p.sync(v);
                    cx.redraw();
                }
            }
            Call::Item(id) => {
                if let Some(p) = state.player.as_mut().filter(|p| p.id == id) {
                    let media = Media::from(&v["item"]);
                    let art = crate::art::covers(&v["item"]);
                    if media != p.media || art != p.art {
                        p.art = art;
                        p.media = media;
                        cx.redraw();
                    }
                }
            }
            Call::Press(KeyAction::Louder | KeyAction::Quieter) => {
                if let Some(n) = v.as_u64().filter(|n| *n <= 100) {
                    cx.toast(&format!("Volume {n}%"));
                    cx.redraw();
                }
            }
            Call::Press(KeyAction::Mute) => {
                cx.toast(if v == true { "Muted" } else { "Sound on" });
                cx.redraw();
            }
            Call::Press(_) | Call::Text => schedule(refresh, cx),
        }
        Ok(())
    }
}

fn schedule(slot: &mut Option<Timer>, cx: &mut Cx) {
    if slot.is_none() {
        *slot = Some(cx.after(120));
    }
}

#[derive(Default)]
pub struct Client {
    pub state: State,
    attempt: Option<Attempt>,
    session: Option<Session>,
    watch: Option<Watch>,
    timer: Option<Timer>,
    refresh: Option<Timer>,
    failures: u8,
}

impl Client {
    pub fn connecting(&self) -> bool {
        self.attempt.is_some() || self.session.is_some() && !self.state.online
    }

    pub fn stop(&mut self, cx: &mut Cx) {
        if let Some(w) = self.watch.take() {
            cx.unwatch(w);
        }
        for t in [self.timer.take(), self.refresh.take()]
            .into_iter()
            .flatten()
        {
            cx.cancel(t);
        }
        self.session = None;
        self.attempt = None;
        // A draft belongs to the editor, never to the TCP session.
        // On reconnect, recheck whether Kodi still has an input window.
        let mut input = self.state.input.take();
        if let Some(i) = &mut input {
            i.requested = false;
        }
        let mut favourites = std::mem::take(&mut self.state.favourites);
        favourites.loading = false;
        self.state = State {
            favourites,
            input,
            ..State::default()
        };
    }

    pub fn change_target(&mut self, cfg: &Config, cx: &mut Cx) {
        self.state.input = None;
        self.state.favourites = Default::default();
        self.failures = 0;
        self.start(cfg, cx);
    }

    pub fn start(&mut self, cfg: &Config, cx: &mut Cx) {
        self.stop(cx);
        let Some(cfg) = cfg.current() else {
            return;
        };
        match Attempt::start(cfg) {
            Ok(a) => {
                self.watch = Some(cx.watch(a.signal.as_raw_fd()));
                self.attempt = Some(a);
                self.timer = Some(cx.after(12000));
            }
            Err(_) => self.failed(cx),
        }
    }

    fn failed(&mut self, cx: &mut Cx) {
        if self.session.as_ref().is_some_and(|s| {
            s.pending
                .iter()
                .any(|p| matches!(p.call, Call::Press(_) | Call::Text))
        }) {
            cx.toast_tone(Tone::Warning, "Disconnected. Command unconfirmed");
        }
        self.stop(cx);
        self.timer = Some(cx.after(1000 << self.failures));
        self.failures = (self.failures + 1).min(3);
        cx.redraw();
    }

    fn connected(&mut self, socket: TcpStream, cx: &mut Cx) -> io::Result<()> {
        socket.set_nonblocking(true)?;
        socket.set_nodelay(true)?;
        let mut s = Session {
            socket,
            frames: Frames::default(),
            pending: vec![],
            serial: 0,
            ticks: 0,
            silent_ticks: 0,
            sync_due: false,
        };
        s.query(Call::Subscribe)?;
        s.sync()?;
        self.watch = Some(cx.watch(s.socket.as_raw_fd()));
        self.timer = Some(cx.every(1000));
        self.session = Some(s);
        Ok(())
    }

    pub fn ready(&mut self, w: Watch, cx: &mut Cx) {
        if self.watch != Some(w) {
            return;
        }
        if let Some(a) = self.attempt.take() {
            self.stop(cx);
            if let Ok(s) = a.result.try_recv() {
                if self.connected(s, cx).is_ok() {
                    return;
                }
            }
            self.failed(cx);
        } else if let Some(s) = &mut self.session {
            if let Err(error) = s.read(&mut self.state, cx, &mut self.refresh) {
                self.failed(cx);
                if error.kind() == ErrorKind::FileTooLarge {
                    // Reopening explicitly retries. Automatic reconnect must not
                    // trigger an endless cycle of oversized catalogue replies.
                    self.state.favourites.failed = true;
                    cx.toast_tone(Tone::Warning, "Kodi reply exceeds 1 MiB");
                }
            }
            if self.state.online {
                self.failures = 0;
            }
        }
    }

    pub fn timer(&mut self, t: Timer, cfg: &Config, cx: &mut Cx) {
        if self.refresh == Some(t) {
            self.refresh = None;
            if let Some(s) = &mut self.session {
                if s.waiting() {
                    s.sync_due = true;
                } else if s.sync().is_err() {
                    self.failed(cx);
                }
            }
        } else if self.timer == Some(t) {
            if let Some(s) = &mut self.session {
                if s.tick().is_err() {
                    self.failed(cx);
                }
            } else if self.attempt.is_some() {
                self.failed(cx);
            } else {
                self.start(cfg, cx);
            }
        }
    }

    pub fn press(&mut self, key: KeyAction, step: i32, cx: &mut Cx) {
        if !self.state.online {
            offline(cx);
            return;
        }
        if matches!(
            key,
            KeyAction::Earlier | KeyAction::Later | KeyAction::Download
        ) && !self.state.player.as_ref().is_some_and(|p| p.video)
        {
            cx.toast("Play a video first");
            return;
        }
        if let Some(request) = route(key, self.state.gui.id, self.state.player_id(), step) {
            self.command(Call::Press(key), request, cx);
        } else {
            cx.toast("Nothing playing");
        }
    }

    pub fn peer(&self) -> Option<std::net::IpAddr> {
        Some(self.session.as_ref()?.socket.peer_addr().ok()?.ip())
    }

    pub fn load_favourites(&mut self, cx: &mut Cx) {
        if self.state.online && !self.state.favourites.loading {
            let call = Call::Favourites;
            self.state.favourites.loading = self.command(call, call.query(), cx);
        }
    }

    pub fn launch(&mut self, cx: &mut Cx) -> bool {
        let Some(item) = self.state.favourites.selected() else {
            return false;
        };
        if self
            .session
            .as_ref()
            .is_some_and(|s| s.pending.iter().any(|p| p.call == Call::Launch))
        {
            cx.toast("Already opening a favourite");
            return false;
        }
        self.command(Call::Launch, item.request(), cx)
    }

    pub fn submit(&mut self, cx: &mut Cx) {
        if let Some(input) = &self.state.input {
            let req = send_text(input.field.text());
            let active = input.active(&self.state.gui);
            if self.command(Call::Text, req, cx) {
                self.state.input = None;
                if !active {
                    cx.toast("Text needs an open Kodi input field");
                }
            }
        }
    }

    fn command(&mut self, call: Call, v: Value, cx: &mut Cx) -> bool {
        let Some(s) = self.session.as_mut().filter(|_| self.state.online) else {
            offline(cx);
            return false;
        };
        // One unacknowledged movement across all repeating keys. Never replay it.
        if call.repeats() && s.pending.iter().any(|p| p.call.repeats()) {
            return false;
        }
        if s.pending.len() >= 12 {
            cx.toast("Kodi busy. Command dropped");
            return false;
        }
        if s.send(call, v).is_err() {
            self.failed(cx);
            offline(cx);
            return false;
        }
        true
    }
}

fn offline(cx: &mut Cx) {
    cx.toast_tone(Tone::Warning, "Offline. Command dropped");
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh0st_app::{testing::Driver, Page, Ui};
    use std::net::{Ipv4Addr, Shutdown, TcpListener};

    #[test]
    fn failed_socket_write_preserves_draft() {
        struct BrokenWriter;

        impl Page for BrokenWriter {
            fn title(&self) -> &str {
                "Write failure"
            }
            fn draw(&self, _: &mut Ui) {}
            fn start(&mut self, cx: &mut Cx) {
                let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
                let socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
                let _peer = listener.accept().unwrap();
                let mut client = Client::default();
                client.connected(socket.try_clone().unwrap(), cx).unwrap();
                client.state.online = true;
                let mut input = Input::manual();
                input.field.set("Návrh");
                client.state.input = Some(input);
                // Force EPIPE without a race against reading the peer's FIN.
                socket.shutdown(Shutdown::Write).unwrap();
                client.submit(cx);
                assert!(!client.state.online);
                assert_eq!(client.state.input.as_ref().unwrap().field.text(), "Návrh");
                client.stop(cx);
            }
        }
        Driver::new(BrokenWriter);
    }
}
