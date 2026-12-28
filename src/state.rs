use crate::{
    favourites::Catalogue,
    protocol::{Kind, VIDEO_WINDOW, VISUALISATION},
};
use gh0st_app::TextField;
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Default, PartialEq)]
pub struct Gui {
    pub id: Option<i64>,
    pub window: String,
    pub control: String,
}

/// Strips only Kodi's formatting tokens, leaving e.g. [AD] intact.
pub fn plain(text: &str, line_break: char) -> String {
    let mut parts = text.split('[');
    let mut out = String::from(parts.next().unwrap_or(""));
    for part in parts {
        if let Some((tag, tail)) = part.split_once(']') {
            if tag == "CR" || formatting(tag) {
                if tag == "CR" {
                    out.push(line_break);
                }
                out.push_str(tail);
                continue;
            }
        }
        out.push('[');
        out.push_str(part);
    }
    out
}

pub fn label(v: &Value) -> String {
    let out = plain(v.as_str().unwrap_or(""), ' ');
    // Some add-ons echo a stream URL as a fallback title or selection.
    if out.contains("://") {
        return String::new();
    }
    out.trim()
        .chars()
        .take(256)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn formatting(tag: &str) -> bool {
    matches!(
        tag.strip_prefix('/').unwrap_or(tag),
        "B" | "I" | "LIGHT" | "UPPERCASE" | "LOWERCASE" | "CAPITALIZE"
    ) || tag == "/COLOR"
        || tag
            .strip_prefix("COLOR ")
            .or_else(|| tag.strip_prefix("COLOR="))
            .is_some_and(|v| !v.trim().is_empty())
        || tag
            .strip_prefix("TABS ")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

impl Gui {
    pub fn from(v: &Value) -> Self {
        Self {
            id: v["currentwindow"]["id"].as_i64(),
            window: label(&v["currentwindow"]["label"]),
            control: label(&v["currentcontrol"]["label"]),
        }
    }
}

pub fn active(v: &Value) -> Option<(u8, Option<Kind>)> {
    v.as_array()?
        .iter()
        .filter_map(|p| {
            let (rank, kind) = match p["type"].as_str()? {
                "video" => (0, Some(Kind::Video)),
                "audio" => (1, Some(Kind::Audio)),
                "picture" => (2, None),
                _ => return None,
            };
            let id = p["playerid"].as_u64()?;
            (id <= 2).then_some((rank, id as u8, kind))
        })
        .min()
        .map(|(_, id, kind)| (id, kind))
}

#[derive(Clone, Default, PartialEq)]
pub struct Media {
    pub title: String,
    pub detail: String,
}

impl Media {
    pub fn from(item: &Value) -> Self {
        let mut title = label(&item["title"]);
        let fallback = label(&item["label"]);
        let channel = label(&item["channel"]);
        if !channel.is_empty() || item["type"] == "channel" {
            let name = if channel.is_empty() {
                fallback
            } else {
                channel
            };
            if name.is_empty() {
                return Self {
                    title,
                    detail: String::new(),
                };
            }
            let detail = if name == title { String::new() } else { title };
            return Self {
                title: name,
                detail,
            };
        }
        if title.is_empty() {
            title = fallback;
        }
        let show = label(&item["showtitle"]);
        let mut detail = String::new();
        if !show.is_empty() || item["type"] == "episode" {
            if let (Some(s), Some(e)) = (item["season"].as_u64(), item["episode"].as_u64()) {
                detail = format!("S{s:02}E{e:02}  ");
            }
            if !show.is_empty() {
                detail.push_str(&title);
                title = show;
            }
        } else if let Some(artists) = item["artist"].as_array() {
            detail = artists
                .iter()
                .take(4)
                .map(label)
                .filter(|a| !a.is_empty())
                .collect::<Vec<_>>()
                .join(", ");
        }
        Self { title, detail }
    }
}

pub struct Playback {
    pub id: u8,
    pub media: Media,
    pub kind: Option<Kind>,
    pub channel: bool,
    pub logos: Vec<String>,
    pub art: Vec<String>,
    pub fanart: Vec<String>,
    pub new_item: bool,
    pub speed: i32,
    pub live: bool,
    pub total: f64,
    pub percent: f64,
    start: Instant,
    offset: f64,
    // Place in the play queue, if Kodi follows one.
    pub position: Option<usize>,
    // Where the item came from: its own address, the one it resolved to and
    // the channel. Empty until Kodi tells.
    pub sources: Vec<String>,
    pub channel_id: Option<u64>,
    watched: Instant,
    grown: u8,
    grew: Option<Instant>,
}

// Near the end of a stream's buffer, where live viewers are.
const EDGE: f64 = 120.;
// Longer than one segment, after which a live buffer must have grown.
const SETTLE: Duration = Duration::from_secs(16);
// A live buffer that stops growing for this long is only a recording.
const STALE: Duration = Duration::from_secs(60);

fn seconds(t: &Value) -> f64 {
    let n = |k: &str, max| t[k].as_u64().unwrap_or(0).min(max) as f64;
    n("hours", 9999) * 3600.
        + n("minutes", 59) * 60.
        + n("seconds", 59)
        + n("milliseconds", 999) / 1000.
}

impl Playback {
    pub fn new(id: u8, kind: Option<Kind>) -> Self {
        Self {
            id,
            media: Media::default(),
            kind,
            channel: false,
            logos: vec![],
            art: vec![],
            fanart: vec![],
            new_item: true,
            speed: 0,
            live: false,
            total: 0.,
            percent: 0.,
            start: Instant::now(),
            offset: 0.,
            position: None,
            sources: vec![],
            channel_id: None,
            watched: Instant::now(),
            grown: 0,
            grew: None,
        }
    }

    /// Another item in the same player.
    pub fn restart(&mut self) {
        self.new_item = true;
        self.sources.clear();
        self.channel_id = None;
        self.watched = Instant::now();
        self.grown = 0;
        self.grew = None;
    }

    pub fn sync(&mut self, props: &Value) {
        let (offset, total) = (seconds(&props["time"]), seconds(&props["totaltime"]));
        // Kodi calls a channel from an add-on a plain video. Its length is
        // only the stream's buffer, which grows by a segment at a time.
        let growth = total - self.total;
        let growing = self.total > 0. && offset >= self.offset && (1. ..=60.).contains(&growth);
        // Only viewers near the edge need it. One growth may be a corrected
        // estimate of a recording's length, two are a stream.
        if growing && (total - offset < EDGE || self.grown >= 2) {
            self.grown = self.grown.saturating_add(1);
            self.grew = Some(Instant::now());
        } else if self.speed == 1 && self.grew.is_some_and(|t| t.elapsed() > STALE) {
            self.grown = 0;
        }
        self.start = Instant::now();
        self.offset = offset;
        self.total = total;
        self.position = props["position"].as_u64().map(|n| n as usize);
        self.percent = props["percentage"].as_f64().unwrap_or(0.).clamp(0., 100.);
        self.speed = props["speed"].as_i64().unwrap_or(0).clamp(-64, 64) as i32;
        self.live = props["live"].as_bool().unwrap_or(false) || self.grown >= 2;
    }

    /// False where time and progress would only describe a live buffer, or
    /// might: at its edge that takes two segments to find out.
    pub fn timed(&self) -> bool {
        !self.live && !self.unsettled()
    }

    fn unsettled(&self) -> bool {
        let recent = |t: Instant| t.elapsed() < SETTLE;
        (recent(self.watched) || self.grew.is_some_and(recent))
            && self.offset > EDGE
            && self.total - self.offset < EDGE
            && self.total > 0.
    }

    pub fn radio(&self) -> bool {
        self.kind == Some(Kind::Audio) && (self.channel || self.live || self.total == 0.)
    }

    pub fn elapsed(&self) -> f64 {
        self.position(self.start.elapsed().as_secs_f64())
    }

    fn position(&self, delta: f64) -> f64 {
        let pos = (self.offset + delta * f64::from(self.speed)).max(0.);
        if self.total > 0. {
            pos.min(self.total)
        } else {
            pos
        }
    }
}

const KEYBOARD: i64 = 10103;
const NUMBER_PAD: i64 = 10109;

pub struct Input {
    pub title: String,
    pub field: TextField,
    pub requested: bool,
}

impl Input {
    pub fn active(&self, gui: &Gui) -> bool {
        self.requested || matches!(gui.id, Some(KEYBOARD | NUMBER_PAD))
    }

    /// Kodi announces an input once, when it opens. After a reconnect only
    /// the active window tells. Its type is unknown, so hide what may be a PIN.
    pub fn found(gui: &Gui) -> Option<Self> {
        let (title, field) = match gui.id? {
            KEYBOARD => ("Kodi input", TextField::new()),
            NUMBER_PAD => ("Kodi number pad", TextField::masked()),
            _ => return None,
        };
        Some(Self {
            title: title.into(),
            field,
            requested: true,
        })
    }

    pub fn manual() -> Self {
        Self {
            title: "Send text".into(),
            field: TextField::new(),
            requested: false,
        }
    }

    pub fn from(data: &Value) -> Self {
        let secret = matches!(data["type"].as_str(), Some("password" | "numericpassword"));
        let mut field = if secret {
            TextField::masked()
        } else {
            TextField::new()
        };
        field.set(
            &data["value"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(4096)
                .collect::<String>(),
        );
        let mut title = label(&data["title"]);
        if title.is_empty() {
            title = if secret { "Password" } else { "Kodi input" }.into();
        }
        Self {
            title,
            field,
            requested: true,
        }
    }
}

#[derive(Default, PartialEq)]
pub enum Tune {
    #[default]
    Idle,
    Opening,
    Opened,
}

#[derive(Default)]
pub struct Channels {
    pub kind: Kind,
    pub list: Catalogue,
    other: Catalogue,
}

impl Channels {
    pub fn clear(&mut self) {
        self.list = Catalogue::default();
        self.other = Catalogue::default();
    }

    pub fn switch(&mut self) {
        self.list.loading = false;
        self.kind = match self.kind {
            Kind::Video => Kind::Audio,
            Kind::Audio => Kind::Video,
        };
        std::mem::swap(&mut self.list, &mut self.other);
        self.list.open();
    }

    pub fn title(&self) -> &'static str {
        match self.kind {
            Kind::Video => "TV channels",
            Kind::Audio => "Radio",
        }
    }
}

#[derive(Default)]
pub struct State {
    pub system: Vec<crate::power::System>,
    pub confirm: Option<crate::power::System>,
    pub favourites: Catalogue,
    pub channels: Channels,
    pub tune: Tune,
    pub browser: crate::browser::Browser,
    pub online: bool,
    pub volume: Option<u8>,
    pub muted: bool,
    // When a TV volume press was last left to Kodi, and whether Kodi then
    // changed its own level, so there is no TV or receiver to pass it to.
    pub tv_sent: Option<Instant>,
    pub no_cec: bool,
    pub gui: Gui,
    pub player: Option<Playback>,
    pub input: Option<Input>,
    // The open Kodi input was already offered. Esc must not bring it back.
    pub offered: bool,
    pub recent: Catalogue,
    pub picker: Option<crate::tracks::Picker>,
    // Only while their panel is open.
    pub details: Option<crate::details::Details>,
    // Addresses and titles added to the play queue from here.
    pub queued: Vec<(String, String)>,
    pub sleep: Option<crate::power::Sleep>,
    // The custom built-in to send once EventServer is checked.
    pub builtin: Option<String>,
    // Kodi refused the last launch.
    pub refused: bool,
}

impl State {
    pub fn playing(&self) -> bool {
        self.player.as_ref().is_some_and(|p| p.speed != 0)
    }

    pub fn full_channel(&self) -> bool {
        self.player.as_ref().is_some_and(|p| {
            p.channel
                && matches!(
                    (p.kind, self.gui.id),
                    (Some(Kind::Video), Some(VIDEO_WINDOW))
                        | (Some(Kind::Audio), Some(VISUALISATION))
                )
        })
    }

    pub fn picked(&mut self, call: crate::protocol::Call, v: &Value) {
        if let Some(picker) = &mut self.picker {
            // A late reply must not fill a list opened after it.
            if call == crate::protocol::Call::Pick(picker.what) {
                picker.fill(v, self.player.as_ref(), &self.queued);
            }
        }
    }

    pub fn player_id(&self) -> Option<u8> {
        self.player.as_ref().map(|p| p.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn strip_only_kodi_formatting() {
        let v = json!(
            "[B][I]Café[/I][/B][CR][COLOR red]crème[/COLOR][TABS 2][LIGHT] brûlée[/LIGHT] [AD] [1080p]"
        );
        assert_eq!(label(&v), "Café crème brûlée [AD] [1080p]");
        assert_eq!(
            label(&json!(
                "[UPPERCASE]Aa[/UPPERCASE][LOWERCASE]É[/LOWERCASE][CAPITALIZE]é[/CAPITALIZE]"
            )),
            "AaÉé"
        );
        assert_eq!(
            label(&json!("[TABS x] [COLORFUL] [B2] [AD] [")),
            "[TABS x] [COLORFUL] [B2] [AD] ["
        );
    }

    #[test]
    fn player_priority_and_bad_values() {
        for v in [
            json!([]),
            Value::Null,
            json!([null,{"type":"video","playerid":7}]),
        ] {
            assert_eq!(active(&v), None);
        }
        assert_eq!(
            active(&json!([{},{"type":"audio","playerid":0},{"type":"video","playerid":1}])),
            Some((1, Some(Kind::Video)))
        );
    }
    #[test]
    fn local_time_handles_speed_pause_and_bounds() {
        let mut p = Playback::new(1, Some(Kind::Video));
        for (rate, want) in [(0, 4.5), (2, 8.5), (-4, 0.), (32, 10.)] {
            p.sync(&json!({"time":{"seconds":4,"milliseconds":500},"totaltime":{"seconds":10},"speed":rate}));
            assert_eq!(p.position(2.), want);
        }
        p.sync(&Value::Null);
        assert_eq!(p.position(1.), 0.);
    }
    #[test]
    fn growing_length_means_live_and_a_corrected_one_does_not() {
        let props = |pos: u64, total: u64| {
            json!({"speed":1,
                "time":{"minutes":pos / 60,"seconds":pos % 60},
                "totaltime":{"minutes":total / 60,"seconds":total % 60}})
        };
        let mut p = Playback::new(1, Some(Kind::Video));
        let ago = |s| Instant::now().checked_sub(Duration::from_secs(s)).unwrap();
        // Kodi's own numbers for a channel opened from an add-on.
        p.sync(&props(1987, 2020));
        assert!(!p.live && !p.timed());
        p.watched = ago(20);
        assert!(p.timed());
        p.sync(&props(1991, 2030));
        assert!(!p.live && !p.timed());
        p.sync(&props(1995, 2030)); // no new segment
        p.sync(&props(1999, 2040));
        assert!(p.live && !p.timed());
        p.sync(&props(2003, 2040));
        assert!(p.live);
        // Paused long behind the edge it stays live while the buffer grows.
        p.grew = Some(ago(70));
        p.sync(&props(2003, 2070));
        assert!(p.live);
        // Without growth it is only a recording.
        p.grew = Some(ago(70));
        p.sync(&props(2007, 2070));
        assert!(!p.live);
        p.restart();
        p.sync(&props(3, 2700));
        for total in [2705, 2708, 2718, 2728] {
            p.sync(&props(10, total));
            assert!(!p.live && p.timed());
        }
        // One correction near the end hides the clock only for a while, and
        // less than a second is no correction at all.
        p.watched = ago(20);
        p.sync(&props(2690, 2728));
        p.sync(&json!({"speed":1,"time":{"minutes":44,"seconds":52},
            "totaltime":{"minutes":45,"seconds":28,"milliseconds":400}}));
        assert!(p.timed());
        p.sync(&props(2696, 2731));
        assert!(!p.live && !p.timed());
        p.grew = Some(ago(17));
        p.sync(&props(2712, 2731));
        assert!(!p.live && p.timed());
    }
    #[test]
    fn episode_music_channel_and_missing_metadata() {
        let ep =
            Media::from(&json!({"showtitle":"Secrets","title":"Déjà vu","season":1,"episode":5}));
        assert_eq!(ep.title, "Secrets");
        assert_eq!(ep.detail, "S01E05  Déjà vu");
        let song = Media::from(&json!({"label":"Song","artist":["A",null,"B"]}));
        assert_eq!(song.title, "Song");
        assert_eq!(song.detail, "A, B");
        assert_eq!(
            Media::from(&json!({"channel":"TV","title":"Show"})).title,
            "TV"
        );
        assert!(Media::from(&Value::Null).title.is_empty());
    }
    #[test]
    fn channel_detail_only_uses_a_distinct_programme_title() {
        for (title, detail) in [("", ""), ("Radio", ""), ("Folk songs", "Folk songs")] {
            let m = Media::from(
                &json!({"type":"channel","channel":"Radio","label":"Other","title":title}),
            );
            assert_eq!(m.title, "Radio");
            assert_eq!(m.detail, detail);
        }
    }
    #[test]
    fn both_password_types_are_masked() {
        for kind in ["password", "numericpassword", "keyboard"] {
            let field = Input::from(&json!({"type":kind,"title":"Field","value":"éñ"}));
            assert_eq!(field.field.is_masked(), kind != "keyboard");
            assert_eq!(field.field.text(), "éñ");
            assert_eq!(field.title, "Field");
        }
    }
}
