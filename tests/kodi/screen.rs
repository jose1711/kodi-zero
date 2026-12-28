//! Kodi's screen on Zero, with a stand-in for its web server and EventServer.
use super::features::{respond, Web};
use super::power::{action, quiet, udp};
use super::*;
use std::net::UdpSocket;

const MEMORY: &str = "/dev/shm/kodi-zero.png";
const DISK: &str = "special://temp/kodi-zero.png";
const LABEL: &str = "Window(home).Property(kodizero)";
const FIRST: &[u8] = include_bytes!("../data/ridge.jpg");
const SECOND: &[u8] = include_bytes!("../data/sunset.jpg");

fn fail(mut stream: TcpStream, status: &str) {
    write!(stream, "HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n").unwrap();
}

fn get(web: &Web, file: &str, width: u32) -> TcpStream {
    let (header, reader) = web.accept();
    let path = match file {
        MEMORY => "%252Fdev%252Fshm%252Fkodi-zero.png",
        _ => "special%253A%252F%252Ftemp%252Fkodi-zero.png",
    };
    let want = format!("GET /image/image%3A%2F%2F{path}%2F?width={width} HTTP");
    assert!(header.starts_with(&want), "{header}");
    reader.into_inner()
}

fn settings(web: &Web, kodi: &UdpSocket) {
    let port = kodi.local_addr().unwrap().port();
    for (name, value) in [
        ("services.esenabled", json!(true)),
        ("services.esallinterfaces", json!(true)),
        ("services.esport", json!(port)),
    ] {
        quiet(kodi);
        let asked = web.answer("Settings.GetSettingValue", json!({"value":value}));
        assert_eq!(asked, json!({"setting":name}));
    }
}

/// The commands for one picture, up to the moment the old one is gone.
fn shutter(web: &Web, kodi: &UdpSocket, file: &str) {
    assert_eq!(action(kodi), format!("TakeScreenshot({file})"));
    let mark = action(kodi);
    let mark = mark.strip_prefix("SetProperty(kodizero,").unwrap();
    let mark = mark.strip_suffix(",home)").unwrap();
    // Not yet: the mark is still the one of the last picture.
    for (n, seen) in ["", "older", mark].into_iter().enumerate() {
        let asked = web.answer("XBMC.GetInfoLabels", json!({ LABEL: seen }));
        assert_eq!(asked, json!({"labels":[LABEL]}), "{n}");
    }
}

/// Kodi's side of one picture.
fn shoot(web: &Web, kodi: &UdpSocket, picture: &[u8]) {
    shutter(web, kodi, MEMORY);
    // A file that is being written.
    fail(get(web, MEMORY, 640), "500 Internal Server Error");
    respond(get(web, MEMORY, 640), picture);
}

fn whole(ui: &mut Driver) -> Vec<u16> {
    ui.frame().pixels().to_vec()
}

fn wait(ui: &mut Driver, before: &[u16]) {
    let end = Instant::now() + Duration::from_secs(3);
    while whole(ui) == before {
        assert!(Instant::now() < end, "no picture");
        ui.pump(10);
    }
}

#[test]
fn the_screen_is_shown_controlled_and_enlarged() {
    let (mut f, _hosts, mut p, web) = Web::new();
    let kodi = udp();
    f.ui.keys("shift+s");
    screen(&mut f.ui, "screen-taking");
    let taking = whole(&mut f.ui);
    settings(&web, &kodi);
    shoot(&web, &kodi, FIRST);
    wait(&mut f.ui, &taking);
    let first = whole(&mut f.ui);
    if std::env::var_os("KODI_SHOTS").is_some() {
        f.ui.save(std::path::Path::new("dist/shots/screen.png"))
            .unwrap();
    }
    // The keys stand over the picture until 0 hides them.
    f.ui.keys("0");
    assert!(whole(&mut f.ui) != first);
    f.ui.keys("0");
    assert!(whole(&mut f.ui) == first);

    // Keys go to Kodi. One picture follows the last of them.
    f.ui.keys("x");
    p.answer("Input.Down", json!("OK"));
    f.ui.pump(10).wait(300).keys("z");
    p.answer("Input.Back", json!("OK"));
    f.ui.pump(10).wait(400);
    quiet(&kodi);
    assert!(web.0.accept().is_err());
    f.ui.wait(300);
    let waiting = whole(&mut f.ui);
    shoot(&web, &kodi, SECOND);
    wait(&mut f.ui, &waiting);
    let second = whole(&mut f.ui);
    assert!(second != first);

    f.ui.keys("esc");
    assert_eq!(f.ui.title(), "Living room");
    p.no_command();
    assert!(web.0.accept().is_err());
}

#[test]
fn a_part_of_a_large_picture_fills_the_screen() {
    let (mut f, _hosts, _p, web) = Web::new();
    let kodi = udp();
    f.ui.keys("shift+s");
    let taking = whole(&mut f.ui);
    settings(&web, &kodi);
    // The icon is square and larger than the screen of Zero.
    shoot(&web, &kodi, include_bytes!("../../icon.png"));
    wait(&mut f.ui, &taking);
    let all = whole(&mut f.ui);
    f.ui.keys("1");
    let corner = whole(&mut f.ui);
    f.ui.keys("5");
    let middle = whole(&mut f.ui);
    assert!(corner != all || middle != all);
    f.ui.keys("0");
    assert!(whole(&mut f.ui) == all);
}

#[test]
fn what_is_wrong_is_said_and_tab_tries_again() {
    let (mut f, _hosts, _p, web) = Web::new();
    let kodi = udp();
    f.ui.keys("shift+s");
    let taking = whole(&mut f.ui);
    web.answer("Settings.GetSettingValue", json!({"value":false}));
    wait(&mut f.ui, &taking);
    screen(&mut f.ui, "screen-refused");
    quiet(&kodi);
    let refused = whole(&mut f.ui);
    f.ui.keys("tab");
    settings(&web, &kodi);
    shoot(&web, &kodi, FIRST);
    wait(&mut f.ui, &refused);
    assert_eq!(f.ui.toast(), None);
}

#[test]
fn leaving_stops_it_before_kodi_is_asked() {
    let (mut f, _hosts, mut p, web) = Web::new();
    let kodi = udp();
    f.ui.keys("shift+s");
    let (request, stream) = web.post("Settings.GetSettingValue");
    f.ui.keys("esc");
    respond(
        stream,
        json!({"id":request["id"],"result":{"value":true}})
            .to_string()
            .as_bytes(),
    );
    f.ui.pump(60);
    assert!(web.0.accept().is_err());
    quiet(&kodi);
    p.no_command();
}

#[test]
fn a_question_for_text_leads_to_the_remote() {
    let (mut f, _hosts, mut p, _web) = Web::new();
    f.ui.keys("shift+s");
    p.notify(
        "Input.OnInputRequested",
        json!({"type":"keyboard","title":"Search","value":""}),
    );
    f.ui.pump(20).keys("type abc\nenter");
    assert_eq!(p.recv("Input.SendText")["params"]["text"], "abc");
}

/// Opens the screen and answers for the first picture.
fn opened() -> (Fake, Hosts, Peer, Web, UdpSocket) {
    let (mut f, hosts, p, web) = Web::new();
    let kodi = udp();
    f.ui.keys("shift+s");
    let taking = whole(&mut f.ui);
    settings(&web, &kodi);
    shoot(&web, &kodi, FIRST);
    wait(&mut f.ui, &taking);
    (f, hosts, p, web, kodi)
}

#[test]
fn a_kodi_without_that_folder_uses_its_own() {
    let (mut f, _hosts, _p, web) = Web::new();
    let kodi = udp();
    f.ui.keys("shift+s");
    let taking = whole(&mut f.ui);
    settings(&web, &kodi);
    shutter(&web, &kodi, MEMORY);
    fail(get(&web, MEMORY, 640), "404 Not Found");
    shutter(&web, &kodi, DISK);
    respond(get(&web, DISK, 640), FIRST);
    wait(&mut f.ui, &taking);
    // It is remembered.
    let first = whole(&mut f.ui);
    f.ui.keys("tab");
    shutter(&web, &kodi, DISK);
    respond(get(&web, DISK, 640), SECOND);
    wait(&mut f.ui, &first);
}

#[test]
fn pictures_come_by_themselves_until_a_stops_them() {
    let (mut f, _hosts, mut p, web, kodi) = opened();
    assert!(!f.ui.awake());
    f.ui.keys("a");
    assert!(f.ui.awake());
    let mut before = whole(&mut f.ui);
    for picture in [SECOND, FIRST, SECOND] {
        shoot(&web, &kodi, picture);
        wait(&mut f.ui, &before);
        before = whole(&mut f.ui);
        quiet(&kodi);
        f.ui.wait(800);
    }
    // One more is on its way, and the last.
    f.ui.keys("a");
    assert!(!f.ui.awake());
    // The dot shows now.
    let before = whole(&mut f.ui);
    shoot(&web, &kodi, FIRST);
    wait(&mut f.ui, &before);
    f.ui.wait(2000);
    quiet(&kodi);
    assert!(web.0.accept().is_err());

    // Trouble stops it too, and so does leaving.
    f.ui.keys("a");
    shutter(&web, &kodi, MEMORY);
    fail(get(&web, MEMORY, 640), "401 Unauthorized");
    let end = Instant::now() + Duration::from_secs(3);
    while f.ui.awake() {
        assert!(Instant::now() < end);
        f.ui.pump(10);
    }
    assert!(f.ui.toast().is_some());
    f.ui.keys("a");
    assert!(f.ui.awake());
    f.ui.keys("esc");
    assert!(!f.ui.awake());
    p.no_command();
}

#[test]
fn s_keeps_the_picture_in_full_size_and_does_not_stop_the_film() {
    let (mut f, hosts, mut p, web, _kodi) = opened();
    let folder = hosts.file.with_extension("home").join("Pictures/Kodi");
    let png = include_bytes!("../../icon.png");
    f.ui.keys("s");
    respond(get(&web, MEMORY, 1920), png);
    let end = Instant::now() + Duration::from_secs(3);
    while f.ui.toast().is_none() {
        assert!(Instant::now() < end);
        f.ui.pump(10);
    }
    assert_eq!(f.ui.toast(), Some("Saved in Pictures/Kodi"));
    let files: Vec<_> = fs::read_dir(&folder).unwrap().flatten().collect();
    assert_eq!(files.len(), 1);
    let name = files[0].file_name().into_string().unwrap();
    assert!(
        name.starts_with("kodi-20") && name.ends_with(".png"),
        "{name}"
    );
    assert_eq!(fs::read(files[0].path()).unwrap(), png);
    p.no_command();

    // Half a picture is not kept.
    f.ui.wait(5000).keys("s");
    respond(get(&web, MEMORY, 1920), &png[..png.len() / 2]);
    let end = Instant::now() + Duration::from_secs(3);
    while f.ui.toast() != Some("Cannot read the picture from Kodi") {
        assert!(Instant::now() < end);
        f.ui.pump(10);
    }
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    fs::remove_dir_all(hosts.file.with_extension("home")).unwrap();
}

#[test]
fn a_lost_connection_lets_the_display_go_dark() {
    let (mut f, _hosts, p, _web, _kodi) = opened();
    f.ui.keys("a");
    assert!(f.ui.awake());
    drop(p);
    let end = Instant::now() + Duration::from_secs(3);
    while f.ui.awake() {
        assert!(Instant::now() < end);
        f.ui.pump(10);
    }
}
