//! Kodi's screen on Zero, with a stand-in for its web server and EventServer.
use super::features::{respond, Web};
use super::power::{action, quiet, udp};
use super::*;
use std::net::UdpSocket;

const SHOT: &str = "TakeScreenshot(special://temp/kodi-zero.png,sync)";
const PATH: &str =
    "GET /image/image%3A%2F%2Fspecial%253A%252F%252Ftemp%252Fkodi-zero.png%2F?width=";
const FIRST: &[u8] = include_bytes!("../data/ridge.jpg");
const SECOND: &[u8] = include_bytes!("../data/sunset.jpg");

fn saved(mut stream: TcpStream, status: &str, time: &str) {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nLast-Modified: {time}\r\nContent-Length: 0\r\n\r\n"
    )
    .unwrap();
}

fn get(web: &Web, width: u32) -> TcpStream {
    let (header, reader) = web.accept();
    assert!(
        header.starts_with(&format!("{PATH}{width} HTTP")),
        "{header}"
    );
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

/// Kodi's side of one picture, saved at `time` after `before`.
fn shoot(web: &Web, kodi: &UdpSocket, before: &str, time: &str, picture: &[u8]) {
    settings(web, kodi);
    saved(get(web, 2), "200 OK", before);
    assert_eq!(action(kodi), SHOT);
    // Still the old one, then a file that is being written.
    saved(get(web, 2), "200 OK", before);
    saved(get(web, 2), "500 Internal Server Error", time);
    let stream = get(web, 640);
    saved(stream, "500 Internal Server Error", time);
    respond(get(web, 640), picture);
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
    shoot(&web, &kodi, "Mon, 1", "Mon, 2", FIRST);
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
    shoot(&web, &kodi, "Mon, 2", "Mon, 3", SECOND);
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
    // The icon is square and larger than the screen of Zero.
    shoot(&web, &kodi, "", "Mon, 2", include_bytes!("../../icon.png"));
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
    shoot(&web, &kodi, "Mon, 1", "Mon, 2", FIRST);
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
