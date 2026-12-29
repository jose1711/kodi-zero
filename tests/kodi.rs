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
        Self::with_http(8080)
    }

    fn with_http(http: u16) -> Self {
        Self::configured(http, |app| app)
    }

    fn configured(http: u16, configure: impl FnOnce(Remote) -> Remote) -> Self {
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
            json!({"host":addr.ip().to_string(),"port":addr.port(),"http_port":http,"step":20})
                .to_string(),
        )
        .unwrap();
        let ui = Driver::new(configure(Remote::with_file(path.clone())));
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

    fn before_volume(&mut self) -> Peer {
        let mut p = self.accept();
        let config = p.answer("JSONRPC.SetConfiguration", json!({}));
        assert_eq!(
            config["notifications"],
            json!({"application":true,"player":true,"input":true})
        );
        p.gui(10000);
        p.answer("Player.GetActivePlayers", json!([]));
        p
    }

    fn connect(&mut self) -> Peer {
        let mut p = self.before_volume();
        p.volume(100, false);
        self.ui.pump(20);
        assert_eq!(self.ui.status().as_deref(), Some("Online"));
        p
    }
}

struct Peer(BufReader<TcpStream>);

impl Peer {
    fn volume(&mut self, level: u8, muted: bool) {
        assert_eq!(
            self.answer(
                "Application.GetProperties",
                json!({"volume":level,"muted":muted})
            ),
            json!({"properties":["volume","muted"]})
        );
    }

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

    fn video_addons(&mut self, result: Value) -> Value {
        let params = self.answer("Addons.GetAddons", result);
        assert_eq!(
            self.answer("Addons.GetAddons", json!({"addons":[]})),
            json!({"type":"xbmc.addon.audio","properties":["name","enabled","thumbnail"]})
        );
        params
    }

    fn gui(&mut self, id: i64) {
        self.answer("GUI.GetProperties",json!({"currentwindow":{"id":id,"label":"Films"},"currentcontrol":{"label":"A flock of woodpeckers teaches a horse to sing"}}));
    }

    fn keep_alive(&mut self, ui: &mut Driver, seconds: usize) {
        for tick in 1..=seconds {
            ui.wait(1000);
            self.gui(10000);
            if tick % 4 == 0 {
                self.answer("Player.GetActivePlayers", json!([]));
            }
            ui.pump(3);
        }
    }

    fn notify(&mut self, method: &str, data: Value) {
        self.write(
            json!({"jsonrpc":"2.0","method":method,"params":{"data":data,"sender":"test"}})
                .to_string()
                .as_bytes(),
        );
    }

    /// Nothing but periodic state reads has arrived: no command was sent.
    fn no_command(&mut self) {
        loop {
            self.0.get_ref().set_nonblocking(true).unwrap();
            let more = self.0.fill_buf().is_ok_and(|b| !b.is_empty());
            self.0.get_ref().set_nonblocking(false).unwrap();
            if !more {
                return;
            }
            let v = serde_json::Deserializer::from_reader(&mut self.0)
                .into_iter::<Value>()
                .next()
                .unwrap()
                .unwrap();
            let result = match v["method"].as_str() {
                Some("GUI.GetProperties") => json!({"currentwindow":{"id":10000}}),
                Some("Player.GetActivePlayers") => json!([]),
                _ => panic!("unexpected {v}"),
            };
            self.write(json!({"id":v["id"],"result":result}).to_string().as_bytes());
        }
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
    shot(d, name);
}

/// Also for a picture that hides the app's own colours.
fn shot(d: &mut Driver, name: &str) {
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
    // Nothing found: the only row is the manual entry.
    d.keys("enter");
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
    p.volume(100, false);
    let msg = format!(
        "{}{}{}",
        json!({"id":gui["id"],"result":{}}),
        json!({"id":active["id"],"result":[]}),
        json!({"method":"Input.OnInputRequested","params":{"data":{"type":"keyboard","title":"Search for a film","value":"Café "}}})
    );
    let split = msg.find('é').unwrap() + 1;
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
        json!({"text":"Café fxzc8 ","done":true})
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
    f.ui.keys("t\ntype abc\nenter");
    assert_eq!(p.answer("Input.SendText", json!("OK"))["text"], "abc");
    assert!(f.ui.toast().unwrap().contains("open Kodi"));
}

// Check the SDK's actual hit areas, including the menu on the right.
fn chip_slots(ui: &mut Driver) -> Vec<u8> {
    let mut keys = Vec::new();
    let mut right = 0;
    for (rect, target) in ui.hits() {
        if let Target::Chip(n) = target {
            assert!(rect.x >= right && rect.right() <= 320, "chip {n}: {rect:?}");
            right = rect.right();
            keys.push(n);
        }
    }
    keys
}

#[test]
fn remote_chips_run_once_even_when_held() {
    for (key, method, params) in [
        (4, "Input.Back", json!({})),
        (
            5,
            "Addons.GetAddons",
            json!({"type":"xbmc.addon.video","properties":["name","enabled","thumbnail"]}),
        ),
        (6, "Input.Home", json!({})),
    ] {
        let mut f = Fake::new();
        let mut p = f.connect();
        assert_eq!(chip_slots(&mut f.ui), [4, 5, 6, 7, 8]);
        f.ui.keys(&format!("down {key}"))
            .wait(800)
            .keys(&format!("up {key}"));
        assert_eq!(p.recv(method)["params"], params);
        if key == 5 {
            assert_eq!(p.recv(method)["params"]["type"], "xbmc.addon.audio");
        }
        assert_eq!(f.ui.title(), if key == 5 { "Add-ons" } else { "Kodi Zero" });
        assert!(!f.ui.quit());
        p.quiet();
    }
}

#[test]
fn four_types_in_fields_and_keeps_local_navigation_outside_the_remote() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("p\n7\n4");
    assert!(f.ui.dialog().is_some());
    f.ui.keys("esc\n4");
    assert_eq!(f.ui.title(), "Kodi Zero");
    f.ui.keys("1");
    p.answer("System.GetProperties", json!({}));
    f.ui.pump(15).keys("4");
    assert_eq!(f.ui.title(), "Kodi Zero");
    f.ui.keys("t\n4\n5\n6\n7\nenter");
    assert_eq!(p.recv("Input.SendText")["params"]["text"], "4567");
    f.ui.keys("backspace");
    p.recv("Input.Back");
    p.quiet();
}

#[test]
fn esc_stays_with_the_shell_and_never_sends_kodi_back() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.listen().shell_hello(&["5"]).keys("esc");
    assert!(!f.ui.quit());
    assert!(f.ui.heard().iter().any(|m| m == "close-hint"));
    f.ui.keys("down esc");
    p.keep_alive(&mut f.ui, 3);
    assert_eq!(
        f.ui.heard().iter().filter(|m| *m == "close-hint").count(),
        1
    );
    p.quiet();
    // The shell sends SIGTERM after the hold.
    f.ui.terminate();
    assert!(f.ui.quit());
    p.closed_without_more_requests();
}

#[test]
fn disconnect_never_replays_offline_keys_and_pause_stops_traffic() {
    let mut f = Fake::new();
    let p = f.connect();
    drop(p);
    f.ui.pump(20);
    assert_eq!(f.ui.status().as_deref(), Some("Offline"));
    screen(&mut f.ui, "offline");
    assert_eq!(chip_slots(&mut f.ui), [8]);
    f.ui.keys("4\n5\n6\n7");
    assert_eq!(f.ui.title(), "Kodi Zero");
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
    f.ui.keys("down r").wait(850).keys("up r");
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
    p.answer("Player.GetItem",json!({"item":{"showtitle":"Secrets of the Old Town","season":2,"episode":3,"title":"The Key to the Locked Door in the Attic"}}));
    d.pump(20);
    screen(d, "video");
    assert_eq!(chip_slots(d), [4, 5, 6, 7, 8]);
    assert!(hint(d, codes::SPACE) && hint(d, 32) && hint(d, codes::F));
    assert!(!hint(d, codes::ENTER));
    d.keys("g");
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
        json!({"item":{"artist":["Stephen and Friends"],"title":"Over Hills and Valleys"}}),
    );
    d.pump(20);
    screen(d, "music");
    d.keys("g");
    p.answer("Input.Right", json!("OK"));
    d.keys("n\na");
    assert_eq!(
        p.answer("Player.SetSubtitle", json!("OK")),
        json!({"playerid":0,"subtitle":"next","enable":true})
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
        json!({"item":{"type":"channel","channel":"Channel 7","title":"News from the Regions"}}),
    );
    d.pump(20);
    screen(d, "live");
    d.keys("s");
    assert_eq!(p.answer("Player.Stop", json!("OK"))["playerid"], 1);
    p.notify("Player.OnStop", json!({}));
    d.pump(20).wait(150);
    p.answer("GUI.GetProperties",json!({"currentwindow":{"id":10000,"label":"Documentaries and nature series"},"currentcontrol":{"label":"Watching rare animals in the protected areas of the Low Mountains during the summer months"}}));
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
    p.recv("Application.GetProperties");
    f.ui.keys("enter");
    assert_eq!(f.ui.toast(), Some("Offline. Command dropped"));
    p.quiet();
    f.ui.wait(10100);
    assert_eq!(f.ui.status().as_deref(), Some("Offline"));
    f.ui.wait(1000);
    let mut p = f.connect();
    for _ in 0..16 {
        p.write(&vec![b'{'; 65536]);
        f.ui.pump(10);
    }
    p.write(b"{");
    f.ui.pump(50);
    assert_eq!(f.ui.toast(), Some("Kodi reply exceeds 1 MiB"));
    assert_eq!(f.ui.status().as_deref(), Some("Offline"));
}

// Bottom hint row, above the SDK chips. All four keys must remain usable.
fn sound_row(d: &mut Driver) -> Vec<u16> {
    for code in [47, 48, 50, 2] {
        // Linux input codes for V, B, M and 1
        assert!(hint(d, code), "missing hint for key code {code}");
    }
    d.frame().pixels()[130 * 320..150 * 320].to_vec()
}

#[test]
fn volume_snapshot_notifications_and_reconnect_without_polling() {
    let mut f = Fake::new();
    let mut p = f.before_volume();
    f.ui.pump(20);
    let unknown = sound_row(&mut f.ui);
    p.volume(100, false);
    f.ui.pump(20);
    let max = sound_row(&mut f.ui);
    assert!(max != unknown);
    let event = "Application.OnVolumeChanged";
    p.notify(event, json!({"volume":0,"muted":false}));
    f.ui.pump(20);
    let zero = sound_row(&mut f.ui);
    assert!(zero != max && zero != unknown);
    p.notify(event, json!({"volume":0,"muted":true}));
    f.ui.pump(20);
    let muted = sound_row(&mut f.ui);
    assert!(muted != zero);
    p.notify(event, json!({"volume":101,"muted":null}));
    f.ui.pump(20);
    assert!(sound_row(&mut f.ui) == muted);
    p.keep_alive(&mut f.ui, 8);
    p.quiet();
    drop(p);
    f.ui.pump(20).wait(1000);
    let mut p = f.before_volume();
    f.ui.pump(20);
    assert!(sound_row(&mut f.ui) == unknown);
    p.volume(0, true);
    f.ui.pump(20);
    assert!(sound_row(&mut f.ui) == muted);
    p.notify(event, json!({"volume":100,"muted":false}));
    f.ui.pump(20);
    assert!(sound_row(&mut f.ui) == max);
    assert_eq!(f.ui.toast(), None);
}

#[test]
fn menu_volume_actions_send_one_command_each() {
    for (steps, method, params, result) in [
        (1, "Application.SetVolume", json!({"volume":95}), json!(74)),
        (2, "Application.SetVolume", json!({"volume":100}), json!(76)),
        (
            3,
            "Application.SetMute",
            json!({"mute":"toggle"}),
            json!(true),
        ),
    ] {
        let mut f = Fake::new();
        let mut p = f.connect();
        f.ui.keys("8").keys(&"down\n".repeat(steps)).keys("enter");
        assert!(!f.ui.menu_open());
        assert_eq!(p.answer(method, result), params);
        f.ui.pump(20);
        p.quiet();
    }
}

#[test]
fn volume_and_rpc_errors_are_visible() {
    let mut f = Fake::new();
    let mut p = f.connect();
    for (key, value, level) in [("v", 95, 0), ("b", 5, 100)] {
        let before = sound_row(&mut f.ui);
        f.ui.keys(key);
        assert_eq!(
            p.answer("Application.SetVolume", json!(level))["volume"],
            value
        );
        f.ui.pump(20);
        assert!(sound_row(&mut f.ui) != before);
        assert_eq!(f.ui.toast(), None);
    }
    let before = sound_row(&mut f.ui);
    f.ui.keys("m");
    assert_eq!(
        p.answer("Application.SetMute", json!(true))["mute"],
        "toggle"
    );
    p.notify(
        "Application.OnVolumeChanged",
        json!({"volume":100,"muted":true}),
    );
    f.ui.pump(20);
    assert!(sound_row(&mut f.ui) != before);
    assert_eq!(f.ui.toast(), None);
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
fn a_mute_over_cec_is_read_later_because_the_answer_is_out_of_date() {
    let mut f = Fake::new();
    let mut p = f.connect();
    let loud = sound_row(&mut f.ui);
    let mut muted = None;
    for now in [true, false, true, false] {
        let before = sound_row(&mut f.ui);
        f.ui.keys("m");
        // Kodi 21 answers before the TV has it, and never notifies.
        p.answer("Application.SetMute", json!(!now));
        f.ui.pump(20);
        assert!(sound_row(&mut f.ui) == before);
        for state in [!now, now] {
            f.ui.wait(1000);
            p.volume(100, state);
            p.no_command();
            f.ui.pump(20);
        }
        let row = sound_row(&mut f.ui);
        if now {
            assert!(row != loud);
            assert!(muted.get_or_insert_with(|| row.clone()) == &row);
        } else {
            assert!(row == loud);
        }
        // Then it stops asking.
        f.ui.wait(1000).pump(5);
        p.no_command();
        f.ui.pump(20);
    }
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
fn input_opened_while_away_is_offered_once_after_each_reconnect() {
    for (id, name) in [(10103, "found-keyboard"), (10109, "found-number-pad")] {
        let mut f = Fake::new();
        let p = f.connect();
        f.ui.pause();
        drop(p); // Kodi announces the input to nobody.
        f.ui.wait(5000).resume();
        let mut p = f.accept();
        p.answer("JSONRPC.SetConfiguration", json!({}));
        p.gui(id);
        p.answer("Player.GetActivePlayers", json!([]));
        p.volume(83, false);
        f.ui.pump(20);
        assert_eq!(f.ui.title(), "Kodi text");
        f.ui.keys("type 12");
        screen(&mut f.ui, name);
        // Esc wins over later polls of the same open dialog.
        f.ui.keys("esc").wait(1000);
        p.gui(id);
        f.ui.pump(20);
        assert_eq!(f.ui.title(), "Kodi Zero");
        f.ui.keys("t\ntype 4321\nenter");
        assert_eq!(p.answer("Input.SendText", json!("OK"))["text"], "4321");
        assert_ne!(f.ui.toast(), Some("Text needs an open Kodi input field"));
        // The next one is announced as usual.
        p.notify("Input.OnInputFinished", Value::Null);
        p.notify("Input.OnInputRequested", json!({"title":"Next"}));
        f.ui.pump(20);
        assert_eq!(f.ui.title(), "Kodi text");
    }
}

#[test]
fn escaped_announced_input_is_not_reopened_by_the_next_poll() {
    let mut f = Fake::new();
    let mut p = f.connect();
    p.notify("Input.OnInputRequested", json!({"title":"PIN"}));
    f.ui.pump(20).keys("esc").wait(1000);
    p.gui(10109);
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "Kodi Zero");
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
        p.volume(100, false);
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
            "Video controls",
            "Audio and subtitles",
            "Secrets of the Old Town",
            "video-osd",
        ),
        (
            10502,
            "audio",
            "Music",
            "Favourite songs",
            "Over Hills and Valleys",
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
        p.volume(100, false);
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
        assert!(hint(d, 19) && hint(d, codes::F) && hint(d, codes::Z));
        d.keys("7");
        assert_eq!(
            p.answer("Player.PlayPause", json!({"speed":0}))["playerid"],
            1
        );
        p.quiet();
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

const LIVING: &str = "Living room";
const LONG: &str = "Bedroom upstairs by the big bookcase and the reading chair";
const STUDY: &str = "Study";

struct Hosts {
    file: std::path::PathBuf,
    sockets: Vec<TcpListener>,
}

impl Hosts {
    fn start(names: &[&str], active: usize) -> (Fake, Self) {
        Self::with_http(names, active, 8080)
    }

    fn with_http(names: &[&str], active: usize, http: u16) -> (Fake, Self) {
        Self::with_network(names, active, http, 0, String::new())
    }

    fn with_network(
        names: &[&str],
        active: usize,
        http: u16,
        wake: u16,
        arp: String,
    ) -> (Fake, Self) {
        let sockets: Vec<_> = names
            .iter()
            .map(|_| {
                let socket = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
                socket.set_nonblocking(true).unwrap();
                socket
            })
            .collect();
        let file = std::env::temp_dir().join(format!(
            "hosts-{}-{}.json",
            std::process::id(),
            sockets[0].local_addr().unwrap().port()
        ));
        let items: Vec<_> = names
            .iter()
            .zip(&sockets)
            .map(|(name, s)| {
                let addr = s.local_addr().unwrap();
                json!({"host":addr.ip().to_string(),"port":addr.port(),"name":name,"http_port":http})
            })
            .collect();
        let data = if names.len() == 1 {
            json!({"host":items[0]["host"],"port":items[0]["port"],"step":23})
        } else {
            json!({"instances":items,"active":active,"step":15})
        };
        fs::write(&file, data.to_string()).unwrap();
        let f = Fake {
            listener: sockets[active].try_clone().unwrap(),
            ui: Driver::new(
                Remote::with_file(file.clone())
                    .with_loopback_wake(wake, arp)
                    .with_image_helper(env!("CARGO_BIN_EXE_kodi-zero").into()),
            ),
        };
        (f, Self { file, sockets })
    }

    fn connect(&self, f: &mut Fake, index: usize) -> Peer {
        f.listener = self.sockets[index].try_clone().unwrap();
        f.connect()
    }

    fn saved(&self) -> Value {
        serde_json::from_slice(&fs::read(&self.file).unwrap()).unwrap()
    }
}

impl Drop for Hosts {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.file);
        let _ = fs::remove_file(self.file.with_extension("recent.json"));
    }
}

impl Peer {
    fn closed_without_more_requests(&mut self) {
        assert!(self.0.fill_buf().unwrap().is_empty());
    }
}

#[test]
fn one_host_explains_add_and_first_save_migrates_without_reconnecting() {
    let (mut f, hosts) = Hosts::start(&[""], 0);
    let old = fs::read_to_string(&hosts.file).unwrap();
    assert!(hosts.saved().get("instances").is_none());
    let mut p = f.connect();
    assert_eq!(f.ui.title(), "Kodi Zero");
    f.ui.keys("w");
    assert!(f.ui.toast().unwrap().contains("Press P"));
    f.ui.keys("p\nesc");
    assert_eq!(fs::read_to_string(&hosts.file).unwrap(), old);
    f.ui.keys("p\nenter\ntab\ntab\ntype Blue Room\nenter\nesc\nh");
    p.answer("Input.Home", json!("OK"));
    assert_eq!(hosts.saved()["instances"][0]["name"], "Blue Room");
    assert_eq!(hosts.saved()["step"], 23);
    assert_eq!(hosts.saved()["active"], 0);
}

#[test]
fn two_hosts_drop_pending_and_offline_commands_and_restore_last_target() {
    let (mut f, hosts) = Hosts::start(&[LIVING, STUDY], 0);
    let mut old = f.connect();
    assert_eq!(f.ui.title(), LIVING);
    screen(&mut f.ui, "named-remote");
    f.ui.keys("down r");
    old.recv("Input.Up"); // deliberately leave the command unacknowledged
    f.ui.keys("w\ns");
    assert_eq!(f.ui.title(), STUDY);
    assert_eq!(f.ui.status().as_deref(), Some("Linking"));
    assert_eq!(f.ui.toast(), Some("Offline. Command dropped"));
    old.closed_without_more_requests();
    let mut new = hosts.connect(&mut f, 1);
    f.ui.wait(650).keys("up r");
    new.quiet();
    f.ui.keys("g");
    new.answer("Input.Right", json!("OK"));
    f.ui.pump(10).pause().wait(3000).resume();
    new.closed_without_more_requests();
    let mut resumed = hosts.connect(&mut f, 1);
    f.ui.keys("h");
    resumed.answer("Input.Home", json!("OK"));
    assert_eq!(hosts.saved()["active"], 1);
    f.ui = Driver::new(Remote::with_file(hosts.file.clone()));
    assert_eq!(f.ui.title(), STUDY);
    hosts.connect(&mut f, 1).quiet();
    assert!(hosts.sockets[0].accept().is_err());
}

#[test]
fn manage_screens_fit_long_names_and_dialogs() {
    let (mut f, _hosts) = Hosts::start(&[LIVING, LONG, STUDY], 1);
    let _peer = f.connect();
    assert_eq!(f.ui.title(), LONG);
    screen(&mut f.ui, "long-name");
    f.ui.keys("p");
    screen(&mut f.ui, "manage");
    f.ui.keys("5");
    screen(&mut f.ui, "add");
    f.ui.keys("esc\n6");
    screen(&mut f.ui, "step");
    f.ui.keys("esc\nesc\np");
    f.ui.keys("enter");
    screen(&mut f.ui, "edit");
    f.ui.keys("esc\n7");
    screen(&mut f.ui, "delete");
    f.ui.keys("esc\nesc");
    assert_eq!(f.ui.title(), LONG);
}

#[test]
fn three_hosts_select_with_arrows_and_stop_list_repeat_before_routing() {
    let (mut f, hosts) = Hosts::start(&[LIVING, LONG, STUDY], 1);
    let mut old = f.connect();
    f.ui.keys("w");
    screen(&mut f.ui, "switch");
    assert!(chip_slots(&mut f.ui).is_empty());
    f.ui.keys("4");
    assert_eq!(chip_slots(&mut f.ui), [4, 5, 6, 7, 8]);
    old.quiet();
    f.ui.keys("w\nup\nx\nr\ndown x\nf\nup x");
    assert_eq!(hosts.saved()["active"], 1);
    f.ui.keys("w\ndown x\nenter");
    assert_eq!(f.ui.title(), STUDY);
    old.closed_without_more_requests();
    let mut new = hosts.connect(&mut f, 2);
    f.ui.wait(750).keys("up x");
    new.quiet();
    f.ui.keys("r");
    new.answer("Input.Up", json!("OK"));
}

#[test]
fn switch_ignores_late_connection_result_and_old_retry_timer() {
    let (mut f, hosts) = Hosts::start(&[LIVING, STUDY], 0);
    // Let connect() finish, without pumping the completion watch.
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut abandoned = loop {
        if let Ok((s, _)) = hosts.sockets[0].accept() {
            s.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
            break Peer(BufReader::new(s));
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    };
    f.ui.keys("w");
    let new = hosts.connect(&mut f, 1);
    abandoned.closed_without_more_requests();
    drop(new);
    f.ui.pump(20);
    assert_eq!(f.ui.status().as_deref(), Some("Offline"));
    f.ui.keys("w");
    let mut again = hosts.connect(&mut f, 0);
    f.ui.wait(1500).keys("h");
    again.answer("Input.Home", json!("OK"));
    assert!(hosts.sockets[1].accept().is_err());
}

#[test]
fn switching_from_editor_drops_draft_and_cancelling_picker_keeps_it() {
    let (mut f, hosts) = Hosts::start(&[LIVING, STUDY, LONG], 0);
    let mut old = f.connect();
    f.ui.keys("t\ntype wow\nctrl+w\nesc\nenter");
    assert_eq!(old.answer("Input.SendText", json!("OK"))["text"], "wow");
    f.ui.pump(20).wait(150);
    old.recv("GUI.GetProperties");
    old.recv("Player.GetActivePlayers");
    old.notify(
        "Input.OnInputRequested",
        json!({"type":"keyboard","value":"secret"}),
    );
    f.ui.pump(20).keys("type draft\nctrl+w\nx\nenter");
    old.closed_without_more_requests();
    let mut new = hosts.connect(&mut f, 1);
    new.quiet();
    f.ui.keys("enter\nt\ntype new\nenter");
    new.answer("Input.Select", json!("OK"));
    assert_eq!(new.answer("Input.SendText", json!("OK"))["text"], "new");
}

#[test]
fn delete_inactive_then_active_then_last_with_confirmation() {
    let (mut f, hosts) = Hosts::start(&[LIVING, STUDY, LONG], 1);
    let mut p = f.connect();
    f.ui.keys("p\nr\n7");
    assert!(f.ui.dialog().is_some());
    f.ui.keys("esc");
    assert_eq!(hosts.saved()["instances"].as_array().unwrap().len(), 3);
    f.ui.keys("7\nf\nz\nh");
    assert_eq!(hosts.saved()["active"], 0);
    assert_eq!(f.ui.title(), STUDY);
    p.recv("Input.Home");
    f.ui.keys("p\n7\nf");
    p.closed_without_more_requests();
    let mut last = hosts.connect(&mut f, 2);
    assert_eq!(hosts.saved()["instances"][0]["name"], LONG);
    f.ui.keys("7\nenter");
    last.closed_without_more_requests();
    assert_eq!(hosts.saved()["instances"], json!([]));
    assert_eq!(f.ui.title(), "Kodi setup");
    f.ui.keys("enter\nenter");
    assert_eq!(f.ui.toast(), Some("Enter a host name or IP address"));
}

#[test]
fn rename_step_and_add_keep_socket_but_editing_active_port_reconnects() {
    let (mut f, hosts) = Hosts::start(&[LIVING, STUDY], 0);
    let mut p = f.connect();
    f.ui.keys("p\nenter\ntab\ntab\nspace\ntype TV\nenter");
    assert_eq!(f.ui.title(), "Living room TV");
    f.ui.keys("6\nbackspace\nbackspace\ntype 42\nenter");
    assert_eq!(hosts.saved()["step"], 42);
    let addr = hosts.sockets[1].local_addr().unwrap();
    f.ui.keys(&format!("5\nenter\ntype {}\nenter\nesc\nh", addr.ip()));
    assert_eq!(hosts.saved()["instances"].as_array().unwrap().len(), 3);
    assert_eq!(hosts.saved()["instances"][2]["name"], "");
    p.answer("Input.Home", json!("OK"));
    f.ui.pump(10).keys("p\nenter\ntab");
    f.ui.keys(
        &"backspace\n".repeat(
            hosts.sockets[0]
                .local_addr()
                .unwrap()
                .port()
                .to_string()
                .len(),
        ),
    );
    f.ui.keys(&format!("type {}\nenter", addr.port()));
    let mut new = hosts.connect(&mut f, 1);
    f.ui.keys("esc\nh");
    new.answer("Input.Home", json!("OK"));
}

#[test]
fn save_error_retains_current_connection_and_unsaved_form() {
    let (mut f, hosts) = Hosts::start(&[LIVING, STUDY], 0);
    let mut old = f.connect();
    let blocked = hosts.file.with_extension("tmp");
    fs::create_dir(&blocked).unwrap();
    f.ui.keys("w");
    assert_eq!(f.ui.toast(), Some("Could not save settings"));
    assert_eq!(f.ui.title(), LIVING);
    f.ui.keys("h\np\nenter\ntab\ntab\ntype abc\nenter");
    old.answer("Input.Home", json!("OK"));
    assert_eq!(hosts.saved()["instances"][0]["name"], LIVING);
    fs::remove_dir(blocked).unwrap();
    f.ui.keys("enter");
    assert_eq!(hosts.saved()["instances"][0]["name"], "Living roomabc");
}

#[test]
fn switch_clears_fullscreen_window_player_and_volume_feedback() {
    let (mut f, hosts) = Hosts::start(&[LIVING, ""], 0);
    let mut old = f.before_volume();
    f.ui.pump(20);
    let unknown = sound_row(&mut f.ui);
    old.volume(100, true);
    old.notify("Player.OnPlay", json!({}));
    f.ui.pump(20).wait(150);
    old.gui(12005);
    old.answer(
        "Player.GetActivePlayers",
        json!([{"playerid":1,"type":"video"}]),
    );
    f.ui.pump(20);
    old.answer("Player.GetProperties", json!({"speed":1}));
    old.answer("Player.GetItem", json!({"item":{"title":"First video"}}));
    f.ui.pump(20).keys("b");
    old.answer("Application.SetMute", json!(false));
    old.answer("Application.SetVolume", json!(23));
    f.ui.pump(20);
    assert_eq!(f.ui.toast(), None);
    assert!(sound_row(&mut f.ui) != unknown);
    assert!(hint(&mut f.ui, codes::SPACE));
    f.ui.keys("w");
    assert_eq!(f.ui.toast(), None);
    assert_eq!(f.ui.title(), Ipv4Addr::LOCALHOST.to_string());
    old.closed_without_more_requests();
    assert!(!hint(&mut f.ui, codes::SPACE));
    f.listener = hosts.sockets[1].try_clone().unwrap();
    let mut new = f.accept();
    new.answer("JSONRPC.SetConfiguration", json!({}));
    new.gui(10000);
    f.ui.pump(20);
    // Even before the new player query returns, the old player must be gone.
    let before = f.ui.frame().pixels()[320 * 18..].to_vec();
    new.answer("Player.GetActivePlayers", json!([]));
    f.ui.pump(20);
    assert!(before == f.ui.frame().pixels()[320 * 18..]);
    assert!(sound_row(&mut f.ui) == unknown);
    new.volume(42, false);
    f.ui.pump(20);
    assert!(sound_row(&mut f.ui) != unknown);
    f.ui.keys("g");
    new.answer("Input.Right", json!("OK"));
}

#[test]
fn save_error_keeps_draft_and_reopens_step_dialog_for_retry() {
    let (mut f, hosts) = Hosts::start(&[LIVING, STUDY], 0);
    let mut p = f.connect();
    let blocked = hosts.file.with_extension("tmp");
    fs::create_dir(&blocked).unwrap();
    f.ui.keys("t\ntype draft\nctrl+w\nenter");
    assert_eq!(p.answer("Input.SendText", json!("OK"))["text"], "draft");
    f.ui.keys("p\ns\nbackspace\nbackspace\ntype 18\nenter");
    assert!(f.ui.dialog().is_some());
    assert_eq!(hosts.saved()["step"], 15);
    fs::remove_dir(blocked).unwrap();
    f.ui.keys("enter");
    assert_eq!(hosts.saved()["step"], 18);
    assert_eq!(hosts.saved()["active"], 0);
}

#[path = "kodi/features.rs"]
mod features;

#[path = "kodi/browser.rs"]
mod browser;

#[path = "kodi/kinds.rs"]
mod kinds;

#[path = "kodi/power.rs"]
mod power;

#[path = "kodi/extras.rs"]
mod extras;

#[path = "kodi/camera.rs"]
mod camera;

#[path = "kodi/ir.rs"]
mod ir;

#[path = "kodi/keys.rs"]
mod keys;

#[path = "kodi/pins.rs"]
mod pins;

#[path = "kodi/find.rs"]
mod find;

#[path = "kodi/custom.rs"]
mod custom;

#[path = "kodi/login.rs"]
mod login;

#[path = "kodi/layers.rs"]
mod layers;

#[path = "kodi/details.rs"]
mod details;

#[path = "kodi/screen.rs"]
mod tv_screen;

#[path = "kodi/explorer.rs"]
mod explorer;

#[path = "kodi/intercom.rs"]
mod intercom;

#[path = "kodi/layout.rs"]
mod layout;

#[path = "kodi/channels.rs"]
mod channels;
#[path = "kodi/paging.rs"]
mod paging;

#[path = "kodi/log.rs"]
mod log;

#[path = "kodi/discover.rs"]
mod discover;
