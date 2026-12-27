//! The camera on the TV, with a stand-in for the helper and for its camera.
use super::extras::{film, Player, OPEN};
use super::*;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

/// Tells what the app sent, says what the test writes and notes its end.
const HELPER: &str = r#"read -r s; echo "$s" > "$0/setup.new"; mv "$0/setup.new" "$0/setup"
exec 3<>"$0/say"; cat <&3 & p=$!; echo $$ $p > "$0/pids"
cat > /dev/null; kill $p; : > "$0/off""#;

struct Helper(PathBuf);

impl Helper {
    fn new() -> (Fake, Player, Self) {
        let mut f = Fake::configured(1, |app| app);
        let port = f.listener.local_addr().unwrap().port();
        let dir = std::env::temp_dir().join(format!("camera-{}-{port}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // The SDK's driver reaps every child of this process, so its exit
        // status may be lost. Look for the result.
        let _ = Command::new("mkfifo").arg(dir.join("say")).status();
        assert!(dir.join("say").exists());
        // The first app connects too. Take that before the second one does.
        drop(f.accept());
        let file = dir.join("settings.json");
        fs::write(&file, json!({"host":"127.0.0.1","port":port}).to_string()).unwrap();
        let argv = ["sh", "-c", HELPER, dir.to_str().unwrap()].map(str::to_owned);
        f.ui = Driver::new(Remote::with_file(file).with_camera(argv.to_vec()));
        let p = Player::new(f.connect());
        (f, p, Self(dir))
    }

    fn wait(&self, name: &str) -> String {
        let end = Instant::now() + Duration::from_secs(3);
        loop {
            if let Ok(text) = fs::read_to_string(self.0.join(name)) {
                return text;
            }
            assert!(Instant::now() < end, "no {name}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn start(&self, f: &mut Fake) -> Value {
        f.ui.keys("shift+c");
        assert!(!f.ui.awake() && !self.0.join("setup").exists());
        f.ui.keys("enter");
        assert!(f.ui.awake());
        serde_json::from_str(&self.wait("setup")).unwrap()
    }

    fn say(&self, f: &mut Fake, line: &str) {
        fs::write(self.0.join("say"), format!("{line}\n")).unwrap();
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(5));
            f.ui.pump(10);
        }
    }

    fn off(&self, f: &Fake) {
        self.wait("off");
        assert!(!f.ui.awake());
        assert_ne!(f.ui.status().as_deref(), Some("On air"));
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn camera_opens_in_kodi_and_s_stops_both() {
    let (mut f, mut p, h) = Helper::new();
    let setup = h.start(&mut f);
    assert_eq!(setup["listen"], "127.0.0.1");
    assert_eq!(setup["kodi"], "127.0.0.1");
    assert_eq!(setup["sound"], false);
    let secret = setup["path"].as_str().unwrap().to_owned();
    assert_eq!(secret.len(), 32);
    screen(&mut f.ui, "camera-starting");
    assert_eq!(f.ui.title(), "Camera to TV");
    p.idle(&mut f);
    h.say(&mut f, "ready 4321");
    let asked = p.answer(&mut f, OPEN, json!("OK"));
    let url = format!("http://127.0.0.1:4321/{secret}/Zero%20camera.mkv");
    assert_eq!(asked, json!({"item":{"file":url}}));
    assert_eq!(f.ui.status().as_deref(), Some("Online"));
    p.item = Some(json!({"label":"Zero camera.mkv","file":url,"mediapath":url}));
    p.plays(&mut f, film(1, 1), "");
    h.say(&mut f, "live 1000");
    assert_eq!(f.ui.status().as_deref(), Some("On air"));
    screen(&mut f.ui, "camera-live");
    // Other letters do nothing here.
    f.ui.keys("h\nv\nr\nf\n8");
    p.idle(&mut f);
    f.ui.keys("s");
    p.answer(&mut f, "Player.Stop", json!("OK"));
    h.off(&f);
    assert_eq!(f.ui.title(), "Kodi Zero");
}

#[test]
fn camera_ends_with_the_app_the_viewer_or_a_refusal_and_leaves_other_videos_alone() {
    for case in ["back", "away", "gone", "refused", "crash", "busy"] {
        let (mut f, mut p, h) = Helper::new();
        h.start(&mut f);
        if case == "busy" {
            h.say(&mut f, "error busy");
            assert_eq!(f.ui.toast(), Some("Camera is in use. Close the Camera app"));
            h.off(&f);
            p.idle(&mut f);
            continue;
        }
        h.say(&mut f, "ready 4321");
        if case == "refused" {
            let v = p.next();
            assert_eq!(v["method"], OPEN);
            p.p.write(
                json!({"id":v["id"],"error":{"code":-32100,"message":"Failed"}})
                    .to_string()
                    .as_bytes(),
            );
            f.ui.pump(30);
            assert_eq!(f.ui.toast(), Some("Kodi cannot open the camera"));
            h.off(&f);
            continue;
        }
        p.answer(&mut f, OPEN, json!("OK"));
        // Somebody opened a film in Kodi meanwhile. It must go on.
        p.plays(&mut f, film(60, 1), "Film");
        match case {
            "back" => {
                f.ui.keys("esc");
            }
            "away" => {
                f.ui.pause();
            }
            "gone" => h.say(&mut f, "gone"),
            _ => {
                let pids = h.wait("pids");
                let _ = Command::new("kill")
                    .arg("-9")
                    .args(pids.split_whitespace())
                    .status();
                for _ in 0..20 {
                    std::thread::sleep(Duration::from_millis(5));
                    f.ui.pump(10);
                }
                assert!(!f.ui.awake());
            }
        }
        if case != "crash" {
            h.off(&f);
        }
        if case != "away" {
            p.idle(&mut f);
        }
        match case {
            "gone" => assert_eq!(f.ui.toast(), Some("Camera is off")),
            "crash" => assert_eq!(f.ui.toast(), Some("The camera stopped unexpectedly")),
            _ => {}
        }
    }
}

#[test]
fn each_reason_the_helper_gives_has_its_words() {
    for (word, text) in [
        ("missing", "No camera found"),
        ("software", "Needs the package python3-picamera2"),
        ("setup", "This camera cannot be set up for video"),
        ("busy", "Camera is in use. Close the Camera app"),
    ] {
        let (mut f, mut p, h) = Helper::new();
        h.start(&mut f);
        h.say(&mut f, &format!("error {word}"));
        assert_eq!(f.ui.toast(), Some(text));
        screen(&mut f.ui, &format!("camera-error-{word}"));
        h.off(&f);
        p.idle(&mut f);
    }
}

#[test]
fn zero_without_a_camera_does_not_offer_it() {
    const NONE: Option<&str> = Some("This Zero has no camera");
    let dir = std::env::temp_dir().join(format!("no-camera-{}", std::process::id()));
    let devices = dir.join("devices");
    fs::create_dir_all(&devices).unwrap();
    let file = dir.join("settings.json");
    let mut f = Fake::new();
    drop(f.accept());
    let port = f.listener.local_addr().unwrap().port();
    let settings = json!({"host":"127.0.0.1","port":port,"pins":["Camera"]});
    fs::write(&file, settings.to_string()).unwrap();
    f.ui = Driver::new(Remote::with_file(file).with_video_devices(devices.clone()));
    let _p = f.connect();
    // An empty list says nothing.
    f.ui.keys("shift+c");
    assert_eq!(f.ui.title(), "Camera to TV");
    f.ui.keys("esc");
    // The codec and a USB camera, but no sensor.
    fs::write(devices.join("video10"), "").unwrap();
    f.ui.pause().resume();
    let _p = f.connect();
    // The row is gone, so nothing is pinned.
    f.ui.keys("down 8").wait(900).keys("up 8");
    assert_eq!(f.ui.toast(), Some("Nothing pinned yet. 6 pins a row"));
    f.ui.keys("esc\nshift+c");
    assert_eq!(f.ui.toast(), NONE);
    assert_eq!(f.ui.title(), "Kodi Zero");
    screen(&mut f.ui, "camera-none");
    // A sensor brings the row and its pin back.
    fs::write(devices.join("v4l-subdev0"), "").unwrap();
    f.ui.pause().resume();
    let _p = f.connect();
    f.ui.keys("down 8").wait(900).keys("up 8\nenter");
    assert_eq!(f.ui.title(), "Camera to TV");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn sound_is_chosen_before_the_start_and_off_every_time() {
    let (mut f, mut p, h) = Helper::new();
    f.ui.keys("shift+c");
    screen(&mut f.ui, "camera-setup");
    // Back leaves the camera alone.
    f.ui.keys("esc");
    assert_eq!(f.ui.title(), "Kodi Zero");
    f.ui.keys("shift+c\ndown\nenter\nesc\nshift+c\ndown\nright\nleft\nright\nenter\nenter");
    screen(&mut f.ui, "camera-sound");
    assert!(!f.ui.awake() && !h.0.join("setup").exists());
    p.idle(&mut f);
    f.ui.keys("up\nenter");
    let setup: Value = serde_json::from_str(&h.wait("setup")).unwrap();
    assert_eq!(setup["sound"], true);
    h.say(&mut f, "ready 4321");
    p.answer(&mut f, OPEN, json!("OK"));
    h.say(&mut f, "live 1000");
    screen(&mut f.ui, "camera-sound-live");
    f.ui.keys("s");
    h.off(&f);
    // The next one is silent again.
    fs::remove_file(h.0.join("setup")).unwrap();
    assert_eq!(h.start(&mut f)["sound"], false);
}

#[test]
fn camera_screen_moves_with_the_printed_arrows_like_the_menu() {
    let (mut f, mut p, h) = Helper::new();
    // Sound on, up with the arrow on F, start.
    f.ui.keys("shift+c\nx\nenter\nf");
    screen(&mut f.ui, "camera-arrows");
    assert!(!f.ui.awake() && !h.0.join("setup").exists());
    f.ui.keys("enter");
    let setup: Value = serde_json::from_str(&h.wait("setup")).unwrap();
    assert_eq!(setup["sound"], true);
    f.ui.keys("s");
    h.off(&f);
    // Ways back. Other letters and digits do nothing.
    for back in ["z", "backspace", "esc"] {
        f.ui.keys("shift+c\n8\nv\nh\ns\nr\nx");
        assert_eq!(f.ui.title(), "Camera to TV");
        f.ui.keys(back);
        assert_eq!(f.ui.title(), "Kodi Zero", "{back}");
    }
    p.idle(&mut f);
}

#[test]
fn camera_goes_on_without_a_microphone() {
    let (mut f, mut p, h) = Helper::new();
    f.ui.keys("shift+c\ndown\nenter\nup\nenter");
    h.wait("setup");
    h.say(&mut f, "silent");
    assert_eq!(
        f.ui.toast(),
        Some("No microphone. Sending the picture only")
    );
    h.say(&mut f, "ready 4321");
    p.answer(&mut f, OPEN, json!("OK"));
    h.say(&mut f, "live 1000");
    assert_eq!(f.ui.status().as_deref(), Some("On air"));
}

#[test]
fn leaving_the_app_stops_the_camera_in_kodi_too() {
    let (mut f, mut p, h) = Helper::new();
    h.start(&mut f);
    h.say(&mut f, "ready 4321");
    let asked = p.answer(&mut f, OPEN, json!("OK"));
    let url = asked["item"]["file"].as_str().unwrap();
    p.item = Some(json!({"label":"Zero camera.mkv","file":url,"mediapath":url}));
    p.plays(&mut f, film(1, 1), "");
    f.ui.pause();
    h.off(&f);
    // The connection closes behind the request.
    assert_eq!(p.next()["method"], "Player.Stop");
}

#[test]
fn a_camera_that_falls_behind_is_opened_again() {
    let (mut f, mut p, h) = Helper::new();
    h.start(&mut f);
    h.say(&mut f, "ready 4321");
    let first = p.answer(&mut f, OPEN, json!("OK"));
    let url = first["item"]["file"].as_str().unwrap();
    p.item = Some(json!({"label":"Zero camera.mkv","file":url,"mediapath":url}));
    p.plays(&mut f, film(2, 1), "");
    h.say(&mut f, "live 1000");
    // Kodi's clock stands at 2 seconds while the stream goes on.
    f.ui.wait(1100);
    p.idle(&mut f);
    std::thread::sleep(Duration::from_millis(2000));
    // One read brings the clock, the next one acts on it.
    f.ui.wait(1100);
    p.idle(&mut f);
    f.ui.wait(1100);
    assert_eq!(p.answer(&mut f, OPEN, json!("OK")), first);
    assert_eq!(f.ui.toast(), Some("Camera fell behind. Opening it again"));
    // Not before the new stream has had its chance.
    std::thread::sleep(Duration::from_millis(1000));
    f.ui.wait(1100);
    p.idle(&mut f);
    // Paused in Kodi is not behind.
    p.plays(&mut f, film(2, 0), "");
    h.say(&mut f, "late");
    f.ui.wait(1100);
    p.idle(&mut f);
    // Kodi gave up on the stream: nothing plays.
    p.props = Value::Null;
    p.p.notify("Player.OnStop", json!({"end":true}));
    f.ui.pump(10).wait(1100);
    p.idle(&mut f);
    f.ui.wait(1100);
    assert_eq!(p.answer(&mut f, OPEN, json!("OK")), first);
    // A film opened by somebody else stays.
    p.item = None;
    p.plays(&mut f, film(60, 1), "Film");
    h.say(&mut f, "late");
    std::thread::sleep(Duration::from_millis(1700));
    f.ui.wait(1100);
    p.idle(&mut f);
}

#[test]
fn a_second_camera_right_after_the_first_is_still_stopped_in_kodi() {
    let (mut f, mut p, h) = Helper::new();
    // Kodi shows an older one under the same name.
    let old = "http://127.0.0.1:1/older/Zero%20camera.mkv";
    p.item = Some(json!({"label":"Zero camera.mkv","file":old,"mediapath":old}));
    p.plays(&mut f, film(1, 1), "");
    h.start(&mut f);
    h.say(&mut f, "ready 4321");
    let asked = p.answer(&mut f, OPEN, json!("OK"));
    let url = asked["item"]["file"].as_str().unwrap();
    p.item = Some(json!({"label":"Zero camera.mkv","file":url,"mediapath":url}));
    p.plays(&mut f, film(1, 1), "");
    f.ui.keys("s");
    p.answer(&mut f, "Player.Stop", json!("OK"));
    h.off(&f);
}

#[test]
fn camera_needs_kodi() {
    let (mut f, p, h) = Helper::new();
    drop(p);
    f.ui.pump(30).keys("shift+c");
    assert_eq!(f.ui.toast(), Some("Connect to Kodi first"));
    assert!(!h.0.join("setup").exists() && !f.ui.awake());
}

/// Modules in place of picamera2. The encoder fills its pipe with "frames".
const MODULES: &str = r#"
import os, sys, threading, time, types
class Device:
    def __init__(self): self.on = False
    @staticmethod
    def global_camera_info(): return [{}]
    def create_video_configuration(self, **kw): return kw
    def configure(self, kw): assert kw["transform"] == {"hflip": 1, "vflip": 1}
    def start(self): pass
    def start_encoder(self, encoder, output):
        assert not self.on
        self.on = True
        self.fd = int(output.partition(":")[2])
        self.thread = threading.Thread(target=self.fill, daemon=True)
        self.thread.start()
    def fill(self):
        while self.on:
            os.write(self.fd, b"frames" * 200)
            time.sleep(0.002)
    def stop_encoder(self):
        self.on = False
        self.thread.join()
def module(name, **kw):
    sys.modules[name] = m = types.ModuleType(name)
    m.__dict__.update(kw)
module("libcamera", Transform=dict)
module("picamera2", Picamera2=Device)
module("picamera2.encoders", H264Encoder=lambda **kw: kw)
class Output(str):
    def __new__(cls, name, **kw): return str.__new__(cls, name)
module("picamera2.outputs", PyavOutput=Output)
"#;

fn serve(kodi: &str, sound: &str) -> (Child, BufReader<std::process::ChildStdout>, u16) {
    let script = include_str!("../../src/camera.py");
    assert!(script.contains("\nGRACE = 5.0\n"));
    assert!(script.contains("\nSTUCK = 4.0\n"));
    let script = script
        .replace("\nGRACE = 5.0\n", "\nGRACE = 0.7\n")
        .replace("\nSTUCK = 4.0\n", "\nSTUCK = 0.8\n");
    let mut child = Command::new("python3")
        .args(["-I", "-c", &format!("{MODULES}\n{sound}\n{script}")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let setup = json!({"listen":"127.0.0.1","kodi":kodi,"path":"secret","sound":!sound.is_empty()});
    writeln!(child.stdin.as_mut().unwrap(), "{setup}").unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    out.read_line(&mut line).unwrap();
    if !sound.is_empty() {
        assert_eq!(line, "silent\n");
        line.clear();
        out.read_line(&mut line).unwrap();
    }
    let port = line.trim().strip_prefix("ready ").unwrap().parse().unwrap();
    (child, out, port)
}

fn get(port: u16, method: &str, path: &str) -> (String, BufReader<TcpStream>) {
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    // A stranger is cut off, maybe before this gets through.
    let _ = write!(s, "{method} {path} HTTP/1.1\r\nHost: x\r\n\r\n");
    let mut s = BufReader::new(s);
    let mut status = String::new();
    let _ = s.read_line(&mut status);
    (status, s)
}

#[test]
fn helper_serves_the_stream_the_way_kodi_opens_it() {
    const FILE: &str = "/secret/Zero%20camera.mkv";
    let (_child, mut out, port) = serve("127.0.0.1", "");
    assert!(get(port, "HEAD", FILE).0.contains(" 200 "));
    // Kodi looks into the stream, drops it and opens it again at once.
    let (status, probe) = get(port, "GET", FILE);
    assert!(status.contains(" 200 "));
    drop(probe);
    let (status, mut stream) = get(port, "GET", FILE);
    assert!(status.contains(" 200 "));
    let mut data = vec![0; 20_000];
    stream.read_exact(&mut data).unwrap();
    assert!(data.windows(12).any(|w| w == b"framesframes"));
    // Its questions about the folder and subtitles must not wait: whatever
    // they take is added to the delay of the picture.
    for path in ["/", "/secret/", "/secret/Zero%20camera.srt", "/other/x.mkv"] {
        let start = Instant::now();
        assert!(get(port, "GET", path).0.contains(" 404 "), "{path}");
        assert!(start.elapsed() < Duration::from_millis(500), "{path}");
    }
    let mut line = String::new();
    let feed = std::thread::spawn(move || {
        let end = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < end {
            stream.read_exact(&mut [0; 1000]).unwrap();
        }
    });
    out.read_line(&mut line).unwrap();
    assert_eq!(line, "live 1000\n");
    // The viewer left: the camera goes off by itself.
    feed.join().unwrap();
    line.clear();
    out.read_line(&mut line).unwrap();
    assert_eq!(line, "gone\n");
    line.clear();
    assert_eq!(out.read_line(&mut line).unwrap(), 0);
}

#[test]
fn helper_tells_a_missing_a_busy_and_an_unfit_camera_apart() {
    let fail = "def fail(*a, **kw): raise RuntimeError()";
    for (change, reason) in [
        ("Device.global_camera_info = lambda: []", "missing"),
        ("sys.modules['picamera2'] = None", "software"),
        ("Device.__init__ = fail", "busy"),
        ("Device.configure = fail", "setup"),
        ("Device.start = fail", "busy"),
    ] {
        let script = include_str!("../../src/camera.py");
        let mut child = Command::new("python3")
            .args([
                "-I",
                "-c",
                &format!("{MODULES}\n{fail}\n{change}\n{script}"),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let setup = json!({"listen":"127.0.0.1","kodi":"127.0.0.1","path":"secret"});
        writeln!(child.stdin.as_mut().unwrap(), "{setup}").unwrap();
        let mut said = String::new();
        let mut out = child.stdout.take().unwrap();
        out.read_to_string(&mut said).unwrap();
        let _ = child.wait();
        assert_eq!(said, format!("error {reason}\n"), "{change}");
    }
}

#[test]
fn helper_answers_only_kodi_and_ends_with_the_app() {
    let (mut child, mut out, port) = serve("127.0.0.2", "");
    assert_eq!(get(port, "GET", "/secret/Zero%20camera.mkv").0, "");
    drop(child.stdin.take());
    // Its output closes when it ends.
    let mut line = String::new();
    assert_eq!(out.read_line(&mut line).unwrap(), 0);
}

#[test]
fn helper_sends_the_picture_when_the_microphone_is_missing_or_stuck() {
    // Gh0st OS with the microphone off may leave the opening hanging.
    for open in ["raise OSError()", "time.sleep(60)"] {
        let sound = format!("def deaf(*a, **kw): {open}\nmodule('av', open=deaf)");
        let (_child, _out, port) = serve("127.0.0.1", &sound);
        let (status, mut stream) = get(port, "GET", "/secret/Zero%20camera.mkv");
        assert!(status.contains(" 200 "));
        stream.read_exact(&mut [0; 20_000]).unwrap();
    }
}

#[test]
fn helper_drops_a_viewer_that_takes_nothing_and_waits_for_the_next() {
    const FILE: &str = "/secret/Zero%20camera.mkv";
    let (_child, mut out, port) = serve("127.0.0.1", "");
    let (_, stuck) = get(port, "GET", FILE);
    let mut line = String::new();
    while line != "late\n" {
        line.clear();
        assert_ne!(out.read_line(&mut line).unwrap(), 0, "ended");
    }
    // Longer than after a viewer that left.
    std::thread::sleep(Duration::from_millis(1300));
    let (status, mut stream) = get(port, "GET", FILE);
    assert!(status.contains(" 200 "));
    stream.read_exact(&mut [0; 20_000]).unwrap();
    drop(stuck);
}

#[test]
fn shorter_delay_is_a_choice_that_a_slow_network_takes_back() {
    let (mut f, mut p, h) = Helper::new();
    f.ui.keys("shift+c\nx\nx\nenter");
    screen(&mut f.ui, "camera-quick");
    // It stays chosen, unlike the sound.
    f.ui.keys("z\nshift+c\nx\nenter\nz\nshift+c\nenter");
    let setup: Value = serde_json::from_str(&h.wait("setup")).unwrap();
    assert_eq!(setup["sound"], false);
    h.say(&mut f, "ready 4321");
    let asked = p.answer(&mut f, OPEN, json!("OK"));
    let secret = setup["path"].as_str().unwrap();
    let url = format!("http://127.0.0.1:4321/{secret}/quick/Zero%20camera.mkv");
    assert_eq!(asked, json!({"item":{"file":url}}));
    p.item = Some(json!({"label":"Zero camera.mkv","file":url,"mediapath":url}));
    p.plays(&mut f, film(2, 1), "");
    h.say(&mut f, "live 200");
    std::thread::sleep(Duration::from_millis(500));
    h.say(&mut f, "late");
    f.ui.wait(1100);
    let url = url.replace("/quick/", "/");
    assert_eq!(
        p.answer(&mut f, OPEN, json!("OK")),
        json!({"item":{"file":url}})
    );
    assert_eq!(
        f.ui.toast(),
        Some("Camera fell behind. Going back to the normal delay")
    );
}

/// Runs the helper's own classes with made-up frames.
const STAMPS: &str = r#"
class Base:
    def __init__(self): self.seen = []; self._container = self
    def outputframe(self, frame, keyframe=True, timestamp=None, packet=None, audio=False): self.seen.append(timestamp)
    def mux(self, packet): self.heard.append((packet.pts, packet.loud))
class Plane:
    buffer_size = 1920
    def update(self, data): assert data == bytes(1920); self.frame.loud = False
class Frame:
    samples, loud = 960, True
    def __init__(self, at): self.time = time.time() - time.clock_gettime(time.CLOCK_BOOTTIME) + at; self.planes = [Plane()]; self.planes[0].frame = self
class Track:
    def encode(self, frame): frame.dts = frame.pts; return [frame]
class Encoder: firsttimestamp = 5_000_000
video = quick(Base)()
for i in range(100): video.outputframe(b"", True, i * 40_000)
steps = [b - a for a, b in zip(video.seen, video.seen[1:])]
assert video.seen[0] == 0 and min(steps) > 10_000 and max(steps) == 40_000, steps
assert video.seen[-1] == 99 * 40_000 - 800_000
for rush in (True, False):
    out = with_sound(Base, rush)()
    out.heard, out.encoder, out.track = [], Encoder, Track()
    for i in range(200): out.hear(Frame(5.01 + i * 0.02))
    pts = [p / RATE for p, _ in out.heard]
    # Without gaps, on the same clock as the picture, silent while it rushes.
    assert all(abs(b - a - 0.02) < 0.004 for a, b in zip(pts, pts[1:])), pts
    end = 0.01 + 199 * 0.02 - 0.8 * rush
    assert abs(pts[-1] - end) < 0.025, (pts[-1], end)
    loud = [p / RATE for p, l in out.heard if l]
    assert abs(loud[0] - (0.4 if rush else 0.01)) < 0.03, loud[0]
"#;

#[test]
fn helper_squeezes_the_first_moments_of_picture_and_sound_alike() {
    let script = include_str!("../../src/camera.py");
    let script = script.strip_suffix("\nmain()\n").unwrap();
    let out = Command::new("python3")
        .args(["-I", "-c", &format!("{script}\n{STAMPS}")])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn helper_tells_how_old_the_stream_is() {
    for (path, age) in [("", "live 1000\n"), ("quick/", "live 200\n")] {
        let (_child, mut out, port) = serve("127.0.0.1", "");
        let (status, mut stream) = get(port, "GET", &format!("/secret/{path}Zero%20camera.mkv"));
        assert!(status.contains(" 200 "));
        std::thread::spawn(move || while stream.read_exact(&mut [0; 1000]).is_ok() {});
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        assert_eq!(line, age);
    }
}
