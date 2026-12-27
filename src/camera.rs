//! Zero's own camera on the TV. A helper owns the camera and serves the
//! stream to the one Kodi that is connected.
use crate::{
    protocol::{rpc, Call, KeyAction},
    settings::Panel,
    state::Playback,
    Remote,
};
use gh0st_app::prelude::*;
use serde_json::json;
use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command as Process, Stdio};
use std::time::{Duration, Instant};

const HELPER: &str = include_str!("camera.py");
const DEVICES: &str = "/sys/class/video4linux";

/// When to open the stream again. After a gap in the network Kodi fills its
/// buffer first, and from then on it shows the past.
struct Limits {
    behind: Duration,
    // Between two attempts. Doubles up to a minute.
    pause: Duration,
}

const LIMITS: Limits = Limits {
    behind: Duration::from_secs(4),
    pause: Duration::from_secs(8),
};
const STEADY: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Starting,
    Opening,
    Live,
}

struct Run {
    // The helper lives as long as this is open.
    _input: ChildStdin,
    output: UnixStream,
    watch: Watch,
    text: Vec<u8>,
    zero: Ipv4Addr,
    // Hard to guess, so no other program on Kodi's machine finds it either.
    secret: String,
    phase: Phase,
    sound: bool,
    // The stream that lets Kodi catch up. Little is left for gaps in the network.
    quick: bool,
    port: u16,
    opened: Instant,
    pause: Duration,
    // When the stream that Kodi reads began.
    began: Option<Instant>,
    late: bool,
}

impl Run {
    fn shown_by(&self, p: &Playback) -> bool {
        p.sources.iter().any(|s| s.contains(&self.secret))
    }
}

#[derive(Default)]
pub struct Camera {
    /// Another helper, for a simulator run.
    pub program: Option<Vec<String>>,
    /// Another list of video devices, for a simulator run.
    pub devices: Option<PathBuf>,
    /// CardputerZero Lite has no camera.
    pub absent: bool,
    run: Option<Run>,
    /// What to do before it starts: start, or switch one of these.
    list: List,
    sound: bool,
    quick: bool,
}

fn secret() -> io::Result<String> {
    let mut bytes = [0; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The video codec is always listed, a sensor only when its driver found it.
/// An empty or unreadable list says nothing, so the camera is offered then.
fn absent(devices: &Path) -> bool {
    let Ok(entries) = devices.read_dir() else {
        return false;
    };
    let names: Vec<_> = entries.flatten().map(|e| e.file_name()).collect();
    let sensor = |n: &std::ffi::OsString| n.to_string_lossy().starts_with("v4l-subdev");
    !names.is_empty() && !names.iter().any(sensor)
}

impl Camera {
    pub(crate) fn look(&mut self) {
        self.absent = absent(self.devices.as_deref().unwrap_or(Path::new(DEVICES)));
    }

    fn switch(&mut self, row: usize) {
        let choice = match row {
            1 => &mut self.sound,
            _ => &mut self.quick,
        };
        *choice = !*choice;
    }

    fn limits(&self) -> Limits {
        if self.program.is_some() {
            // Simulator runs do not wait that long.
            return Limits {
                behind: LIMITS.behind / 5,
                pause: LIMITS.pause / 20,
            };
        }
        LIMITS
    }

    fn start(&self, zero: Ipv4Addr, kodi: Ipv4Addr, cx: &mut Cx) -> io::Result<Run> {
        let secret = secret()?;
        let (output, theirs) = UnixStream::pair()?;
        output.set_nonblocking(true)?;
        let mut process = match &self.program {
            Some(argv) => {
                let mut p = Process::new(&argv[0]);
                p.args(&argv[1..]);
                p
            }
            None => {
                let mut p = Process::new("python3");
                p.args(["-I", "-c", HELPER]);
                p
            }
        };
        let mut child = process
            .stdin(Stdio::piped())
            .stdout(Stdio::from(OwnedFd::from(theirs)))
            .stderr(Stdio::null())
            .spawn()?;
        // The SDK reaps it.
        cx.adopt(child.id() as i32);
        let mut input = child.stdin.take().ok_or(ErrorKind::BrokenPipe)?;
        let setup = json!({"listen":zero.to_string(),"kodi":kodi.to_string(),"path":secret,"sound":self.sound});
        writeln!(input, "{setup}")?;
        Ok(Run {
            _input: input,
            watch: cx.watch(output.as_raw_fd()),
            output,
            text: vec![],
            zero,
            secret,
            phase: Phase::Starting,
            sound: self.sound,
            quick: self.quick,
            port: 0,
            opened: Instant::now(),
            pause: self.limits().pause,
            began: None,
            late: false,
        })
    }
}

impl Remote {
    /// Asks first. The sound is off every time, the delay stays as chosen.
    pub(crate) fn camera(&mut self, cx: &mut Cx) {
        self.camera.look();
        if self.camera.absent {
            cx.toast("This Zero has no camera");
            return;
        }
        if self.client.addresses().is_none() {
            cx.toast("Connect to Kodi first");
            return;
        }
        cx.reset_interaction();
        self.camera.sound = false;
        self.camera.list = List::new();
        self.camera.list.set_len(3);
        self.panel = Panel::Camera;
    }

    fn camera_on(&mut self, cx: &mut Cx) {
        let Some((zero, kodi)) = self.client.addresses() else {
            cx.toast("Connect to Kodi first");
            return;
        };
        let (IpAddr::V4(zero), IpAddr::V4(kodi)) = (zero, kodi) else {
            cx.toast("The camera needs an IPv4 connection");
            return;
        };
        cx.reset_interaction();
        match self.camera.start(zero, kodi, cx) {
            Ok(run) => {
                self.camera.run = Some(run);
                // Letters are keys again. The held one must not go on.
                cx.reset_interaction();
                cx.keep_awake(true);
            }
            Err(_) => cx.toast_tone(Tone::Warning, "Cannot start the camera helper"),
        }
    }

    /// Turns the camera off. Kodi is stopped only if it still shows it.
    pub(crate) fn camera_off(&mut self, cx: &mut Cx) {
        let Some(run) = self.camera.run.take() else {
            return;
        };
        cx.unwatch(run.watch);
        cx.keep_awake(false);
        let player = self.client.state.player.as_ref();
        if self.client.state.online && player.is_some_and(|p| run.shown_by(p)) {
            self.client.press(KeyAction::Stop, 0, cx);
        }
    }

    fn camera_ended(&mut self, tone: Tone, text: &str, cx: &mut Cx) {
        self.close_panel(cx);
        cx.toast_tone(tone, text);
    }

    pub(crate) fn camera_refused(&mut self, cx: &mut Cx) {
        if self
            .camera
            .run
            .as_ref()
            .is_some_and(|r| r.phase == Phase::Opening)
        {
            self.camera_ended(Tone::Warning, "Kodi cannot open the camera", cx);
        }
    }

    pub(crate) fn camera_ready(&mut self, w: Watch, cx: &mut Cx) -> bool {
        let Some(run) = self.camera.run.as_mut().filter(|r| r.watch == w) else {
            return false;
        };
        cx.redraw();
        let mut buf = [0; 512];
        let open = match run.output.read(&mut buf) {
            Ok(n) => {
                run.text.extend(&buf[..n]);
                n > 0
            }
            Err(e) => matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted),
        };
        while let Some(run) = &mut self.camera.run {
            let Some(end) = run.text.iter().position(|&b| b == b'\n') else {
                break;
            };
            let line: Vec<u8> = run.text.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            self.camera_says(line.trim(), cx);
        }
        // More than any of its words means that something else answers.
        let lost = |r: &Run| !open || r.text.len() > 200;
        if self.camera.run.as_ref().is_some_and(lost) {
            self.camera_ended(Tone::Warning, "The camera stopped unexpectedly", cx);
        }
        true
    }

    fn camera_open(&mut self, cx: &mut Cx) -> bool {
        let Some(run) = &mut self.camera.run else {
            return false;
        };
        run.phase = Phase::Opening;
        run.opened = Instant::now();
        run.began = None;
        run.late = false;
        let url = format!(
            "http://{}:{}/{}/{}Zero%20camera.mkv",
            run.zero,
            run.port,
            run.secret,
            if run.quick { "quick/" } else { "" }
        );
        let request = rpc("Player.Open", json!({"item":{"file":url}}));
        self.history.settle();
        self.client.launch(Call::OpenFile, request, cx)
    }

    /// Keeps the picture live. Runs with every read of the player.
    pub(crate) fn camera_check(&mut self, cx: &mut Cx) {
        if self.camera.run.is_some() {
            self.client.follow();
        }
        let limits = self.camera.limits();
        let player = self.client.state.player.as_ref();
        let Some(run) = &mut self.camera.run else {
            return;
        };
        if run.phase == Phase::Starting || !self.client.state.online {
            return;
        }
        // Paused, or something else plays now.
        if player.is_some_and(|p| p.speed == 0 || !run.shown_by(p)) {
            return;
        }
        let behind = player.zip(run.began).is_some_and(|(p, began)| {
            began.elapsed().as_secs_f64() - p.elapsed() > limits.behind.as_secs_f64()
        });
        let since = run.opened.elapsed();
        if !behind && !run.late {
            if since > STEADY {
                run.pause = limits.pause;
            }
        } else if since > run.pause {
            run.pause = (run.pause * 2).min(STEADY);
            // This network does not keep up with it.
            let slower = run.quick && since < STEADY;
            run.quick &= !slower;
            cx.toast(if slower {
                "Camera fell behind. Going back to the normal delay"
            } else {
                "Camera fell behind. Opening it again"
            });
            if !self.camera_open(cx) {
                if let Some(run) = &mut self.camera.run {
                    run.late = true;
                }
            }
        }
    }

    fn camera_says(&mut self, line: &str, cx: &mut Cx) {
        let Some(run) = &mut self.camera.run else {
            return;
        };
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match (word, rest.parse::<u16>()) {
            ("ready", Ok(port)) if run.phase == Phase::Starting => {
                run.port = port;
                if !self.camera_open(cx) {
                    self.camera_ended(Tone::Warning, "Kodi is busy. Try again", cx);
                }
            }
            ("live", Ok(age)) => {
                run.phase = Phase::Live;
                run.began = Instant::now().checked_sub(Duration::from_millis(age.into()));
            }
            ("late", _) => run.late = true,
            ("silent", _) => {
                run.sound = false;
                cx.toast_tone(Tone::Warning, "No microphone. Sending the picture only");
            }
            ("gone", _) => self.camera_ended(Tone::Info, "Camera is off", cx),
            ("error", _) => {
                let text = match rest {
                    "software" => "Needs the package python3-picamera2",
                    "missing" => "No camera found",
                    "setup" => "This camera cannot be set up for video",
                    _ => "Camera is in use. Close the Camera app",
                };
                self.camera_ended(Tone::Warning, text, cx);
            }
            _ => {}
        }
    }

    pub(crate) fn camera_key(&mut self, key: Key, cx: &mut Cx) {
        if self.camera.run.is_some() {
            if key == Key::Char('s') {
                self.camera_ended(Tone::Info, "Camera is off", cx);
            }
            return;
        }
        // It looks and moves like the menu it opens from.
        let key = match key {
            Key::Char('f' | 'r') => Key::Up,
            Key::Char('x') => Key::Down,
            Key::Char('z') | Key::Backspace => return self.close_panel(cx),
            other => other,
        };
        let list = &mut self.camera.list;
        let step = matches!(key, Key::Left | Key::Right);
        match (list.selected(), step) {
            (row @ 1.., true) => self.camera.switch(row),
            (_, true) => {}
            _ => match crate::list_key(list, key) {
                Some(0) => self.camera_on(cx),
                Some(row) => self.camera.switch(row),
                None => {}
            },
        }
    }

    pub(crate) fn camera_live(&self) -> Option<bool> {
        self.camera.run.as_ref().map(|r| r.phase == Phase::Live)
    }

    pub(crate) fn camera_asks(&self) -> bool {
        matches!(self.panel, Panel::Camera) && self.camera.run.is_none()
    }

    pub(crate) fn draw_camera(&self, ui: &mut Ui) {
        let Some(run) = &self.camera.run else {
            ui.note("Shows what Zero's camera sees in Kodi");
            let rows = [
                Row::text("Start").icon("camera"),
                Row::toggle("Sound from the microphone", self.camera.sound).icon("mic"),
                Row::toggle("Shorter delay (experimental)", self.camera.quick).icon("timer"),
            ];
            return ui.list(&self.camera.list, &rows);
        };
        ui.heading(match run.phase {
            Phase::Starting => "Starting the camera",
            Phase::Opening => "Opening it on the TV",
            Phase::Live if run.sound => "Camera and sound are on",
            Phase::Live => "Your camera is on the TV",
        });
        ui.text_max(
            if run.sound {
                "Everyone at the TV sees and hears what Zero does. Nothing is saved."
            } else {
                "Everyone at the TV sees what Zero sees. There is no sound and nothing is saved."
            },
            3,
        );
        ui.note("Leaving the app turns it off too");
    }
}
