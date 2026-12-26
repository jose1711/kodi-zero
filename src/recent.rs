//! What was opened from this app, newest first and kept per Kodi.
use crate::{
    config::Instance,
    favourites::{Catalogue, Entry},
    protocol::Call,
    settings::Panel,
    Remote,
};
use gh0st_app::Cx;
use serde_json::{json, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const LIMIT: usize = 20;

#[derive(Default)]
pub struct History {
    settings: PathBuf,
    kodis: Vec<(String, Vec<Entry>)>,
}

fn name(k: &Instance) -> String {
    format!("{}:{}", k.host, k.port)
}

impl History {
    /// Beside the settings, so that a full list never endangers them.
    pub fn load(settings: &Path) -> Self {
        let mut kodis = Vec::new();
        let file = File::open(settings.with_extension("recent.json"));
        let v: Value = file
            .ok()
            .and_then(|f| serde_json::from_reader(f.take(1 << 20)).ok())
            .unwrap_or_default();
        for (key, items) in v.as_object().into_iter().flatten() {
            let items = items.as_array().map_or(&[][..], |i| i);
            let items = items.iter().filter_map(Entry::restore).take(LIMIT);
            kodis.push((key.clone(), items.collect()));
        }
        Self {
            settings: settings.into(),
            kodis,
        }
    }

    pub fn of(&self, k: &Instance) -> &[Entry] {
        let key = name(k);
        self.kodis
            .iter()
            .find(|(k, _)| *k == key)
            .map_or(&[], |(_, items)| items)
    }

    fn add(&mut self, k: &Instance, entry: Entry) {
        let key = name(k);
        let i = self.kodis.iter().position(|(k, _)| *k == key);
        let i = i.unwrap_or_else(|| {
            self.kodis.push((key, Vec::new()));
            self.kodis.len() - 1
        });
        let items = &mut self.kodis[i].1;
        items.retain(|old| !old.same(&entry));
        items.insert(0, entry);
        items.truncate(LIMIT);
    }

    /// Forget every Kodi that is no longer set up.
    pub fn keep(&mut self, all: &[Instance]) {
        let before = self.kodis.len();
        self.kodis
            .retain(|(key, _)| all.iter().any(|k| name(k) == *key));
        if self.kodis.len() != before {
            let _ = self.save();
        }
    }

    fn save(&self) -> io::Result<()> {
        // No history without the settings it belongs to.
        if !self.settings.exists() {
            return Ok(());
        }
        let all: serde_json::Map<_, _> = self
            .kodis
            .iter()
            .map(|(key, items)| {
                let items: Vec<_> = items.iter().filter_map(Entry::store).collect();
                (key.clone(), json!(items))
            })
            .collect();
        let tmp = self.settings.with_extension("recent.tmp");
        // Add-on addresses can carry access tokens.
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(Value::from(all).to_string().as_bytes())?;
        f.sync_all()?;
        fs::rename(tmp, self.settings.with_extension("recent.json"))
    }
}

impl Remote {
    pub(crate) fn remember(&mut self, entry: &Entry) {
        let Some(k) = self.config.current() else {
            return;
        };
        // K must never repeat what asks first, such as signing out.
        if entry.confirm(false) {
            return;
        }
        // Folders and overlong addresses cannot be stored.
        if let Some(entry) = entry.store().as_ref().and_then(Entry::restore) {
            self.history.add(k, entry);
            // The list still works for this run if the disk is full.
            let _ = self.history.save();
        }
    }

    pub(crate) fn recent(&mut self, cx: &mut Cx) {
        cx.reset_interaction();
        let items = self
            .config
            .current()
            .map_or(&[][..], |k| self.history.of(k));
        self.client.state.recent = Catalogue::from_items(items.to_vec());
        self.panel = Panel::Recent;
    }

    pub(crate) fn reopen(&mut self, entry: &Entry, cx: &mut Cx) {
        if self.client.launch(Call::OpenFile, entry.request(), cx) {
            self.remember(entry);
            self.close_panel(cx);
            let title: String = entry.title.chars().take(40).collect();
            cx.toast(&format!("Opening {title}"));
        }
    }

    /// Like the last-channel button of a TV remote. Pressed again it comes
    /// back, because opening an entry moves it to the front.
    pub(crate) fn previous(&mut self, cx: &mut Cx) {
        let items = self
            .config
            .current()
            .map_or(&[][..], |k| self.history.of(k));
        let playing = self.client.state.player.is_some();
        match items.get(usize::from(playing)).cloned() {
            Some(entry) => self.reopen(&entry, cx),
            None => cx.toast("Nothing opened from here before"),
        }
    }
}
