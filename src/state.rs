use crate::{
    favourites::Catalogue,
    protocol::{Kind, VIDEO_WINDOW, VISUALISATION},
};
use gh0st_app::TextField;
use serde_json::Value;
use std::time::Instant;

#[derive(Default, PartialEq)]
pub struct Gui {
    pub id: Option<i64>,
    pub window: String,
    pub control: String,
}

pub fn label(v: &Value) -> String {
    // Strip only Kodi's formatting tokens, leaving e.g. [AD] intact.
    let mut parts = v.as_str().unwrap_or("").split('[');
    let mut out = String::from(parts.next().unwrap_or(""));
    for part in parts {
        if let Some((tag, tail)) = part.split_once(']') {
            if tag == "CR" || formatting(tag) {
                if tag == "CR" {
                    out.push(' ');
                }
                out.push_str(tail);
                continue;
            }
        }
        out.push('[');
        out.push_str(part);
    }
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

#[derive(Default, PartialEq)]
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
}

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
        }
    }

    pub fn sync(&mut self, props: &Value) {
        self.start = Instant::now();
        self.offset = seconds(&props["time"]);
        self.total = seconds(&props["totaltime"]);
        self.percent = props["percentage"].as_f64().unwrap_or(0.).clamp(0., 100.);
        self.speed = props["speed"].as_i64().unwrap_or(0).clamp(-64, 64) as i32;
        self.live = props["live"].as_bool().unwrap_or(false);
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
    pub gui: Gui,
    pub player: Option<Playback>,
    pub input: Option<Input>,
    // The open Kodi input was already offered. Esc must not bring it back.
    pub offered: bool,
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
            "[B][I]Ľad[/I][/B][CR][COLOR red]žltý[/COLOR][TABS 2][LIGHT] kôň[/LIGHT] [AD] [1080p]"
        );
        assert_eq!(label(&v), "Ľad žltý kôň [AD] [1080p]");
        assert_eq!(
            label(&json!(
                "[UPPERCASE]Aa[/UPPERCASE][LOWERCASE]Č[/LOWERCASE][CAPITALIZE]ď[/CAPITALIZE]"
            )),
            "AaČď"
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
    fn episode_music_channel_and_missing_metadata() {
        let ep =
            Media::from(&json!({"showtitle":"Tajomstvo","title":"Kľúč","season":1,"episode":5}));
        assert_eq!(ep.title, "Tajomstvo");
        assert_eq!(ep.detail, "S01E05  Kľúč");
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
        for (title, detail) in [("", ""), ("Rádio", ""), ("Ľudové piesne", "Ľudové piesne")] {
            let m = Media::from(
                &json!({"type":"channel","channel":"Rádio","label":"Other","title":title}),
            );
            assert_eq!(m.title, "Rádio");
            assert_eq!(m.detail, detail);
        }
    }
    #[test]
    fn both_password_types_are_masked() {
        for kind in ["password", "numericpassword", "keyboard"] {
            let field = Input::from(&json!({"type":kind,"title":"Field","value":"šč"}));
            assert_eq!(field.field.is_masked(), kind != "keyboard");
            assert_eq!(field.field.text(), "šč");
            assert_eq!(field.title, "Field");
        }
    }
}
