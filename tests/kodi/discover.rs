//! Kodi that announces itself on the network. The responder is on loopback.
use super::*;
use std::net::{SocketAddr, UdpSocket};

struct Net(UdpSocket);

impl Net {
    fn new() -> (Self, u16) {
        let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let port = s.local_addr().unwrap().port();
        (Self(s), port)
    }

    fn asked(&self) -> SocketAddr {
        let mut buf = [0; 512];
        let (len, from) = self.0.recv_from(&mut buf).expect("a question");
        let text = String::from_utf8_lossy(&buf[..len]).into_owned();
        assert!(text.contains("_xbmc-jsonrpc\u{4}") && text.contains("_xbmc-jsonrpc-h"));
        from
    }

    fn quiet(&self) {
        self.0.set_nonblocking(true).unwrap();
        assert!(self.0.recv_from(&mut [0; 512]).is_err());
        self.0.set_nonblocking(false).unwrap();
    }

    /// One Kodi with its TCP port and perhaps a web server.
    fn answer(&self, to: SocketAddr, instance: &str, port: u16, http: Option<u16>) {
        self.send(to, instance, [Some(port), http], true);
    }

    fn send(&self, to: SocketAddr, instance: &str, ports: [Option<u16>; 2], srv: bool) {
        let mut records = vec![];
        for (kind, port) in ["_xbmc-jsonrpc", "_xbmc-jsonrpc-h"].iter().zip(ports) {
            let Some(port) = port else { continue };
            let full = name(&[instance, kind, "_tcp", "local"]);
            records.push(record(&name(&[kind, "_tcp", "local"]), 12, &full));
            if !srv {
                continue;
            }
            let mut data = vec![0, 0, 0, 0];
            data.extend(port.to_be_bytes());
            data.extend(name(&["box", "local"]));
            records.push(record(&full, 33, &data));
        }
        let mut p = vec![0, 0, 0x84, 0, 0, 0, 0, records.len() as u8, 0, 0, 0, 0];
        p.extend(records.concat());
        self.0.send_to(&p, to).unwrap();
    }
}

fn name(labels: &[&str]) -> Vec<u8> {
    let mut out = vec![];
    for l in labels {
        out.push(l.len() as u8);
        out.extend(l.as_bytes());
    }
    out.push(0);
    out
}

fn record(owner: &[u8], kind: u16, data: &[u8]) -> Vec<u8> {
    let mut out = owner.to_vec();
    out.extend(kind.to_be_bytes());
    out.extend([0, 1, 0, 0, 0, 10]);
    out.extend((data.len() as u16).to_be_bytes());
    out.extend(data);
    out
}

struct Temp(std::path::PathBuf);

impl Temp {
    fn new(port: u16) -> Self {
        let file = format!("discover-{}-{port}.json", std::process::id());
        Self(std::env::temp_dir().join(file))
    }

    fn saved(&self) -> Value {
        serde_json::from_slice(&fs::read(&self.0).unwrap()).unwrap()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn first_run() -> (Fake, Net, Temp, u16) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let kodi = listener.local_addr().unwrap().port();
    let (net, port) = Net::new();
    let file = Temp::new(port);
    let ui = Driver::new(Remote::with_file(file.0.clone()).with_discovery(port));
    (Fake { listener, ui }, net, file, kodi)
}

#[test]
fn first_run_connects_to_a_found_kodi() {
    let (mut f, net, file, kodi) = first_run();
    let app = net.asked();
    screen(&mut f.ui, "found-searching");
    net.answer(app, "Kodi (Living room)", kodi, Some(8123));
    net.answer(app, "Study", 9090, None);
    // The same answer again adds nothing.
    net.answer(app, "Study", 9090, None);
    f.ui.pump(30);
    screen(&mut f.ui, "found");
    // The selection went to the first Kodi. Enter fills the form, Enter saves.
    f.ui.keys("enter");
    screen(&mut f.ui, "found-form");
    f.ui.keys("enter");
    let saved = &file.saved()["instances"];
    assert_eq!(saved.as_array().unwrap().len(), 1);
    assert_eq!(saved[0]["host"], "127.0.0.1");
    assert_eq!(saved[0]["port"], kodi);
    assert_eq!(saved[0]["http_port"], 8123);
    assert_eq!(saved[0]["name"], "Living room");
    f.connect();
    // Nobody asks once the list is closed.
    f.ui.wait(500);
    net.quiet();
}

#[test]
fn another_host_typed_over_a_found_one_keeps_nothing_of_it() {
    let (mut f, net, file, kodi) = first_run();
    net.answer(net.asked(), "TV", kodi, Some(8123));
    f.ui.pump(30).keys("enter\ntype 0\nenter");
    let saved = &file.saved()["instances"][0];
    assert_eq!(saved["host"], "127.0.0.10");
    assert_eq!(saved["name"], "");
    assert_eq!(saved["http_port"], 8080);
}

#[test]
fn the_search_goes_on_and_a_late_kodi_does_not_move_the_choice() {
    let (mut f, net, _file, kodi) = first_run();
    net.asked();
    f.ui.wait(1100);
    net.asked();
    f.ui.wait(2100);
    let app = net.asked();
    screen(&mut f.ui, "found-nothing");
    // The manual entry was chosen on purpose, so it stays chosen.
    f.ui.keys("x");
    net.answer(app, "TV", kodi, None);
    f.ui.pump(30).keys("enter\nenter");
    assert_eq!(f.ui.toast(), Some("Enter a host name or IP address"));
    // Back goes to the list with the rows found before.
    f.ui.wait(6000).keys("esc\nr\nenter\nenter");
    f.connect();
}

#[test]
fn the_search_stops_in_the_background() {
    let (mut f, net, _file, _) = first_run();
    net.asked();
    f.ui.pause();
    f.ui.wait(30_000);
    net.quiet();
    f.ui.resume();
    net.asked();
}

#[test]
fn adding_marks_a_saved_kodi_and_keeps_the_connection() {
    let (net, port) = Net::new();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let kodi = listener.local_addr().unwrap().port();
    let file = Temp::new(port);
    fs::write(
        &file.0,
        json!({"host":"127.0.0.1","port":kodi,"step":20}).to_string(),
    )
    .unwrap();
    let ui = Driver::new(Remote::with_file(file.0.clone()).with_discovery(port));
    let mut f = Fake { listener, ui };
    let mut p = f.connect();
    net.quiet();
    f.ui.keys("p\na");
    let app = net.asked();
    net.answer(app, "Kodi (elf)", kodi, Some(8080));
    net.answer(app, "Kodi (attic)", 9191, Some(8181));
    f.ui.pump(30);
    screen(&mut f.ui, "found-add");
    f.ui.keys("enter");
    assert_eq!(f.ui.toast(), Some("This Kodi is already in your list"));
    f.ui.keys("x\nenter\nenter\nesc\nh");
    p.answer("Input.Home", json!("OK"));
    let saved = &file.saved()["instances"];
    assert_eq!(saved.as_array().unwrap().len(), 2);
    assert_eq!(saved[1]["name"], "attic");
    assert_eq!(saved[1]["port"], 9191);
    assert_eq!(saved[1]["http_port"], 8181);
    net.quiet();
}

#[test]
fn an_answer_without_ports_does_not_replace_known_ones() {
    let (mut f, net, file, kodi) = first_run();
    let app = net.asked();
    net.answer(app, "TV", kodi, Some(8123));
    net.send(app, "TV", [Some(0), Some(0)], false);
    f.ui.pump(30).keys("enter\nenter");
    let saved = &file.saved()["instances"][0];
    assert_eq!(saved["port"], kodi);
    assert_eq!(saved["http_port"], 8123);
}

#[test]
fn a_kodi_with_the_host_name_of_a_saved_one_can_still_be_added() {
    let (net, port) = Net::new();
    let file = Temp::new(port);
    let settings = json!({"host":"box.invalid","port":9191,"step":20});
    fs::write(&file.0, settings.to_string()).unwrap();
    let mut ui = Driver::new(Remote::with_file(file.0.clone()).with_discovery(port));
    ui.keys("p\na");
    net.answer(net.asked(), "Kodi (box)", 9191, None);
    ui.pump(30);
    screen(&mut ui, "found-same-name");
    ui.keys("enter\nenter");
    let saved = &file.saved()["instances"];
    assert_eq!(saved.as_array().unwrap().len(), 2);
    assert_eq!(saved[1]["host"], "127.0.0.1");
}
