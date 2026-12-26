//! TV buttons over infrared. Kodi changes only its own volume, so the app
//! learns buttons of the TV remote and repeats their raw timings.
use crate::{settings::Panel, Remote};
use gh0st_app::prelude::*;
use serde_json::{json, Value};
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Pulse, space, pulse and so on in microseconds, ending with a pulse.
pub type Frame = Vec<u32>;

// linux/lirc.h
const GET_FEATURES: u32 = 0x8004_6900;
const SET_SEND_CARRIER: u32 = 0x4004_6913;
const CAN_SEND_PULSE: u32 = 0x2;
const CAN_REC_MODE2: u32 = 0x4_0000;
const SPACE: u32 = 0;
const PULSE: u32 = 1;
const TIMEOUT: u32 = 3;
const OVERFLOW: u32 = 4;

// No common protocol pauses this long inside a frame.
const FRAME_GAP: u32 = 12_000;
// A held button repeats sooner than this, a second press comes later.
const PRESS_GAP: u32 = 160_000;
// TVs need a pause to tell two frames apart.
const SEND_GAP: Duration = Duration::from_millis(40);
const MAX_LEN: usize = 151;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Up,
    Down,
    Mute,
    Power,
    Input,
}

const BUTTONS: [Button; 5] = [
    Button::Up,
    Button::Down,
    Button::Mute,
    Button::Power,
    Button::Input,
];

impl Button {
    /// Name, letter for Ctrl and Shift, key in the settings file.
    fn detail(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Up => ("volume up", "B", "up"),
            Self::Down => ("volume down", "V", "down"),
            Self::Mute => ("mute", "M", "mute"),
            Self::Power => ("power", "P", "power"),
            Self::Input => ("input", "I", "input"),
        }
    }
}

/// What one button sends. Remotes with a toggle bit (RC5, RC6) alternate
/// two frames, so that the TV can tell a new press from a held button.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Codes([Vec<Frame>; 5]);

impl Codes {
    pub fn get(&self, b: Button) -> &[Frame] {
        &self.0[b as usize]
    }

    pub fn set(&mut self, b: Button, frames: Vec<Frame>) {
        self.0[b as usize] = frames;
    }

    pub fn json(&self) -> Value {
        let all = BUTTONS.map(|b| (b.detail().2.to_owned(), json!(self.get(b))));
        Value::Object(all.into_iter().collect())
    }

    pub fn from_json(v: &Value) -> Self {
        Self(BUTTONS.map(|b| {
            let frames: Vec<Frame> = v[b.detail().2].as_array().map_or_else(Vec::new, |all| {
                all.iter()
                    .map(|f| {
                        let f = f.as_array().map_or(&[][..], |f| f);
                        f.iter().map(|n| n.as_u64().unwrap_or(0) as u32).collect()
                    })
                    .collect()
            });
            // One damaged frame would send only every other press.
            if frames.len() <= 2 && frames.iter().all(|f| valid(f)) {
                frames
            } else {
                Vec::new()
            }
        }))
    }
}

fn valid(f: &[u32]) -> bool {
    f.len() % 2 == 1
        && (13..=MAX_LEN).contains(&f.len())
        && f.iter().all(|n| (100..20_000).contains(n))
        && (12_000..250_000).contains(&f.iter().sum::<u32>())
}

fn same(a: &[u32], b: &[u32]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(&a, &b)| a.abs_diff(b) <= a.max(b) / 4 + 100)
}

fn average(a: &[u32], b: &[u32]) -> Frame {
    a.iter().zip(b).map(|(a, b)| (a + b) / 2).collect()
}

/// Carrier in Hz and the samples to write. The receiver hides the carrier,
/// so the frame's shape has to tell the protocol.
fn signal(f: &[u32]) -> (u32, Frame) {
    if (2000..=2900).contains(&f[0]) && f[1] < 720 {
        // Sony sends every code at least three times, 45 ms apart.
        let gap = 45_000u32.saturating_sub(f.iter().sum()).max(10_000);
        return (40_000, [f, &[gap], f, &[gap], f].concat());
    }
    let philips = half_bit(f).is_some();
    (if philips { 36_000 } else { 38_000 }, f.to_vec())
}

/// Length of half a bit in RC5 and RC6, the protocols with a toggle bit.
fn half_bit(f: &[u32]) -> Option<u32> {
    if (600..=2100).contains(&f[0]) && f.iter().all(|&n| n < 2200) {
        Some(889)
    } else if (2000..=2900).contains(&f[0]) && f[1] >= 720 {
        Some(444)
    } else {
        None
    }
}

/// Whether two frames of one button differ only in the toggle bit. Another
/// button differs in at least one more bit.
fn toggled(a: &[u32], b: &[u32]) -> bool {
    let (Some(unit), true) = (half_bit(a), half_bit(a) == half_bit(b)) else {
        return false;
    };
    let halves = |f: &[u32]| -> Vec<bool> {
        f.iter()
            .enumerate()
            .flat_map(|(i, n)| vec![i % 2 == 0; ((n + unit / 2) / unit) as usize])
            .collect()
    };
    let (a, b) = (halves(a), halves(b));
    // The toggle bit of RC6 is twice as long.
    let limit = if unit == 444 { 4 } else { 2 };
    a.len() == b.len() && a.iter().zip(&b).filter(|(a, b)| a != b).count() <= limit
}

#[derive(Debug, PartialEq)]
enum Step {
    More,
    Different,
    Done(Vec<Frame>),
}

/// Collects one frame per press until two presses agree.
struct Learner {
    frame: Frame,
    quiet: u32,
    taken: bool,
    takes: Vec<Frame>,
}

impl Learner {
    fn new() -> Self {
        Self {
            frame: Vec::new(),
            quiet: u32::MAX,
            taken: false,
            takes: Vec::new(),
        }
    }

    fn sample(&mut self, raw: u32) -> Option<Step> {
        let (kind, us) = (raw >> 24, raw & 0xff_ffff);
        match kind {
            PULSE => {
                if self.quiet >= PRESS_GAP {
                    self.taken = false;
                }
                self.quiet = 0;
                if !self.taken {
                    self.push(us, true);
                }
                None
            }
            SPACE | TIMEOUT => {
                self.quiet = self.quiet.max(us);
                if kind == TIMEOUT || us >= FRAME_GAP {
                    return self.end();
                }
                if !self.frame.is_empty() {
                    self.push(us, false);
                }
                None
            }
            OVERFLOW => {
                self.frame.clear();
                None
            }
            _ => None,
        }
    }

    fn push(&mut self, us: u32, pulse: bool) {
        // Even places hold pulses. Join two of a kind in a row.
        if (self.frame.len() % 2 == 0) == pulse {
            // One past the limit is enough to refuse the frame.
            if self.frame.len() <= MAX_LEN {
                self.frame.push(us);
            }
        } else if let Some(last) = self.frame.last_mut() {
            *last += us;
        }
    }

    fn end(&mut self) -> Option<Step> {
        let mut frame = std::mem::take(&mut self.frame);
        if frame.len() % 2 == 0 {
            frame.pop();
        }
        if !valid(&frame) {
            return None;
        }
        // Whatever follows in this press only repeats it.
        self.taken = true;
        let step = match self.takes.as_slice() {
            [a] if same(a, &frame) => Step::Done(vec![average(a, &frame)]),
            [a, b] if same(a, &frame) && toggled(a, b) => {
                Step::Done(vec![average(a, &frame), b.clone()])
            }
            // Without a toggle bit the second press was a slip or damaged.
            [a, _] if same(a, &frame) && half_bit(a).is_none() => {
                Step::Done(vec![average(a, &frame)])
            }
            // The first press was.
            [_, b] if same(b, &frame) => Step::Done(vec![average(b, &frame)]),
            [_, _] => {
                self.takes = vec![frame];
                return Some(Step::Different);
            }
            _ => Step::More,
        };
        self.takes.push(frame);
        Some(step)
    }
}

struct Session {
    button: Button,
    file: File,
    watch: Watch,
    learner: Learner,
    note: &'static str,
}

#[derive(Default)]
pub struct Ir {
    /// Receiver and transmitter for tests in place of the real devices.
    files: Option<(PathBuf, PathBuf)>,
    session: Option<Session>,
    // Row of the button list that learning goes back to.
    pub listed: Option<usize>,
    sent: Option<Instant>,
    second: bool,
}

// The numbers depend on the order in which the drivers load.
fn device(feature: u32, options: &OpenOptions) -> io::Result<File> {
    let mut failed = io::Error::from(ErrorKind::NotFound);
    for n in 0..8 {
        match options.open(format!("/dev/lirc{n}")) {
            Ok(file) => {
                let mut bits = 0u32;
                // SAFETY: the call writes one u32 to a live local.
                let r = unsafe { libc::ioctl(file.as_raw_fd(), GET_FEATURES as _, &mut bits) };
                if r == 0 && bits & feature != 0 {
                    return Ok(file);
                }
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => failed = e,
        }
    }
    Err(failed)
}

fn open(path: Option<&Path>, feature: u32, options: &OpenOptions) -> io::Result<File> {
    match path {
        Some(path) => options.open(path),
        None => device(feature, options),
    }
}

impl Ir {
    pub fn with(receiver: PathBuf, transmitter: PathBuf) -> Self {
        Self {
            files: Some((receiver, transmitter)),
            ..Self::default()
        }
    }

    fn receiver(&self) -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.read(true).custom_flags(libc::O_NONBLOCK);
        let path = self.files.as_ref().map(|f| f.0.as_path());
        open(path, CAN_REC_MODE2, &options)
    }

    fn send(&mut self, frame: &[u32]) -> io::Result<()> {
        let path = self.files.as_ref().map(|f| f.1.as_path());
        let mut options = OpenOptions::new();
        options.write(true).append(path.is_some());
        let mut file = open(path, CAN_SEND_PULSE, &options)?;
        let (carrier, samples) = signal(frame);
        // A sender without a settable carrier still has a usable default.
        // SAFETY: the call reads one u32 from a live local.
        unsafe { libc::ioctl(file.as_raw_fd(), SET_SEND_CARRIER as _, &carrier) };
        let bytes: Vec<u8> = samples.iter().flat_map(|n| n.to_ne_bytes()).collect();
        // One write is one signal. It returns when the signal is out.
        if file.write(&bytes)? != bytes.len() {
            return Err(ErrorKind::WriteZero.into());
        }
        Ok(())
    }

    pub fn stop(&mut self, cx: &mut Cx) {
        if let Some(session) = self.session.take() {
            cx.unwatch(session.watch);
        }
    }
}

impl Remote {
    pub(crate) fn send_button(&mut self, button: Button, cx: &mut Cx) {
        let (word, key, _) = button.detail();
        let frames = self.config.current().map_or(&[][..], |k| k.ir.get(button));
        if frames.is_empty() {
            // Nothing learned: Kodi may reach the TV over HDMI-CEC.
            if matches!(button, Button::Up | Button::Down)
                && self.client.tv_volume(button == Button::Up, cx)
            {
                return;
            }
            cx.toast(&format!("Press Ctrl+{key} to learn TV {word}"));
            return;
        }
        // A held key repeats faster than the TV can follow.
        if self.ir.sent.is_some_and(|t| t.elapsed() < SEND_GAP) {
            return;
        }
        self.ir.second = !self.ir.second;
        let frame = frames[usize::from(self.ir.second) % frames.len()].clone();
        match self.ir.send(&frame) {
            Ok(()) => cx.toast(&format!("TV {word}")),
            Err(_) => cx.toast_tone(Tone::Warning, "Cannot use the IR transmitter"),
        }
        self.ir.sent = Some(Instant::now());
    }

    pub(crate) fn learn(&mut self, button: Button, cx: &mut Cx) {
        if self.config.current().is_none() {
            return;
        }
        self.ir.stop(cx);
        let Ok(file) = self.ir.receiver() else {
            cx.toast_tone(Tone::Warning, "Cannot use the IR receiver");
            return;
        };
        // Drops the toast that may have led here.
        cx.reset_interaction();
        self.ir.session = Some(Session {
            button,
            watch: cx.watch(file.as_raw_fd()),
            file,
            learner: Learner::new(),
            note: "Point it at Zero. Use short presses",
        });
        self.panel = Panel::Learn;
    }

    pub(crate) fn buttons_key(&mut self, key: Key, cx: &mut Cx) {
        if let Panel::Buttons(list) = &mut self.panel {
            list.set_len(BUTTONS.len());
            if let Some(i) = crate::list_key(list, key) {
                self.learn(BUTTONS[i], cx);
                self.ir.listed = matches!(self.panel, Panel::Learn).then_some(i);
            }
        }
    }

    pub(crate) fn draw_buttons(&self, list: &List, ui: &mut Ui) {
        let labels = BUTTONS.map(|b| {
            let (word, key, _) = b.detail();
            format!("Shift+{key}  TV {word}")
        });
        let known = |b| {
            self.config
                .current()
                .is_some_and(|k| !k.ir.get(b).is_empty())
        };
        let rows: Vec<_> = labels
            .iter()
            .zip(BUTTONS)
            .map(|(label, b)| Row::info(label, if known(b) { "learned" } else { "not yet" }))
            .collect();
        ui.list(list, &rows);
    }

    pub(crate) fn ir_ready(&mut self, w: Watch, cx: &mut Cx) -> bool {
        let Some(session) = self.ir.session.as_mut().filter(|s| s.watch == w) else {
            return false;
        };
        cx.redraw();
        let mut buf = [0; 1024];
        let n = match session.file.read(&mut buf) {
            Ok(n) if n > 0 => n,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                return true
            }
            _ => {
                self.close_panel(cx);
                cx.toast_tone(Tone::Warning, "Lost the IR receiver");
                return true;
            }
        };
        // The driver returns whole samples only.
        for raw in buf[..n].as_chunks::<4>().0 {
            match session.learner.sample(u32::from_ne_bytes(*raw)) {
                None => {}
                Some(Step::More) => session.note = "Got it. Use short presses",
                Some(Step::Different) => session.note = "The codes differ. Trying again",
                Some(Step::Done(frames)) => {
                    let button = session.button;
                    self.learned(button, frames, cx);
                    break;
                }
            }
        }
        true
    }

    fn learned(&mut self, button: Button, frames: Vec<Frame>, cx: &mut Cx) {
        let mut next = self.config.clone();
        let Some(kodi) = next.instances.get_mut(next.active) else {
            return;
        };
        let taken = BUTTONS.into_iter().filter(|&b| b != button).any(|b| {
            let known = kodi.ir.get(b);
            known.iter().any(|f| frames.iter().any(|new| same(f, new)))
        });
        if taken {
            if let Some(session) = &mut self.ir.session {
                session.learner = Learner::new();
                session.note = "Another button already sends this";
            }
            return;
        }
        kodi.ir.set(button, frames);
        let saved = self.save(next, false, cx);
        self.close_panel(cx);
        if saved {
            let (word, key, _) = button.detail();
            cx.toast_tone(
                Tone::Ok,
                &format!("TV {word} learned. Shift+{key} sends it"),
            );
        }
    }

    pub(crate) fn draw_learn(&self, ui: &mut Ui) {
        let Some(session) = &self.ir.session else {
            return;
        };
        let word = session.button.detail().0;
        ui.heading(&format!("TV {word}"));
        ui.text_max(
            &match session.learner.takes.len() {
                0 => format!("Press {word} on the TV remote"),
                1 => "Press the same button again".into(),
                _ => "Press it once more".into(),
            },
            2,
        );
        ui.note(session.note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: u32 = 1690;

    fn nec(code: u32) -> Frame {
        let mut f = vec![9000, 4500];
        for bit in 0..32 {
            f.extend([560, if code >> bit & 1 == 1 { LONG } else { 560 }]);
        }
        f.push(560);
        f
    }

    // Biphase as the receiver sees it: equal halves join.
    fn rc5(toggle: bool) -> Frame {
        rc5_code(toggle, 0)
    }

    fn rc5_code(toggle: bool, low: u8) -> Frame {
        let bits = [1, 1, toggle as u8, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, low];
        let halves: Vec<bool> = bits.iter().flat_map(|&b| [b == 0, b == 1]).collect();
        let mut f: Frame = Vec::new();
        for (i, &on) in halves.iter().enumerate().skip(1) {
            match f.last_mut() {
                Some(last) if halves[i - 1] == on => *last += 889,
                _ => f.push(889),
            }
        }
        if f.len() % 2 == 0 {
            f.pop();
        }
        f
    }

    fn feed(l: &mut Learner, gap: u32, f: &[u32], jitter: i32) -> Option<Step> {
        l.sample(gap);
        for (i, &us) in f.iter().enumerate() {
            // Receivers stretch pulses and shorten spaces.
            let (kind, us) = match i % 2 {
                0 => (PULSE << 24, us as i32 + jitter),
                _ => (0, us as i32 - jitter),
            };
            assert_eq!(l.sample(kind | us as u32), None);
        }
        l.sample(TIMEOUT << 24 | 12_664)
    }

    #[test]
    fn two_equal_presses_learn_and_a_held_button_counts_once() {
        let mut l = Learner::new();
        assert_eq!(
            feed(&mut l, 500_000, &nec(0xf708fb04), 80),
            Some(Step::More)
        );
        // NEC repeat marks and full repeats of the same press.
        assert_eq!(feed(&mut l, 40_000, &[9000, 2250, 560], 0), None);
        assert_eq!(feed(&mut l, 96_000, &nec(0xf708fb04), 0), None);
        let Some(Step::Done(frames)) = feed(&mut l, 300_000, &nec(0xf708fb04), 20) else {
            panic!()
        };
        assert_eq!(frames.len(), 1);
        assert!(same(&frames[0], &nec(0xf708fb04)));
        assert_eq!(signal(&frames[0]), (38_000, frames[0].clone()));
    }

    #[test]
    fn a_toggle_bit_needs_three_presses_and_keeps_both_frames() {
        let (a, b) = (rc5(false), rc5(true));
        assert!(valid(&a) && valid(&b) && !same(&a, &b));
        let mut l = Learner::new();
        assert_eq!(feed(&mut l, 500_000, &a, 60), Some(Step::More));
        assert_eq!(feed(&mut l, 500_000, &b, 40), Some(Step::More));
        let Some(Step::Done(frames)) = feed(&mut l, 500_000, &a, 50) else {
            panic!()
        };
        assert!(frames.len() == 2 && same(&frames[0], &a) && same(&frames[1], &b));
        assert_eq!(signal(&frames[0]).0, 36_000);
    }

    #[test]
    fn a_slip_to_another_button_is_not_a_toggle_bit() {
        // NEC: the two equal presses win.
        let mut l = Learner::new();
        for (n, want) in [(5, Some(Step::More)), (9, Some(Step::More))] {
            assert_eq!(feed(&mut l, 500_000, &nec(n), 0), want);
        }
        let last = feed(&mut l, 500_000, &nec(5), 0);
        assert_eq!(last, Some(Step::Done(vec![nec(5)])));
        // RC5: volume down between two presses of volume up.
        let mut l = Learner::new();
        feed(&mut l, 500_000, &rc5(false), 0);
        feed(&mut l, 500_000, &rc5_code(true, 1), 0);
        let last = feed(&mut l, 500_000, &rc5(false), 0);
        assert_eq!(last, Some(Step::Different));
        // RC6 has a leader and a toggle bit twice as long.
        let rc6 = |toggle: bool, code: u32| -> Frame {
            let mut halves = vec![true; 6];
            halves.extend([false, false, true, false]);
            halves.extend([false, true].repeat(3));
            halves.extend([toggle, toggle, !toggle, !toggle]);
            for bit in (0..16).rev() {
                let one = code >> bit & 1 == 1;
                halves.extend([one, !one]);
            }
            let mut f: Frame = Vec::new();
            for (n, &on) in halves.iter().enumerate() {
                match f.last_mut() {
                    Some(last) if halves[n - 1] == on => *last += 444,
                    _ => f.push(444),
                }
            }
            f.truncate((f.len() - 1) | 1);
            f
        };
        let up = rc6(false, 16);
        assert!(valid(&up) && half_bit(&up) == Some(444));
        assert!(toggled(&up, &rc6(true, 16)));
        assert!(!toggled(&up, &rc6(true, 17)) && !toggled(&up, &rc6(false, 17)));
    }

    #[test]
    fn noise_overflow_and_other_buttons_are_not_learned() {
        let mut l = Learner::new();
        assert_eq!(feed(&mut l, 500_000, &[178], 0), None);
        assert_eq!(feed(&mut l, 20_000, &nec(1), 0), Some(Step::More));
        l.sample(500_000);
        for us in &nec(1)[..20] {
            l.sample(PULSE << 24 | us);
            l.sample(560);
        }
        l.sample(OVERFLOW << 24);
        assert_eq!(l.sample(TIMEOUT << 24 | 12_664), None);
        assert_eq!(feed(&mut l, 500_000, &nec(2), 0), Some(Step::More));
        assert_eq!(feed(&mut l, 500_000, &nec(4), 0), Some(Step::Different));
        assert!(matches!(
            feed(&mut l, 500_000, &nec(4), 0),
            Some(Step::Done(f)) if f.len() == 1
        ));
    }

    #[test]
    fn sony_goes_out_three_times_at_its_own_period() {
        let mut f = vec![2400];
        for bit in [0, 1, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0] {
            f.extend([600, if bit == 1 { 1200 } else { 600 }]);
        }
        assert!(valid(&f));
        let (carrier, out) = signal(&f);
        assert_eq!((carrier, out.len()), (40_000, 3 * f.len() + 2));
        assert_eq!(out[..=f.len()].iter().sum::<u32>(), 45_000);
        // RC6 opens with the same pulse but a longer space.
        assert_eq!(signal(&[2666, 889, 444]).0, 36_000);
    }

    #[test]
    fn stored_codes_round_trip_and_damage_is_dropped() {
        let mut codes = Codes::default();
        codes.set(Button::Up, vec![rc5(false), rc5(true)]);
        codes.set(Button::Down, vec![nec(7)]);
        assert_eq!(Codes::from_json(&codes.json()), codes);
        let mut bad = codes.json();
        bad["up"][1][3] = json!(-5);
        bad["down"] = json!("x");
        assert_eq!(Codes::from_json(&bad), Codes::default());
        assert_eq!(Codes::from_json(&Value::Null), Codes::default());
    }
}
