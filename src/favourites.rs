use crate::{
    protocol::{rpc, Kind},
    state::label,
};
use gh0st_app::{Edit, Key, List, Search};
use serde_json::{json, Value};

fn fold(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter_map(|c| {
            Some(match c {
                'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
                'č' | 'ć' | 'ç' => 'c',
                'ď' | 'đ' => 'd',
                'é' | 'ě' | 'è' | 'ê' | 'ë' => 'e',
                'í' | 'ì' | 'î' | 'ï' => 'i',
                'ľ' | 'ĺ' | 'ł' => 'l',
                'ň' | 'ń' | 'ñ' => 'n',
                'ó' | 'ô' | 'ò' | 'ö' | 'ő' | 'õ' => 'o',
                'ŕ' | 'ř' => 'r',
                'š' | 'ś' => 's',
                'ť' => 't',
                'ú' | 'ů' | 'ü' | 'ù' | 'û' | 'ű' => 'u',
                'ý' | 'ÿ' => 'y',
                'ž' | 'ź' | 'ż' => 'z',
                '\u{300}'..='\u{36f}' => return None,
                _ => c,
            })
        })
        .collect()
}

// Never format a target for display, even on an RPC error.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    Channel { number: u32, sub: u32, id: u32 },
    Directory(String, Kind),
    File(String),
    Window(String, String),
    Method(String),
}

#[derive(Clone)]
pub struct Entry {
    pub title: String,
    pub thumbnail: String,
    pub programme: Option<Box<crate::programme::Programme>>,
    folded: String,
    target: Target,
}

impl Entry {
    fn parse(v: &Value) -> Option<Self> {
        let target = match v["type"].as_str()? {
            "media" => Target::File(v["path"].as_str().filter(|s| !s.is_empty())?.into()),
            "window" => Target::Window(
                v["window"].as_str().filter(|s| !s.is_empty())?.into(),
                v["windowparameter"].as_str().unwrap_or_default().into(),
            ),
            _ => return None,
        };
        Some(Self::new(label(&v["title"]), v, target))
    }

    fn new(mut title: String, v: &Value, target: Target) -> Self {
        if title.is_empty()
            || matches!(&target, Target::File(path) | Target::Directory(path, _) if path == &title)
        {
            title = "Untitled".into();
        }
        Self {
            folded: fold(&title),
            title,
            target,
            programme: None,
            thumbnail: v["thumbnail"].as_str().unwrap_or_default().into(),
        }
    }

    fn channel(v: &Value, kind: Kind) -> Option<Self> {
        let other = if kind == Kind::Audio { "tv" } else { "radio" };
        if v["hidden"] == true || v["channeltype"] == other || v["type"] == other {
            return None;
        }
        let number = u32::try_from(v["channelnumber"].as_u64()?).ok()?;
        let sub = u32::try_from(v["subchannelnumber"].as_u64().unwrap_or(0)).ok()?;
        let id = u32::try_from(v["channelid"].as_u64()?).ok()?;
        if number == 0 || id == 0 {
            return None;
        }
        let mut entry = Self::new(label(&v["label"]), v, Target::Channel { number, sub, id });
        let now = &v["broadcastnow"];
        entry.programme = crate::programme::Programme::parse(now).map(Box::new);
        if entry.programme.is_some() {
            if let Some(url) = now["thumbnail"].as_str().filter(|s| crate::art::usable(s)) {
                entry.thumbnail = url.into();
            }
        } else if !now.is_null() {
            entry.thumbnail.clear();
        }
        // Keep only the name in the folded search text.
        entry.title = if sub == 0 {
            format!("{number}  {}", entry.title)
        } else {
            format!("{number}.{sub}  {}", entry.title)
        };
        Some(entry)
    }

    pub fn method(name: &str) -> Self {
        Self::new(name.into(), &Value::Null, Target::Method(name.into()))
    }

    pub fn current(&self, now: i64) -> Option<&crate::programme::Programme> {
        self.programme.as_deref().filter(|p| p.current(now))
    }

    pub fn picture(&self, now: i64) -> Option<&String> {
        self.programme
            .as_ref()
            .is_none_or(|p| p.current(now))
            .then_some(&self.thumbnail)
    }

    pub fn addon(v: &Value) -> Option<Self> {
        let id = v["addonid"].as_str()?;
        let (prefix, name) = id.strip_prefix("plugin.")?.split_once('.')?;
        let kind = match prefix {
            "video" => Kind::Video,
            "audio" => Kind::Audio,
            _ => return None,
        };
        if name.is_empty()
            || v["enabled"] != true
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return None;
        }
        let mut name = label(&v["name"]);
        if name.is_empty() {
            name = id.into();
        }
        Some(Self::new(
            name,
            v,
            Target::Directory(format!("plugin://{id}/"), kind),
        ))
    }

    pub fn merge_addons(items: &mut Vec<Self>) {
        items.sort_by(|a, b| a.target.cmp(&b.target));
        items.dedup_by(|a, b| a.target == b.target);
        items.sort_by(|a, b| a.folded.cmp(&b.folded));
    }

    pub fn kind(&self) -> Kind {
        match self.target {
            Target::Directory(_, kind) => kind,
            _ => Kind::Video,
        }
    }

    pub fn file(v: &Value, kind: Kind) -> Option<Self> {
        let file = v["file"].as_str().filter(|s| !s.is_empty())?;
        let target = match v["filetype"].as_str()? {
            "directory" => Target::Directory(file.into(), kind),
            "file" => Target::File(file.into()),
            _ => return None,
        };
        // An add-on may copy the raw path to the label. Check before
        // truncating or stripping markup, including paths without a scheme.
        let title = if v["label"]
            .as_str()
            .is_some_and(|s| s == file || (file.contains('/') && s.contains(file)))
        {
            String::new()
        } else {
            label(&v["label"])
        };
        Some(Self::new(title, v, target))
    }

    /// A single playable item, as the history file keeps it.
    pub fn store(&self) -> Option<Value> {
        let mut v = match &self.target {
            // The picture belongs to a programme, not to the station.
            Target::Channel { number, sub, id } => {
                return Some(json!({"title":self.title,"channel":id,"number":number,"sub":sub}))
            }
            Target::File(path) if path.len() <= 4096 => json!({"title":self.title,"file":path}),
            _ => return None,
        };
        if self.thumbnail.len() <= 2048 {
            v["thumbnail"] = self.thumbnail.as_str().into();
        }
        Some(v)
    }

    pub fn restore(v: &Value) -> Option<Self> {
        let n = |key: &str| u32::try_from(v[key].as_u64()?).ok();
        let target = match v["file"].as_str() {
            Some(path) if !path.is_empty() => Target::File(path.into()),
            _ => Target::Channel {
                number: n("number")?,
                sub: n("sub")?,
                id: n("channel").filter(|id| *id > 0)?,
            },
        };
        Some(Self::new(label(&v["title"]), v, target))
    }

    pub fn same(&self, other: &Self) -> bool {
        self.target == other.target
    }

    /// Whether this is what plays. Also true when that cannot be told.
    pub fn plays(&self, p: &crate::state::Playback) -> bool {
        match &self.target {
            Target::Channel { id, .. } => match p.channel_id {
                Some(playing) => playing == u64::from(*id),
                None => p.sources.is_empty(),
            },
            Target::File(path) => {
                // An add-on's item may be known only by its final stream.
                let resolved = |s: &String| s.starts_with("http");
                !p.channel
                    && (p.sources.is_empty()
                        || p.sources.contains(path)
                        || path.starts_with("plugin://") && p.sources.iter().all(resolved))
            }
            _ => false,
        }
    }

    pub fn path(&self) -> Option<&str> {
        match &self.target {
            Target::File(path) => Some(path),
            _ => None,
        }
    }

    pub fn youtube(&self) -> bool {
        matches!(&self.target, Target::Directory(path, _) | Target::File(path) if path.starts_with("plugin://plugin.video.youtube/"))
    }

    pub fn confirm(&self, youtube: bool) -> bool {
        matches!(&self.target, Target::File(path) if (youtube || self.youtube()) && !path.starts_with("plugin://plugin.video.youtube/play/"))
    }

    fn bytes(&self) -> usize {
        let target = match &self.target {
            Target::Channel { .. } => 0,
            Target::File(path) | Target::Directory(path, _) => path.capacity(),
            Target::Window(a, b) => a.capacity() + b.capacity(),
            Target::Method(name) => name.capacity(),
        };
        target + self.title.capacity() + self.thumbnail.capacity() + self.folded.capacity()
    }

    pub fn folder(&self) -> bool {
        matches!(self.target, Target::Window(..) | Target::Directory(..))
    }

    pub fn request(&self) -> Value {
        match &self.target {
            Target::Channel { id, .. } => rpc("Player.Open", json!({"item":{"channelid":id}})),
            Target::Directory(path, kind) => directory(path, *kind),
            Target::File(path) => rpc("Player.Open", json!({"item":{"file":path}})),
            Target::Method(name) => rpc(name, json!({})),
            Target::Window(window, param) => {
                let mut args = json!({"window":window});
                if !param.is_empty() {
                    args["parameters"] = json!([param, "return"]);
                }
                rpc("GUI.ActivateWindow", args)
            }
        }
    }
}

pub fn directory(path: &str, kind: Kind) -> Value {
    rpc(
        "Files.GetDirectory",
        json!({"directory":path,"media":if kind == Kind::Audio {"music"} else {"video"},"properties":["thumbnail","duration"]}),
    )
}

#[derive(Default)]
pub struct Catalogue {
    items: Vec<Entry>,
    visible: Vec<usize>,
    // Only the add-on root narrows by kind. Everywhere else it stays None.
    kind: Option<Kind>,
    pub list: List,
    pub search: Search,
    pub loading: bool,
    pub failed: bool,
    navigated: bool,
}

// A list filter always edits at the end, even while the folder is loading.
pub(crate) fn edit_filter(search: &mut Search, key: Key) -> bool {
    match key {
        Key::Char(_) if search.query().len() >= 128 => false,
        Key::Char(_) | Key::Backspace | Key::Delete => search.key(key) == Some(Edit::Changed),
        _ => false,
    }
}

impl Catalogue {
    pub fn from_items(items: Vec<Entry>) -> Self {
        let mut result = Self {
            items,
            ..Default::default()
        };
        result.open();
        result
    }

    pub fn bytes(&self) -> usize {
        self.items.capacity() * std::mem::size_of::<Entry>()
            + self.items.len() * std::mem::size_of::<usize>()
            + self.items.iter().map(Entry::bytes).sum::<usize>()
    }

    pub fn open(&mut self) {
        let selected = self.visible.get(self.list.selected()).copied().unwrap_or(0);
        self.failed = false;
        self.navigated = false;
        self.search.start();
        self.filter();
        self.list.select(selected);
    }

    pub fn clear_filter(&mut self) {
        let keep = self.visible.get(self.list.selected()).copied();
        self.search.start();
        self.navigated = false;
        self.filter();
        self.follow(keep);
    }

    fn follow(&mut self, item: Option<usize>) {
        if let Some(row) = item.and_then(|id| self.visible.iter().position(|&i| i == id)) {
            self.list.select(row);
        }
    }

    pub fn update(&mut self, result: &Value) {
        self.loading = false;
        let Some(rows) = result["favourites"].as_array() else {
            self.failed = true;
            return;
        };
        self.failed = false;
        self.replace(rows.iter().filter_map(Entry::parse).collect());
    }

    pub fn update_channels(&mut self, kind: Kind, result: &Value) {
        self.loading = false;
        let Some(rows) = result["channels"].as_array() else {
            if result["limits"]["total"] == 0 {
                self.replace(Vec::new());
                self.failed = false;
            } else {
                // A failed refresh must not erase the still usable stations.
                self.failed = self.empty();
            }
            return;
        };
        self.failed = false;
        let mut items: Vec<_> = rows
            .iter()
            .filter_map(|v| Entry::channel(v, kind))
            .collect();
        // Numeric order puts the exact match before every longer prefix.
        items.sort_by(|a, b| a.target.cmp(&b.target));
        if !self.navigated && self.number_query() {
            self.items = items;
            self.filter();
        } else {
            self.replace(items);
        }
    }

    fn replace(&mut self, items: Vec<Entry>) {
        let pos = self.list.selected();
        let keep = self.selected().and_then(|old| {
            items
                .iter()
                .position(|i| i.target == old.target && i.title == old.title)
        });
        self.items = items;
        self.filter();
        let selected = keep
            .and_then(|id| self.visible.iter().position(|&i| i == id))
            .unwrap_or(pos);
        self.list
            .select(selected.min(self.visible.len().saturating_sub(1)));
    }

    pub fn apply_filter(&mut self, search: Search) {
        self.search = search;
        self.filter();
    }

    // Change what is shown, never what is loaded. Follow the selected item.
    pub fn set_kind(&mut self, kind: Option<Kind>) {
        let keep = self.visible.get(self.list.selected()).copied();
        self.kind = kind;
        self.filter();
        self.follow(keep);
    }

    pub fn kind_empty(&self) -> bool {
        !self.items.iter().any(|item| self.shows(item))
    }

    fn shows(&self, item: &Entry) -> bool {
        self.kind.is_none_or(|kind| item.kind() == kind)
    }

    fn number_query(&self) -> bool {
        let q = self.search.query();
        !q.is_empty() && q.bytes().all(|b| b.is_ascii_digit())
    }

    fn filter(&mut self) {
        let query = fold(self.search.query());
        let words: Vec<_> = query.split_whitespace().collect();
        let numeric = self.number_query();
        self.visible = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| self.shows(item))
            .filter(|(_, item)| {
                if numeric && matches!(item.target, Target::Channel { .. }) {
                    item.title.starts_with(&query)
                } else {
                    words.iter().all(|word| item.folded.contains(word))
                }
            })
            .map(|(i, _)| i)
            .collect();
        self.list.select(0);
        self.list.set_len(self.visible.len());
    }

    pub fn rows(&self) -> impl Iterator<Item = &Entry> {
        self.visible.iter().map(|&i| &self.items[i])
    }

    pub fn has_youtube(&self) -> bool {
        self.items.iter().any(Entry::youtube)
    }

    pub fn empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn selected(&self) -> Option<&Entry> {
        self.items.get(*self.visible.get(self.list.selected())?)
    }

    pub fn channel_key(&mut self, key: Key) -> bool {
        // Prefixes are suggestions. Never tune 120 for a missing 12
        // unless the user deliberately chose a row with an arrow.
        if key == Key::Enter && !self.navigated && self.number_query() {
            let query = self.search.query().parse::<u32>();
            let exact = self.selected().is_some_and(|entry| {
                matches!(entry.target, Target::Channel { number, .. } if query == Ok(number))
            });
            if !exact {
                self.visible.clear();
                self.list.set_len(0);
                return false;
            }
        }
        if matches!(key, Key::Left | Key::Right | Key::Up | Key::Down) && self.selected().is_some()
        {
            self.navigated = true;
        }
        self.key(key)
    }

    pub fn key(&mut self, key: Key) -> bool {
        if edit_filter(&mut self.search, key) {
            self.navigated = false;
            self.filter();
        }
        crate::list_key(&mut self.list, key).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_folds_words_and_keeps_distinct_targets_on_refresh() {
        let mut f = Catalogue::default();
        let data = json!({"favourites":[
            {"type":"media","title":"  [B][COLOR=lime][I]Crème[/I][/COLOR] [LIGHT]brûlée[/LIGHT][/B] [AD]","path":"plugin://a"},
            {"type":"media","title":"Crème brûlée [AD]","path":"plugin://b"},
            {"type":"window","title":"Other","window":"videos"}
        ]});
        f.open();
        f.update(&data);
        for c in "brulee creME".chars() {
            f.key(Key::Char(c));
        }
        assert_eq!(f.rows().count(), 2);
        assert_eq!(f.selected().unwrap().title, "Crème brûlée [AD]");
        f.key(Key::Down);
        let mut changed = data.clone();
        changed["favourites"].as_array_mut().unwrap().reverse();
        f.update(&changed);
        assert_eq!(
            f.selected().unwrap().request()["params"]["item"]["file"],
            "plugin://b"
        );
        assert_eq!(
            fold("ČĎĽŇŘŠŤŽ Crème BRÛLÉE a\u{301}"),
            "cdlnrstz creme brulee a"
        );
    }

    #[test]
    fn exact_channel_replaces_cached_prefix_and_subchannels_sort_numerically() {
        let mut list = Catalogue::default();
        list.open();
        list.update_channels(
            Kind::Video,
            &json!({"channels":[
                {"channelnumber":240,"channelid":6,"label":"Later"}
            ]}),
        );
        for c in "24".chars() {
            list.channel_key(Key::Char(c));
        }
        let fresh = json!({"channels":[
            {"channelnumber":240,"channelid":6,"label":"Later"},
            {"channelnumber":24,"subchannelnumber":10,"channelid":33,"label":"Regional"},
            {"channelnumber":24,"subchannelnumber":2,"channelid":99,"label":"Local"},
            {"channelnumber":24,"channelid":65,"label":"Café TV"}
        ]});
        list.update_channels(Kind::Video, &fresh);
        assert_eq!(list.selected().unwrap().title, "24  Café TV");
        list.channel_key(Key::Down);
        list.update_channels(Kind::Video, &fresh);
        assert_eq!(list.selected().unwrap().title, "24.2  Local");
        assert_eq!(
            list.selected().unwrap().request()["params"]["item"]["channelid"],
            99
        );
    }

    #[test]
    fn malformed_entries_and_credentials_are_not_labels() {
        let mut f = Catalogue::default();
        f.update(
            &json!({"favourites":[null,{"type":"media","title":"No file"},
            {"type":"media","title":"[B][/B]","path":"https://user:secret@example.invalid/v"},
            {"type":"window","title":"plugin://secret","window":"videos","windowparameter":""}]}),
        );
        assert_eq!(f.rows().count(), 2);
        assert!(f.rows().all(|i| i.title == "Untitled"));
        assert_eq!(
            f.rows().last().unwrap().request()["params"],
            json!({"window":"videos"})
        );
    }
}
