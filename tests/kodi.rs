use gh0st_app::gfx::color::hex;
use gh0st_app::testing::Driver;
use gh0st_app::{codes, Target};
use kodi_zero::Remote;
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

struct Fake {
    listener: TcpListener,
    ui: Driver,
}

impl Fake {
    fn new() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let path = std::env::temp_dir().join(format!(
            "loopback-{}-{}.json",
            std::process::id(),
            addr.port()
        ));
        fs::write(
            &path,
            json!({"host":addr.ip().to_string(),"port":addr.port(),"step":20}).to_string(),
        )
        .unwrap();
        let ui = Driver::new(Remote::with_file(path.clone()));
        fs::remove_file(path).unwrap();
        Self { listener, ui }
    }

    fn accept(&mut self) -> Peer {
        let end = Instant::now() + Duration::from_secs(2);
        loop {
            self.ui.pump(10);
            if let Ok((socket, _)) = self.listener.accept() {
                socket
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .unwrap();
                socket.set_nodelay(true).unwrap();
                self.ui.pump(10);
                return Peer(BufReader::new(socket));
            }
            assert!(Instant::now() < end, "connection deadline");
        }
    }

    fn connect(&mut self) -> Peer {
        let mut p = self.accept();
        p.answer("JSONRPC.SetConfiguration", json!({}));
        p.gui(10000);
        p.answer("Player.GetActivePlayers", json!([]));
        self.ui.pump(20);
        assert_eq!(self.ui.status().as_deref(), Some("Online"));
        p
    }
}

struct Peer(BufReader<TcpStream>);

impl Peer {
    fn recv(&mut self, expected: &str) -> Value {
        let v = loop {
            let v = serde_json::Deserializer::from_reader(&mut self.0)
                .into_iter::<Value>()
                .next()
                .expect("EOF")
                .unwrap();
            if v["method"] == expected {
                break v;
            }
            // Periodic state reads can interleave with any action.
            let result = match v["method"].as_str() {
                Some("GUI.GetProperties") => json!({}),
                Some("Player.GetActivePlayers") => json!([]),
                _ => panic!("expected {expected}, received {v}"),
            };
            self.write(
                json!({"jsonrpc":"2.0","id":v["id"],"result":result})
                    .to_string()
                    .as_bytes(),
            );
        };
        assert_eq!(v["jsonrpc"], "2.0");
        v
    }

    fn write(&mut self, bytes: &[u8]) {
        self.0.get_mut().write_all(bytes).unwrap();
    }

    fn answer(&mut self, method: &str, result: Value) -> Value {
        let v = self.recv(method);
        self.write(
            json!({"jsonrpc":"2.0","id":v["id"],"result":result})
                .to_string()
                .as_bytes(),
        );
        v["params"].clone()
    }

    fn gui(&mut self, id: i64) {
        self.answer("GUI.GetProperties",json!({"currentwindow":{"id":id,"label":"Filmy"},"currentcontrol":{"label":"Kŕdeľ ďatľov učí koňa spievať"}}));
    }

    fn notify(&mut self, method: &str, data: Value) {
        self.write(
            json!({"jsonrpc":"2.0","method":method,"params":{"data":data,"sender":"test"}})
                .to_string()
                .as_bytes(),
        );
    }

    fn quiet(&mut self) {
        self.0.get_ref().set_nonblocking(true).unwrap();
        assert_eq!(
            self.0.fill_buf().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
        self.0.get_ref().set_nonblocking(false).unwrap();
    }
}

fn screen(d: &mut Driver, name: &str) {
    let issues = d.lint();
    assert!(issues.is_empty(), "{name} {issues:?}");
    assert!(
        d.frame().pixels().contains(&hex("#17b2e7")),
        "{name} missing Kodi blue"
    );
    if std::env::var_os("KODI_SHOTS").is_some() {
        let dir = std::path::Path::new("dist/shots");
        fs::create_dir_all(dir).unwrap();
        d.save(&dir.join(format!("{name}.png"))).unwrap();
    }
}

#[test]
fn first_run_and_invalid_host() {
    let path = std::env::temp_dir().join(format!("missing-{}.json", std::process::id()));
    let mut d = Driver::new(Remote::with_file(path));
    assert_eq!(d.title(), "Kodi setup");
    screen(&mut d, "setup");
    d.keys("enter");
    assert_eq!(d.toast(), Some("Enter a host name or IP address"));
    screen(&mut d, "toast");
    d.keys("type fxc8z\ntab").wait(5000);
    assert!(!d.menu_open());
    assert_eq!(d.idle_wakes(5000), 0);
}

#[test]
fn split_utf8_joined_messages_and_text_lifecycle() {
    let mut f = Fake::new();
    let mut p = f.accept();
    p.answer("JSONRPC.SetConfiguration", json!({}));
    let gui = p.recv("GUI.GetProperties");
    let active = p.recv("Player.GetActivePlayers");
    let msg = format!(
        "{}{}{}",
        json!({"id":gui["id"],"result":{}}),
        json!({"id":active["id"],"result":[]}),
        json!({"method":"Input.OnInputRequested","params":{"data":{"type":"keyboard","title":"Hľadať film","value":"Žilina "}}})
    );
    let split = msg.find('Ž').unwrap() + 1;
    p.write(&msg.as_bytes()[..split]);
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "Kodi Zero");
    p.write(&msg.as_bytes()[split..]);
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "Kodi text");
    screen(&mut f.ui, "text");
    f.ui.keys("type fxzc8\nspace\nenter");
    assert_eq!(
        p.answer("Input.SendText", json!("OK")),
        json!({"text":"Žilina fxzc8 ","done":true})
    );
    p.notify(
        "Input.OnInputRequested",
        json!({"type":"numericpassword","title":"PIN","value":"123456"}),
    );
    f.ui.pump(20);
    screen(&mut f.ui, "password");
    let masked = f.ui.frame().pixels().to_vec();
    p.notify(
        "Input.OnInputRequested",
        json!({"type":"numericpassword","title":"PIN","value":"654321"}),
    );
    f.ui.pump(20);
    assert_eq!(masked, f.ui.frame().pixels());
    p.notify("Input.OnInputFinished", Value::Null);
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "Kodi Zero");
    f.ui.wait(800).keys("t\ntype abc\nesc");
    assert_eq!(f.ui.title(), "Kodi Zero");
    f.ui.keys("5\ntype abc\nenter");
    assert_eq!(p.answer("Input.SendText", json!("OK"))["text"], "abc");
    assert!(f.ui.toast().unwrap().contains("open Kodi"));
}

#[test]
fn disconnect_never_replays_offline_keys_and_pause_stops_traffic() {
    let mut f = Fake::new();
    let p = f.connect();
    drop(p);
    f.ui.pump(20);
    assert_eq!(f.ui.status().as_deref(), Some("Offline"));
    screen(&mut f.ui, "offline");
    f.ui.keys("enter\ns\nf");
    assert_eq!(f.ui.toast(), Some("Offline. Command dropped"));
    f.ui.wait(1000);
    let mut p = f.connect();
    p.quiet();
    f.ui.keys("h");
    p.answer("Input.Home", json!("OK"));
    f.ui.pump(10).pause().wait(15000);
    assert!(p.0.fill_buf().unwrap().is_empty());
    assert!(f.listener.accept().is_err());
    f.ui.resume();
    f.connect().quiet();
}

#[test]
fn any_received_bytes_restart_the_silence_timeout() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.wait(1000);
    p.recv("GUI.GetProperties");
    f.ui.wait(6000);
    assert_eq!(f.ui.status().as_deref(), Some("Online"));
    p.quiet();
    p.notify("GUI.OnScreensaverActivated", Value::Null);
    f.ui.pump(20).wait(6000);
    assert_eq!(f.ui.status().as_deref(), Some("Online"));
    p.write(br#"{"id":"#);
    f.ui.pump(20).wait(9000);
    assert_eq!(f.ui.status().as_deref(), Some("Online"));
    p.quiet();
    f.ui.wait(1100);
    assert_eq!(f.ui.status().as_deref(), Some("Offline"));
    f.ui.wait(1000);
    f.connect().quiet();
}

#[test]
fn slow_remote_cannot_accumulate_held_keys() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("down f").wait(850).keys("up f");
    p.answer("Input.Up", json!("OK"));
    f.ui.pump(20);
    p.quiet();
    f.ui.keys("down space").wait(700).keys("up space");
    assert_eq!(
        p.answer("Input.ExecuteAction", json!("OK"))["action"],
        "playpause"
    );
    p.quiet();
}

#[test]
fn remote_screens_routing_and_player_updates() {
    let mut f = Fake::new();
    let mut p = f.connect();
    let d = &mut f.ui;
    screen(d, "browse");
    d.keys("8");
    assert!(d.menu_open());
    screen(d, "menu");
    d.keys("esc\nhelp");
    screen(d, "help");
    d.keys("esc\np");
    assert_eq!(d.title(), "Kodi setup");
    screen(d, "settings");
    d.keys("esc\nfn+c");
    p.answer("Input.Right", json!("OK"));
    p.notify("Player.OnPlay", json!({}));
    d.pump(20).wait(150);
    p.gui(12005);
    p.answer(
        "Player.GetActivePlayers",
        json!([{"playerid":0,"type":"audio"},{"playerid":1,"type":"video"}]),
    );
    d.pump(20);
    let params=p.answer("Player.GetProperties",json!({"speed":1,"time":{"minutes":21,"seconds":45},"totaltime":{"minutes":49,"seconds":37}}));
    assert_eq!(params["playerid"], 1);
    p.answer("Player.GetItem",json!({"item":{"showtitle":"Tajomstvá starého mesta","season":2,"episode":3,"title":"Kľúč od zamknutých dverí v podkroví"}}));
    d.pump(20);
    screen(d, "video");
    assert!(hint(d, codes::SPACE) && hint(d, codes::C) && hint(d, codes::ENTER));
    assert!(!hint(d, codes::F));
    d.keys("c");
    assert_eq!(
        p.answer("Player.Seek", json!({})),
        json!({"playerid":1,"value":{"seconds":20}})
    );
    d.keys("enter");
    p.answer("Input.ShowOSD", json!("OK"));
    d.pump(20).wait(150);
    p.gui(12006);
    p.answer(
        "Player.GetActivePlayers",
        json!([{"playerid":0,"type":"audio"}]),
    );
    d.pump(20);
    p.answer(
        "Player.GetProperties",
        json!({"speed":0,"time":{"minutes":1,"seconds":55},"totaltime":{"minutes":3,"seconds":38}}),
    );
    p.answer(
        "Player.GetItem",
        json!({"item":{"artist":["Štefan a priatelia"],"title":"Cez hory a doliny"}}),
    );
    d.pump(20);
    screen(d, "music");
    d.keys("c");
    p.answer("Input.Right", json!("OK"));
    d.keys("n\nd\na");
    assert_eq!(
        p.answer("Player.SetSubtitle", json!("OK")),
        json!({"playerid":0,"subtitle":"next","enable":true})
    );
    assert_eq!(
        p.answer("Player.SetSubtitle", json!("OK"))["subtitle"],
        "off"
    );
    assert_eq!(
        p.answer("Player.SetAudioStream", json!("OK"))["stream"],
        "next"
    );
}

#[test]
fn live_channel_then_long_selection_after_stop() {
    let mut f = Fake::new();
    let mut p = f.connect();
    let d = &mut f.ui;
    p.notify("Player.OnAVStart", json!({}));
    d.pump(20).wait(150);
    p.gui(12005);
    p.answer(
        "Player.GetActivePlayers",
        json!([{"type":"video","playerid":1}]),
    );
    d.pump(20);
    p.answer(
        "Player.GetProperties",
        json!({"live":true,"speed":1,"time":{"minutes":9,"seconds":12},"percentage":27.0}),
    );
    p.answer(
        "Player.GetItem",
        json!({"item":{"type":"channel","channel":"Kanál 7","title":"Správy z regiónov"}}),
    );
    d.pump(20);
    screen(d, "live");
    d.keys("s");
    assert_eq!(p.answer("Player.Stop", json!("OK"))["playerid"], 1);
    p.notify("Player.OnStop", json!({}));
    d.pump(20).wait(150);
    p.answer("GUI.GetProperties",json!({"currentwindow":{"id":10000,"label":"Dokumentárne filmy a prírodopisné seriály"},"currentcontrol":{"label":"Pozorovanie vzácnych živočíchov v chránených oblastiach Nízkych Tatier počas letných mesiacov"}}));
    p.answer("Player.GetActivePlayers", json!([]));
    d.pump(20);
    screen(d, "long-selection");
}

#[test]
fn unresponsive_on_start_and_oversized_input_drop_the_session() {
    let mut f = Fake::new();
    let mut p = f.accept();
    p.recv("JSONRPC.SetConfiguration");
    p.recv("GUI.GetProperties");
    p.recv("Player.GetActivePlayers");
    f.ui.keys("enter");
    assert_eq!(f.ui.toast(), Some("Offline. Command dropped"));
    p.quiet();
    f.ui.wait(10100);
    assert_eq!(f.ui.status().as_deref(), Some("Offline"));
    f.ui.wait(1000);
    let mut p = f.connect();
    p.write(&vec![b'{'; 131073]);
    f.ui.pump(50);
    assert_eq!(f.ui.status().as_deref(), Some("Offline"));
}

#[test]
fn volume_and_rpc_errors_are_visible() {
    let mut f = Fake::new();
    let mut p = f.connect();
    for (key, value) in [("b", "increment"), ("v", "decrement")] {
        f.ui.keys(key);
        assert_eq!(
            p.answer("Application.SetVolume", json!(75))["volume"],
            value
        );
        f.ui.pump(20);
        assert_eq!(f.ui.toast(), Some("Volume 75%"));
    }
    f.ui.keys("m");
    assert_eq!(
        p.answer("Application.SetMute", json!(true))["mute"],
        "toggle"
    );
    f.ui.pump(20);
    assert_eq!(f.ui.toast(), Some("Muted"));
    f.ui.keys("backspace");
    let v = p.recv("Input.Back");
    p.write(
        json!({"jsonrpc":"2.0","id":v["id"],"error":{"code":-32100}})
            .to_string()
            .as_bytes(),
    );
    f.ui.pump(20);
    assert_eq!(f.ui.toast(), Some("Kodi rejected the command"));
}

#[test]
fn reconnect_does_not_turn_typing_into_commands_or_replay_text() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("t\ntype fx");
    p.quiet();
    drop(p);
    f.ui.pump(20).wait(1000);
    let mut p = f.connect();
    assert_eq!(f.ui.title(), "Kodi text");
    f.ui.keys("type zc\nesc");
    p.quiet();
    drop(p);
    f.ui.pump(20).keys("t\ntype abc\nenter");
    assert_eq!(f.ui.toast(), Some("Offline. Command dropped"));
    f.ui.wait(1000);
    f.connect().quiet();
}

fn hint(d: &mut Driver, code: u16) -> bool {
    d.hits().iter().any(|(_, t)| *t == Target::Key(code))
}

#[test]
fn requested_draft_survives_disconnect_failed_enter_and_pause() {
    let mut f = Fake::new();
    let mut p = f.connect();
    p.notify(
        "Input.OnInputRequested",
        json!({"type":"password","title":"PIN","value":"1"}),
    );
    f.ui.pump(20).keys("type 23");
    drop(p);
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "Kodi text");
    f.ui.keys("type s\nenter");
    assert_eq!(f.ui.title(), "Kodi text");
    f.ui.wait(1000);
    let mut p = f.connect();
    p.quiet();
    f.ui.pause().wait(15000).resume();
    let mut p = f.connect();
    assert_eq!(f.ui.title(), "Kodi text");
    f.ui.keys("type f");
    p.quiet();
    f.ui.keys("enter");
    assert_eq!(p.answer("Input.SendText", json!("OK"))["text"], "123sf");
}

#[test]
fn finished_field_guards_held_keys_and_continued_typing() {
    for manual in [true, false] {
        let mut f = Fake::new();
        let mut p = f.connect();
        if manual {
            f.ui.keys("t");
        } else {
            p.notify(
                "Input.OnInputRequested",
                json!({"type":"keyboard","value":""}),
            );
            f.ui.pump(20).keys("down f");
        }
        p.notify("Input.OnInputFinished", Value::Null);
        f.ui.pump(20);
        assert_eq!(f.ui.title(), "Kodi Zero");
        if !manual {
            f.ui.wait(750).keys("up f");
        }
        f.ui.keys("type s")
            .wait(350)
            .keys("type 78s")
            .wait(350)
            .keys("space\nenter");
        assert!(!f.ui.menu_open());
        assert_eq!(f.ui.toast(), None);
        p.gui(10000);
        p.quiet();
        f.ui.wait(800).keys("h");
        p.answer("Input.Home", json!("OK"));
    }
}

#[test]
fn guard_survives_switching_away() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("t");
    p.notify("Input.OnInputFinished", Value::Null);
    f.ui.pump(20).pause().wait(5000).resume();
    let mut p = f.connect();
    f.ui.keys("s\nspace");
    p.quiet();
    assert_eq!(f.ui.toast(), None);
}

#[test]
fn offline_enter_keeps_manual_draft_until_explicit_retry() {
    let mut f = Fake::new();
    drop(f.connect());
    f.ui.pump(20).keys("t\ntype abc\nenter");
    assert_eq!(f.ui.title(), "Kodi text");
    f.ui.wait(1000);
    let mut p = f.connect();
    p.quiet();
    f.ui.keys("enter");
    assert_eq!(p.answer("Input.SendText", json!("OK"))["text"], "abc");
}

#[test]
fn busy_enter_keeps_draft() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys(&"h\n".repeat(12)).keys("t\na\nenter");
    assert_eq!(f.ui.title(), "Kodi text");
    for _ in 0..12 {
        p.answer("Input.Home", json!("OK"));
    }
    f.ui.pump(20).keys("enter");
    assert_eq!(p.answer("Input.SendText", json!("OK"))["text"], "a");
}

#[test]
fn existing_kodi_fields_need_no_notification_or_warning() {
    for id in [10103, 10109] {
        let mut f = Fake::new();
        let mut p = f.accept();
        p.answer("JSONRPC.SetConfiguration", json!({}));
        p.gui(id);
        p.answer("Player.GetActivePlayers", json!([]));
        f.ui.pump(20).keys("t\nesc").wait(1000);
        p.gui(id);
        f.ui.pump(20);
        assert_eq!(f.ui.title(), "Kodi Zero");
        f.ui.keys("t\n1\nenter");
        assert_eq!(p.answer("Input.SendText", json!("OK"))["text"], "1");
        assert_eq!(f.ui.toast(), None);
    }
}

#[test]
fn osd_and_music_menu_prioritize_selection_and_keep_playback() {
    for (id, kind, window, selection, title, shot) in [
        (
            12901,
            "video",
            "Ovládanie videa",
            "Zvuk a titulky",
            "Tajomstvá starého mesta",
            "video-osd",
        ),
        (
            10502,
            "audio",
            "Hudba",
            "Obľúbené skladby",
            "Cez hory a doliny",
            "music-menu",
        ),
    ] {
        let mut f = Fake::new();
        let mut p = f.accept();
        p.answer("JSONRPC.SetConfiguration", json!({}));
        p.gui(id);
        p.answer(
            "Player.GetActivePlayers",
            json!([{"type":kind,"playerid":1}]),
        );
        let d = &mut f.ui;
        d.pump(20);
        p.answer(
            "Player.GetProperties",
            json!({"speed":1,"time":{"minutes":2,"seconds":7},"totaltime":{"minutes":5}}),
        );
        p.answer("Player.GetItem", json!({"item":{"title":title}}));
        d.pump(20);
        let before = d.frame().pixels().to_vec();
        d.wait(1000);
        p.answer(
            "GUI.GetProperties",
            json!({"currentwindow":{"id":id,"label":window},"currentcontrol":{"label":selection}}),
        );
        d.pump(20);
        screen(d, shot);
        let width = d.frame().width() as usize;
        let selection_area = 25 * width..70 * width;
        assert!(
            before[selection_area.clone()] != d.frame().pixels()[selection_area],
            "selection should change the top of the screen"
        );
        assert!(hint(d, codes::F) && hint(d, codes::BACKSPACE) && hint(d, codes::ENTER));
        d.keys("7");
        assert_eq!(
            p.answer("Player.PlayPause", json!({"speed":0}))["playerid"],
            1
        );
    }
}

#[test]
fn slow_addon_then_response_resumes_polling_on_same_socket() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.wait(1000);
    let request = p.recv("GUI.GetProperties");
    p.notify("Player.OnPlay", json!({}));
    f.ui.pump(20).wait(8100);
    p.quiet();
    p.write(
        json!({"jsonrpc":"2.0","id":request["id"],"result":{"currentwindow":{"id":10000}}})
            .to_string()
            .as_bytes(),
    );
    f.ui.pump(20);
    p.gui(10000);
    p.answer("Player.GetActivePlayers", json!([]));
    f.ui.pump(20).keys("enter");
    p.answer("Input.Select", json!("OK"));
    assert!(f.listener.accept().is_err());
}
