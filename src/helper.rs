//! A Python program that owns a device of Zero. It lives as long as the app
//! keeps its standard input open, and speaks in lines.
use gh0st_app::prelude::*;
use serde_json::Value;
use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::{ChildStdin, Command as Process, Stdio};

pub struct Helper {
    input: ChildStdin,
    output: UnixStream,
    pub watch: Watch,
    text: Vec<u8>,
}

/// Hard to guess, so no other program on Kodi's machine finds the address.
pub fn secret() -> io::Result<String> {
    let mut bytes = [0; 16];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl Helper {
    /// Runs `script`, or another program in a simulator run.
    pub fn start(
        script: &str,
        instead: Option<&[String]>,
        setup: &Value,
        cx: &mut Cx,
    ) -> io::Result<Self> {
        let (output, theirs) = UnixStream::pair()?;
        output.set_nonblocking(true)?;
        let mut process = match instead {
            Some(argv) => {
                let mut p = Process::new(&argv[0]);
                p.args(&argv[1..]);
                p
            }
            None => {
                let mut p = Process::new("python3");
                p.args(["-I", "-c", script]);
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
        let input = child.stdin.take().ok_or(ErrorKind::BrokenPipe)?;
        let mut helper = Self {
            input,
            watch: cx.watch(output.as_raw_fd()),
            output,
            text: vec![],
        };
        helper.tell(&setup.to_string())?;
        Ok(helper)
    }

    pub fn tell(&mut self, line: &str) -> io::Result<()> {
        writeln!(self.input, "{line}")
    }

    /// The lines that came, and whether it still runs. More than any of its
    /// words means that something else answers.
    pub fn read(&mut self) -> (Vec<String>, bool) {
        let mut buf = [0; 512];
        let open = match self.output.read(&mut buf) {
            Ok(n) => {
                self.text.extend(&buf[..n]);
                n > 0
            }
            Err(e) => matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted),
        };
        let mut lines = Vec::new();
        while let Some(end) = self.text.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.text.drain(..=end).collect();
            lines.push(String::from_utf8_lossy(&line).trim().to_owned());
        }
        (lines, open && self.text.len() <= 200)
    }
}
