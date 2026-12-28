use super::features::{body, wait_change, Web};
use super::*;

const CORE: &str = "%2Fstorage%2F.kodi%2Ftemp%2Fkodi.log";
const OSMC: &str = "%2Fhome%2Fosmc%2F.kodi%2Ftemp%2Fkodi.log";
const HOME: &str = "%2Fhome%2Fkodi%2F.kodi%2Ftemp%2Fkodi.log";
const LIB: &str = "%2Fvar%2Flib%2Fkodi%2F.kodi%2Ftemp%2Fkodi.log";

fn open(d: &mut Driver) {
    d.keys("8").keys(&"down\n".repeat(10)).keys("enter");
    assert!(!d.menu_open());
}

fn start() -> (Fake, Peer, Web) {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    l.set_nonblocking(true).unwrap();
    let mut f = Fake::with_http(l.local_addr().unwrap().port());
    let p = f.connect();
    open(&mut f.ui);
    assert_eq!(f.ui.title(), "Kodi log");
    (f, p, Web(l))
}

fn get(web: &Web, path: &str) -> TcpStream {
    let (header, s) = web.accept();
    assert!(header.starts_with(&format!("GET /vfs/{path} HTTP/1.1\r\n")));
    assert_eq!(
        header
            .lines()
            .filter(|l| *l == "Range: bytes=-131072")
            .count(),
        1
    );
    s.into_inner()
}

fn tail(mut s: TcpStream, data: &[u8]) {
    let len = data.len();
    write!(s,"HTTP/1.1 206 Partial Content\r\nContent-Type: text/plain\r\nContent-Range: bytes 0-{}/{len}\r\nContent-Length: {len}\r\n\r\n",len-1).unwrap();
    s.write_all(data).unwrap();
}

fn status(mut s: TcpStream, code: u16) {
    write!(s, "HTTP/1.1 {code} Error\r\nContent-Length: 0\r\n\r\n").unwrap();
}

fn entry(i: usize, level: &str, msg: &str) -> String {
    format!("2026-12-26 08:52:{i:02}.674 T:12448    {level} <general>: {msg}\n")
}

fn demo() -> String {
    let mut data = (0..23)
        .map(|i| entry(i, "info", &format!("Opening video {i}")))
        .collect::<String>();
    data += &entry(23, "warning", "Stream buffer low");
    data += &entry(24, "info", "Playing Wide Open Plains");
    data += &entry(25, "error", "Script failed");
    data +=
        "Traceback (most recent call last)\n  File demo.py, line 27\nValueError: Unknown station\n";
    data += &entry(26, "info", "Player stopped");
    data
}

#[test]
fn filter_scroll_hold_refresh_returns_to_tail_and_no_polling() {
    let (mut f, mut p, web) = start();
    let d = &mut f.ui;
    screen(d, "log-loading");
    let loading = body(d);
    tail(get(&web, CORE), demo().as_bytes());
    wait_change(d, &loading);
    screen(d, "log-all");
    let end = body(d);
    assert!(end.contains(&hex("#ff6b6b")));
    assert!(end == body(d.keys("x\ng")));
    let prev = body(d.keys("r"));
    assert!(prev != end);
    assert!(end == body(d.keys("down")));
    assert!(prev == body(d.keys("up")));
    let page = body(d.keys("left"));
    assert!(prev != page);
    assert!(prev == body(d.keys("g")));
    assert!(page == body(d.keys("d")));
    d.keys("down d").wait(1000).keys("up d");
    let first = body(d);
    assert!(page != first);
    assert!(body(d.keys("left\nup")) == first);
    d.keys("e");
    screen(d, "log-filter");
    let issues = body(d);
    assert!(issues.contains(&hex("#f0b84a")) && issues.contains(&hex("#ff6b6b")));
    assert!(end == body(d.keys("e")));
    d.keys("d\nf\nenter");
    assert!(loading == body(d));
    tail(get(&web, CORE), demo().as_bytes());
    wait_change(d, &loading);
    assert!(end == body(d));
    d.wait(2000).pump(20);
    assert!(web.0.accept().is_err());
    p.gui(10000);
    p.quiet();
    d.keys("esc");
    assert_eq!(d.title(), "Kodi Zero");
}

#[test]
fn paths_cache_only_in_instance_and_late_reply_is_ignored() {
    let (mut f, hosts, _old, web) = Web::new();
    open(&mut f.ui);
    status(get(&web, CORE), 404);
    let loading = body(&mut f.ui);
    tail(get(&web, OSMC), demo().as_bytes());
    wait_change(&mut f.ui, &loading);
    f.ui.keys("f");
    let mut stale = get(&web, OSMC);
    f.ui.keys("esc\nw");
    let _next = hosts.connect(&mut f, 1);
    open(&mut f.ui);
    let new = get(&web, CORE);
    let pending = body(&mut f.ui);
    // Esc may already have closed the socket.
    let _ =
        stale.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-2/3\r\n\r\nold");
    f.ui.pump(40);
    assert!(body(&mut f.ui) == pending);
    tail(new, b"Second server");
    wait_change(&mut f.ui, &pending);
    assert!(!hosts.saved().to_string().contains("kodi.log"));
}

#[test]
fn a_desktop_kodi_tells_its_folder_and_it_is_remembered() {
    let (mut f, _p, web) = start();
    let d = &mut f.ui;
    let loading = body(d);
    for path in [CORE, OSMC, HOME, LIB] {
        status(get(&web, path), 404);
    }
    let params = web.answer(
        "Addons.GetAddons",
        json!({"addons":[
            {"addonid":"skin.estuary","path":"/usr/share/kodi/addons/skin.estuary"},
            {"addonid":"plugin.demo","path":"/home/demo user/.kodi/addons/plugin.demo"},
        ]}),
    );
    assert_eq!(params, json!({"enabled":"all","properties":["path"]}));
    let own = "%2Fhome%2Fdemo%20user%2F.kodi%2Ftemp%2Fkodi.log";
    tail(get(&web, own), demo().as_bytes());
    wait_change(d, &loading);
    let shown = body(d);
    d.keys("f");
    tail(get(&web, own), demo().as_bytes());
    wait_change(d, &loading);
    assert!(body(d) == shown);
    assert!(web.0.accept().is_err());
}

#[test]
fn missing_denied_closed_and_ignored_range_are_distinct() {
    let (mut f, _p, web) = start();
    let d = &mut f.ui;
    let loading = body(d);
    for path in [CORE, OSMC, HOME, LIB] {
        status(get(&web, path), 404);
    }
    web.answer("Addons.GetAddons", json!({"addons":[]}));
    wait_change(d, &loading);
    screen(d, "log-missing");
    let missing = body(d);
    d.keys("f");
    status(get(&web, CORE), 403);
    wait_change(d, &loading);
    screen(d, "log-denied");
    let denied = body(d);
    assert!(denied != missing);
    // Kodi's answer for a file outside its media sources.
    d.keys("f");
    status(get(&web, CORE), 401);
    wait_change(d, &loading);
    assert!(body(d) == denied);
    d.keys("f");
    drop(get(&web, CORE));
    wait_change(d, &loading);
    let closed = body(d);
    assert!(closed != denied && closed != missing);
    d.keys("f");
    let mut ignored = get(&web, CORE);
    ignored
        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 8000000\r\n\r\n")
        .unwrap();
    wait_change(d, &loading);
    assert!(body(d) != closed);
    screen(d, "log-no-range");
    assert!(web.0.accept().is_err());
}

#[test]
fn empty_filter_long_line_and_invalid_utf8() {
    let (mut f, _p, web) = start();
    let d = &mut f.ui;
    let loading = body(d);
    get(&web, CORE)
        .write_all(b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */0\r\n\r\n")
        .unwrap();
    wait_change(d, &loading);
    screen(d, "log-empty");
    d.keys("f");
    let mut data = entry(5, "info", &format!("{} end", "Mountain12345".repeat(90))).into_bytes();
    data.extend_from_slice(b"Bad byte: \xff\n");
    tail(get(&web, CORE), &data);
    wait_change(d, &loading);
    screen(d, "log-long");
    d.keys("e");
    screen(d, "log-no-issues");
}

#[test]
fn offline_does_not_fetch() {
    let (mut f, p, web) = start();
    let mut pending = get(&web, CORE);
    drop(p);
    f.ui.pump(40).keys("f");
    assert_eq!(f.ui.status().as_deref(), Some("Offline"));
    screen(&mut f.ui, "log-offline");
    let _ = pending.write_all(b"HTTP/1.1 404 Missing\r\n\r\n");
    f.ui.pump(30);
    assert!(web.0.accept().is_err());
}

#[test]
fn partial_range_masks_before_render_and_reloading_drops_previous_content() {
    let (mut f, _p, web) = start();
    let d = &mut f.ui;
    let loading = body(d);
    let mut s = get(&web, CORE);
    let raw = format!(
        "cut-off-credential/playlist\n{}",
        entry(7, "warning", "Stream /live/name/private/7")
    );
    let len = raw.len();
    let header = format!(
        "HTTP/1.1 206 Partial Content\r\ncontent-range: bytes 500-{}/{}\r\n\r\n",
        499 + len,
        500 + len
    );
    for chunk in header.as_bytes().chunks(12) {
        s.write_all(chunk).unwrap();
    }
    s.write_all(raw.as_bytes()).unwrap();
    wait_change(d, &loading);
    let sanitized = body(d);
    assert!(sanitized.contains(&hex("#f0b84a")));
    d.keys("esc");
    open(d);
    assert!(loading == body(d));
    tail(
        get(&web, CORE),
        entry(7, "warning", "Stream /live/***").as_bytes(),
    );
    wait_change(d, &loading);
    assert!(sanitized == body(d));
}

#[test]
fn esc_cancels_stalled_download_and_no_more_paths_are_attempted() {
    use std::io::Read;
    let (mut f, _p, web) = start();
    let mut s = get(&web, CORE);
    s.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-499/500\r\n\r\npart")
        .unwrap();
    f.ui.keys("esc");
    assert_eq!(f.ui.title(), "Kodi Zero");
    let mut data = [0; 8];
    match s.read(&mut data) {
        Ok(0) => {}
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
        other => panic!("expected cancellation, got {other:?}"),
    }
    assert!(web.0.accept().is_err());
}
