//! Kodi's own screen on Zero, for controlling it from another room. Kodi
//! saves a picture into one file in its folder for temporary files.
use crate::{
    art::{image_path, isolated},
    http::{self, Error, Peer},
    power::{send, Check},
    protocol::KeyAction,
    settings::Panel,
    ui::line,
    Remote,
};
use gh0st_app::gfx::{Rect, Theme};
use gh0st_app::prelude::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const FILE: &str = "special://temp/kodi-zero.png";
/// The larger one is for looking closer. The smaller fits into one reply
/// even when the larger does not.
const WIDTHS: [usize; 2] = [640, 320];
pub const LIMIT: usize = 640;
const PATIENCE: Duration = Duration::from_secs(10);
/// Kodi draws first. A held key takes one picture at the end.
const SETTLE: u64 = 600;
/// The time of a file has whole seconds only.
const APART: Duration = Duration::from_millis(1050);

/// The keys that work in Kodi while its screen shows here.
pub const KEYS: [KeyAction; 18] = {
    use KeyAction::*;
    [
        Up, Down, Left, Right, Select, Back, Home, Context, Info, Osd, Play, Stop, Rewind, Forward,
        Quieter, Louder, Mute, Subtitle,
    ]
};

type Taken = Result<Picture, &'static str>;

struct Picture {
    w: usize,
    h: usize,
    px: Vec<u16>,
    small: (usize, usize, Vec<u16>),
    saved: Instant,
}

#[derive(Default)]
pub struct Screen {
    pub helper: Option<PathBuf>,
    worker: Option<http::Worker<Taken>>,
    picture: Option<Picture>,
    error: Option<&'static str>,
    due: Option<Timer>,
    // A key was pressed while a picture was on its way.
    again: bool,
    // One of nine parts, from the top left. None is the whole screen.
    part: Option<usize>,
    // The line with the keys is hidden, for what lies under it.
    bare: bool,
}

/// Averages what falls into a pixel, so that thin letters stay readable.
fn shrink(px: &[u16], w: usize, h: usize, to: (usize, usize)) -> Vec<u16> {
    let span = |i: usize, from: usize, to: usize| {
        let start = i * from / to;
        start..((i + 1) * from).div_ceil(to).clamp(start + 1, from)
    };
    let mut out = Vec::with_capacity(to.0 * to.1);
    for y in 0..to.1 {
        for x in 0..to.0 {
            let (mut sum, mut n) = ([0u32; 3], 0);
            for sy in span(y, h, to.1) {
                for sx in span(x, w, to.0) {
                    let p = u32::from(px[sy * w + sx]);
                    for (s, c) in sum.iter_mut().zip([p >> 11, p >> 5 & 63, p & 31]) {
                        *s += c;
                    }
                    n += 1;
                }
            }
            let [r, g, b] = sum.map(|s| (s + n / 2) / n);
            out.push((r << 11 | g << 5 | b) as u16);
        }
    }
    out
}

/// The largest size of the same shape inside `room`.
fn fit(w: usize, h: usize, room: (usize, usize)) -> (usize, usize) {
    if w * room.1 >= h * room.0 {
        (room.0, (h * room.0 / w).max(1))
    } else {
        ((w * room.1 / h).max(1), room.1)
    }
}

fn unpack(data: &[u8], saved: Instant) -> Option<Picture> {
    let (size, pixels) = data.split_at_checked(4)?;
    let w = u16::from_le_bytes([size[0], size[1]]) as usize;
    let h = u16::from_le_bytes([size[2], size[3]]) as usize;
    if !(1..=LIMIT).contains(&w) || !(1..=LIMIT).contains(&h) || pixels.len() != w * h * 2 {
        return None;
    }
    let px: Vec<_> = pixels
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u16::from_le_bytes(*p))
        .collect();
    let t = Theme::default();
    let (sw, sh) = fit(w, h, (t.m.width as usize, t.m.height as usize));
    let small = (sw, sh, shrink(&px, w, h, (sw, sh)));
    Some(Picture {
        w,
        h,
        px,
        small,
        saved,
    })
}

fn take(peer: &Peer, exe: &Path, last: Option<Instant>, live: impl Fn() -> bool + Copy) -> Taken {
    let deadline = Instant::now() + PATIENCE;
    let mut to = peer.addr;
    for check in [Check::Enabled, Check::Interfaces, Check::Port] {
        let mut request = check.request();
        request["id"] = 1.into();
        let v = http::ask(peer, &request, false, deadline, live).map_err(|e| e.message())?;
        match (check, v["value"].as_u64().map(u16::try_from)) {
            (Check::Port, Some(Ok(port @ 1..))) => to.set_port(port),
            (Check::Enabled | Check::Interfaces, _) if v["value"] == true => {}
            _ => return Err(check.advice()),
        }
    }
    let path = image_path(FILE);
    let time = || http::modified(peer, &format!("{path}?width=2"), deadline, live);
    if let Some(wait) = last.and_then(|t| APART.checked_sub(t.elapsed())) {
        std::thread::sleep(wait);
    }
    let before = time().map_err(|e| e.message())?;
    if !live() {
        return Err("");
    }
    send(&[format!("TakeScreenshot({FILE},sync)")], to)
        .map_err(|_| "Could not send to EventServer")?;
    // Never show an old picture as a new one.
    while time().map_err(|e| e.message())? == before {
        if !live() || Instant::now() + Duration::from_secs(2) > deadline {
            return Err("Kodi took no picture. Is UDP to its EventServer blocked?");
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    let saved = Instant::now();
    let mut widths = WIDTHS.iter().peekable();
    while live() && Instant::now() < deadline {
        let Some(width) = widths.peek() else { break };
        match http::get(peer, &format!("{path}?width={width}"), deadline, live) {
            Ok(bytes) => {
                let limit = LIMIT * LIMIT * 2 + 4;
                if let Some(picture) = isolated(exe, "--decode-screen", &bytes, deadline, limit)
                    .ok()
                    .and_then(|data| unpack(&data, saved))
                {
                    return Ok(picture);
                }
            }
            Err(Error::Oversize) => {
                widths.next();
                continue;
            }
            Err(e @ (Error::Login | Error::NoConnection)) => return Err(e.message()),
            Err(_) => {}
        }
        // Kodi may still be writing it.
        std::thread::sleep(Duration::from_millis(120));
    }
    Err("Cannot read the picture from Kodi")
}

impl Screen {
    pub fn stop(&mut self, cx: &mut Cx) {
        if let Some(job) = self.worker.take() {
            cx.unwatch(job.watch);
        }
        if let Some(t) = self.due.take() {
            cx.cancel(t);
        }
        self.again = false;
    }

    pub fn close(&mut self, cx: &mut Cx) {
        self.stop(cx);
        *self = Self {
            helper: self.helper.take(),
            ..Self::default()
        };
    }

    /// 0 on the whole screen hides the keys or shows them again.
    fn part(&mut self, digit: char) {
        let part = (digit as usize).checked_sub('1' as usize);
        self.bare ^= part.is_none() && self.part.is_none();
        self.part = part;
    }

    /// Where a part starts in the full picture.
    fn corner(&self, p: &Picture, view: (usize, usize)) -> Option<(usize, usize)> {
        let part = self.part?;
        let at = |n: usize, whole: usize, view: usize| whole.saturating_sub(view) * n / 2;
        Some((at(part % 3, p.w, view.0), at(part / 3, p.h, view.1)))
    }
}

impl Remote {
    pub(crate) fn screen(&mut self, cx: &mut Cx) {
        if !self.client.state.online {
            cx.toast("Connect to Kodi first");
            return;
        }
        cx.reset_interaction();
        self.panel = Panel::Screen;
        self.screen_take(cx);
    }

    pub(crate) fn screen_take(&mut self, cx: &mut Cx) {
        if let Some(t) = self.screen.due.take() {
            cx.cancel(t);
        }
        if self.screen.worker.is_some() {
            self.screen.again = true;
            return;
        }
        let exe = self.screen.helper.clone();
        let exe = exe.or_else(|| std::env::current_exe().ok());
        let (Some(peer), Some(exe)) = (self.client.http_peer(), exe) else {
            return;
        };
        let last = self.screen.picture.as_ref().map(|p| p.saved);
        let job = self.client.background(cx, move |live| {
            take(&peer, &exe, last, || live.strong_count() > 0)
        });
        self.screen.error = None;
        match job {
            Ok(job) => self.screen.worker = Some(job),
            Err(_) => self.screen.error = Some("HTTP busy. Press Tab to try again"),
        }
        cx.redraw();
    }

    /// A new picture once Kodi has had time to react to a key.
    pub(crate) fn screen_soon(&mut self, cx: &mut Cx) {
        if let Some(t) = self.screen.due.replace(cx.after(SETTLE)) {
            cx.cancel(t);
        }
    }

    pub(crate) fn screen_timer(&mut self, t: Timer, cx: &mut Cx) -> bool {
        let mine = self.screen.due == Some(t);
        if mine {
            self.screen.due = None;
            self.screen_take(cx);
        }
        mine
    }

    pub(crate) fn screen_ready(&mut self, w: Watch, cx: &mut Cx) -> bool {
        let Some(job) = self.screen.worker.take_if(|job| job.watch == w) else {
            return false;
        };
        cx.unwatch(w);
        match job
            .result
            .try_recv()
            .unwrap_or(Err("Cannot read the picture from Kodi"))
        {
            Ok(picture) => self.screen.picture = Some(picture),
            Err(why) if self.screen.picture.is_some() => cx.toast_tone(Tone::Warning, why),
            Err(why) => self.screen.error = Some(why),
        }
        if std::mem::take(&mut self.screen.again) {
            self.screen_take(cx);
        }
        cx.redraw();
        true
    }

    pub(crate) fn screen_key(&mut self, key: Key, cx: &mut Cx) {
        match key {
            Key::Tab => self.screen_take(cx),
            Key::Char(c @ '0'..='9') => {
                self.screen.part(c);
                cx.redraw();
            }
            _ => {}
        }
    }

    /// The keys stay in sight over the picture, which fills the screen.
    pub(crate) fn screen_bars(&self) -> Bars {
        let screen = &self.screen;
        if screen.bare && screen.picture.is_some() && self.client.state.online {
            return Bars::none().no_menu();
        }
        let bars = Bars::actions().over().no_menu();
        if screen.picture.is_none() {
            return bars.hints([("Esc", "back"), ("Tab", "again")]);
        }
        let zero = if screen.part.is_some() { "all" } else { "off" };
        bars.hints([
            ("Esc", "back"),
            ("R X", "Kodi"),
            ("1-9", "zoom"),
            ("0", zero),
        ])
    }

    pub(crate) fn draw_screen(&self, ui: &mut Ui) {
        let t = *ui.theme();
        let screen = &self.screen;
        let picture = screen.picture.as_ref().filter(|_| self.client.state.online);
        let Some(p) = picture else {
            ui.space(t.m.margin_v);
            line(ui, t.f.small_bold, t.m.note_h, t.c.accent, "TV screen");
            ui.heading(if !self.client.state.online {
                "Offline"
            } else if screen.error.is_some() {
                "No picture"
            } else {
                "Taking a picture…"
            });
            ui.text_max(
                screen
                    .error
                    .unwrap_or("The usual keys control Kodi. Each one brings a new picture."),
                3,
            );
            return;
        };
        let area = ui.area();
        let view = (area.w as usize, area.h as usize);
        let c = ui.canvas();
        c.fill(area, 0);
        let (w, h, stride, px) = match screen.corner(p, view) {
            Some((x, y)) => {
                let (w, h) = (view.0.min(p.w - x), view.1.min(p.h - y));
                (w, h, p.w, &p.px[y * p.w + x..])
            }
            None => (p.small.0, p.small.1, p.small.0, &p.small.2[..]),
        };
        let x = area.x + (area.w - w as i32) / 2;
        let y = area.y + (area.h - h as i32) / 2;
        c.blit565(x, y, w as i32, h as i32, stride, px);
        if screen.worker.is_some() || screen.due.is_some() {
            // This picture is about to be replaced.
            let dot = Rect::new(area.right() - 11, area.y + 4, 7, 7);
            c.round_rect(dot, 3, t.c.accent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_keeps_its_shape_and_colours() {
        assert_eq!(fit(640, 360, (320, 170)), (302, 170));
        assert_eq!(fit(640, 268, (320, 170)), (320, 134));
        assert_eq!(fit(1, 640, (320, 170)), (1, 170));
        for colour in [0, 0xffff, 0xf800, 0x07e0, 0x001f] {
            assert!(shrink(&[colour; 48], 8, 6, (3, 2))
                .iter()
                .all(|c| *c == colour));
            // A small screen is enlarged.
            assert_eq!(shrink(&[colour; 4], 2, 2, (5, 5)).len(), 25);
        }
        assert_eq!(shrink(&[0, 0xffff], 2, 1, (1, 1)), [0x8410]);
    }

    #[test]
    fn only_a_whole_frame_is_a_picture() {
        let now = Instant::now();
        let mut data = vec![2, 0, 1, 0, 1, 2, 3, 4];
        assert_eq!(unpack(&data, now).unwrap().px, [0x0201, 0x0403]);
        data.pop();
        assert!(unpack(&data, now).is_none());
        assert!(unpack(&[0, 0, 0, 0], now).is_none() && unpack(&[1], now).is_none());
        assert!(unpack(&[129, 2, 1, 0], now).is_none());
    }

    #[test]
    fn nine_parts_reach_every_edge() {
        let mut data = vec![128, 2, 104, 1];
        data.resize(4 + 640 * 360 * 2, 0);
        let p = unpack(&data, Instant::now()).unwrap();
        let mut s = Screen::default();
        assert_eq!(s.corner(&p, (320, 170)), None);
        for (digit, want) in [('1', (0, 0)), ('5', (160, 95)), ('9', (320, 190))] {
            s.part(digit);
            assert_eq!(s.corner(&p, (320, 170)), Some(want));
        }
        s.part('0');
        assert_eq!(s.corner(&p, (320, 170)), None);
    }
}
