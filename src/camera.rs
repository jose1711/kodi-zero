//! Zero's own camera on the TV. A helper owns the camera and serves the
//! stream to the one Kodi that is connected.
use crate::{
    protocol::{rpc, Call, KeyAction},
    settings::Panel,
    Remote,
};
use gh0st_app::prelude::*;
use serde_json::json;
use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::{ChildStdin, Command as Process, Stdio};

const HELPER: &str = include_str!("camera.py");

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
}

#[derive(Default)]
pub struct Camera {
    /// Another helper, for a simulator run.
    pub program: Option<Vec<String>>,
    run: Option<Run>,
}

fn secret() -> io::Result<String> {
    let mut bytes = [0; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl Camera {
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
        let setup = json!({"listen":zero.to_string(),"kodi":kodi.to_string(),"path":secret});
        writeln!(input, "{setup}")?;
        Ok(Run {
            _input: input,
            watch: cx.watch(output.as_raw_fd()),
            output,
            text: vec![],
            zero,
            secret,
            phase: Phase::Starting,
        })
    }
}

impl Remote {
    pub(crate) fn camera(&mut self, cx: &mut Cx) {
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
                self.panel = Panel::Camera;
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
        let shown = |p: &crate::state::Playback| p.sources.iter().any(|s| s.contains(&run.secret));
        if self.client.state.online && self.client.state.player.as_ref().is_some_and(shown) {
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

    fn camera_says(&mut self, line: &str, cx: &mut Cx) {
        let Some(run) = &mut self.camera.run else {
            return;
        };
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        match (word, rest.parse::<u16>()) {
            ("ready", Ok(port)) if run.phase == Phase::Starting => {
                run.phase = Phase::Opening;
                let url = format!(
                    "http://{}:{port}/{}/Zero%20camera.mkv",
                    run.zero, run.secret
                );
                let request = rpc("Player.Open", json!({"item":{"file":url}}));
                self.history.settle();
                if !self.client.launch(Call::OpenFile, request, cx) {
                    self.camera_ended(Tone::Warning, "Kodi is busy. Try again", cx);
                }
            }
            ("live", _) => run.phase = Phase::Live,
            ("gone", _) => self.camera_ended(Tone::Info, "Camera is off", cx),
            ("error", _) => {
                let text = match rest {
                    "software" => "Needs the package python3-picamera2",
                    "missing" => "No camera found",
                    _ => "Camera is in use. Close the Camera app",
                };
                self.camera_ended(Tone::Warning, text, cx);
            }
            _ => {}
        }
    }

    pub(crate) fn camera_key(&mut self, key: Key, cx: &mut Cx) {
        if key == Key::Char('s') {
            self.camera_ended(Tone::Info, "Camera is off", cx);
        }
    }

    pub(crate) fn camera_live(&self) -> Option<bool> {
        self.camera.run.as_ref().map(|r| r.phase == Phase::Live)
    }

    pub(crate) fn draw_camera(&self, ui: &mut Ui) {
        let Some(run) = &self.camera.run else {
            return;
        };
        ui.heading(match run.phase {
            Phase::Starting => "Starting the camera",
            Phase::Opening => "Opening it on the TV",
            Phase::Live => "Your camera is on the TV",
        });
        ui.text_max(
            "Everyone at the TV sees what Zero sees. There is no sound and nothing is saved.",
            3,
        );
        ui.note("Leaving the app turns it off too");
    }
}
