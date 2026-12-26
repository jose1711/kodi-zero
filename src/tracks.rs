//! Lists of what the current player offers: subtitles, audio, the queue.
use crate::{
    protocol::{rpc, Call, KeyAction},
    settings::Panel,
    state::{label, Playback},
    Remote,
};
use gh0st_app::{prelude::*, Tone};
use serde_json::{json, Value};

// Long addresses must fit into one reply of 1 MiB.
const PAGE: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Subtitles,
    Audio,
    Queue,
}

impl What {
    pub fn title(self) -> &'static str {
        match self {
            Self::Subtitles => "Subtitles",
            Self::Audio => "Audio track",
            Self::Queue => "Play queue",
        }
    }

    fn request(self, player: u8, start: usize) -> Value {
        let properties = match self {
            Self::Subtitles => json!(["subtitles", "currentsubtitle", "subtitleenabled"]),
            Self::Audio => json!(["audiostreams", "currentaudiostream"]),
            Self::Queue => {
                return rpc(
                    "Playlist.GetItems",
                    json!({"playlistid":player,"properties":["title","file"],"limits":{"start":start,"end":start + PAGE}}),
                )
            }
        };
        rpc(
            "Player.GetProperties",
            json!({"playerid":player,"properties":properties}),
        )
    }
}

pub struct Picker {
    pub what: What,
    player: u8,
    // Place of the first row in the queue.
    start: usize,
    // Labels and the requests they send. None until Kodi answers.
    rows: Option<Vec<(String, Value)>>,
    current: Option<usize>,
    list: List,
}

fn language(code: &str) -> String {
    match code {
        "" | "unk" | "und" | "mis" | "zxx" => "",
        "slo" | "slk" | "sk" => "Slovak",
        "cze" | "ces" | "cs" => "Czech",
        "eng" | "en" => "English",
        "ger" | "deu" | "de" => "German",
        "hun" | "hu" => "Hungarian",
        "pol" | "pl" => "Polish",
        "fre" | "fra" | "fr" => "French",
        "spa" | "es" => "Spanish",
        "ita" | "it" => "Italian",
        "rus" | "ru" => "Russian",
        "ukr" | "uk" => "Ukrainian",
        "jpn" | "ja" => "Japanese",
        _ => return code.to_uppercase(),
    }
    .into()
}

fn track(v: &Value, number: usize) -> String {
    let mut parts = vec![language(v["language"].as_str().unwrap_or(""))];
    let name = label(&v["name"]);
    let channels = match v["channels"].as_u64() {
        None | Some(0) => String::new(),
        Some(1) => "mono".into(),
        Some(2) => "stereo".into(),
        Some(6) => "5.1".into(),
        Some(8) => "7.1".into(),
        Some(n) => format!("{n} channels"),
    };
    let told = !channels.is_empty() && name.to_lowercase().contains(&channels);
    if name != parts[0] {
        parts.push(name);
    }
    if !told {
        parts.push(channels);
    }
    for (key, word) in [("isforced", "forced"), ("isimpaired", "impaired")] {
        if v[key] == true {
            parts.push(word.into());
        }
    }
    parts.retain(|p| !p.is_empty());
    if parts.is_empty() {
        format!("Track {number}")
    } else {
        parts.join(" · ")
    }
}

fn decode(text: &str) -> String {
    let b = text.as_bytes();
    let hex = |i: usize| (*b.get(i)? as char).to_digit(16);
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match (b[i], hex(i + 1), hex(i + 2)) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 2;
            }
            (c, ..) => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Kodi's label, unless it only repeats an address that may hold a token.
fn shown(v: &Value, file: &str) -> String {
    let raw = v.as_str().unwrap_or("");
    let private = file.starts_with("plugin://") || raw.contains(['?', '&', '=']);
    if private
        && file.contains("://")
        && (file.contains(raw) || decode(file).contains(&decode(raw)))
    {
        return String::new();
    }
    label(v)
}

impl Picker {
    pub fn fill(&mut self, v: &Value, player: Option<&Playback>, queued: &[(String, String)]) {
        let id = self.player;
        let mut rows = Vec::new();
        self.current = None;
        match self.what {
            What::Subtitles => {
                let all = v["subtitles"].as_array().map_or(&[][..], |a| a);
                let set = |to: Value| json!({"playerid":id,"subtitle":to,"enable":true});
                if !all.is_empty() {
                    rows.push((
                        "Off".into(),
                        rpc(
                            "Player.SetSubtitle",
                            json!({"playerid":id,"subtitle":"off"}),
                        ),
                    ));
                    self.current = Some(0);
                }
                for (n, s) in all.iter().enumerate() {
                    let index = s["index"].as_u64().unwrap_or(n as u64);
                    if v["subtitleenabled"] == true && v["currentsubtitle"]["index"] == index {
                        self.current = Some(rows.len());
                    }
                    rows.push((
                        track(s, n + 1),
                        rpc("Player.SetSubtitle", set(index.into())),
                    ));
                }
            }
            What::Audio => {
                let all = v["audiostreams"].as_array().map_or(&[][..], |a| a);
                for (n, s) in all.iter().enumerate() {
                    let index = s["index"].as_u64().unwrap_or(n as u64);
                    if v["currentaudiostream"]["index"] == index {
                        self.current = Some(n);
                    }
                    rows.push((
                        track(s, n + 1),
                        rpc(
                            "Player.SetAudioStream",
                            json!({"playerid":id,"stream":index}),
                        ),
                    ));
                }
            }
            What::Queue => {
                self.current = player
                    .filter(|p| p.id == id)
                    .and_then(|p| p.position?.checked_sub(self.start));
                for (n, item) in v["items"].as_array().into_iter().flatten().enumerate() {
                    // Kodi knows an add-on's title only once it has played.
                    // Until then its label is made from the address.
                    let file = item["file"].as_str().unwrap_or("");
                    let mut title = match queued.iter().rev().find(|(f, _)| f == file) {
                        Some((_, title)) => title.clone(),
                        None => label(&item["title"]),
                    };
                    if title.is_empty() {
                        title = shown(&item["label"], file);
                    }
                    if let Some(p) = player.filter(|_| title.is_empty() && self.current == Some(n))
                    {
                        title = p.media.title.clone();
                    }
                    if title.is_empty() {
                        title = "Untitled".into();
                    }
                    let place = self.start + n;
                    rows.push((
                        format!("{}  {title}", place + 1),
                        rpc(
                            "Player.Open",
                            json!({"item":{"playlistid":id,"position":place}}),
                        ),
                    ));
                }
            }
        }
        self.list.set_len(rows.len());
        self.list.select(self.current.unwrap_or(0));
        self.rows = Some(rows);
    }
}

impl Remote {
    pub(crate) fn pick(&mut self, what: What, cx: &mut Cx) {
        let Some(player) = self.client.state.player_id() else {
            cx.toast("Nothing playing");
            return;
        };
        // From a little before what plays now.
        let position = self.client.state.player.as_ref().and_then(|p| p.position);
        let start = position.unwrap_or(0).saturating_sub(20);
        if self
            .client
            .command(Call::Pick(what), what.request(player, start), cx)
        {
            self.client.state.picker = Some(Picker {
                what,
                player,
                start,
                rows: None,
                current: None,
                list: List::new(),
            });
            cx.reset_interaction();
            self.panel = Panel::Pick;
        }
    }

    pub(crate) fn pick_key(&mut self, key: Key, cx: &mut Cx) {
        let Some(picker) = &mut self.client.state.picker else {
            return;
        };
        let Some(rows) = &picker.rows else { return };
        let Some((_, request)) =
            crate::list_key(&mut picker.list, key).and_then(|i| rows.get(i).cloned())
        else {
            return;
        };
        let sent = match picker.what {
            // An add-on may take its time to find the stream.
            What::Queue => {
                self.history.settle();
                self.client.launch(Call::OpenFile, request, cx)
            }
            What::Subtitles => self
                .client
                .command(Call::Press(KeyAction::Subtitle), request, cx),
            What::Audio => self
                .client
                .command(Call::Press(KeyAction::Audio), request, cx),
        };
        if sent {
            self.close_panel(cx);
        }
    }

    pub(crate) fn draw_pick(&self, ui: &mut Ui) {
        let state = &self.client.state;
        let Some(picker) = state.picker.as_ref().filter(|_| state.online) else {
            ui.heading("Offline");
            ui.note("Go back and try again");
            return;
        };
        let Some(rows) = &picker.rows else {
            ui.heading("Loading…");
            return;
        };
        if rows.is_empty() {
            ui.heading(match picker.what {
                What::Subtitles => "No subtitles",
                What::Audio => "No audio tracks",
                What::Queue => "The queue is empty",
            });
            ui.note(match picker.what {
                What::Subtitles => "Menu 8 can search for some",
                What::Audio => "",
                What::Queue => "Press Q on a video or song to add it",
            });
            return;
        }
        let rows: Vec<_> = rows
            .iter()
            .enumerate()
            .map(|(i, (label, _))| Row::pick(label, picker.current == Some(i)))
            .collect();
        ui.list(&picker.list, &rows);
    }

    /// Plays the selected item of a list after everything already queued.
    pub(crate) fn enqueue(&mut self, cx: &mut Cx) {
        let state = &self.client.state;
        let (list, youtube) = match self.panel {
            Panel::Favourites => (Some(&state.favourites), false),
            Panel::Recent => (Some(&state.recent), false),
            Panel::Addons => (
                state.browser.visible(),
                state.browser.current().is_some_and(|l| l.youtube),
            ),
            _ => (None, false),
        };
        let entry = list.and_then(|l| l.selected());
        let Some((file, title)) = entry
            .filter(|e| !e.confirm(youtube))
            .and_then(|e| Some((e.path()?.to_owned(), e.title.clone())))
        else {
            cx.toast("Only a video or a song can be queued");
            return;
        };
        let Some(player) = &state.player else {
            cx.toast("Nothing playing. Press F to open it");
            return;
        };
        // Without a position Kodi would never get to what is added.
        if player.position.is_none() {
            cx.toast("Kodi has no queue for this. Press F to open");
            return;
        }
        let request = rpc(
            "Playlist.Add",
            json!({"playlistid":player.id,"item":{"file":file}}),
        );
        if self.client.command(Call::Queue, request, cx) {
            let queued = &mut self.client.state.queued;
            queued.push((file, title));
            if queued.len() > 200 {
                queued.remove(0);
            }
        }
    }
}

pub fn added(ok: bool, cx: &mut Cx) {
    if ok {
        cx.toast("Added. Shift+Q shows the queue");
    } else {
        cx.toast_tone(Tone::Warning, "Kodi cannot queue this item");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_labels_never_show_an_address() {
        for (label, file, want) in [
            (
                "play?id=5&token=abc",
                "plugin://demo/play?id=5&token=abc",
                "",
            ),
            ("play?t=a b", "plugin://demo/play?t=a%20b", ""),
            (
                "list.m3u8?key=1",
                "https://example.invalid/list.m3u8?key=1",
                "",
            ),
            ("Leto.mkv", "smb://nas/filmy/Leto.mkv", "Leto.mkv"),
            ("JOJ | [B]Film[/B]", "plugin://demo/?id=5", "JOJ | Film"),
            ("Čo? Áno & nie", "/media/7.mp4", "Čo? Áno & nie"),
        ] {
            assert_eq!(shown(&json!(label), file), want);
        }
    }

    #[test]
    fn track_labels_name_what_kodi_knows() {
        for (v, want) in [
            (
                json!({"language":"slo","name":"Slovenské"}),
                "Slovak · Slovenské",
            ),
            (
                json!({"language":"unk","name":"AAC ","channels":2}),
                "AAC · stereo",
            ),
            (
                json!({"language":"cze","name":"AC3 5.1","channels":6}),
                "Czech · AC3 5.1",
            ),
            (
                json!({"language":"eng","name":"English","channels":6}),
                "English · 5.1",
            ),
            (
                json!({"language":"swe","name":"","isforced":true}),
                "SWE · forced",
            ),
            (json!({"name":"https://example.invalid/a.srt"}), "Track 3"),
        ] {
            assert_eq!(track(&v, 3), want);
        }
    }
}
