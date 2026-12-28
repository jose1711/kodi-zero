use crate::{http, protocol::rpc, redact};
use gh0st_app::gfx::{widgets::scrollbar, Font, Rect, Theme};
use gh0st_app::prelude::*;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

// Where Kodi keeps its data on the usual boxes. A path on this device or
// user input never enters the request.
const HOMES: [&str; 4] = [
    "/storage/.kodi",
    "/home/osmc/.kodi",
    "/home/kodi/.kodi",
    "/var/lib/kodi/.kodi",
];
const MARK: i32 = 14;

fn column(t: &Theme) -> Rect {
    let area = Bars::top().content(t);
    let margin = t.m.margin;
    Rect::new(
        area.x + margin,
        area.y + t.m.note_h,
        area.w - 2 * margin - t.m.scrollbar_w,
        area.h - t.m.note_h,
    )
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Level {
    Info,
    Warning,
    Error,
}

struct Row {
    level: Level,
    text: String,
}

fn header(line: &str) -> Option<(&str, Level, &str)> {
    let (meta, message) = line.split_once(">:")?;
    let mut fields = meta.split_whitespace();
    let date = fields.next()?;
    let time = fields.next()?.get(..8)?;
    if date.len() != 10
        || !date.contains('-')
        || !time.bytes().enumerate().all(|(i, b)| {
            if i == 2 || i == 5 {
                b == b':'
            } else {
                b.is_ascii_digit()
            }
        })
        || !fields.next()?.starts_with("T:")
    {
        return None;
    }
    let level = match fields.next()?.to_ascii_lowercase().as_str() {
        "error" | "critical" | "fatal" => Level::Error,
        "warning" | "warn" => Level::Warning,
        _ => Level::Info,
    };
    Some((time, level, message.trim_start()))
}

fn parse(data: &[u8], partial: bool, font: Font, width: i32) -> Vec<Row> {
    let mut lines = data.split(|&b| b == b'\n');
    if partial {
        lines.next();
    }
    let mut rows = Vec::new();
    let mut level = Level::Info;
    let mut sensitive = false;
    for raw in lines {
        let line = String::from_utf8_lossy(raw);
        let text = if let Some((time, severity, msg)) = header(&line) {
            level = severity;
            sensitive = false;
            format!("{time}  {}", redact::message(msg, &mut sensitive))
        } else {
            redact::message(&line, &mut sensitive)
        };
        // Split even a single, unbroken URL or Python identifier.
        for line in font.wrap(&text, width) {
            for text in font.wrap_chars(&line, width) {
                rows.push(Row { level, text });
            }
        }
    }
    rows
}

/// Elsewhere, such as on a desktop, the data folder follows from where Kodi has
/// its add-ons. Kodi does not serve special://logpath over HTTP.
fn homes(addons: &Value) -> Vec<String> {
    let mut homes: Vec<String> = Vec::new();
    for addon in addons["addons"].as_array().into_iter().flatten() {
        let Some((home, _)) = addon["path"]
            .as_str()
            .and_then(|p| p.rsplit_once("/addons/"))
        else {
            continue;
        };
        // Add-ons of the system lie next to the program.
        if home.starts_with('/')
            && !home.starts_with("/usr/")
            && !HOMES.contains(&home)
            && !homes.iter().any(|h| h == home)
        {
            homes.push(home.into());
        }
    }
    homes.truncate(4);
    homes
}

type Tail = Result<(String, Vec<Row>), http::Error>;

fn fetch(
    peer: &http::Peer,
    preferred: Option<String>,
    font: Font,
    width: i32,
    live: impl Fn() -> bool,
) -> Tail {
    let deadline = Instant::now() + Duration::from_secs(8);
    let read = |home: String| {
        let (data, partial) =
            http::log_tail(peer, &format!("{home}/temp/kodi.log"), deadline, &live)?;
        if !live() {
            return Err(http::Error::Http);
        }
        Ok((home, parse(&data, partial, font, width)))
    };
    let usual = HOMES.iter().map(|h| h.to_string());
    let usual = usual.filter(|h| Some(h) != preferred.as_ref());
    for home in preferred.iter().cloned().chain(usual) {
        match read(home) {
            Err(http::Error::Missing) => continue,
            done => return done,
        }
    }
    let mut query = rpc(
        "Addons.GetAddons",
        json!({"enabled":"all","properties":["path"]}),
    );
    query["id"] = 1.into();
    for home in homes(&http::ask(peer, &query, false, deadline, &live)?) {
        match read(home) {
            Err(http::Error::Missing) => continue,
            done => return done,
        }
    }
    Err(http::Error::Missing)
}

#[derive(Default)]
pub struct Viewer {
    worker: Option<http::Worker<Tail>>,
    error: Option<&'static str>,
    rows: Vec<Row>,
    visible: Vec<usize>,
    issues: bool,
    first: usize,
}

pub fn bars() -> Bars {
    Bars::top()
        .no_menu()
        .hints([("Z", "back"), ("E", "filter"), ("F", "refresh")])
}

fn page(t: &Theme) -> usize {
    (column(t).h / t.m.line_h).max(1) as usize
}

impl Viewer {
    pub fn close(&mut self, cx: &mut Cx) {
        if let Some(job) = self.worker.take() {
            cx.unwatch(job.watch);
        }
        *self = Self::default();
        self.error = Some("Press F to load the log");
    }

    pub fn load(
        &mut self,
        jobs: &http::Jobs,
        peer: http::Peer,
        preferred: Option<String>,
        cx: &mut Cx,
    ) {
        if self.worker.is_some() {
            return;
        }
        let t = cx.theme();
        let width = column(t).w - MARK;
        let font = t.f.small;
        self.error = None;
        match jobs.spawn(cx, move |live| {
            fetch(&peer, preferred, font, width, || live.strong_count() > 0)
        }) {
            Ok(worker) => self.worker = Some(worker),
            Err(_) => self.error = Some("HTTP busy. Try again later"),
        }
    }

    pub fn ready(&mut self, w: Watch, preferred: &mut Option<String>, cx: &mut Cx) -> bool {
        if !self.worker.as_ref().is_some_and(|job| job.watch == w) {
            return false;
        }
        cx.unwatch(w);
        if let Some(job) = self.worker.take() {
            match job.result.try_recv().unwrap_or(Err(http::Error::Http)) {
                Ok((home, rows)) => {
                    *preferred = Some(home);
                    self.rows = rows;
                    self.filter(page(cx.theme()));
                }
                Err(e) => {
                    self.error = Some(match e {
                        http::Error::NoConnection | http::Error::Http => {
                            "Cannot read log. Check Kodi HTTP"
                        }
                        _ => e.message(),
                    })
                }
            }
        }
        cx.redraw();
        true
    }

    fn filter(&mut self, n: usize) {
        self.visible = (0..self.rows.len())
            .filter(|&i| !self.issues || self.rows[i].level != Level::Info)
            .collect();
        self.first = self.visible.len().saturating_sub(n);
    }

    pub fn toggle(&mut self, t: &Theme) {
        self.issues = !self.issues;
        self.filter(page(t));
    }

    pub fn scroll(&mut self, key: Key, t: &Theme) {
        let n = page(t);
        let end = self.visible.len().saturating_sub(n);
        self.first = match key {
            Key::Up => self.first.saturating_sub(1),
            Key::Down => (self.first + 1).min(end),
            Key::Left => self.first.saturating_sub(n),
            Key::Right => (self.first + n).min(end),
            _ => self.first,
        };
    }

    pub fn draw(&self, online: bool, ui: &mut Ui) {
        let t = *ui.theme();
        let (x, width) = ui.column();
        let font = t.f.small;
        let top = ui.area().y;
        let y = top + (t.m.note_h + font.cap()) / 2;
        let hint = "R/X line  D/G page";
        let mode = if self.issues {
            "Errors + warnings"
        } else {
            "All entries"
        };
        let c = ui.canvas();
        t.f.small_bold.draw(c, x, y, mode, t.c.accent);
        font.draw(c, x + width - font.measure(hint), y, hint, t.c.muted);
        let message = if !online {
            Some("Offline")
        } else if self.worker.is_some() {
            Some("Loading log…")
        } else if self.error.is_some() {
            self.error
        } else if self.visible.is_empty() && self.issues {
            Some("No errors or warnings")
        } else if self.rows.is_empty() {
            Some("Log is empty")
        } else {
            None
        };
        if let Some(msg) = message {
            ui.space(t.m.note_h);
            ui.text_max(msg, 2);
            return;
        }
        let n = page(&t);
        let h = t.m.line_h;
        let track = column(&t);
        let start = track.y
            + (track.h - h * n as i32) / 2
            + n.saturating_sub(self.visible.len()) as i32 * h;
        for (i, &index) in self.visible.iter().skip(self.first).take(n).enumerate() {
            let row = &self.rows[index];
            let y = start + i as i32 * h + (h + font.cap()) / 2;
            let (mark, color) = match row.level {
                Level::Error => ("E", t.c.critical),
                Level::Warning => ("W", t.c.warning),
                Level::Info => ("", t.c.fg),
            };
            t.f.small_bold.draw(c, track.x, y, mark, color);
            font.draw(c, track.x + MARK, y, &row.text, color);
        }
        scrollbar(c, &t, track, self.first, n, self.visible.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rows(data: &[u8], partial: bool) -> Vec<Row> {
        let t = Theme::default();
        parse(data, partial, t.f.small, column(&t).w - MARK)
    }

    #[test]
    fn the_data_folder_follows_from_the_addons() {
        let paths = |paths: &[&str]| {
            let addons: Vec<_> = paths.iter().map(|p| json!({"path":p})).collect();
            homes(&json!({"addons":addons}))
        };
        assert_eq!(
            paths(&[
                "/usr/share/kodi/addons/skin.estuary",
                "/home/user/.kodi/addons/plugin.a",
                "/home/user/.kodi/addons/plugin.b/",
                "/home/addons/.var/app/tv.kodi.Kodi/data/addons/plugin.c",
                "/storage/.kodi/addons/plugin.d",
                "special://xbmc/addons/plugin.e",
                "",
            ]),
            [
                "/home/user/.kodi",
                "/home/addons/.var/app/tv.kodi.Kodi/data"
            ]
        );
        assert!(homes(&Value::Null).is_empty());
    }

    #[test]
    fn incomplete_first_record_invalid_utf8_and_short_file() {
        let data =
            b"truncated-password/a\n2026-12-26 08:52:10.674 T:12448    info <general>: short\xff\n";
        let result = rows(data, true);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "08:52:10  short�");
        assert!(rows(b"", false).is_empty());
        assert!(rows(b"partial", true).is_empty());
        assert_eq!(rows(b"complete", false)[0].text, "complete");
    }

    #[test]
    fn sensitive_json_value_on_following_line_is_hidden_until_next_record() {
        let data = b"2026-12-26 08:52:10.674 T:1 info <general>: {\"token\":\n  \"HIDDEN\"}\n2026-12-26 08:52:11.674 T:1 info <general>: Done";
        let result = rows(data, false);
        assert!(result.iter().all(|l| !l.text.contains("HIDDEN")));
        assert!(result.last().unwrap().text.ends_with("Done"));
    }

    #[test]
    fn filtering_includes_tracebacks_and_severity_aliases() {
        let mut v = Viewer::default();
        for (level, expected) in [
            ("info", Level::Info),
            ("debug", Level::Info),
            ("warning", Level::Warning),
            ("error", Level::Error),
            ("critical", Level::Error),
            ("fatal", Level::Error),
        ] {
            let text=format!("2026-12-26 08:52:10.674 T:12448    {level} <general>: Test\nTraceback\n  File demo.py\nValueError");
            let lines = rows(text.as_bytes(), false);
            assert_eq!(lines.len(), 4);
            assert!(lines.iter().all(|l| l.level == expected));
            v.rows.extend(lines);
        }
        v.toggle(&Theme::default());
        assert_eq!(v.visible, (8..24).collect::<Vec<_>>());
        assert_eq!(v.rows[v.visible[7]].text, "ValueError");
        v.toggle(&Theme::default());
        assert_eq!(v.visible.len(), 24);
    }

    #[test]
    fn unbroken_line_wraps_without_loss_and_scroll_clamps() {
        let text = "Café1234".repeat(1500);
        let t = Theme::default();
        let mut v = Viewer {
            rows: rows(text.as_bytes(), false),
            ..Default::default()
        };
        assert!(v
            .rows
            .iter()
            .all(|l| t.f.small.measure(&l.text) <= column(&t).w - MARK));
        assert_eq!(
            v.rows.iter().map(|l| l.text.as_str()).collect::<String>(),
            text
        );
        let n = page(&t);
        v.filter(n);
        let last = v.visible.len() - n;
        assert_eq!(v.first, last);
        v.scroll(Key::Down, &t);
        assert_eq!(v.first, last);
        v.scroll(Key::Left, &t);
        assert_eq!(v.first, last - n);
        v.scroll(Key::Up, &t);
        assert_eq!(v.first, last - n - 1);
        for _ in 0..last {
            v.scroll(Key::Left, &t);
        }
        assert_eq!(v.first, 0);
        v.scroll(Key::Right, &t);
        assert_eq!(v.first, n);
    }
}
