//! Rows of menu 8 that the user writes into a JSON file.
use crate::{
    protocol::{rpc, Call},
    Remote,
};
use gh0st_app::prelude::*;
use serde_json::{json, Value};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;

const LIMIT: usize = 50;
const FIRST: u32 = 2000;
const BUILTIN: usize = 990;
/// Ids of the chips under a modifier, four for each.
const CHIP: u32 = 1100;
pub const CONFIRM: u32 = 500;

#[derive(Clone, Debug, PartialEq)]
enum Run {
    /// A JSON-RPC method with its params.
    Rpc(String, Value),
    /// A Kodi built-in function, sent through EventServer.
    Builtin(String),
}

#[derive(Clone, Debug, PartialEq)]
struct Row {
    name: String,
    run: Run,
    confirm: bool,
    /// A place in the bottom line: the modifier and the key 4 to 7.
    key: Option<(Layer, u8)>,
}

/// `Ctrl+7` and the like.
fn place(v: &Value) -> Option<(Layer, u8)> {
    let (name, key) = v.as_str()?.split_once('+')?;
    let layer = Layer::ALL
        .into_iter()
        .find(|l| l.name().eq_ignore_ascii_case(name.trim()))?;
    let key = key.trim().parse().ok().filter(|k| (4..=7).contains(k))?;
    Some((layer, key))
}

/// As much of a name as fits over a key: whole words, or the start of a long
/// first one.
fn short(name: &str) -> String {
    let t = gh0st_app::gfx::Theme::default();
    let room = t.m.softkey_x[1] - t.m.softkey_x[0] - 2 * t.m.chip_inset;
    let fits = |s: &str| t.f.chip.measure(s) <= room;
    let mut out = String::new();
    for word in name.split_whitespace() {
        let next = format!("{out} {word}");
        if !fits(next.trim_start()) {
            break;
        }
        out = next.trim_start().into();
    }
    if out.is_empty() {
        for c in name.chars() {
            out.push(c);
            if !fits(&out) {
                out.pop();
                break;
            }
        }
    }
    out
}

impl Row {
    fn parse(v: &Value) -> Result<Self, &'static str> {
        let map = v.as_object().ok_or("must be an object")?;
        // A misspelt key would otherwise change what the command does.
        if !map.keys().all(|k| {
            ["name", "method", "params", "builtin", "confirm", "key"].contains(&k.as_str())
        }) {
            return Err("has an unknown key");
        }
        let text = |key: &str, max: usize| {
            v[key]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.chars().count() <= max)
                .filter(|s| !s.chars().any(char::is_control))
        };
        let name = text("name", 40).ok_or("needs a name of up to 40 characters")?;
        let run = match (map.get("method"), map.get("builtin")) {
            (Some(_), None) => {
                let method = text("method", 80).ok_or("has a wrong method")?;
                let params = map.get("params").cloned().unwrap_or_else(|| json!({}));
                if !params.is_object() && !params.is_array() {
                    return Err("has wrong params");
                }
                Run::Rpc(method.into(), params)
            }
            // An EventServer packet has 1024 bytes, 34 of them around the text.
            (None, Some(_)) if !map.contains_key("params") => Run::Builtin(
                text("builtin", BUILTIN)
                    .filter(|s| s.len() <= BUILTIN)
                    .ok_or("has a wrong builtin")?
                    .into(),
            ),
            (None, Some(_)) => return Err("has params, which only a method takes"),
            _ => return Err("needs either method or builtin"),
        };
        let confirm = match map.get("confirm") {
            None => false,
            Some(v) => v.as_bool().ok_or("needs true or false in confirm")?,
        };
        let key = match map.get("key") {
            None => None,
            Some(v) => Some(place(v).ok_or("needs a key like Ctrl+7, with 4 to 7")?),
        };
        Ok(Self {
            name: name.into(),
            run,
            confirm,
            key,
        })
    }
}

/// The good rows, and the first thing wrong with the file.
fn parse(text: &str) -> (Vec<Row>, Option<String>) {
    let v: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => return (vec![], Some(format!("error on line {}", e.line()))),
    };
    let Some(items) = v.as_array() else {
        return (vec![], Some("must be a list in [ ]".into()));
    };
    let mut rows: Vec<Row> = Vec::new();
    let mut problem = None;
    for (i, item) in items.iter().enumerate() {
        let row = if i < LIMIT {
            Row::parse(item)
        } else {
            Err("is over the limit of 50")
        };
        // Pins go by the name.
        let row = row.and_then(|row| {
            if rows.iter().any(|r| r.name == row.name) {
                Err("repeats a name")
            } else if row.key.is_some() && rows.iter().any(|r| r.key == row.key) {
                Err("repeats a key")
            } else {
                Ok(row)
            }
        });
        match row {
            Ok(row) => rows.push(row),
            Err(why) => {
                problem.get_or_insert_with(|| format!("item {} {why}", i + 1));
            }
        }
    }
    (rows, problem)
}

#[derive(Default)]
pub struct Custom {
    rows: Vec<Row>,
    /// Id of the first row. A changed file gets new ids, so a menu left open
    /// over the change cannot run another command than it shows.
    first: u32,
    problem: Option<String>,
    /// The row a dialog asks about.
    asked: Option<u32>,
}

impl Custom {
    /// Reads the file beside the settings. Returns a problem not told before.
    fn load(&mut self, settings: &Path) -> Option<String> {
        let mut text = String::new();
        let read = File::open(settings.with_extension("commands.json"))
            .and_then(|f| f.take(1 << 18).read_to_string(&mut text));
        let (rows, problem) = match read {
            Ok(_) => parse(&text),
            Err(e) if e.kind() == ErrorKind::NotFound => (vec![], None),
            Err(_) => (vec![], Some("cannot be read".into())),
        };
        if rows != self.rows {
            self.first += self.rows.len() as u32;
            self.rows = rows;
        }
        let news = problem.clone().filter(|_| problem != self.problem);
        self.problem = problem;
        news
    }

    fn get(&self, id: u32) -> Option<&Row> {
        let i = id.checked_sub(FIRST + self.first)?;
        self.rows.get(i as usize)
    }

    /// Whether a pin still has its row. While the file has a mistake, a row
    /// that is missing may come back.
    pub fn knows(&self, pin: &str) -> bool {
        self.problem.is_some()
            || pin
                .strip_prefix("Custom:")
                .is_none_or(|name| self.rows.iter().any(|r| r.name == name))
    }

    pub fn pin_name(&self, id: u32) -> Option<String> {
        Some(format!("Custom:{}", self.get(id)?.name))
    }
}

impl Remote {
    pub(crate) fn load_custom(&mut self, cx: &mut Cx) {
        if let Some(why) = self.file.as_deref().and_then(|p| self.custom.load(p)) {
            cx.toast_tone(Tone::Warning, &format!("Custom commands: {why}"));
        }
    }

    pub(crate) fn custom_commands(&self, c: &mut Commands) {
        if self.custom.rows.is_empty() {
            return;
        }
        c.group("Custom");
        for (i, row) in self.custom.rows.iter().enumerate() {
            let id = FIRST + self.custom.first + i as u32;
            let cmd = self.pinnable(Command::action(id, row.name.clone()));
            c.add(if row.confirm { cmd.confirm() } else { cmd });
        }
        c.group("");
    }

    /// Puts the rows that name a key over what the app has there.
    pub(crate) fn custom_chips(&self, mut bars: Bars) -> Bars {
        for row in &self.custom.rows {
            if let Some((layer, key)) = row.key {
                let id = CHIP + layer as u32 * 4 + u32::from(key) - 4;
                bars = bars.layer_chip(layer, key, Chip::new("", &short(&row.name)).runs(id));
            }
        }
        bars
    }

    /// True when the id belongs to such a chip. A row that wants a second
    /// Enter in the menu asks here.
    pub(crate) fn custom_chip(&mut self, id: u32, cx: &mut Cx) -> bool {
        let Some(n) = id.checked_sub(CHIP).filter(|n| *n < 20) else {
            return false;
        };
        let place = Some((Layer::ALL[n as usize / 4], (n % 4) as u8 + 4));
        if let Some(i) = self.custom.rows.iter().position(|r| r.key == place) {
            let id = FIRST + self.custom.first + i as u32;
            let row = &self.custom.rows[i];
            if row.confirm {
                let title = format!("{}?", row.name);
                self.custom.asked = Some(id);
                cx.ask(
                    CONFIRM,
                    Dialog::confirm(&title, "Your own command.").yes("run"),
                );
            } else {
                self.run_custom(id, cx);
            }
        }
        true
    }

    pub(crate) fn custom_answer(&mut self, answer: Answer, cx: &mut Cx) {
        if let (Some(id), Answer::Yes(_)) = (self.custom.asked.take(), answer) {
            self.run_custom(id, cx);
        }
    }

    /// True when the id belongs to a row of the file.
    pub(crate) fn run_custom(&mut self, id: u32, cx: &mut Cx) -> bool {
        let Some(row) = self.custom.get(id).cloned() else {
            return false;
        };
        match row.run {
            Run::Builtin(command) => self.client.builtin(command, cx),
            Run::Rpc(method, params) => {
                let request = rpc(&method, params);
                // Kodi does not care about the case either.
                if method.eq_ignore_ascii_case("Player.Open") {
                    self.launch_unlisted(Call::CustomOpen, request, cx);
                } else {
                    self.client.custom(request, cx);
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_rows_stay_and_the_first_problem_is_named() {
        let (rows, problem) = parse(
            r#"[{"name":" Scan ","method":"VideoLibrary.Scan"},
                {"name":"Bad","method":"A.B","parms":{}},
                {"name":"Scan","builtin":"UpdateLibrary(video)"},
                {"name":"Skin","builtin":"ReloadSkin()","confirm":true}]"#,
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "Scan");
        assert_eq!(rows[0].run, Run::Rpc("VideoLibrary.Scan".into(), json!({})));
        assert!(!rows[0].confirm && rows[1].confirm);
        assert_eq!(problem.as_deref(), Some("item 2 has an unknown key"));
    }

    #[test]
    fn wrong_rows_and_files_are_refused() {
        for bad in [
            json!(7),
            json!({"name":"A"}),
            json!({"method":"A.B"}),
            json!({"name":" ","method":"A.B"}),
            json!({"name":"x".repeat(41),"method":"A.B"}),
            json!({"name":"A","method":"A.B","builtin":"C"}),
            json!({"name":"A","method":"A.B","params":"x"}),
            json!({"name":"A","builtin":"C","params":{}}),
            json!({"name":"A","builtin":"C\0D"}),
            json!({"name":"A","builtin":"é".repeat(496)}),
            json!({"name":"A","builtin":"x".repeat(991)}),
            json!({"name":"A","builtin":"C","confirm":"yes"}),
            json!({"name":"A","builtin":"C","key":"Ctrl+8"}),
            json!({"name":"A","builtin":"C","key":"Meta+4"}),
            json!({"name":"A","builtin":"C","key":"4"}),
            json!({"name":"A","builtin":"C","key":4}),
        ] {
            assert!(Row::parse(&bad).is_err(), "{bad}");
        }
        assert!(Row::parse(&json!({"name":"A","builtin":"x".repeat(990)})).is_ok());
        for (name, chip) in [
            ("Skin", "Skin"),
            ("Show notification", "Show"),
            ("Reboot", "Reboot"),
        ] {
            assert_eq!(short(name), chip);
        }
        let long = short("Notifications");
        assert!("Notifications".starts_with(&long) && (5..10).contains(&long.len()));
        let row = Row::parse(&json!({"name":"A","builtin":"C","key":"ctrl + 7"}));
        assert_eq!(row.unwrap().key, Some((Layer::Ctrl, 7)));
        let twice = r#"[{"name":"A","builtin":"C","key":"Alt+4"},
            {"name":"B","builtin":"C","key":"alt+4"}]"#;
        assert_eq!(parse(twice).1.as_deref(), Some("item 2 repeats a key"));
        assert_eq!(parse("[\n{,").1.as_deref(), Some("error on line 2"));
        assert!(parse("{}").1.unwrap().contains("list"));
        let many: Vec<_> = (0..60)
            .map(|i| json!({"name":format!("N{i}"),"method":"A.B"}))
            .collect();
        let (rows, problem) = parse(&json!(many).to_string());
        assert_eq!(rows.len(), LIMIT);
        assert!(problem.unwrap().starts_with("item 51 "));
    }
}
