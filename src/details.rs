//! What plays, on Zero's own screen: people, plot, lyrics and the streams.
use crate::{
    protocol::{rpc, Call, KeyAction, Kind},
    settings::Panel,
    state::{label, plain, Media, Playback},
    ui::{beside_preview, line},
    Remote,
};
use gh0st_app::gfx::{widgets::scrollbar, Rect, Theme};
use gh0st_app::prelude::*;
use serde_json::{json, Value};

/// The keys that keep their meaning while the details are open.
pub const KEYS: [KeyAction; 9] = [
    KeyAction::Fanart,
    KeyAction::Info,
    KeyAction::Play,
    KeyAction::Stop,
    KeyAction::Rewind,
    KeyAction::Forward,
    KeyAction::Quieter,
    KeyAction::Louder,
    KeyAction::Mute,
];

// A plot or lyrics longer than this are a mistake in the file.
const PROSE: usize = 20_000;
const CAST: usize = 200;

pub fn item(player: u8, kind: Kind) -> Value {
    let properties = match kind {
        Kind::Video => json!([
            "year",
            "genre",
            "runtime",
            "rating",
            "director",
            "cast",
            "plot",
            "plotoutline"
        ]),
        Kind::Audio => json!(["year", "genre", "duration", "album", "track", "lyrics"]),
    };
    rpc(
        "Player.GetItem",
        json!({"playerid":player,"properties":properties}),
    )
}

/// The streams, and what Kodi knows of a TV programme only here.
pub fn labels(kind: Kind) -> Value {
    let labels = match kind {
        Kind::Video => json!([
            "VideoPlayer.VideoResolution",
            "VideoPlayer.VideoCodec",
            "VideoPlayer.HdrType",
            "VideoPlayer.AudioCodec",
            "VideoPlayer.AudioChannels",
            "VideoPlayer.StartTime",
            "VideoPlayer.EndTime",
            "VideoPlayer.Genre",
            "VideoPlayer.Year",
            "VideoPlayer.Director",
            "VideoPlayer.Cast",
            "VideoPlayer.Plot"
        ]),
        Kind::Audio => json!([
            "MusicPlayer.Codec",
            "MusicPlayer.Channels",
            "MusicPlayer.SampleRate",
            "MusicPlayer.BitRate",
            "MusicPlayer.Album",
            "MusicPlayer.Genre",
            "MusicPlayer.Year",
            "MusicPlayer.Lyrics"
        ]),
    };
    rpc("XBMC.GetInfoLabels", json!({"labels":labels}))
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Page {
    #[default]
    Overview,
    Cast,
    Text,
}

#[derive(Debug, Default, PartialEq)]
struct Facts {
    title: String,
    detail: String,
    about: String,
    rating: String,
    people: Vec<String>,
    streams: String,
    cast: Vec<(String, String)>,
    text: Vec<String>,
}

fn names(list: &Value, fallback: &Value) -> Vec<String> {
    let mut all: Vec<_> = match list.as_array() {
        Some(list) if !list.is_empty() => list.iter().map(label).collect(),
        _ => split(fallback),
    };
    all.retain(|s| !s.is_empty());
    all
}

/// An info label joins several names into one text.
fn split(v: &Value) -> Vec<String> {
    let text = v.as_str().unwrap_or("");
    let by = if text.contains('\n') { "\n" } else { " / " };
    text.split(by).map(|s| label(&s.into())).collect()
}

fn channels(v: &Value) -> &'static str {
    match v.as_str().unwrap_or("") {
        "1" => "mono",
        "2" => "stereo",
        "3" => "2.1",
        "6" => "5.1",
        "7" => "6.1",
        "8" => "7.1",
        _ => "",
    }
}

fn codec(v: &Value) -> String {
    let name = label(v);
    match name.to_ascii_lowercase().as_str() {
        "h264" | "avc1" => "H.264",
        "hevc" | "hvc1" | "hev1" => "HEVC",
        "mpeg2video" => "MPEG-2",
        "dca" | "dts" => "DTS",
        "dtshd_ma" => "DTS-HD MA",
        "dtshd_hra" => "DTS-HD HRA",
        "dtshd_ma_x" | "dtshd_ma_x_imax" => "DTS:X",
        "eac3" => "E-AC3",
        "eac3_ddp_atmos" => "E-AC3 Atmos",
        "truehd" => "TrueHD",
        "truehd_atmos" => "TrueHD Atmos",
        "aac_latm" => "AAC",
        "vorbis" => "Vorbis",
        "opus" => "Opus",
        other if other.starts_with("pcm") => "PCM",
        _ => return name.to_uppercase(),
    }
    .into()
}

fn hdr(v: &Value) -> String {
    match label(v).to_ascii_lowercase().as_str() {
        "dolbyvision" => "Dolby Vision".into(),
        "hdr10plus" => "HDR10+".into(),
        other => other.to_uppercase(),
    }
}

fn join(parts: impl IntoIterator<Item = String>, by: &str) -> String {
    let parts: Vec<_> = parts.into_iter().filter(|s| !s.is_empty()).collect();
    parts.join(by)
}

/// A positive number of `v`, with its unit.
fn unit(v: &Value, unit: &str) -> String {
    let n = label(v);
    if n.parse::<f64>().is_ok_and(|n| n > 0.) {
        format!("{n}{unit}")
    } else {
        String::new()
    }
}

fn streams(kind: Kind, v: &Value) -> String {
    let parts = match kind {
        Kind::Video => {
            let size = label(&v["VideoPlayer.VideoResolution"]);
            let size = if size.parse::<u32>().is_ok_and(|n| n > 0) {
                size + "p"
            } else {
                size.trim_start_matches('0').into()
            };
            let sound = join(
                [
                    codec(&v["VideoPlayer.AudioCodec"]),
                    channels(&v["VideoPlayer.AudioChannels"]).into(),
                ],
                " ",
            );
            vec![
                size,
                codec(&v["VideoPlayer.VideoCodec"]),
                hdr(&v["VideoPlayer.HdrType"]),
                sound,
            ]
        }
        Kind::Audio => vec![
            codec(&v["MusicPlayer.Codec"]),
            channels(&v["MusicPlayer.Channels"]).into(),
            unit(&v["MusicPlayer.SampleRate"], " kHz"),
            unit(&v["MusicPlayer.BitRate"], " kbit/s"),
        ],
    };
    join(parts, " · ")
}

/// Text in lines, as the add-on or the file has them.
pub(crate) fn prose(v: &Value) -> Vec<String> {
    let raw: String = v.as_str().unwrap_or("").chars().take(PROSE).collect();
    let mut lines: Vec<String> = Vec::new();
    for line in plain(&raw, '\n').lines() {
        let line: String = line
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        let line = line.trim();
        // One empty line between two paragraphs, none at the start.
        if !line.is_empty() || lines.last().is_some_and(|l| !l.is_empty()) {
            lines.push(line.into());
        }
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}

/// Lyrics without the times and the header of an LRC file.
fn sung(lines: Vec<String>) -> Vec<String> {
    let lines = lines.into_iter().filter_map(|line| {
        let mut rest = line.as_str();
        while let Some((tag, tail)) = rest.strip_prefix('[').and_then(|s| s.split_once(']')) {
            let Some((name, _)) = tag.split_once(':') else {
                break;
            };
            if !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit()) {
                rest = tail.trim_start();
            } else if matches!(
                name,
                "ar" | "al" | "ti" | "au" | "by" | "re" | "ve" | "offset" | "length"
            ) {
                return None;
            } else {
                break;
            }
        }
        Some(rest.to_owned())
    });
    prose(&lines.collect::<Vec<_>>().join("\n").into())
}

fn first(sources: [&Value; 3]) -> Vec<String> {
    let mut texts = sources.into_iter().map(prose);
    texts.find(|t| !t.is_empty()).unwrap_or_default()
}

impl Facts {
    fn from(playing: &Playing, item: &Value, labels: &Value) -> Self {
        let Media { title, detail } = playing.media.clone();
        let kind = playing.kind;
        let (seconds, prefix) = match kind {
            Kind::Video => (&item["runtime"], "VideoPlayer"),
            Kind::Audio => (&item["duration"], "MusicPlayer"),
        };
        let told = |name: &str| &labels[format!("{prefix}.{name}")];
        let year = item["year"]
            .as_u64()
            .filter(|y| *y > 0)
            .map(|y| y.to_string())
            .or_else(|| Some(label(told("Year"))).filter(|y| y.parse::<u32>().is_ok_and(|y| y > 0)))
            .unwrap_or_default();
        let genre = names(&item["genre"], told("Genre")).join(", ");
        let length = match seconds.as_u64().unwrap_or(0) {
            // A song has its time on the remote.
            _ if kind == Kind::Audio || playing.channel => String::new(),
            0 => String::new(),
            s => format!("{} min", s.div_ceil(60)),
        };
        let mut facts = Self {
            title: if title.is_empty() {
                "Unknown title".into()
            } else {
                title
            },
            detail,
            streams: streams(kind, labels),
            ..Self::default()
        };
        if kind == Kind::Audio {
            let album = match label(&item["album"]) {
                name if name.is_empty() => label(told("Album")),
                name => name,
            };
            let track = item["track"].as_u64().filter(|n| *n > 0);
            facts.about = join([year, genre], " · ");
            if !album.is_empty() {
                facts.people.push(format!("Album: {album}"));
                if let Some(n) = track {
                    facts.people.push(format!("Track {n}"));
                }
            }
            facts.text = sung(first([&item["lyrics"], told("Lyrics"), &Value::Null]));
            return facts;
        }
        let mut times = String::new();
        if playing.channel {
            let (from, to) = (label(told("StartTime")), label(told("EndTime")));
            if !from.is_empty() && !to.is_empty() {
                times = format!("{from} to {to}");
            }
        }
        // As on a poster. A series has the year among the rest.
        if facts.detail.is_empty() && !year.is_empty() && !facts.title.contains(&year) {
            facts.title = format!("{} ({year})", facts.title);
            facts.about = genre;
        } else {
            facts.about = join([times, year, genre], " · ");
        }
        let rating = item["rating"].as_f64().unwrap_or(0.);
        let rating = if (0.05..=10.).contains(&rating) {
            format!("Rating {rating:.1}/10")
        } else {
            String::new()
        };
        facts.rating = join([rating, length], " · ");
        let director = names(&item["director"], told("Director")).join(", ");
        if !director.is_empty() {
            facts.people.push(format!("Director: {director}"));
        }
        facts.cast = match item["cast"].as_array() {
            Some(all) if !all.is_empty() => all
                .iter()
                .map(|p| (label(&p["name"]), label(&p["role"])))
                .collect(),
            _ => split(told("Cast"))
                .into_iter()
                .map(|name| (name, String::new()))
                .collect(),
        };
        facts.cast.retain(|(name, _)| !name.is_empty());
        facts.cast.truncate(CAST);
        if !facts.cast.is_empty() {
            let stars: Vec<_> = facts.cast.iter().take(4).map(|p| p.0.as_str()).collect();
            facts.people.push(stars.join(", "));
        }
        facts.text = first([&item["plot"], &item["plotoutline"], told("Plot")]);
        facts
    }
}

/// The item that the details belong to.
#[derive(Clone, PartialEq)]
struct Playing {
    id: u8,
    kind: Kind,
    channel: bool,
    media: Media,
    sources: Vec<String>,
}

impl Playing {
    fn from(p: &Playback) -> Option<Self> {
        Some(Self {
            id: p.id,
            kind: p.kind?,
            channel: p.channel,
            media: p.media.clone(),
            sources: p.sources.clone(),
        })
    }
}

pub struct Details {
    playing: Playing,
    // None until Kodi answers.
    item: Option<Value>,
    labels: Value,
    facts: Facts,
    page: Page,
    lines: Vec<String>,
    first: usize,
}

/// Puts the rest into the last line, which is then drawn shortened.
fn at_most(max: usize, mut lines: Vec<String>) -> Vec<String> {
    if lines.len() > max {
        let rest = lines.split_off(max - 1).join(" ");
        lines.push(rest);
    }
    lines
}

pub(crate) fn column(t: &Theme) -> Rect {
    let area = Bars::top().content(t);
    Rect::new(
        area.x + t.m.margin,
        area.y + t.m.gap,
        area.w - 2 * t.m.margin - t.m.scrollbar_w,
        area.h - 2 * t.m.gap,
    )
}

fn rows(t: &Theme) -> usize {
    (column(t).h / t.m.text_h).max(1) as usize
}

impl Details {
    pub fn kind(&self) -> Kind {
        self.playing.kind
    }

    /// Takes a reply. True when the screen changes.
    pub fn fill(&mut self, call: Call, v: &Value, t: &Theme) -> bool {
        match call {
            Call::Details => self.item = Some(v["item"].clone()),
            _ => self.labels = v.clone(),
        }
        let Some(item) = &self.item else {
            return false;
        };
        let facts = Facts::from(&self.playing, item, &self.labels);
        if facts == self.facts {
            return call == Call::Details;
        }
        if facts.text != self.facts.text {
            let (font, width) = (t.f.body, column(t).w);
            self.lines = facts
                .text
                .iter()
                .flat_map(|line| match line.as_str() {
                    "" => vec![String::new()],
                    line => font.wrap(line, width),
                })
                .flat_map(|line| match line.as_str() {
                    "" => vec![line],
                    _ => font.wrap_chars(&line, width),
                })
                .collect();
        }
        self.facts = facts;
        if self.len() == 0 {
            self.page = Page::Overview;
        }
        self.first = self.first.min(self.len().saturating_sub(rows(t)));
        true
    }

    fn len(&self) -> usize {
        match self.page {
            Page::Overview => 0,
            Page::Cast => self.facts.cast.len(),
            Page::Text => self.lines.len(),
        }
    }

    fn key(&mut self, key: Key, t: &Theme) {
        if self.page == Page::Overview {
            self.page = match key {
                Key::Up | Key::Down if !self.facts.cast.is_empty() => Page::Cast,
                Key::Enter if !self.lines.is_empty() => Page::Text,
                _ => return,
            };
            self.first = 0;
            return;
        }
        let n = rows(t);
        let end = self.len().saturating_sub(n);
        self.first = match key {
            Key::Up => self.first.saturating_sub(1),
            Key::Down => (self.first + 1).min(end),
            Key::Left => self.first.saturating_sub(n),
            Key::Right => (self.first + n).min(end),
            _ => self.first,
        };
    }

    /// Leaves a page for the overview. False on the overview itself.
    fn back(&mut self) -> bool {
        std::mem::take(&mut self.page) != Page::Overview
    }

    fn overview(&self, ui: &mut Ui) {
        let t = *ui.theme();
        let facts = &self.facts;
        let (_, w) = ui.column();
        let end = ui.area().bottom();
        for text in at_most(2, t.f.title.wrap(&facts.title, w)) {
            line(ui, t.f.title, t.m.head_h, t.c.fg, &text);
        }
        let h = t.m.note_h;
        let foot = if facts.streams.is_empty() { 0 } else { h };
        let put = |ui: &mut Ui, text: &str, max: usize, color| {
            let lines = at_most(max, t.f.small.wrap(text, w));
            for text in lines.iter().filter(|l| !l.is_empty()) {
                if ui.rest().y + h + foot <= end {
                    line(ui, t.f.small, h, color, text);
                }
            }
        };
        put(ui, &facts.detail, 1, t.c.fg);
        put(ui, &facts.about, 2, t.c.muted);
        put(ui, &facts.rating, 1, t.c.accent);
        for text in &facts.people {
            put(ui, text, 2, t.c.fg);
        }
        line(ui, t.f.small, h, t.c.accent, &facts.streams);
    }

    fn page(&self, ui: &mut Ui) {
        let t = *ui.theme();
        let (track, n, h) = (column(&t), rows(&t), t.m.text_h);
        let font = t.f.body;
        let c = ui.canvas();
        for i in 0..n.min(self.len() - self.first) {
            let y = track.y + i as i32 * h + (h + font.cap()) / 2;
            let index = self.first + i;
            if self.page == Page::Text {
                font.draw(c, track.x, y, &self.lines[index], t.c.fg);
                continue;
            }
            let (name, role) = &self.facts.cast[index];
            // The role takes what the name leaves, and at least a third.
            let room = if role.is_empty() {
                track.w
            } else {
                track.w - (font.measure(role) + 12).min(track.w / 3)
            };
            font.draw_elided(c, track.x, y, name, room, t.c.fg);
            let x = track.x + font.measure(name).min(room) + 12;
            if !role.is_empty() {
                font.draw_elided(c, x, y, role, track.right() - x, t.c.muted);
            }
        }
        scrollbar(c, &t, track, self.first, n, self.len());
    }
}

impl Remote {
    /// Opens the details of what plays. False when nothing does.
    pub(crate) fn details(&mut self, cx: &mut Cx) -> bool {
        let playing = self.client.state.player.as_ref().and_then(Playing::from);
        let Some(playing) = playing.filter(|_| matches!(self.panel, Panel::Remote)) else {
            return false;
        };
        if self.load_details(playing, cx) {
            cx.reset_interaction();
            self.panel = Panel::Details;
        }
        true
    }

    fn load_details(&mut self, playing: Playing, cx: &mut Cx) -> bool {
        let sent = self.client.load_details(playing.id, playing.kind, cx);
        if sent {
            self.client.state.details = Some(Details {
                playing,
                item: None,
                labels: Value::Null,
                facts: Facts::default(),
                page: Page::Overview,
                lines: vec![],
                first: 0,
            });
            cx.redraw();
        }
        sent
    }

    /// Keeps the open details with what plays, also after a reconnect.
    pub(crate) fn follow_details(&mut self, cx: &mut Cx) {
        if !matches!(self.panel, Panel::Details) || !self.client.state.online {
            return;
        }
        let state = &mut self.client.state;
        let Some(playing) = state.player.as_ref().and_then(Playing::from) else {
            if state.details.take().is_some() {
                cx.redraw();
            }
            return;
        };
        // Between two items the address is unknown for a moment.
        if playing.sources.is_empty()
            && state
                .details
                .as_ref()
                .map_or(playing.media == Media::default(), |d| {
                    d.playing.media == playing.media
                })
        {
            return;
        }
        if state.details.as_ref().map(|d| &d.playing) != Some(&playing) {
            self.load_details(playing, cx);
        }
    }

    pub(crate) fn details_key(&mut self, key: Key, cx: &mut Cx) {
        if let Some(details) = &mut self.client.state.details {
            details.key(key, cx.theme());
            cx.redraw();
        }
    }

    pub(crate) fn details_back(&mut self) -> bool {
        self.client
            .state
            .details
            .as_mut()
            .is_some_and(Details::back)
    }

    pub(crate) fn details_bars(&self) -> Bars {
        let mut hints = vec![("Z", "back")];
        match self.client.state.details.as_ref() {
            Some(d) if d.page != Page::Overview => {
                hints.extend([("R X", "line"), ("D G", "page")]);
            }
            Some(d) => {
                if !d.facts.cast.is_empty() {
                    hints.push(("X", "cast"));
                }
                if !d.lines.is_empty() {
                    let lyrics = d.kind() == Kind::Audio;
                    hints.push(("F", if lyrics { "lyrics" } else { "plot" }));
                }
                hints.push(("I", "on TV"));
            }
            None => {}
        }
        Bars::top().no_menu().hints(hints)
    }

    pub(crate) fn draw_details(&self, ui: &mut Ui) {
        let state = &self.client.state;
        if !state.online {
            ui.heading("Offline");
            ui.note("Waiting for Kodi");
            return;
        }
        // Dimmed so that every colour of the text stays readable on it.
        if let Some(background) = self.background.image() {
            background.draw(ui.canvas());
        }
        match &state.details {
            None if state.player.is_none() => ui.heading("Nothing playing"),
            Some(d) if d.item.is_some() && d.page == Page::Overview => {
                beside_preview(self, ui, 0, |ui| d.overview(ui))
            }
            Some(d) if d.item.is_some() => d.page(ui),
            _ => ui.heading("Loading…"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(kind: Kind, media: Value) -> Playing {
        Playing {
            id: 1,
            kind,
            channel: media["type"] == "channel",
            media: Media::from(&media),
            sources: vec![],
        }
    }

    #[test]
    fn streams_read_as_on_a_label() {
        for (v, want) in [
            (["1080", "hevc", "", "dca", "6"], "1080p · HEVC · DTS 5.1"),
            (
                ["4K", "av1", "dolbyvision", "truehd_atmos", "8"],
                "4K · AV1 · Dolby Vision · TrueHD Atmos 7.1",
            ),
            (["720", "h264", "", "aac", "2"], "720p · H.264 · AAC stereo"),
            (["0", "", "", "", "0"], ""),
        ] {
            let labels = json!({
                "VideoPlayer.VideoResolution":v[0],"VideoPlayer.VideoCodec":v[1],
                "VideoPlayer.HdrType":v[2],"VideoPlayer.AudioCodec":v[3],
                "VideoPlayer.AudioChannels":v[4]});
            assert_eq!(streams(Kind::Video, &labels), want);
        }
        let music = json!({"MusicPlayer.Codec":"flac","MusicPlayer.Channels":"2",
            "MusicPlayer.SampleRate":"44.1","MusicPlayer.BitRate":"0"});
        assert_eq!(streams(Kind::Audio, &music), "FLAC · stereo · 44.1 kHz");
        assert_eq!(streams(Kind::Audio, &Value::Null), "");
    }

    #[test]
    fn an_item_without_metadata_has_no_empty_lines() {
        let item = json!({"cast":[],"director":[],"genre":[],"plot":"","rating":0.0,
            "runtime":0,"year":0});
        let facts = Facts::from(&playing(Kind::Video, Value::Null), &item, &Value::Null);
        let want = Facts {
            title: "Unknown title".into(),
            ..Facts::default()
        };
        assert_eq!(facts, want);
        let played = playing(Kind::Audio, json!({"title":"Song"}));
        let facts = Facts::from(&played, &Value::Null, &Value::Null);
        assert_eq!((facts.title.as_str(), facts.people.len()), ("Song", 0));
    }

    #[test]
    fn labels_fill_in_what_a_programme_lacks() {
        let labels = json!({"VideoPlayer.Plot":"What happened","VideoPlayer.StartTime":"19:00",
            "VideoPlayer.EndTime":"19:30","VideoPlayer.Genre":"News",
            "VideoPlayer.Cast":"Ann\nBen"});
        let news = json!({"type":"channel","channel":"Channel 7","title":"News"});
        let facts = Facts::from(&playing(Kind::Video, news), &Value::Null, &labels);
        assert_eq!(facts.about, "19:00 to 19:30 · News");
        assert_eq!(facts.text, ["What happened"]);
        assert_eq!(facts.people, ["Ann, Ben"]);
    }

    #[test]
    fn prose_keeps_paragraphs_and_addresses() {
        let v = json!("\n[B]One[/B][CR][CR]\n\nsee https://example.invalid\r\n\ttwo\n\n");
        assert_eq!(prose(&v), ["One", "", "see https://example.invalid", "two"]);
        assert!(prose(&Value::Null).is_empty());
        assert!(prose(&json!("x".repeat(PROSE * 2)))[0].len() == PROSE);
    }

    #[test]
    fn long_text_ends_in_the_last_line() {
        let lines = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(at_most(2, lines("a b c d")), ["a", "b c d"]);
        assert_eq!(at_most(1, lines("a b")), ["a b"]);
        assert_eq!(at_most(2, lines("a b")), ["a", "b"]);
    }

    #[test]
    fn lyrics_lose_their_times_only() {
        let v = json!("[ar:Band]\n[00:12.30][01:02.10]Over the hill\n[Chorus]\n[Chorus: all]\nLa");
        assert_eq!(
            sung(prose(&v)),
            ["Over the hill", "[Chorus]", "[Chorus: all]", "La"]
        );
    }
}
