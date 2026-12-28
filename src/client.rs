use crate::config::{Config, Instance};
use crate::http;
use crate::power::{Check, Event, System};
use crate::protocol::{route, rpc, send_text, Call, Frames, KeyAction, Kind};
use crate::state::{active, Gui, Input, Media, Playback, State, Tune};
use gh0st_app::{Cx, Timer, Tone, Watch};
use serde_json::{json, Value};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

// Only resolution and connect can block. Dropping the worker's pipe wakes
// the SDK, even on failure. A cancelled attempt owns no future session.
struct Attempt {
    signal: Arc<UnixStream>,
    // `None` means that the host answered but refused the port.
    result: Receiver<Option<TcpStream>>,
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
                let mut refused = false;
                for a in addrs.take(4) {
                    // Pause or a host change may have happened during DNS.
                    if alive.strong_count() == 0 {
                        break;
                    }
                    match TcpStream::connect_timeout(&a, Duration::from_secs(2)) {
                        Ok(s) => {
                            let _ = tx.send(Some(s));
                            refused = false;
                            break;
                        }
                        Err(e) => refused |= e.kind() == ErrorKind::ConnectionRefused,
                    }
                }
                if refused {
                    let _ = tx.send(None);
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
    /// Ticks that still read the mute state after a change.
    mute_checks: u8,
    expected_disconnect: u8,
    // A notification has no RPC id. Attribute it to Esc only while that
    // worker is still waiting and no other user action has intervened.
    cancelled: Option<std::sync::Weak<()>>,
}

/// Seconds without a word from Kodi during a custom command, as over HTTP.
const SLOW: u8 = 90;
const ACCEPTED: &str = "Kodi accepted the command";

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
        self.pending.iter().any(|p| !p.call.launch())
    }

    fn tick(&mut self) -> io::Result<()> {
        self.expected_disconnect = self.expected_disconnect.saturating_sub(1);
        if self.waiting() {
            self.silent_ticks += 1;
            // Kodi answers in order, so everything waits for a slow command.
            let slow = self.pending.iter().any(|p| p.call.custom());
            if self.silent_ticks >= if slow { SLOW } else { 10 } {
                return Err(ErrorKind::TimedOut.into());
            }
            return Ok(());
        }
        if self.mute_checks > 0 {
            self.mute_checks -= 1;
            self.query(Call::Volume)?;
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
    ) -> io::Result<Option<Value>> {
        let mut directory = None;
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
                    if let Call::Addons(kind) = call {
                        let result = if v.get("error").is_some() {
                            // The other kind may still load and hide the failure.
                            cx.toast_tone(
                                Tone::Warning,
                                match kind {
                                    Kind::Video => "Cannot load video add-ons",
                                    Kind::Audio => "Cannot load music add-ons",
                                },
                            );
                            &Value::Null
                        } else {
                            &v["result"]
                        };
                        if self
                            .pending
                            .iter()
                            .any(|p| matches!(p.call, Call::Addons(_)))
                        {
                            state.browser.first_addons(result);
                        } else {
                            directory = state.browser.reply(result);
                        }
                        cx.redraw();
                        continue;
                    }
                    if v.get("error").is_some() {
                        if matches!(call, Call::Check(..)) {
                            cx.toast_tone(Tone::Warning, "Cannot check Kodi EventServer settings");
                        } else if matches!(call, Call::Debug(_)) {
                            cx.toast_tone(Tone::Warning, "Kodi cannot switch debug mode");
                        } else if call == Call::Capabilities {
                            cx.toast_tone(Tone::Warning, "Cannot check Kodi power options");
                        } else if call == Call::System {
                            self.expected_disconnect = 0;
                            cx.toast_tone(Tone::Warning, "Kodi rejected power request");
                        } else if call == Call::OpenFile {
                            state.refused = true;
                            cx.toast_tone(Tone::Warning, "Cannot open item. Check add-on");
                            cx.redraw();
                        } else if call == Call::Launch {
                            state.refused = true;
                            cx.toast_tone(Tone::Warning, "Cannot open favourite. Check add-on");
                            cx.redraw();
                        } else if call == Call::Favourites {
                            state.favourites.update(&Value::Null);
                            cx.toast_tone(Tone::Warning, "Cannot load favourites");
                            cx.redraw();
                        } else if matches!(call, Call::Pick(_)) {
                            state.picked(call, &Value::Null);
                            cx.toast_tone(Tone::Warning, "Kodi cannot list this now");
                            cx.redraw();
                        } else if call == Call::Details {
                            // The title and the streams are still there.
                            fill_details(state, call, &Value::Null, cx);
                        } else if call == Call::Queue {
                            crate::tracks::added(false, cx);
                        } else if call.custom() {
                            state.refused = call.launch();
                            cx.toast_tone(Tone::Warning, &http::refusal(&v["error"]));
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
                        Some("Application.OnVolumeChanged") => {
                            let data = &v["params"]["data"];
                            let sent = state.tv_sent.take();
                            if sent.is_some_and(|t| t.elapsed() < Duration::from_secs(2))
                                && data["volume"].as_u64() != state.volume.map(u64::from)
                            {
                                state.no_cec = true;
                                cx.toast("No HDMI-CEC. Ctrl+B/V learns the TV");
                            }
                            update_volume(state, &data["volume"], &data["muted"], cx);
                        }
                        Some("Input.OnInputRequested") => {
                            state.offered = true;
                            if self
                                .cancelled
                                .take()
                                .and_then(|job| job.upgrade())
                                .is_some()
                                && state.input.is_none()
                            {
                                self.send(
                                    Call::Press(KeyAction::Back),
                                    rpc("Input.Back", serde_json::json!({})),
                                )?;
                                continue;
                            }
                            state.input = Some(Input::from(&v["params"]["data"]));
                            cx.redraw();
                        }
                        Some("Input.OnInputFinished") => {
                            self.cancelled = None;
                            state.offered = false;
                            state.input = None;
                            cx.redraw();
                        }
                        Some(m) if m.starts_with("Player.") => {
                            // Drop the previous picture immediately, including any
                            // item reply still in flight before the next sync.
                            if matches!(m, "Player.OnStop" | "Player.OnPlay") {
                                if let Some(p) = state.player.as_mut().filter(|p| {
                                    v["params"]["data"]["player"]["playerid"]
                                        .as_u64()
                                        .is_none_or(|id| id == u64::from(p.id))
                                }) {
                                    self.pending.retain(|q| q.call != Call::Item(p.id));
                                    p.logos.clear();
                                    p.art.clear();
                                    p.fanart.clear();
                                    p.restart();
                                    cx.redraw();
                                    // Kodi may go on with the queue
                                    // without announcing a stop.
                                    let ended =
                                        m == "Player.OnPlay" || v["params"]["data"]["end"] == true;
                                    if let Some(sleep) = state.sleep.take() {
                                        sleep.changed(ended, cx);
                                    }
                                }
                            }
                            schedule(refresh, cx);
                        }
                        _ => {}
                    }
                }
            }
        }
        if !self.waiting() && self.sync_due {
            self.sync_due = false;
            self.sync()?;
        }
        Ok(directory)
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
            Call::Capabilities => {
                state.system = System::allowed(v);
                cx.redraw();
            }
            Call::System => {}
            Call::Debug(None) => match v["value"].as_bool() {
                Some(on) => self.query(Call::Debug(Some(!on)))?,
                None => cx.toast_tone(Tone::Warning, "Kodi cannot switch debug mode"),
            },
            Call::Debug(Some(on)) => {
                if v != true {
                    cx.toast_tone(Tone::Warning, "Kodi cannot switch debug mode");
                } else {
                    cx.toast(if on {
                        "Debug mode on"
                    } else {
                        "Debug mode off"
                    });
                }
            }
            Call::Check(event, check) => {
                let value = &v["value"];
                match check {
                    Check::Enabled | Check::Interfaces if value != true => {
                        cx.toast_tone(Tone::Warning, check.advice())
                    }
                    Check::Port => {
                        let Some(port) = value
                            .as_u64()
                            .and_then(|n| u16::try_from(n).ok())
                            .filter(|p| *p > 0)
                        else {
                            cx.toast_tone(Tone::Warning, check.advice());
                            return Ok(());
                        };
                        let mut addr = self.socket.peer_addr()?;
                        addr.set_port(port);
                        let sent = match state.builtin.take() {
                            Some(run) if event == Event::Builtin => {
                                crate::power::send(&[run], addr)
                            }
                            _ => event.send(addr),
                        };
                        if sent.is_ok() {
                            if event.timer() {
                                state.sleep =
                                    crate::power::Sleep::start(event, addr, state.player.as_ref());
                            }
                            cx.toast(if state.sleep.is_some() && event.timer() {
                                "TV turns off when this ends"
                            } else {
                                "Command sent to Kodi"
                            });
                        } else {
                            cx.toast_tone(Tone::Warning, "Could not send to EventServer");
                        }
                    }
                    stage => {
                        let next = if stage == Check::Enabled {
                            Check::Interfaces
                        } else {
                            Check::Port
                        };
                        self.query(Call::Check(event, next))?;
                    }
                }
            }
            Call::Subscribe
            | Call::Directory
            | Call::Addons(_)
            | Call::Channels(_)
            | Call::Tune => {}
            Call::Pick(_) => {
                state.picked(call, v);
                cx.redraw();
            }
            Call::Details | Call::Labels(_) => fill_details(state, call, v, cx),
            Call::Queue => crate::tracks::added(true, cx),
            Call::Custom | Call::CustomOpen => {
                cx.toast(ACCEPTED);
                schedule(refresh, cx);
            }
            Call::Favourites => {
                state.favourites.update(v);
                cx.redraw();
            }
            Call::Launch | Call::OpenFile => schedule(refresh, cx),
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
                if !state.offered && state.input.is_none() {
                    state.input = Input::found(&state.gui);
                    state.offered = state.input.is_some();
                }
            }
            Call::Players => {
                let player = active(v);
                if player.is_none() {
                    // It ended or was stopped while the app was away.
                    if let Some(sleep) = state.sleep.take() {
                        sleep.changed(true, cx);
                    }
                }
                if state.player.as_ref().map(|p| (p.id, p.kind)) != player {
                    state.player = player.map(|(id, kind)| Playback::new(id, kind));
                    cx.redraw();
                }
                if let Some((id, _)) = player {
                    self.query(Call::Time(id))?;
                    self.query(Call::Item(id))?;
                }
            }
            Call::Time(id) => {
                if let Some(p) = state.player.as_mut().filter(|p| p.id == id) {
                    p.sync(v);
                    if state.sleep.as_mut().is_some_and(|s| !s.follow(p, cx)) {
                        state.sleep = None;
                    }
                    cx.redraw();
                }
            }
            Call::Item(id) => {
                if let Some(p) = state.player.as_mut().filter(|p| p.id == id) {
                    let media = Media::from(&v["item"]);
                    let logos = crate::art::logos(&v["item"]);
                    let art = crate::art::covers(&v["item"], &logos);
                    let fanart = crate::art::backgrounds(&v["item"], &logos);
                    let channel = v["item"]["type"] == "channel";
                    if media != p.media
                        || logos != p.logos
                        || art != p.art
                        || fanart != p.fanart
                        || p.channel != channel
                    {
                        p.channel = channel;
                        if media != p.media {
                            p.restart();
                        }
                        p.logos = logos;
                        p.fanart = fanart;
                        p.art = art;
                        p.media = media;
                        cx.redraw();
                    }
                    // Two items may differ in nothing else.
                    p.sources = ["mediapath", "file"]
                        .iter()
                        .filter_map(|key| v["item"][key].as_str())
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect();
                    p.channel_id = v["item"]["id"].as_u64().filter(|_| channel);
                }
            }
            Call::Volume => update_volume(state, &v["volume"], &v["muted"], cx),
            Call::Press(KeyAction::Louder | KeyAction::Quieter) => {
                update_volume(state, v, &Value::Null, cx);
            }
            // Over HDMI-CEC Kodi mutes the TV later: it answers with the state
            // from before and sends no notification. Without CEC there is one.
            // The first check may still come too early.
            Call::Press(KeyAction::Mute) => self.mute_checks = 2,
            Call::Press(_) | Call::Text => schedule(refresh, cx),
        }
        Ok(())
    }
}

fn fill_details(state: &mut State, call: Call, v: &Value, cx: &mut Cx) {
    if let Some(details) = &mut state.details {
        if details.fill(call, v, cx.theme()) {
            cx.redraw();
        }
    }
}

fn update_volume(state: &mut State, volume: &Value, muted: &Value, cx: &mut Cx) {
    let before = (state.volume, state.muted);
    if let Some(level) = volume.as_u64().filter(|n| *n <= 100) {
        state.volume = Some(level as u8);
    }
    if let Some(muted) = muted.as_bool() {
        state.muted = muted;
    }
    if before != (state.volume, state.muted) {
        cx.redraw();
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
    pub clock: Option<fn() -> i64>,
    channels_requested: i64,
    channel_cooldown: Option<Timer>,
    pub log: crate::log::Viewer,
    attempt: Option<Attempt>,
    session: Option<Session>,
    watch: Option<Watch>,
    timer: Option<Timer>,
    refresh: Option<Timer>,
    failures: u8,
    refused: bool,
    wake: Option<Timer>,
    pub last_ip: Option<std::net::Ipv4Addr>,
    http: http::Jobs,
    http_port: u16,
    http_auth: Option<Arc<str>>,
}

impl Client {
    pub fn now(&self) -> i64 {
        use std::time::{SystemTime, UNIX_EPOCH};
        self.clock.map_or_else(
            || {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs() as i64
            },
            |clock| clock(),
        )
    }

    pub fn waking(&self) -> bool {
        self.wake.is_some()
    }

    pub fn end_wake(&mut self, cx: &mut Cx) {
        if let Some(t) = self.wake.take() {
            cx.cancel(t);
        }
    }

    pub fn begin_wake(&mut self, cfg: &Config, cx: &mut Cx) {
        self.wake = Some(cx.after(90000));
        self.failures = 0;
        if !self.connecting() {
            self.start(cfg, cx);
        }
        cx.redraw();
    }

    pub fn capabilities(&mut self, cx: &mut Cx) {
        self.state.system.clear();
        if !self
            .session
            .as_ref()
            .is_some_and(|s| s.pending.iter().any(|p| p.call == Call::Capabilities))
        {
            self.command(Call::Capabilities, Call::Capabilities.query(), cx);
        }
    }

    fn checking(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.pending.iter().any(|p| matches!(p.call, Call::Check(..))))
    }

    /// Runs a built-in function of the user's own.
    pub fn builtin(&mut self, run: String, cx: &mut Cx) {
        // The one being checked keeps its place.
        if !self.checking() {
            self.state.builtin = Some(run);
        }
        self.event(Event::Builtin, cx);
    }

    /// Over the main connection: EventServer needs its own UDP port open and
    /// never says whether the command arrived.
    pub fn debug(&mut self, cx: &mut Cx) {
        let running = self
            .session
            .as_ref()
            .is_some_and(|s| s.pending.iter().any(|p| matches!(p.call, Call::Debug(_))));
        if !running {
            let call = Call::Debug(None);
            self.command(call, call.query(), cx);
        }
    }

    pub fn event(&mut self, event: Event, cx: &mut Cx) {
        if self.checking() {
            cx.toast("Checking EventServer");
            return;
        }
        let call = Call::Check(event, Check::Enabled);
        self.command(call, call.query(), cx);
    }

    pub fn system(&mut self, system: System, cx: &mut Cx) {
        if self.command(Call::System, system.request(), cx) {
            if let Some(s) = &mut self.session {
                s.expected_disconnect = 20;
            }
            cx.toast("Power request sent");
        }
    }

    pub fn connecting(&self) -> bool {
        self.attempt.is_some() || self.session.is_some() && !self.state.online
    }

    /// The last attempt reached the host, but nothing accepts connections on
    /// the port. Kept during the next attempt, so that the advice stays.
    pub fn refused(&self) -> bool {
        self.refused
    }

    pub fn stop(&mut self, cx: &mut Cx) {
        self.log.close(cx);
        self.http.clear(cx);
        if let Some(w) = self.watch.take() {
            cx.unwatch(w);
        }
        for t in [
            self.timer.take(),
            self.refresh.take(),
            self.channel_cooldown.take(),
        ]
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
        let mut channels = std::mem::take(&mut self.state.channels);
        channels.list.loading = false;
        let mut favourites = std::mem::take(&mut self.state.favourites);
        favourites.loading = false;
        let mut browser = std::mem::take(&mut self.state.browser);
        if browser.loading.is_some() {
            browser.fail("Connection interrupted. Go back");
        }
        self.state = State {
            browser,
            favourites,
            channels,
            input,
            queued: std::mem::take(&mut self.state.queued),
            recent: std::mem::take(&mut self.state.recent),
            sleep: self.state.sleep.take(),
            ..State::default()
        };
    }

    pub fn change_target(&mut self, cfg: &Config, cx: &mut Cx) {
        self.end_wake(cx);
        self.last_ip = None;
        self.state.input = None;
        self.state.favourites = Default::default();
        self.state.channels.clear();
        self.state.browser = Default::default();
        self.state.queued.clear();
        // Nothing would move the alarm of a Kodi that is out of sight.
        if let Some(sleep) = self.state.sleep.take() {
            sleep.changed(false, cx);
        }
        self.failures = 0;
        self.refused = false;
        self.start(cfg, cx);
    }

    pub fn start(&mut self, cfg: &Config, cx: &mut Cx) {
        self.stop(cx);
        let Some(cfg) = cfg.current() else {
            return;
        };
        self.http_port = cfg.http_port;
        self.http_auth = cfg.auth();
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
            s.expected_disconnect == 0
                && (self.http.custom()
                    || s.pending.iter().any(|p| {
                        p.call.custom()
                            || matches!(
                                p.call,
                                Call::Press(_) | Call::Text | Call::Check(..) | Call::Debug(_)
                            )
                    }))
        }) {
            cx.toast_tone(Tone::Warning, "Disconnected. Command unconfirmed");
        }
        self.stop(cx);
        self.refused = false;
        self.timer = Some(cx.after(if self.waking() {
            2000
        } else {
            1000 << self.failures
        }));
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
            mute_checks: 0,
            expected_disconnect: 0,
            cancelled: None,
        };
        s.query(Call::Subscribe)?;
        s.sync()?;
        s.query(Call::Volume)?;
        self.watch = Some(cx.watch(s.socket.as_raw_fd()));
        self.timer = Some(cx.every(1000));
        self.session = Some(s);
        self.refused = false;
        Ok(())
    }

    pub fn ready(&mut self, w: Watch, cx: &mut Cx) {
        if let Some(reply) = self.http.finish(w, cx) {
            self.http_reply(reply, cx);
            cx.redraw();
            return;
        }
        if self.watch != Some(w) {
            return;
        }
        if let Some(a) = self.attempt.take() {
            self.stop(cx);
            let result = a.result.try_recv();
            let refused = matches!(result, Ok(None));
            if let Ok(Some(s)) = result {
                if self.connected(s, cx).is_ok() {
                    return;
                }
            }
            self.failed(cx);
            self.refused = refused;
        } else if let Some(s) = &mut self.session {
            match s.read(&mut self.state, cx, &mut self.refresh) {
                Ok(Some(req)) => self.load_folder(req, cx),
                Ok(None) => {}
                Err(error) => {
                    self.failed(cx);
                    if error.kind() == ErrorKind::FileTooLarge {
                        // Reopening explicitly retries. Automatic reconnect must not
                        // trigger an endless cycle of oversized catalogue replies.
                        self.state.favourites.failed = true;
                        cx.toast_tone(Tone::Warning, "Kodi reply exceeds 1 MiB");
                    }
                }
            }
            if self.state.online {
                self.end_wake(cx);
                self.failures = 0;
            }
        }
    }

    pub fn timer(&mut self, t: Timer, cfg: &Config, channels: bool, cx: &mut Cx) {
        if self.channel_cooldown == Some(t) {
            self.channel_cooldown = None;
        }
        if self.timer == Some(t) && channels && self.state.online && self.state.tune == Tune::Idle {
            self.tick_channels(cx);
        }
        if self.wake == Some(t) {
            self.wake = None;
            cx.toast_tone(Tone::Warning, "Kodi did not respond to wake");
            cx.redraw();
        } else if self.refresh == Some(t) {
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
                if self.state.browser.loading.is_some() && self.state.input.is_none() {
                    self.state.browser.phase = self.state.browser.phase.wrapping_add(27);
                    cx.redraw();
                }
                let mut result = s.tick();
                // The streams are known only after a while and may change.
                if let Some(details) = self.state.details.as_ref().filter(|_| s.ticks == 2) {
                    result = result.and_then(|_| s.query(Call::Labels(details.kind())));
                }
                if result.is_err() {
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
        ) && !self
            .state
            .player
            .as_ref()
            .is_some_and(|p| p.kind == Some(Kind::Video))
        {
            cx.toast("Play a video first");
            return;
        }
        if matches!(key, KeyAction::Louder | KeyAction::Quieter) {
            if self.state.volume.is_none() {
                cx.toast("Reading the volume. Try again");
                self.command(Call::Volume, Call::Volume.query(), cx);
                return;
            }
            // A new level alone would stay silent.
            if self.state.muted {
                let unmute = rpc("Application.SetMute", json!({"mute":false}));
                self.command(Call::Press(KeyAction::Mute), unmute, cx);
            }
        }
        if let Some(request) = route(
            key,
            self.state.gui.id,
            self.state.player_id(),
            step,
            self.state.full_channel(),
            self.state.volume,
        ) {
            self.command(Call::Press(key), request, cx);
        } else {
            cx.toast("Nothing playing");
        }
    }

    /// The TV's volume over HDMI-CEC. False if Kodi cannot pass it on.
    pub fn tv_volume(&mut self, up: bool, cx: &mut Cx) -> bool {
        if !self.state.online || self.state.no_cec {
            return false;
        }
        let (key, action, word) = if up {
            (KeyAction::TvLouder, "volumeup", "TV volume up")
        } else {
            (KeyAction::TvQuieter, "volumedown", "TV volume down")
        };
        let request = rpc("Input.ExecuteAction", json!({"action":action}));
        if self.command(Call::Press(key), request, cx) {
            self.state.tv_sent = Some(Instant::now());
            cx.toast(word);
        }
        true
    }

    /// Reads the player again with the next tick, not only with every fourth.
    pub fn follow(&mut self) {
        if let Some(s) = &mut self.session {
            s.ticks = 3;
        }
    }

    /// Zero's own address and Kodi's, as the connection has them.
    pub fn addresses(&self) -> Option<(std::net::IpAddr, std::net::IpAddr)> {
        let socket = &self.session.as_ref().filter(|_| self.state.online)?.socket;
        let ip = |a: std::net::SocketAddr| a.ip().to_canonical();
        Some((ip(socket.local_addr().ok()?), ip(socket.peer_addr().ok()?)))
    }

    pub fn http_peer(&self) -> Option<http::Peer> {
        let mut addr = self.session.as_ref()?.socket.peer_addr().ok()?;
        addr.set_port(self.http_port);
        Some(http::Peer {
            addr,
            auth: self.http_auth.clone(),
        })
    }

    /// Runs beside the main connection, within the limit of HTTP requests.
    pub fn background<T: Send + 'static>(
        &self,
        cx: &mut Cx,
        run: impl FnOnce(std::sync::Weak<UnixStream>) -> T + Send + 'static,
    ) -> io::Result<http::Worker<T>> {
        self.http.spawn(cx, run)
    }

    /// Both replies belong to the same item. An older one is dropped.
    pub fn load_details(&mut self, player: u8, kind: Kind, cx: &mut Cx) -> bool {
        if let Some(s) = &mut self.session {
            s.pending
                .retain(|p| !matches!(p.call, Call::Details | Call::Labels(_)));
        }
        let labels = Call::Labels(kind);
        self.command(Call::Details, crate::details::item(player, kind), cx)
            && self.command(labels, labels.query(), cx)
    }

    pub fn load_favourites(&mut self, cx: &mut Cx) {
        if self.state.online && !self.state.favourites.loading {
            let call = Call::Favourites;
            self.state.favourites.loading = self.command(call, call.query(), cx);
        }
    }

    pub fn load_log(&mut self, cfg: &Config, cx: &mut Cx) {
        if let Some(addr) = self.http_peer().filter(|_| self.state.online) {
            self.log.load(
                &self.http,
                addr,
                cfg.current().and_then(|k| k.log_home.clone()),
                cx,
            );
        }
    }

    pub fn switch_channels(&mut self, cx: &mut Cx) {
        self.http
            .cancel(Call::Channels(self.state.channels.kind), cx);
        self.state.channels.switch();
        self.load_channels(cx);
    }

    // Use the existing foreground tick. An end already covered by the last
    // request cannot trigger another refresh, even if Kodi returns stale data.
    fn tick_channels(&mut self, cx: &mut Cx) {
        let list = &self.state.channels.list;
        if list.failed {
            return;
        }
        if list
            .rows()
            .skip(list.list.first())
            .take(4)
            .any(|e| e.programme.is_some())
        {
            cx.redraw();
        }
        if list.loading || self.channel_cooldown.is_some() {
            return;
        }
        if let Some(show) = list.selected().and_then(|e| e.programme.as_deref()) {
            if show.end > self.channels_requested && show.end <= self.now() {
                self.load_channels(cx);
            }
        }
    }

    pub fn load_channels(&mut self, cx: &mut Cx) {
        if self.state.online && !self.state.channels.list.loading {
            let call = Call::Channels(self.state.channels.kind);
            self.channels_requested = self.now();
            if let Some(t) = self.channel_cooldown.replace(cx.after(60_000)) {
                cx.cancel(t);
            }
            let started = self.post(call, call.query(), cx);
            self.state.channels.list.loading = started;
            self.state.channels.list.failed = !started && self.state.channels.list.empty();
        }
    }

    pub fn http_changed(&mut self, cfg: &Instance, cx: &mut Cx) {
        self.http.clear(cx);
        self.state.channels.list.loading = false;
        self.user_action();
        self.http_port = cfg.http_port;
        self.http_auth = cfg.auth();
    }

    pub fn manual_text(&mut self) {
        self.user_action();
        self.state.input = Some(Input::manual());
    }

    fn user_action(&mut self) {
        if let Some(s) = &mut self.session {
            s.cancelled = None;
        }
    }

    fn post(&mut self, call: Call, req: Value, cx: &mut Cx) -> bool {
        self.user_action();
        let Some(addr) = self.http_peer().filter(|_| self.state.online) else {
            offline(cx);
            return false;
        };
        if self.http.start(addr, call, req, cx).is_err() {
            cx.toast("HTTP busy. Try again later");
            return false;
        }
        true
    }

    fn http_reply(&mut self, reply: http::Reply, cx: &mut Cx) {
        if let Call::Channels(kind) = reply.call {
            if self.state.channels.kind != kind {
                return;
            }
            match reply.result {
                Ok(v) => self.state.channels.list.update_channels(kind, &v),
                Err(e) => {
                    self.state.channels.list.update_channels(kind, &Value::Null);
                    cx.toast_tone(Tone::Warning, e.message());
                }
            }
            return;
        }
        if reply.call == Call::Tune {
            // Esc detaches the panel. A late reply must not close a new one.
            let waiting = self.state.tune == Tune::Opening;
            self.state.tune = Tune::Idle;
            match reply.result {
                Ok(v) if v == "OK" => {
                    if waiting {
                        self.state.tune = Tune::Opened;
                    }
                    schedule(&mut self.refresh, cx);
                }
                Ok(_) => {
                    self.state.refused = true;
                    cx.toast_tone(Tone::Warning, "Cannot open channel");
                }
                Err(e) => {
                    self.state.refused = e == http::Error::NoConnection;
                    cx.toast_tone(Tone::Warning, e.message());
                }
            }
            return;
        }
        if reply.call == Call::Directory {
            match reply.result {
                Ok(v) => {
                    self.state.browser.reply(&v);
                }
                Err(e) => self.state.browser.fail(e.message()),
            }
            return;
        }
        match (reply.result, reply.fallback) {
            (Err(http::Error::NoConnection), Some(req)) if reply.call.custom() => {
                self.command(reply.call, req, cx);
            }
            (Err(http::Error::Refused(why)), _) => {
                self.state.refused = reply.call.launch();
                cx.toast_tone(Tone::Warning, &why);
            }
            // It may have run, or still be running.
            (Err(http::Error::Http), _) if reply.call.custom() => {
                cx.toast_tone(Tone::Warning, "No answer from Kodi. Command unconfirmed");
            }
            (Ok(_), _) if reply.call.custom() => {
                cx.toast(ACCEPTED);
                schedule(&mut self.refresh, cx);
            }
            (Err(http::Error::NoConnection), Some(req)) => {
                self.command(Call::Launch, req, cx);
            }
            (Err(e), _) => cx.toast_tone(Tone::Warning, e.message()),
            (Ok(Value::Null), _) => {
                self.state.refused = true;
                cx.toast_tone(Tone::Warning, "Cannot open item. Check add-on");
            }
            (Ok(_), _) => schedule(&mut self.refresh, cx),
        }
    }

    pub fn load_addons(&mut self, cx: &mut Cx) {
        let video = Call::Addons(Kind::Video);
        let audio = Call::Addons(Kind::Audio);
        let started = self.command(video, video.query(), cx);
        if !self.command(audio, audio.query(), cx) && !started {
            self.folder_unavailable();
        }
    }

    pub fn load_folder(&mut self, req: Value, cx: &mut Cx) {
        if !self.post(Call::Directory, req, cx) {
            self.folder_unavailable();
        }
    }

    fn folder_unavailable(&mut self) {
        self.state.browser.fail(if self.state.online {
            "Kodi busy. Go back and retry"
        } else {
            "Offline. Go back and retry"
        });
    }

    pub fn cancel_folder(&mut self, cx: &mut Cx) {
        self.state.browser.loading = None;
        self.state.browser.filter.cancel();
        if let Some(session) = &mut self.session {
            session
                .pending
                .retain(|p| !matches!(p.call, Call::Addons(_)));
            session.cancelled = self.http.cancel(Call::Directory, cx);
        }
        if self
            .state
            .input
            .take()
            .is_some_and(|i| i.active(&self.state.gui))
        {
            self.command(
                Call::Press(KeyAction::Back),
                rpc("Input.Back", serde_json::json!({})),
                cx,
            );
        }
    }

    pub fn launch(&mut self, call: Call, request: Value, cx: &mut Cx) -> bool {
        if self.http.launching()
            || self
                .session
                .as_ref()
                .is_some_and(|s| s.pending.iter().any(|p| p.call.launch()))
        {
            cx.toast(if call == Call::Launch {
                "Already opening a favourite"
            } else {
                "Already opening an item"
            });
            return false;
        }
        // Whatever Kodi has to look up first would block the TCP channel.
        if call == Call::CustomOpen {
            return self.post(call, request, cx);
        }
        let item = &request["params"]["item"];
        if item["file"]
            .as_str()
            .is_none_or(|path| path.starts_with("plugin://"))
            && request["method"] == "Player.Open"
        {
            self.post(call, request, cx)
        } else {
            self.command(call, request, cx)
        }
    }

    /// A command from the user's file. Nobody knows how long it takes, so it
    /// stays off the TCP channel unless there is no web server.
    pub fn custom(&mut self, request: Value, cx: &mut Cx) {
        self.post(Call::Custom, request, cx);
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

    pub fn command(&mut self, call: Call, v: Value, cx: &mut Cx) -> bool {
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
        s.cancelled = None;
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
                input.field.set("Résumé");
                client.state.input = Some(input);
                // Force EPIPE without a race against reading the peer's FIN.
                socket.shutdown(Shutdown::Write).unwrap();
                client.submit(cx);
                assert!(!client.state.online);
                assert_eq!(client.state.input.as_ref().unwrap().field.text(), "Résumé");
                client.stop(cx);
            }
        }
        Driver::new(BrokenWriter);
    }
}
