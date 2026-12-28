//! Every JSON-RPC method that this Kodi knows: what it takes, a call with
//! values typed on Zero, and the whole answer.
use crate::{
    details::{column, prose},
    favourites::{Catalogue, Entry},
    http::{self, Peer},
    protocol::rpc,
    settings::Panel,
    Remote,
};
use gh0st_app::gfx::{widgets::scrollbar, Color, Theme};
use gh0st_app::prelude::*;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

const PARAMS: u32 = 600;
const CONFIRM: u32 = 601;
const PATIENCE: Duration = Duration::from_secs(10);
/// What the memory of Zero and the patience of a reader take.
const LINES: usize = 4000;
const TEXT: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ink {
    Plain,
    Quiet,
    Strong,
}
type Line = (Ink, String);

#[derive(Debug)]
struct Param {
    name: String,
    required: bool,
    /// Takes a list, so that one value alone becomes a list too.
    list: bool,
    /// Takes nothing but text, so that 2012 stays a title.
    text: bool,
}

#[derive(Debug)]
struct Method {
    name: String,
    permission: String,
    params: Vec<Param>,
    about: Vec<Line>,
}

impl Method {
    /// Kodi calls even a change of its settings reading.
    fn reads(&self) -> bool {
        let verb = self.name.rsplit('.').next().unwrap_or("");
        self.permission == "ReadData"
            && (verb.starts_with("Get")
                || matches!(verb, "Introspect" | "Permission" | "Ping" | "Version"))
    }

    fn grave(&self) -> bool {
        matches!(
            self.permission.as_str(),
            "RemoveData" | "ControlPower" | "ControlSystem" | "WriteFile" | "ManageAddon"
        )
    }

    fn template(&self) -> String {
        let needed = self.params.iter().filter(|p| p.required);
        needed
            .map(|p| format!("{}=", p.name))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// A schema with what it takes over from the types it refers to.
fn resolve(v: &Value, types: &Value, depth: usize) -> Value {
    let mut out = Map::new();
    let named = [&v["$ref"], &v["extends"]].into_iter().flat_map(|v| {
        let many = v.as_array().map_or(&[][..], |a| a);
        v.as_str()
            .into_iter()
            .chain(many.iter().filter_map(Value::as_str))
    });
    for name in named.filter(|_| depth < 8) {
        let Value::Object(base) = resolve(&types[name], types, depth + 1) else {
            continue;
        };
        for (key, value) in base {
            match (out.get_mut(&key), value) {
                (Some(Value::Object(old)), Value::Object(new)) => old.extend(new),
                (_, value) => {
                    out.insert(key, value);
                }
            }
        }
    }
    for (key, value) in v.as_object().into_iter().flatten() {
        match (out.get_mut(key), value) {
            (Some(Value::Object(old)), Value::Object(new)) => old.extend(new.clone()),
            _ => {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    Value::Object(out)
}

/// What a value may be, in words.
fn kind(v: &Value, types: &Value, depth: usize) -> String {
    let v = resolve(v, types, 0);
    if let Some(all) = v["enums"].as_array() {
        let words: Vec<_> = all.iter().map(short).collect();
        return words.join(" | ");
    }
    if let Some(all) = v["type"].as_array() {
        let mut words: Vec<String> = all.iter().map(|v| kind(v, types, depth)).collect();
        words.retain(|w| w != "null");
        words.dedup();
        return words.join(" or ");
    }
    match v["type"].as_str().unwrap_or("any") {
        "string" => "text".into(),
        "boolean" => "true | false".into(),
        "array" if v["items"].is_object() => {
            format!("list of {}", kind(&v["items"], types, depth))
        }
        "array" => "list".into(),
        "integer" | "number" => match (v["minimum"].as_i64(), v["maximum"].as_i64()) {
            (Some(min), Some(max)) => format!("number {min} to {max}"),
            (Some(min), None) if min > 0 => format!("number from {min}"),
            _ => "number".into(),
        },
        "object" => match v["properties"].as_object() {
            Some(all) if !all.is_empty() && depth < 2 => {
                let words: Vec<_> = all
                    .iter()
                    .map(|(name, v)| format!("{name}: {}", kind(v, types, depth + 1)))
                    .collect();
                format!("{{{}}}", words.join(", "))
            }
            _ => "{…}".into(),
        },
        other => other.into(),
    }
}

fn takes(v: &Value, types: &Value, want: &str) -> bool {
    let v = resolve(v, types, 0);
    match &v["type"] {
        Value::Array(all) => {
            let mut all = all.iter().filter(|v| v["type"] != "null").peekable();
            all.peek().is_some() && all.all(|v| takes(v, types, want))
        }
        one => one == want,
    }
}

fn short(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn methods(v: &Value) -> Vec<Method> {
    let types = &v["types"];
    let mut all = Vec::new();
    for (name, m) in v["methods"].as_object().into_iter().flatten() {
        let permission = short(&m["permission"]);
        let mut about: Vec<Line> = vec![(Ink::Strong, name.clone())];
        about.extend(
            prose(&m["description"])
                .into_iter()
                .map(|l| (Ink::Plain, l)),
        );
        let mut params = Vec::new();
        for p in m["params"].as_array().into_iter().flatten() {
            let name = short(&p["name"]);
            let required = p["required"] == true;
            let mark = if required { " (needed)" } else { "" };
            about.push((Ink::Strong, format!("{name}{mark}")));
            let full = resolve(p, types, 0);
            about.extend(
                prose(&full["description"])
                    .into_iter()
                    .map(|l| (Ink::Plain, l)),
            );
            about.push((Ink::Quiet, kind(p, types, 0)));
            params.push(Param {
                name,
                required,
                list: takes(p, types, "array"),
                text: takes(p, types, "string"),
            });
        }
        if params.is_empty() {
            about.push((Ink::Quiet, "Takes no parameters".into()));
        }
        about.push((Ink::Quiet, format!("Permission: {permission}")));
        all.push(Method {
            name: name.clone(),
            permission,
            params,
            about,
        });
    }
    all
}

/// Splits at `by` outside quotes and brackets.
fn split(text: &str, by: char) -> Result<Vec<String>, &'static str> {
    let (mut parts, mut depth, mut quoted, mut escaped) = (vec![String::new()], 0, false, false);
    for c in text.chars() {
        let part = parts.last_mut().unwrap();
        match c {
            _ if escaped => escaped = false,
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '[' | '{' if !quoted => depth += 1,
            ']' | '}' if !quoted => depth -= 1,
            c if c == by && !quoted && depth == 0 => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        part.push(c);
    }
    if quoted || depth != 0 {
        return Err("A quote or bracket is not closed");
    }
    Ok(parts)
}

fn value(text: &str) -> Result<Value, &'static str> {
    match serde_json::from_str(text) {
        Ok(v) => Ok(v),
        Err(_) if text.starts_with(['{', '[', '"']) => Err("This is not valid JSON"),
        Err(_) => Ok(text.into()),
    }
}

/// Either JSON, or `name=value` pairs with a space between them. A dot goes
/// inside an object, a comma makes a list where the method takes one.
fn read(text: &str, params: &[Param]) -> Result<Value, &'static str> {
    let text = text.trim();
    if text.starts_with(['{', '[']) {
        return serde_json::from_str(text).map_err(|_| "This is not valid JSON");
    }
    let mut out = json!({});
    for pair in split(text, ' ')?.iter().filter(|p| !p.is_empty()) {
        let (name, raw) = pair
            .split_once('=')
            .filter(|(name, _)| !name.is_empty())
            .ok_or("Write name=value, text with spaces in \" \"")?;
        if raw.is_empty() {
            return Err("A value is missing after =");
        }
        let param = params.iter().find(|p| p.name == name);
        let value = if param.is_some_and(|p| p.list) && !raw.starts_with('[') {
            split(raw, ',')?
                .iter()
                .filter(|v| !v.is_empty())
                .map(|v| value(v))
                .collect::<Result<_, _>>()?
        } else if param.is_some_and(|p| p.text) && !raw.starts_with('"') {
            raw.into()
        } else {
            value(raw)?
        };
        let mut place = &mut out;
        for step in name.split('.') {
            if place.is_null() {
                *place = json!({});
            }
            place = place
                .as_object_mut()
                .ok_or("One name has two values")?
                .entry(step)
                .or_insert(Value::Null);
        }
        if !place.is_null() {
            return Err("One name has two values");
        }
        *place = value;
    }
    Ok(out)
}

/// An answer in lines, without most of the brackets of JSON.
fn lay(v: &Value, name: &str, depth: usize, out: &mut Vec<Line>) {
    if out.len() >= LINES {
        return;
    }
    let pad = " ".repeat(depth.min(8));
    let mut head = |ink, text: String| out.push((ink, format!("{pad}{text}")));
    match v {
        Value::Object(all) if !all.is_empty() => {
            if !name.is_empty() {
                head(Ink::Strong, name.into());
            }
            for (key, v) in all {
                lay(v, key, depth + usize::from(!name.is_empty()), out);
            }
        }
        Value::Array(all) if !all.is_empty() => {
            head(Ink::Strong, format!("{name} [{}]", all.len()).trim().into());
            for (i, v) in all.iter().enumerate() {
                lay(v, &format!("{}", i + 1), depth + 1, out);
            }
        }
        v => {
            let text: String = match v {
                Value::String(s) if s.is_empty() => "\"\"".into(),
                v => short(v).chars().take(TEXT).collect(),
            };
            let text: String = text
                .chars()
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            head(
                Ink::Plain,
                if name.is_empty() {
                    text
                } else {
                    format!("{name}: {text}")
                },
            );
        }
    }
}

/// Lines wrapped to the screen, and where the reader is in them.
#[derive(Default)]
struct Sheet {
    lines: Vec<Line>,
    first: usize,
}

fn rows(t: &Theme) -> usize {
    (column(t).h / t.m.note_h).max(1) as usize
}

impl Sheet {
    fn new(lines: &[Line], t: &Theme) -> Self {
        let (font, width) = (t.f.small, column(t).w);
        let wrapped = lines.iter().flat_map(|(ink, text)| {
            let lines = font.wrap(text, width).into_iter();
            // Wrapping drops the indent, which tells what belongs where.
            let indent = text.len() - text.trim_start().len();
            lines.enumerate().flat_map(move |(i, line)| {
                let line = if i == 0 && indent > 0 {
                    format!("{}{}", &text[..indent], line.trim_start())
                } else {
                    line
                };
                font.wrap_chars(&line, width)
                    .into_iter()
                    .map(move |l| (*ink, l))
            })
        });
        Self {
            lines: wrapped.collect(),
            first: 0,
        }
    }

    fn key(&mut self, key: Key, t: &Theme) {
        let n = rows(t);
        let end = self.lines.len().saturating_sub(n);
        self.first = match key {
            Key::Up => self.first.saturating_sub(1),
            Key::Down => (self.first + 1).min(end),
            Key::Left => self.first.saturating_sub(n),
            Key::Right => (self.first + n).min(end),
            _ => self.first,
        };
    }

    fn draw(&self, ui: &mut Ui) {
        let t = *ui.theme();
        let (area, n, h) = (column(&t), rows(&t), t.m.note_h);
        let c = ui.canvas();
        for (i, (ink, text)) in self.lines.iter().skip(self.first).take(n).enumerate() {
            let y = area.y + i as i32 * h + (h + t.f.small.cap()) / 2;
            let color: Color = match ink {
                Ink::Plain => t.c.fg,
                Ink::Quiet => t.c.muted,
                Ink::Strong => t.c.accent,
            };
            t.f.small.draw(c, area.x, y, text, color);
        }
        scrollbar(c, &t, area, self.first, n, self.lines.len());
    }
}

enum Got {
    Methods(SocketAddr, Vec<Method>),
    Answer(Vec<Line>),
}

#[derive(Default)]
pub struct Explorer {
    worker: Option<http::Worker<Result<Got, String>>>,
    // Of which Kodi the methods are.
    of: Option<SocketAddr>,
    methods: Vec<Method>,
    pub list: Catalogue,
    error: Option<String>,
    open: Option<(usize, Sheet)>,
    answer: Option<Sheet>,
    // Waits for a yes.
    asked: Option<Value>,
    // What was typed last for a method.
    typed: HashMap<String, String>,
}

impl Explorer {
    pub fn stop(&mut self, cx: &mut Cx) {
        if let Some(job) = self.worker.take() {
            cx.unwatch(job.watch);
        }
        self.asked = None;
    }

    pub fn listing(&self) -> bool {
        self.open.is_none() && !self.list.empty()
    }

    fn method(&self) -> Option<&Method> {
        self.methods.get(self.open.as_ref()?.0)
    }
}

impl Remote {
    pub(crate) fn explorer(&mut self, cx: &mut Cx) {
        if !self.client.state.online {
            cx.toast("Connect to Kodi first");
            return;
        }
        cx.reset_interaction();
        self.panel = Panel::Explorer;
        self.explorer.open = None;
        self.explorer.answer = None;
        self.explorer.list.open();
        self.explorer_load(cx);
    }

    /// Reads the methods of this Kodi, once.
    pub(crate) fn explorer_load(&mut self, cx: &mut Cx) {
        let Some(peer) = self.client.http_peer() else {
            return;
        };
        if self.explorer.of == Some(peer.addr) || self.explorer.worker.is_some() {
            return;
        }
        // Those of another Kodi may differ.
        self.explorer.of = None;
        self.explorer.open = None;
        self.explorer.answer = None;
        self.explorer.list = Catalogue::default();
        let request = rpc(
            "JSONRPC.Introspect",
            json!({"getdescriptions":true,"getmetadata":true,"filterbytransport":false}),
        );
        self.explorer_ask(peer, request, cx, |addr, v| Got::Methods(addr, methods(v)));
    }

    fn explorer_ask(
        &mut self,
        peer: Peer,
        mut request: Value,
        cx: &mut Cx,
        read: impl Fn(SocketAddr, &Value) -> Got + Send + 'static,
    ) {
        request["id"] = 1.into();
        let job = self.client.background(cx, move |live| {
            let live = || live.strong_count() > 0;
            let deadline = Instant::now() + PATIENCE;
            match http::ask(&peer, &request, true, deadline, live) {
                Ok(v) => Ok(read(peer.addr, &v)),
                Err(http::Error::Refused(why)) => Err(why),
                Err(http::Error::Oversize) => {
                    Err("The answer exceeds 1 MiB. Ask for less, like limits.end=50".into())
                }
                Err(_) if Instant::now() >= deadline => Err("No answer in 10 seconds".into()),
                Err(e) => Err(e.message().into()),
            }
        });
        self.explorer.error = None;
        match job {
            Ok(job) => self.explorer.worker = Some(job),
            Err(_) => self.explorer.error = Some("HTTP busy. Try again".into()),
        }
        cx.redraw();
    }

    pub(crate) fn explorer_ready(&mut self, w: Watch, cx: &mut Cx) -> bool {
        let Some(job) = self.explorer.worker.take_if(|job| job.watch == w) else {
            return false;
        };
        cx.unwatch(w);
        cx.redraw();
        let lost = || Err("Cannot read the answer".into());
        match job.result.try_recv().unwrap_or_else(|_| lost()) {
            Ok(Got::Methods(_, all)) if all.is_empty() => {
                self.explorer.error = Some("This Kodi does not list its methods".into());
            }
            Ok(Got::Methods(addr, all)) => {
                let entries = all.iter().map(|m| Entry::method(&m.name)).collect();
                self.explorer.of = Some(addr);
                self.explorer.methods = all;
                self.explorer.list = Catalogue::from_items(entries);
                self.explorer.open = None;
            }
            Ok(Got::Answer(lines)) => {
                self.explorer.answer = Some(Sheet::new(&lines, cx.theme()));
            }
            Err(why) if self.explorer.open.is_some() => {
                // A long reason needs more room than a toast has.
                self.explorer.answer = Some(Sheet::new(
                    &[(Ink::Strong, "No result".into()), (Ink::Plain, why)],
                    cx.theme(),
                ));
            }
            Err(why) => self.explorer.error = Some(why),
        }
        true
    }

    /// Leaves a page. False on the list.
    pub(crate) fn explorer_back(&mut self, cx: &mut Cx) -> bool {
        if !matches!(self.panel, Panel::Explorer) || self.explorer.open.is_none() {
            return false;
        }
        let waiting = self.explorer.worker.is_some();
        self.explorer.stop(cx);
        if !waiting && self.explorer.answer.take().is_none() {
            self.explorer.open = None;
        }
        true
    }

    pub(crate) fn explorer_key(&mut self, key: Key, cx: &mut Cx) {
        cx.redraw();
        let explorer = &mut self.explorer;
        if let Some(sheet) = &mut explorer.answer {
            return sheet.key(key, cx.theme());
        }
        if let Some((_, sheet)) = &mut explorer.open {
            if key == Key::Enter {
                self.explorer_params(None, cx);
            } else {
                sheet.key(key, cx.theme());
            }
            return;
        }
        if explorer.list.empty() {
            if key == Key::Enter {
                self.explorer_load(cx);
            }
            return;
        }
        if explorer.list.key(key) {
            let name = explorer.list.selected().map(|e| e.title.as_str());
            let index = explorer
                .methods
                .iter()
                .position(|m| Some(m.name.as_str()) == name);
            if let Some(i) = index {
                let sheet = Sheet::new(&explorer.methods[i].about, cx.theme());
                explorer.open = Some((i, sheet));
                cx.reset_interaction();
            }
        }
    }

    /// Asks for the parameters. `wrong` is what was typed and why it is bad.
    fn explorer_params(&mut self, wrong: Option<(String, &str)>, cx: &mut Cx) {
        if self.explorer.worker.is_some() {
            return;
        }
        let Some(method) = self.explorer.method() else {
            return;
        };
        if method.params.is_empty() {
            return self.explorer_call(json!({}), cx);
        }
        let verb = method.name.rsplit('.').next().unwrap_or("");
        let typed = self.explorer.typed.get(&method.name).cloned();
        let mut dialog = Dialog::text(verb, "name=value name=value").yes("run");
        dialog = match wrong {
            Some((text, why)) => dialog.value(&text).error(why),
            None => dialog.value(&typed.unwrap_or_else(|| method.template())),
        };
        cx.ask(PARAMS, dialog);
    }

    fn explorer_call(&mut self, params: Value, cx: &mut Cx) {
        let Some(method) = self.explorer.method() else {
            return;
        };
        let request = rpc(&method.name, params);
        if method.reads() {
            return self.explorer_run(request, cx);
        }
        let dialog = Dialog::confirm("Run it in Kodi?", &method.name).yes("run");
        let dialog = if method.grave() {
            dialog.danger()
        } else {
            dialog
        };
        self.explorer.asked = Some(request);
        cx.ask(CONFIRM, dialog);
    }

    fn explorer_run(&mut self, request: Value, cx: &mut Cx) {
        let Some(peer) = self.client.http_peer().filter(|_| self.client.state.online) else {
            cx.toast("Connect to Kodi first");
            return;
        };
        // Another Kodi may answer at this place by now.
        if self.explorer.of != Some(peer.addr) {
            cx.toast("This is another Kodi. Open the explorer again");
            return;
        }
        self.explorer_ask(peer, request, cx, |_, v| {
            let mut lines = Vec::new();
            lay(v, "", 0, &mut lines);
            if lines.len() >= LINES {
                lines.push((Ink::Strong, "The rest is left out".into()));
            }
            Got::Answer(lines)
        });
    }

    /// True when the dialog was one of the explorer's.
    pub(crate) fn explorer_answer(&mut self, id: u32, answer: &Answer, cx: &mut Cx) -> bool {
        match (id, answer) {
            (CONFIRM, answer) => {
                let asked = self.explorer.asked.take();
                if let (Some(request), Answer::Yes(_)) = (asked, answer) {
                    self.explorer_run(request, cx);
                }
            }
            (PARAMS, Answer::Yes(text)) => {
                let Some(method) = self.explorer.method() else {
                    return true;
                };
                let name = method.name.clone();
                match read(text, &method.params) {
                    Ok(params) => {
                        self.explorer.typed.insert(name, text.clone());
                        self.explorer_call(params, cx);
                    }
                    Err(why) => self.explorer_params(Some((text.clone(), why)), cx),
                }
            }
            (PARAMS, _) => {}
            _ => return false,
        }
        true
    }

    pub(crate) fn explorer_bars(&self) -> Bars {
        let bars = Bars::top().no_menu();
        let explorer = &self.explorer;
        if explorer.answer.is_some() {
            bars.hints([("Z", "back"), ("R X", "line"), ("D G", "page")])
        } else if explorer.open.is_some() {
            bars.hints([("Z", "back"), ("R X", "line"), ("F", "run")])
        } else if explorer.error.is_some() {
            bars.hints([("Z", "back"), ("F", "again")])
        } else {
            bars.hints([("Z", "back")])
        }
    }

    pub(crate) fn draw_explorer(&self, ui: &mut Ui) {
        let explorer = &self.explorer;
        if let Some(sheet) = &explorer.answer {
            return sheet.draw(ui);
        }
        if let Some((_, sheet)) = &explorer.open {
            if explorer.worker.is_some() {
                ui.heading("Waiting for Kodi…");
                return;
            }
            return sheet.draw(ui);
        }
        if explorer.list.empty() {
            match &explorer.error {
                Some(why) => {
                    ui.heading("No methods");
                    ui.text_max(why, 3);
                }
                None => ui.heading("Reading the methods…"),
            }
            return;
        }
        let rows: Vec<_> = explorer.list.rows().map(|e| Row::text(&e.title)).collect();
        if rows.is_empty() {
            ui.heading("No matches");
            return;
        }
        ui.list(&explorer.list.list, &rows);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Vec<Method> {
        methods(&json!({"methods":{
            "Player.GetItem":{"description":"Retrieves the item","permission":"ReadData","params":[
                {"name":"playerid","$ref":"Player.Id","required":true},
                {"name":"properties","$ref":"Fields"},
                {"name":"filter","type":"string"}]},
            "Settings.SetSettingValue":{"permission":"ReadData","params":[]},
            "System.Reboot":{"permission":"ControlPower","params":[]}
        },"types":{
            "Player.Id":{"type":"integer","minimum":0,"maximum":2},
            "Base":{"type":"array","items":{"type":"string"}},
            "Fields":{"extends":"Base","items":{"enums":["title","year"]}}
        }}))
    }

    #[test]
    fn only_getting_runs_without_a_question() {
        let all = known();
        let reads: Vec<_> = all.iter().map(Method::reads).collect();
        assert_eq!(reads, [true, false, false]);
        assert!(all[2].grave() && !all[1].grave());
        assert_eq!(all[0].template(), "playerid=");
    }

    #[test]
    fn a_method_says_what_it_takes() {
        let all = known();
        let text: Vec<_> = all[0].about.iter().map(|l| l.1.as_str()).collect();
        assert_eq!(
            text,
            [
                "Player.GetItem",
                "Retrieves the item",
                "playerid (needed)",
                "number 0 to 2",
                "properties",
                "list of title | year",
                "filter",
                "text",
                "Permission: ReadData"
            ]
        );
        // A type that refers to itself ends too.
        let types = json!({"A":{"type":"object","properties":{"a":{"$ref":"A"}}},"B":{"$ref":"B"}});
        assert_eq!(kind(&json!({"$ref":"A"}), &types, 0), "{a: {a: {…}}}");
        assert_eq!(kind(&json!({"$ref":"B"}), &types, 0), "any");
    }

    #[test]
    fn short_writing_and_json_give_the_same() {
        let all = known();
        let read = |text: &str| read(text, &all[0].params);
        for (text, want) in [
            ("", json!({})),
            ("playerid=1", json!({"playerid":1})),
            (
                " playerid=1  properties=title,year ",
                json!({"playerid":1,"properties":["title","year"]}),
            ),
            ("properties=title", json!({"properties":["title"]})),
            (r#"properties=["a"]"#, json!({"properties":["a"]})),
            (
                r#"item.file="/a b=c.mkv" item.x.y=true"#,
                json!({"item":{"file":"/a b=c.mkv","x":{"y":true}}}),
            ),
            ("filter=2012", json!({"filter":"2012"})),
            ("sort=2012", json!({"sort":2012})),
            (r#"{"playerid": 1}"#, json!({"playerid":1})),
            ("[1, 2]", json!([1, 2])),
        ] {
            assert_eq!(read(text), Ok(want), "{text}");
        }
        for bad in [
            "playerid",
            "playerid=",
            "=1",
            "a=1 a=2",
            "a=1 a.b=2",
            "a=\"x",
            "a=[1",
            "{a:1}",
            "a={b}",
        ] {
            assert!(read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn an_answer_reads_without_brackets() {
        let lines = |v: Value| {
            let mut out = Vec::new();
            lay(&v, "", 0, &mut out);
            out.into_iter().map(|l| l.1).collect::<Vec<_>>()
        };
        assert_eq!(lines(json!("OK")), ["OK"]);
        assert_eq!(lines(json!([])), ["[]"]);
        assert_eq!(
            lines(json!({"item":{"a":"","n":1.5},"list":[{"id":7},true],"none":null})),
            [
                "item",
                " a: \"\"",
                " n: 1.5",
                "list [2]",
                " 1",
                "  id: 7",
                " 2: true",
                "none: null"
            ]
        );
        assert_eq!(lines(json!(vec![0; LINES * 2])).len(), LINES);
        assert_eq!(lines(json!("a\nb")), ["a b"]);
    }
}
