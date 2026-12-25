use crate::{protocol::rpc, state::label};
use gh0st_app::{Action, Edit, Key, List, Search};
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
#[derive(PartialEq)]
enum Target {
    File(String),
    Window(String, String),
}

pub struct Favourite {
    pub title: String,
    pub thumbnail: String,
    folded: String,
    target: Target,
}

impl Favourite {
    fn parse(v: &Value) -> Option<Self> {
        let target = match v["type"].as_str()? {
            "media" => Target::File(v["path"].as_str().filter(|s| !s.is_empty())?.into()),
            "window" => Target::Window(
                v["window"].as_str().filter(|s| !s.is_empty())?.into(),
                v["windowparameter"].as_str().unwrap_or_default().into(),
            ),
            _ => return None,
        };
        let mut title = label(&v["title"]);
        if title.is_empty() || matches!(&target, Target::File(path) if path == &title) {
            title = "Untitled".into();
        }
        Some(Self {
            folded: fold(&title),
            title,
            target,
            thumbnail: v["thumbnail"].as_str().unwrap_or_default().into(),
        })
    }

    pub fn folder(&self) -> bool {
        matches!(self.target, Target::Window(..))
    }

    pub fn request(&self) -> Value {
        match &self.target {
            Target::File(path) => rpc("Player.Open", json!({"item":{"file":path}})),
            Target::Window(window, param) => {
                let mut args = json!({"window":window});
                if !param.is_empty() {
                    args["parameters"] = json!([param]);
                }
                rpc("GUI.ActivateWindow", args)
            }
        }
    }
}

#[derive(Default)]
pub struct Favourites {
    items: Vec<Favourite>,
    visible: Vec<usize>,
    pub list: List,
    pub search: Search,
    pub loading: bool,
    pub failed: bool,
}

impl Favourites {
    pub fn open(&mut self) {
        let selected = self.visible.get(self.list.selected()).copied().unwrap_or(0);
        self.failed = false;
        self.search.start();
        self.filter();
        self.list.select(selected);
    }

    pub fn update(&mut self, result: &Value) {
        self.loading = false;
        let Some(rows) = result["favourites"].as_array() else {
            self.failed = true;
            return;
        };
        self.failed = false;
        let items: Vec<_> = rows.iter().filter_map(Favourite::parse).collect();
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

    fn filter(&mut self) {
        let query = fold(self.search.query());
        let words: Vec<_> = query.split_whitespace().collect();
        self.visible = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| words.iter().all(|word| item.folded.contains(word)))
            .map(|(i, _)| i)
            .collect();
        self.list.select(0);
        self.list.set_len(self.visible.len());
    }

    pub fn rows(&self) -> impl Iterator<Item = &Favourite> {
        self.visible.iter().map(|&i| &self.items[i])
    }

    pub fn empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn selected(&self) -> Option<&Favourite> {
        self.items.get(*self.visible.get(self.list.selected())?)
    }

    pub fn key(&mut self, key: Key) -> bool {
        if matches!(key, Key::Char(_)) && self.search.query().len() >= 128 {
            return false;
        }
        if self.search.key(key) == Some(Edit::Changed) {
            self.filter();
        }
        matches!(self.list.key(key), Some(Action::Open(_)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn search_folds_words_and_keeps_distinct_targets_on_refresh() {
        let mut f = Favourites::default();
        let data = json!({"favourites":[
            {"type":"media","title":"  [B][COLOR=lime][I]Čierny[/I][/COLOR] [LIGHT]kôň[/LIGHT][/B] [AD]","path":"plugin://a"},
            {"type":"media","title":"Čierny kôň [AD]","path":"plugin://b"},
            {"type":"window","title":"Iné","window":"videos"}
        ]});
        f.open();
        f.update(&data);
        for c in "kon cierNY".chars() {
            f.key(Key::Char(c));
        }
        assert_eq!(f.rows().count(), 2);
        assert_eq!(f.selected().unwrap().title, "Čierny kôň [AD]");
        f.key(Key::Down);
        let mut changed = data.clone();
        changed["favourites"].as_array_mut().unwrap().reverse();
        f.update(&changed);
        assert_eq!(
            f.selected().unwrap().request()["params"]["item"]["file"],
            "plugin://b"
        );
        assert_eq!(fold("ŽLUŤOUČKÝ kôň a\u{301}"), "zlutoucky kon a");
    }

    #[test]
    fn malformed_entries_and_credentials_are_not_labels() {
        let mut f = Favourites::default();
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
