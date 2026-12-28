//! A spoken message, with a stand-in for the program with the microphone.
use super::extras::{film, Player, OPEN};
use super::*;
use std::io::Read;
use std::path::PathBuf;
use std::process::{ChildStdin, Command, Stdio};

/// Keeps what the app tells it and says what the test writes.
const HELPER: &str = r#"exec 3<>"$0/say"; cat <&3 & p=$!
while read -r l; do echo "$l" >> "$0/told"; done; kill $p; : > "$0/off""#;

struct Helper(PathBuf);

impl Helper {
    fn new() -> (Fake, Player, Self) {
        let mut f = Fake::configured(1, |app| app);
        let port = f.listener.local_addr().unwrap().port();
        let dir = std::env::temp_dir().join(format!("intercom-{}-{port}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let _ = Command::new("mkfifo").arg(dir.join("say")).status();
        assert!(dir.join("say").exists());
        // The first app connects too. Take that before the second one does.
        drop(f.accept());
        let file = dir.join("settings.json");
        fs::write(&file, json!({"host":"127.0.0.1","port":port}).to_string()).unwrap();
        let argv = ["sh", "-c", HELPER, dir.to_str().unwrap()].map(str::to_owned);
        f.ui = Driver::new(Remote::with_file(file).with_intercom(argv.to_vec()));
        let p = Player::new(f.connect());
        (f, p, Self(dir))
    }

    /// The last line that the app wrote, once there are `n`.
    fn told(&self, n: usize) -> String {
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            let text = fs::read_to_string(self.0.join("told")).unwrap_or_default();
            let lines: Vec<_> = text.lines().collect();
            if lines.len() >= n {
                assert_eq!(lines.len(), n, "{text}");
                return lines[n - 1].into();
            }
            assert!(Instant::now() < end, "only {text}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn say(&self, f: &mut Fake, line: &str) {
        fs::write(self.0.join("say"), format!("{line}\n")).unwrap();
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(5));
            f.ui.pump(10);
        }
    }

    /// Opens the page and returns the secret of the address.
    fn open(&self, f: &mut Fake) -> String {
        f.ui.keys("shift+t");
        assert_eq!(f.ui.title(), "Intercom");
        let setup: Value = serde_json::from_str(&self.told(1)).unwrap();
        assert_eq!(setup["listen"], "127.0.0.1");
        assert_eq!(setup["kodi"], "127.0.0.1");
        self.say(f, "ready 4321");
        setup["path"].as_str().unwrap().into()
    }

    /// Speaks a message, up to the request to Kodi.
    fn speak(&self, f: &mut Fake, p: &mut Player, told: usize) -> (String, String) {
        f.ui.keys("down f");
        assert_eq!(self.told(told + 1), "rec");
        self.say(f, "on");
        self.say(f, "level 60");
        assert_eq!(f.ui.status().as_deref(), Some("On air"));
        std::thread::sleep(Duration::from_millis(450));
        f.ui.keys("up f");
        let name = self.told(told + 2);
        assert_eq!(f.ui.status().as_deref(), Some("Online"));
        fs::write(self.0.join("say"), "sent 2000\n").unwrap();
        std::thread::sleep(Duration::from_millis(30));
        let asked = p.answer(f, OPEN, json!("OK"));
        let url = asked["item"]["file"].as_str().unwrap().to_owned();
        (name, url)
    }

    fn off(&self) {
        let end = Instant::now() + Duration::from_secs(3);
        while !self.0.join("off").exists() {
            assert!(Instant::now() < end, "the helper still runs");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn message(p: &mut Player, f: &mut Fake, url: &str) {
    p.item = Some(json!({"label":"Message from Zero.wav","file":url,"mediapath":url}));
    p.plays(f, film(1, 1), "");
}

fn queued(minutes: i64, speed: i64) -> Value {
    json!({"speed":speed,"time":{"minutes":minutes},"totaltime":{"hours":2},"position":2})
}

const FILM: &str = "/films/valley.mkv";
fn valley() -> Option<Value> {
    Some(json!({"title":"The Long Valley","file":FILM,"mediapath":FILM}))
}

#[test]
fn a_message_interrupts_a_film_which_goes_on_from_its_place() {
    let (mut f, mut p, h) = Helper::new();
    p.item = valley();
    p.plays(&mut f, queued(34, 0), "");
    let secret = h.open(&mut f);
    screen(&mut f.ui, "intercom-ready");
    let (name, url) = h.speak(&mut f, &mut p, 1);
    assert_eq!(name, "send Message%20from%20Zero.wav");
    let want = format!("http://127.0.0.1:4321/{secret}/Message%20from%20Zero.wav");
    assert_eq!(url, want);
    message(&mut p, &mut f, &url);
    screen(&mut f.ui, "intercom-playing");

    // The end of the message.
    p.props = Value::Null;
    p.p.notify("Player.OnStop", json!({}));
    f.ui.pump(10).wait(150);
    let back = p.answer(&mut f, OPEN, json!("OK"));
    assert_eq!(back, json!({"item":{"playlistid":1,"position":2}}));
    p.item = valley();
    p.props = queued(0, 1);
    p.p.notify("Player.OnPlay", json!({}));
    f.ui.pump(10).wait(150);
    let place = p.answer(&mut f, "Player.Seek", json!({}));
    let time = json!({"hours":0,"minutes":33,"seconds":58,"milliseconds":0});
    assert_eq!(place, json!({"playerid":1,"value":{"time":time}}));
    // It was paused before.
    let paused = p.answer(&mut f, "Player.PlayPause", json!({"speed":0}));
    assert_eq!(paused, json!({"playerid":1,"play":false}));
    p.idle(&mut f);
    // Ready for another one.
    f.ui.keys("esc");
    assert_eq!(f.ui.title(), "Kodi Zero");
    h.off();
    assert!(!f.ui.awake());
}

#[test]
fn leaving_ends_the_message_and_brings_the_film_back() {
    for leave in ["esc", "z", "away"] {
        let (mut f, mut p, h) = Helper::new();
        p.item = valley();
        p.plays(&mut f, queued(34, 1), "");
        h.open(&mut f);
        let (_, url) = h.speak(&mut f, &mut p, 1);
        message(&mut p, &mut f, &url);
        if leave == "away" {
            f.ui.pause();
            assert_eq!(p.next()["method"], OPEN);
        } else {
            f.ui.keys(leave);
            assert_eq!(f.ui.title(), "Kodi Zero");
            let back = p.answer(&mut f, OPEN, json!("OK"));
            assert_eq!(back["item"]["playlistid"], 1);
        }
        h.off();
    }
}

#[test]
fn another_choice_on_the_tv_stays() {
    let (mut f, mut p, h) = Helper::new();
    p.item = valley();
    p.plays(&mut f, queued(34, 1), "");
    h.open(&mut f);
    let (_, url) = h.speak(&mut f, &mut p, 1);
    message(&mut p, &mut f, &url);
    p.item = Some(json!({"title":"Other","file":"/films/other.mkv"}));
    p.plays(&mut f, queued(1, 1), "");
    p.idle(&mut f);
    f.ui.keys("esc");
    p.idle(&mut f);
}

#[test]
fn a_tap_a_dropped_and_an_empty_message_send_nothing() {
    let (mut f, mut p, h) = Helper::new();
    h.open(&mut f);
    f.ui.keys("f");
    assert_eq!(h.told(3), "cancel");
    assert_eq!(f.ui.toast(), Some("Hold F while you speak"));
    // Esc while speaking drops only the message.
    f.ui.keys("down space");
    h.told(4);
    h.say(&mut f, "on");
    h.say(&mut f, "level 40");
    screen(&mut f.ui, "intercom-speaking");
    f.ui.keys("esc");
    assert_eq!(h.told(5), "cancel");
    f.ui.keys("up space");
    assert_eq!(f.ui.title(), "Intercom");
    f.ui.keys("down f");
    h.told(6);
    std::thread::sleep(Duration::from_millis(450));
    f.ui.keys("up f");
    h.told(7);
    h.say(&mut f, "short");
    assert_eq!(
        f.ui.toast(),
        Some("Heard nothing. Speak when the bar moves")
    );
    p.idle(&mut f);
}

#[test]
fn a_helper_without_a_microphone_or_software_says_so() {
    for (word, text) in [
        ("microphone", "Cannot use the microphone"),
        ("software", "Needs the package python3-av"),
    ] {
        let (mut f, mut p, h) = Helper::new();
        h.open(&mut f);
        h.say(&mut f, &format!("error {word}"));
        assert_eq!(f.ui.toast(), Some(text));
        assert_eq!(f.ui.title(), "Kodi Zero");
        h.off();
        p.idle(&mut f);
    }
}

/// The real program with a microphone that hums, so no test ever listens.
const MICROPHONE: &str = r#"
import math, sys, time, types
class Frame:
    def __init__(self, n):
        import array
        wave = (100 + 300 * math.sin(2 * math.pi * 300 * (n * 1200 + i) / 24000) for i in range(1200))
        if n < 3: wave = [32767] * 1200
        self.planes, self.samples = [array.array("h", map(int, wave)).tobytes()], 1200
class Source:
    def decode(self, audio):
        for n in range(1000):
            time.sleep(0.01)
            yield Frame(n)
    def close(self): pass
av = types.ModuleType("av")
av.open = lambda *_, **__: Source()
sys.modules["av"] = av
"#;

fn get(port: u16, path: &str, range: &str) -> (String, Vec<u8>) {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n{range}\r\n").unwrap();
    let mut all = Vec::new();
    s.read_to_end(&mut all).unwrap();
    let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let header = String::from_utf8(all[..end].to_vec()).unwrap();
    (header, all[end + 4..].to_vec())
}

#[test]
fn the_program_serves_a_loud_message_only_under_its_secret() {
    let script = format!("{MICROPHONE}\n{}", include_str!("../../src/intercom.py"));
    let mut child = Command::new("python3")
        .args(["-I", "-c", &script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let tell = |input: &mut ChildStdin, s: &str| writeln!(input, "{s}").unwrap();
    let mut until = |word: &str| loop {
        let mut line = String::new();
        assert_ne!(output.read_line(&mut line).unwrap(), 0, "no {word}");
        if let Some(rest) = line.trim().strip_prefix(word) {
            return rest.trim().to_owned();
        }
        assert!(
            line.starts_with("level") || line.starts_with("on"),
            "{line}"
        );
    };
    tell(
        &mut input,
        r#"{"listen":"127.0.0.1","kodi":"127.0.0.1","path":"key"}"#,
    );
    let port: u16 = until("ready").parse().unwrap();
    assert!(get(port, "/key/a.wav", "").0.contains("404"));

    // Too short to be one.
    tell(&mut input, "rec\nsend a.wav");
    until("short");
    tell(&mut input, "rec");
    until("on");
    std::thread::sleep(Duration::from_millis(500));
    tell(&mut input, "send a.wav");
    let length: usize = until("sent").parse().unwrap();
    let (header, data) = get(port, "/key/a.wav", "");
    assert!(header.contains("200 OK") && header.contains("audio/wav"));
    assert_eq!(&data[..4], b"RIFF");
    assert!((data.len() * 1000 / 48000).abs_diff(length) <= 2);
    let samples: Vec<i16> = data[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes(*b))
        .collect();
    // Silence, a chime, then the hum: raised from 300 and without its offset.
    assert!(samples[..8000].iter().all(|v| *v == 0));
    let speech = &samples[17000..];
    let (top, low) = (speech.iter().max().unwrap(), speech.iter().min().unwrap());
    assert!((6500..11000).contains(top), "{top}");
    assert!((top + low).abs() < 400, "{top} {low}");

    let (header, part) = get(port, "/key/a.wav", "Range: bytes=4-7\r\n");
    assert!(header.contains("206") && header.contains("bytes 4-7/"));
    assert_eq!(part, data[4..8]);
    for wrong in ["/a.wav", "/other/a.wav", "/key/b.wav", "/key/"] {
        assert!(get(port, wrong, "").0.contains("404"), "{wrong}");
    }
    // The other name makes Kodi keep its music queue. A new message
    // forgets the old one.
    tell(&mut input, "rec");
    until("on");
    assert!(get(port, "/key/a.wav", "").0.contains("404"));
    std::thread::sleep(Duration::from_millis(500));
    tell(&mut input, "send b.mkv");
    until("sent");
    assert!(get(port, "/key/b.mkv", "").0.contains("video/x-matroska"));
    // It ends with the app.
    drop(input);
    let mut rest = String::new();
    output.read_to_string(&mut rest).unwrap();
    let _ = child.wait();
}
