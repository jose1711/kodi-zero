//! A spoken message from Zero on the TV. Kodi plays it like a song and then
//! goes back to what it played before.
use crate::{
    helper::{secret, Helper},
    protocol::{rpc, Call, KeyAction, Kind},
    settings::Panel,
    state::Playback,
    Remote,
};
use gh0st_app::gfx::Rect;
use gh0st_app::prelude::*;
use gh0st_app::RawKey;
use serde_json::{json, Value};
use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

const HELPER: &str = include_str!("intercom.py");
const LONGEST: Duration = Duration::from_secs(30);
/// A tap of the key, not a message.
const TAP: Duration = Duration::from_millis(400);
/// How long Kodi has to open something.
const PATIENCE: Duration = Duration::from_secs(15);
/// Back by this much, to find the thread again.
const AGAIN: f64 = 2.;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Starting,
    Ready,
    // Since the key went down, and whether the microphone runs yet.
    Speaking(Instant, bool),
    Packing,
    Opening(Instant),
    Playing,
}

/// What Kodi played, and how to get there again.
#[derive(Clone, Debug, PartialEq)]
struct Before {
    title: String,
    sources: Vec<String>,
    request: Value,
    id: u8,
    // Kodi takes the place along only for a single file.
    seek: Option<f64>,
    paused: bool,
}

fn time(seconds: f64) -> Value {
    let s = seconds.max(0.) as u64;
    json!({"hours":s / 3600,"minutes":s / 60 % 60,"seconds":s % 60,"milliseconds":0})
}

impl Before {
    fn of(p: &Playback) -> Option<Self> {
        let place = (!p.channel && !p.live && p.total > 0.)
            .then(|| p.elapsed() - AGAIN)
            .filter(|s| *s > 0.);
        let mut seek = None;
        let item = if let Some(id) = p.channel_id.filter(|_| p.channel) {
            json!({"item":{"channelid":id}})
        } else if let Some(n) = p.position {
            // The queue has the item as it was opened, also an add-on's.
            seek = place;
            let queue = if p.kind? == Kind::Audio { 0 } else { 1 };
            json!({"item":{"playlistid":queue,"position":n}})
        } else {
            let file = p.sources.first()?;
            let mut item = json!({"item":{"file":file}});
            if let Some(s) = place {
                item["options"]["resume"] = time(s);
            }
            item
        };
        Some(Self {
            title: p.media.title.clone(),
            sources: p.sources.clone(),
            request: rpc("Player.Open", item),
            id: p.id,
            seek,
            paused: p.speed == 0 && !p.channel,
        })
    }
}

struct Run {
    helper: Helper,
    zero: Ipv4Addr,
    secret: String,
    port: u16,
    phase: Phase,
    level: i32,
    name: &'static str,
}

#[derive(Default)]
pub struct Intercom {
    /// Another helper, for a simulator run.
    pub program: Option<Vec<String>>,
    run: Option<Run>,
    before: Option<Before>,
    // Kodi was told to go back. The place in the film comes after that.
    returning: Option<(Before, Instant)>,
}

impl Intercom {
    fn phase(&self) -> Option<Phase> {
        self.run.as_ref().map(|r| r.phase)
    }

    pub fn speaking(&self) -> bool {
        matches!(self.phase(), Some(Phase::Speaking(..)))
    }

    /// Kodi has the message, or is about to get it.
    fn sent(&self) -> bool {
        matches!(self.phase(), Some(Phase::Opening(_) | Phase::Playing))
    }
}

impl Remote {
    pub(crate) fn intercom(&mut self, cx: &mut Cx) {
        let Some((zero, kodi)) = self.client.addresses() else {
            cx.toast("Connect to Kodi first");
            return;
        };
        let (IpAddr::V4(zero), IpAddr::V4(kodi)) = (zero, kodi) else {
            cx.toast("The intercom needs an IPv4 connection");
            return;
        };
        cx.reset_interaction();
        let started = secret().and_then(|secret| {
            let setup = json!({"listen":zero.to_string(),"kodi":kodi.to_string(),"path":secret});
            let helper = Helper::start(HELPER, self.intercom.program.as_deref(), &setup, cx)?;
            Ok((helper, secret))
        });
        match started {
            Ok((helper, secret)) => {
                self.intercom.run = Some(Run {
                    helper,
                    zero,
                    secret,
                    port: 0,
                    phase: Phase::Starting,
                    level: 0,
                    name: "",
                });
                self.panel = Panel::Intercom;
                cx.keep_awake(true);
            }
            Err(_) => cx.toast_tone(Tone::Warning, "Cannot start the intercom helper"),
        }
    }

    /// Closes the microphone. A message under way ends and Kodi goes back.
    pub(crate) fn intercom_off(&mut self, cx: &mut Cx) {
        let sent = self.intercom.sent();
        let Some(run) = self.intercom.run.take() else {
            return;
        };
        cx.unwatch(run.helper.watch);
        cx.keep_awake(false);
        if sent {
            self.intercom_return(&run.secret, cx);
        }
    }

    fn intercom_ended(&mut self, text: &str, cx: &mut Cx) {
        self.close_panel(cx);
        cx.toast_tone(Tone::Warning, text);
    }

    pub(crate) fn intercom_ready(&mut self, w: Watch, cx: &mut Cx) -> bool {
        let run = self.intercom.run.as_mut();
        let Some(run) = run.filter(|r| r.helper.watch == w) else {
            return false;
        };
        cx.redraw();
        let (lines, open) = run.helper.read();
        for line in lines {
            self.intercom_says(&line, cx);
        }
        if !open && self.intercom.run.is_some() {
            self.intercom_ended("The intercom stopped unexpectedly", cx);
        }
        true
    }

    fn intercom_says(&mut self, line: &str, cx: &mut Cx) {
        let Some(run) = &mut self.intercom.run else {
            return;
        };
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match (word, run.phase, rest.parse::<u32>()) {
            ("ready", Phase::Starting, Ok(port)) => {
                run.port = port as u16;
                run.phase = Phase::Ready;
            }
            ("on", Phase::Speaking(since, _), _) => run.phase = Phase::Speaking(since, true),
            ("level", Phase::Speaking(since, _), Ok(n)) => {
                run.level = n.min(100) as i32;
                if since.elapsed() > LONGEST {
                    self.intercom_send(cx);
                }
            }
            ("sent", Phase::Packing, _) => self.intercom_open(cx),
            ("short", Phase::Packing, _) => {
                run.phase = Phase::Ready;
                cx.toast("Heard nothing. Speak when the bar moves");
            }
            ("error", ..) => {
                let text = if rest == "software" {
                    "Needs the package python3-av"
                } else {
                    "Cannot use the microphone"
                };
                self.intercom_ended(text, cx);
            }
            _ => {}
        }
    }

    fn intercom_send(&mut self, cx: &mut Cx) {
        let player = self.client.state.player.as_ref();
        // The message replaces the queue of its own kind. Take the other one.
        let music = player.is_some_and(|p| p.kind == Some(Kind::Audio));
        let Some(run) = &mut self.intercom.run else {
            return;
        };
        run.name = if music {
            "Message%20from%20Zero.mkv"
        } else {
            "Message%20from%20Zero.wav"
        };
        run.phase = Phase::Packing;
        run.level = 0;
        if run.helper.tell(&format!("send {}", run.name)).is_err() {
            self.intercom_ended("The intercom stopped unexpectedly", cx);
        }
    }

    fn intercom_open(&mut self, cx: &mut Cx) {
        let Some(run) = &mut self.intercom.run else {
            return;
        };
        let url = format!(
            "http://{}:{}/{}/{}",
            run.zero, run.port, run.secret, run.name
        );
        run.phase = Phase::Opening(Instant::now());
        // A second message may come before the film is back.
        self.intercom.before = match self.intercom.returning.take() {
            Some((before, _)) => Some(before),
            None => self.client.state.player.as_ref().and_then(Before::of),
        };
        let request = rpc("Player.Open", json!({"item":{"file":url}}));
        if !self.launch_unlisted(Call::OpenFile, request, cx) {
            if let Some(run) = &mut self.intercom.run {
                run.phase = Phase::Ready;
            }
        }
    }

    /// Kodi goes back to what it played. `ours` is what it may play now.
    fn intercom_return(&mut self, ours: &str, cx: &mut Cx) {
        let before = self.intercom.before.take();
        let player = self.client.state.player.as_ref();
        let ours = player.is_some_and(|p| p.sources.iter().any(|s| s.contains(ours)));
        let Some(before) = before else {
            if ours && self.client.state.online {
                self.client.press(KeyAction::Stop, 0, cx);
            }
            return;
        };
        // It never stopped, or somebody chose something else.
        let other = player.is_some_and(|p| !p.sources.is_empty() && !ours);
        if other || !self.client.state.online {
            return;
        }
        // Not over HTTP: when the app leaves, only what is sent at once counts.
        if self
            .client
            .command(Call::OpenFile, before.request.clone(), cx)
        {
            self.history.settle();
            self.intercom.returning = Some((before, Instant::now()));
        }
    }

    /// Follows the message and the way back. Runs with every read of the player.
    pub(crate) fn intercom_check(&mut self, cx: &mut Cx) {
        if !self.client.state.online {
            return;
        }
        self.intercom_place(cx);
        if !self.intercom.sent() {
            return;
        }
        self.client.follow();
        let player = self.client.state.player.as_ref();
        let Some(run) = &mut self.intercom.run else {
            return;
        };
        let ours = player.is_some_and(|p| p.sources.iter().any(|s| s.contains(&run.secret)));
        let unknown = player.is_some_and(|p| p.sources.is_empty());
        match run.phase {
            Phase::Opening(_) if ours => run.phase = Phase::Playing,
            Phase::Opening(since) if since.elapsed() > PATIENCE => {
                run.phase = Phase::Ready;
                let secret = run.secret.clone();
                cx.toast_tone(Tone::Warning, "Kodi did not play it. Can it reach Zero?");
                self.intercom_return(&secret, cx);
            }
            Phase::Playing if !ours && !unknown => {
                run.phase = Phase::Ready;
                let secret = run.secret.clone();
                self.intercom_return(&secret, cx);
            }
            _ => return,
        }
        cx.redraw();
    }

    /// Finds the place in the film once it plays again.
    fn intercom_place(&mut self, cx: &mut Cx) {
        let Some((before, since)) = &self.intercom.returning else {
            return;
        };
        self.client.follow();
        let player = self.client.state.player.as_ref();
        // A film from the network has no length until it really plays.
        let plays = player.is_some_and(|p| {
            p.id == before.id
                && !p.sources.is_empty()
                && p.sources.iter().any(|s| before.sources.contains(s))
                && (before.seek.is_none() || p.total > 0.)
        });
        if plays {
            let before = before.clone();
            self.intercom.returning = None;
            if let Some(place) = before.seek {
                let v = json!({"playerid":before.id,"value":{"time":time(place)}});
                self.client.command(Call::Custom, rpc("Player.Seek", v), cx);
            }
            if before.paused {
                let v = json!({"playerid":before.id,"play":false});
                self.client
                    .command(Call::Custom, rpc("Player.PlayPause", v), cx);
            }
        } else if since.elapsed() > PATIENCE {
            let title: String = before.title.chars().take(24).collect();
            self.intercom.returning = None;
            cx.toast_tone(Tone::Warning, &format!("Kodi did not go back to {title}"));
        }
    }

    pub(crate) fn intercom_refused(&mut self) {
        let refused = |r: &&mut Run| matches!(r.phase, Phase::Opening(_));
        if let Some(run) = self.intercom.run.as_mut().filter(refused) {
            // The film goes on.
            run.phase = Phase::Ready;
            self.intercom.before = None;
        } else {
            self.intercom.returning = None;
        }
    }

    pub(crate) fn intercom_key(&mut self, key: &RawKey, cx: &mut Cx) {
        use gh0st_app::codes::{BACKSPACE, ENTER, F, SPACE, Z};
        use gh0st_app::KeyState as State;
        if matches!(key.code, Z | BACKSPACE) && key.state == State::Press {
            if !self.intercom_back(cx) {
                self.close_panel(cx);
            }
            return;
        }
        let Some(run) = self.intercom.run.as_mut() else {
            return;
        };
        if !matches!(key.code, F | SPACE | ENTER) {
            return;
        }
        match (key.state, run.phase) {
            (State::Press, Phase::Ready) => {
                run.phase = Phase::Speaking(Instant::now(), false);
                run.level = 0;
                if run.helper.tell("rec").is_err() {
                    self.intercom_ended("The intercom stopped unexpectedly", cx);
                }
            }
            (State::Release, Phase::Speaking(since, _)) if since.elapsed() < TAP => {
                self.intercom_back(cx);
                cx.toast("Hold F while you speak");
            }
            (State::Release, Phase::Speaking(..)) => self.intercom_send(cx),
            _ => return,
        }
        cx.redraw();
    }

    /// Drops the message that is being spoken. False when there is none.
    pub(crate) fn intercom_back(&mut self, cx: &mut Cx) -> bool {
        let Some(run) = self.intercom.run.as_mut() else {
            return false;
        };
        if !matches!(run.phase, Phase::Speaking(..)) {
            return false;
        }
        run.phase = Phase::Ready;
        let _ = run.helper.tell("cancel");
        cx.redraw();
        true
    }

    pub(crate) fn intercom_bars(&self) -> Bars {
        let bars = Bars::top().no_menu();
        match self.intercom.phase() {
            Some(Phase::Ready) => bars.hints([("Z", "back"), ("F", "hold and speak")]),
            Some(Phase::Speaking(..)) => bars.hints([("Z", "drop"), ("F", "let go to send")]),
            Some(Phase::Opening(_) | Phase::Playing) => bars.hints([("Z", "stop it")]),
            _ => bars.hints([("Z", "back")]),
        }
    }

    pub(crate) fn draw_intercom(&self, ui: &mut Ui) {
        let Some(run) = &self.intercom.run else {
            return;
        };
        ui.heading(match run.phase {
            Phase::Starting => "Starting…",
            Phase::Ready => "Hold F and speak",
            Phase::Speaking(_, false) => "Wait…",
            Phase::Speaking(_, true) => "Speak now",
            Phase::Packing | Phase::Opening(_) => "Sending…",
            Phase::Playing => "The TV plays it",
        });
        if let Phase::Speaking(since, _) = run.phase {
            let t = *ui.theme();
            let (x, w) = ui.column();
            let bar = ui.take(2 * t.m.gap + 8);
            let track = Rect::new(x, bar.y + t.m.gap, w, 8);
            let c = ui.canvas();
            c.round_rect(track, t.m.radius_small, t.c.border);
            let level = Rect::new(x, track.y, w * run.level / 100, 8);
            if level.w > 0 {
                c.round_rect(level, t.m.radius_small, t.c.accent);
            }
            let left = LONGEST.saturating_sub(since.elapsed()).as_secs();
            ui.note(&format!("{left} seconds left"));
            return;
        }
        let state = &self.client.state;
        let before = match &self.intercom.before {
            Some(before) => Some((before.title.clone(), true)),
            None => state
                .player
                .as_ref()
                .map(|p| (p.media.title.clone(), Before::of(p).is_some())),
        };
        let playing = run.phase == Phase::Playing;
        let text = match before {
            Some((title, true)) if playing => format!("Then it goes back to {title}."),
            _ if playing => "Nothing played before.".into(),
            Some((title, true)) if title.is_empty() => {
                "It interrupts what plays. Kodi goes back to it afterwards.".into()
            }
            Some((title, true)) => format!("It interrupts {title}. Kodi goes back afterwards."),
            Some((_, false)) => "It ends what plays. Kodi cannot go back to this.".into(),
            None => "The TV plays the message when you let go of the key.".into(),
        };
        ui.text_max(&text, 3);
        ui.note("Nothing is saved");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(kind: Kind, position: Value, speed: i32) -> Playback {
        let mut p = Playback::new(u8::from(kind == Kind::Video), Some(kind));
        p.sync(&json!({"speed":speed,"position":position,
            "time":{"hours":1,"minutes":2,"seconds":5},"totaltime":{"hours":2}}));
        p.sources = vec!["/films/a.mkv".into()];
        p
    }

    #[test]
    fn the_way_back_depends_on_what_plays() {
        let b = Before::of(&playing(Kind::Video, json!(3), 0)).unwrap();
        assert_eq!(
            b.request["params"],
            json!({"item":{"playlistid":1,"position":3}})
        );
        assert!(b.paused && b.seek == Some(3723.));
        let b = Before::of(&playing(Kind::Audio, json!(0), 0)).unwrap();
        assert_eq!(b.request["params"]["item"]["playlistid"], 0);

        let b = Before::of(&playing(Kind::Video, json!(-1), 0)).unwrap();
        assert_eq!(b.seek, None);
        assert_eq!(
            b.request["params"],
            json!({"item":{"file":"/films/a.mkv"},"options":{"resume":
                {"hours":1,"minutes":2,"seconds":3,"milliseconds":0}}})
        );

        let mut tv = playing(Kind::Video, json!(-1), 1);
        (tv.channel, tv.channel_id) = (true, Some(7));
        let b = Before::of(&tv).unwrap();
        assert_eq!(b.request["params"], json!({"item":{"channelid":7}}));
        assert!(b.seek.is_none() && !b.paused);

        let mut unknown = playing(Kind::Video, json!(-1), 1);
        unknown.sources.clear();
        assert!(Before::of(&unknown).is_none());
    }
}
