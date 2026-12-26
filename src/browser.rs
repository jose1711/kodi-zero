use crate::{
    art::encode,
    favourites::{directory, edit_filter, Catalogue, Entry},
    protocol::{Call, Kind},
    settings::Panel,
    Remote,
};
use gh0st_app::prelude::*;
use serde_json::Value;

const MAX_LEVELS: usize = 12;
const MAX_BYTES: usize = 4 * 1024 * 1024;
const SEARCH: u32 = 201;
const CONFIRM: u32 = 202;
const MISSING: &str = "Install or enable YouTube in Kodi";
const DEEP: &str = "Folder limit reached. Go back first";

pub struct Level {
    pub title: String,
    pub list: Catalogue,
    pub youtube: bool,
}

// A pending folder is separate from the stack. Only a successful reply
// commits a level, so cancellation never has to reconstruct its parent.
pub enum Load {
    Root {
        query: Option<String>,
        first: Option<Vec<Entry>>,
    },
    Folder {
        title: String,
        youtube: bool,
        kind: Kind,
    },
}

#[derive(Default)]
pub struct Browser {
    stack: Vec<Level>,
    pub loading: Option<Load>,
    pub error: Option<&'static str>,
    pub phase: u8,
    pub filter: Search,
    // Lasts for the run, including across folders and reloads of the root.
    pub kind: Option<Kind>,
}

impl Browser {
    pub fn current(&self) -> Option<&Level> {
        self.stack.last()
    }

    pub fn at_root(&self) -> bool {
        self.stack.len() == 1
    }

    pub fn visible(&self) -> Option<&Catalogue> {
        if self.loading.is_some() || self.error.is_some() {
            return None;
        }
        self.current().map(|l| &l.list)
    }

    /// What the root shows and where Tab leads. None wherever Tab is idle.
    pub fn tab(&self) -> Option<(&'static str, &'static str)> {
        let root = match &self.loading {
            Some(Load::Root { query, .. }) => query.is_none(),
            Some(Load::Folder { .. }) => false,
            None => self.error.is_none() && self.at_root(),
        };
        root.then_some(match self.kind {
            None => ("All add-ons", "Tab to Music"),
            Some(Kind::Audio) => ("Music add-ons", "Tab to Video"),
            Some(Kind::Video) => ("Video add-ons", "Tab to All"),
        })
    }

    pub fn clear_filter(&mut self) {
        if self.loading.is_some() {
            self.filter.start();
        } else if let Some(level) = self.stack.last_mut() {
            level.list.clear_filter();
        }
    }

    fn next_kind(&mut self) {
        self.kind = match self.kind {
            None => Some(Kind::Audio),
            Some(Kind::Audio) => Some(Kind::Video),
            Some(Kind::Video) => None,
        };
        // While the root loads, its reply applies the kind.
        if let (None, [root]) = (&self.loading, self.stack.as_mut_slice()) {
            root.list.set_kind(self.kind);
        }
    }

    pub fn title(&self) -> &str {
        match &self.loading {
            Some(Load::Folder { title, .. }) => title,
            _ => self.current().map_or("Add-ons", |level| &level.title),
        }
    }

    pub fn fail(&mut self, message: &'static str) {
        self.loading = None;
        self.filter.cancel();
        self.error = Some(message);
    }

    fn start(&mut self, load: Load) {
        if !self.filter.active() {
            self.filter.start();
        }
        self.error = None;
        self.phase = 0;
        self.loading = Some(load);
    }

    fn query(&mut self, text: &str) -> Option<Value> {
        if !self.stack.first()?.list.has_youtube() {
            self.fail(MISSING);
            return None;
        }
        self.start(Load::Folder {
            title: "YouTube results".into(),
            youtube: true,
            kind: Kind::Video,
        });
        Some(directory(
            &format!(
                "plugin://plugin.video.youtube/kodion/search/query/?q={}",
                encode(text)
            ),
            Kind::Video,
        ))
    }

    // Replies may arrive in either order. Keep the first successful list
    // inside the pending load so that Esc also discards partial results.
    pub fn first_addons(&mut self, v: &Value) {
        if let Some(Load::Root { first, .. }) = &mut self.loading {
            *first = v["addons"]
                .as_array()
                .map(|rows| rows.iter().filter_map(Entry::addon).collect());
        }
    }

    // Only the initial add-on lookup for a confirmed Q search can lead
    // directly to a second request.
    pub fn reply(&mut self, v: &Value) -> Option<Value> {
        let load = self.loading.take()?;
        let root = matches!(load, Load::Root { .. });
        let (title, youtube, items, query) = match load {
            Load::Root { query, first } => {
                let rows = v["addons"].as_array();
                if first.is_none() && rows.is_none() {
                    self.fail("Cannot load add-ons");
                    return None;
                }
                let mut items = first.unwrap_or_default();
                if let Some(rows) = rows {
                    items.extend(rows.iter().filter_map(Entry::addon));
                }
                Entry::merge_addons(&mut items);
                ("Add-ons".into(), false, items, query)
            }
            Load::Folder {
                title,
                youtube,
                kind,
            } => {
                let Some(rows) = v["files"].as_array() else {
                    self.fail("Cannot open folder. Check add-on");
                    return None;
                };
                (
                    title,
                    youtube,
                    rows.iter().filter_map(|v| Entry::file(v, kind)).collect(),
                    None,
                )
            }
        };
        let mut list = Catalogue::from_items(items);
        if query.is_none() {
            list.apply_filter(std::mem::take(&mut self.filter));
        }
        if root {
            list.set_kind(self.kind);
        }
        let used: usize = self.stack.iter().map(|level| level.list.bytes()).sum();
        if used + list.bytes() > MAX_BYTES {
            self.fail("List too large. Go back first");
            return None;
        }
        self.stack.push(Level {
            title,
            list,
            youtube,
        });
        // A quick search first checks Addons. Keep typing for its results.
        query.and_then(|q| self.query(&q))
    }
}

fn search_dialog() -> Dialog {
    Dialog::text("Search YouTube", "Search terms").yes("search")
}

impl Remote {
    pub(crate) fn addons(&mut self, query: Option<String>, cx: &mut Cx) {
        let browser = &mut self.client.state.browser;
        if browser.loading.is_some() {
            return;
        }
        cx.reset_interaction();
        self.panel = Panel::Addons;
        if browser.current().is_none() {
            browser.start(Load::Root { query, first: None });
            self.client.load_addons(cx);
        } else if let Some(q) = query {
            // Each search adds a level. Start again from the root rather than
            // refuse a search because of the ones before it.
            if browser.stack.len() >= MAX_LEVELS {
                browser.stack.truncate(1);
            }
            if let Some(req) = browser.query(&q) {
                self.client.load_folder(req, cx);
            }
        }
    }

    pub(crate) fn youtube(&self, cx: &mut Cx) {
        cx.ask(SEARCH, search_dialog());
    }

    pub(crate) fn browser_answer(&mut self, id: u32, answer: Answer, cx: &mut Cx) {
        let Answer::Yes(text) = answer else { return };
        match id {
            SEARCH if matches!(self.panel, Panel::Remote) => {
                let q = text.trim();
                if q.is_empty() {
                    cx.ask(
                        SEARCH,
                        search_dialog().value(&text).error("Enter a search term"),
                    );
                } else {
                    self.addons(Some(q.into()), cx);
                }
            }
            CONFIRM if matches!(self.panel, Panel::Addons) => self.open_entry(true, cx),
            _ => {}
        }
        self.update_art(cx);
    }

    pub(crate) fn browser_key(&mut self, key: Key, cx: &mut Cx) {
        let state = &mut self.client.state;
        if let Some(input) = &mut state.input {
            if crate::edit(&mut input.field, key) {
                self.client.submit(cx);
            }
        } else if key == Key::Tab {
            if state.browser.tab().is_some() {
                cx.reset_interaction();
                state.browser.next_kind();
            }
        } else if state.browser.loading.is_some() {
            edit_filter(&mut state.browser.filter, key);
        } else if state.browser.error.is_none()
            && state
                .browser
                .stack
                .last_mut()
                .is_some_and(|level| level.list.key(key))
        {
            self.open_entry(false, cx);
        }
    }

    fn open_entry(&mut self, confirmed: bool, cx: &mut Cx) {
        let browser = &mut self.client.state.browser;
        let Some(level) = browser.current() else {
            return;
        };
        let Some(entry) = level.list.selected() else {
            return;
        };
        if !confirmed && entry.confirm(level.youtube) {
            cx.ask(
                CONFIRM,
                Dialog::confirm("Run YouTube action?", &entry.title)
                    .yes("run")
                    .danger(),
            );
        } else if entry.folder() {
            if browser.stack.len() >= MAX_LEVELS {
                browser.fail(DEEP);
                return;
            }
            let request = entry.request();
            cx.reset_interaction();
            browser.start(Load::Folder {
                title: entry.title.clone(),
                youtube: level.youtube || entry.youtube(),
                kind: entry.kind(),
            });
            self.client.load_folder(request, cx);
        } else {
            // Never offer again what had to be confirmed.
            let keep = (!entry.confirm(level.youtube)).then(|| entry.clone());
            let request = entry.request();
            if self.client.launch(Call::OpenFile, request, cx) {
                if let Some(entry) = keep {
                    self.remember(&entry);
                }
                self.close_panel(cx);
                cx.toast("Opening in Kodi…");
            }
        }
    }

    pub(crate) fn browser_back(&mut self, cx: &mut Cx) {
        cx.reset_interaction();
        let state = &mut self.client.state;
        if state.browser.loading.is_some() || state.input.is_some() {
            self.client.cancel_folder(cx);
        } else if state.browser.error.take().is_none() {
            state.browser.stack.pop();
        }
        if self.client.state.browser.current().is_none() {
            self.panel = Panel::Remote;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn search_encodes_utf8_and_reserved_characters() {
        let mut b = Browser::default();
        b.start(Load::Root {
            query: Some("Žltá & +".into()),
            first: None,
        });
        let req = b
            .reply(&json!({"addons":[{"addonid":"plugin.video.youtube","enabled":true}]}))
            .unwrap();
        assert_eq!(
            req["params"]["directory"],
            "plugin://plugin.video.youtube/kodion/search/query/?q=%C5%BDlt%C3%A1%20%26%20%2B"
        );
    }

    #[test]
    fn memory_limit_leaves_loaded_parents_intact() {
        let mut b = Browser::default();
        let data = json!({"files":[{"filetype":"file","label":"Item","file":"x".repeat(900_000)}]});
        for _ in 0..5 {
            b.start(Load::Folder {
                title: "Folder".into(),
                youtube: false,
                kind: Kind::Video,
            });
            b.reply(&data);
        }
        assert_eq!(b.stack.len(), 4);
        assert!(b.error.is_some());
        assert_eq!(b.current().unwrap().list.selected().unwrap().title, "Item");
    }

    #[test]
    fn only_play_is_a_direct_youtube_file() {
        for (path, confirm) in [
            ("users/switch/", true),
            ("sign/out/", true),
            ("config/play/", true),
            ("play/?video_id=a", false),
        ] {
            let file = format!("plugin://plugin.video.youtube/{path}");
            let entry = Entry::file(
                &json!({"filetype":"file","file":file,"label":file}),
                Kind::Video,
            )
            .unwrap();
            assert_eq!(entry.confirm(false), confirm);
            assert_eq!(entry.title, "Untitled");
        }
    }
}
