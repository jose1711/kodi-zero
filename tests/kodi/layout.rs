use super::*;

fn pad(ui: &mut Driver) -> bool {
    ui.hits()
        .iter()
        .filter(|(_, t)| matches!(t, Target::Command(_)))
        .count()
        == 7
}

#[test]
fn shared_layout_survives_switch_reload_and_offline_changes() {
    let (mut f, hosts) = Hosts::start(&[LIVING, STUDY], 0);
    let mut p = f.connect();
    assert!(!pad(&mut f.ui));
    f.ui.keys("tab");
    assert_eq!(hosts.saved()["classic"], true);
    assert!(pad(&mut f.ui));
    screen(&mut f.ui, "classic");
    f.ui.keys("r");
    p.answer("Input.Up", json!("OK"));
    f.ui.pump(15).keys("w");
    p.closed_without_more_requests();
    let mut other = hosts.connect(&mut f, 1);
    f.ui.keys("c");
    other.answer("Input.ContextMenu", json!("OK"));
    f.ui = Driver::new(Remote::with_file(hosts.file.clone()));
    let mut restarted = f.connect();
    assert!(pad(&mut f.ui));
    f.ui.keys("z");
    restarted.answer("Input.Back", json!("OK"));
    f.ui.pump(20);
    drop(restarted);
    f.ui.pump(20);
    assert_eq!(f.ui.status().as_deref(), Some("Offline"));
    f.ui.keys("tab");
    assert_eq!(hosts.saved()["classic"], false);
    assert!(!pad(&mut f.ui));
    f.ui.keys("tab");
    assert!(pad(&mut f.ui));
    screen(&mut f.ui, "classic-offline");
    f.ui.keys("f");
    assert_eq!(f.ui.toast(), Some("Offline. Command dropped"));
}

#[test]
fn a_refused_connection_gives_advice_until_kodi_accepts() {
    let mut f = Fake::new();
    let addr = f.listener.local_addr().unwrap();
    let p = f.connect();
    drop(p);
    f.ui.pump(20);
    let dropped = f.ui.frame().pixels()[25 * 320..120 * 320].to_vec();
    // The port is closed from now on.
    f.listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    f.ui.wait(1000);
    let end = Instant::now() + Duration::from_secs(2);
    let refused = loop {
        f.ui.pump(20);
        let now = f.ui.frame().pixels()[25 * 320..120 * 320].to_vec();
        // Two lines of advice reach below the single line of the other states.
        if now[72 * 320..].iter().any(|p| *p != now[0]) {
            break now;
        }
        assert!(Instant::now() < end, "no advice");
    };
    assert_ne!(refused, dropped);
    screen(&mut f.ui, "refused");
    f.ui.keys("tab");
    screen(&mut f.ui, "classic-refused");
    f.ui.keys("tab");
    // The next attempt does not make the advice blink.
    for _ in 0..5 {
        f.ui.wait(1000).pump(20);
        assert!(f.ui.frame().pixels()[25 * 320..120 * 320] == refused[..]);
    }
    f.listener = TcpListener::bind(addr).unwrap();
    f.listener.set_nonblocking(true).unwrap();
    f.ui.wait(8000);
    f.connect().quiet();
}

#[test]
fn layout_change_cancels_held_keys_in_both_directions() {
    for setup in ["tab", ""] {
        let (mut f, _hosts) = Hosts::start(&[""], 0);
        let mut p = f.connect();
        f.ui.keys(setup).keys("down r");
        p.answer("Input.Up", json!("OK"));
        f.ui.pump(10).keys("tab").wait(660).keys("up r");
        // Only the ordinary refresh after the old command is allowed.
        p.gui(10000);
        p.answer("Player.GetActivePlayers", json!([]));
        f.ui.pump(10);
        p.quiet();
        f.ui.keys("r");
        p.answer("Input.Up", json!("OK"));
    }
}

#[test]
fn failed_layout_save_keeps_the_cover() {
    let (mut f, hosts) = Hosts::start(&[""], 0);
    let mut p = f.connect();
    let tmp = hosts.file.with_extension("tmp");
    fs::create_dir(&tmp).unwrap();
    f.ui.keys("tab");
    fs::remove_dir(tmp).unwrap();
    assert_eq!(f.ui.toast(), Some("Could not save settings"));
    assert!(!pad(&mut f.ui));
    f.ui.keys("g");
    p.answer("Input.Right", json!("OK"));
}

fn video() -> (Fake, Hosts, Peer) {
    let (mut f, hosts) = Hosts::start(&[""], 0);
    let mut p = f.accept();
    p.answer("JSONRPC.SetConfiguration", json!({}));
    p.gui(12005);
    p.answer(
        "Player.GetActivePlayers",
        json!([{"type":"video","playerid":1}]),
    );
    p.volume(83, false);
    f.ui.pump(20).keys("tab");
    p.answer(
        "Player.GetProperties",
        json!({"speed":1,"time":{"hours":1,"minutes":20},"totaltime":{"hours":2,"minutes":49}}),
    );
    p.answer("Player.GetItem",json!({"item":{"showtitle":"Secrets of the Peaks","title":"The Road to the Valley","season":2,"episode":3}}));
    f.ui.pump(20);
    (f, hosts, p)
}

#[test]
fn seven_taps_play_or_pause_and_holds_to_stop_never_both() {
    let (mut f, _hosts, mut p) = video();
    for down in [100, 500] {
        f.ui.keys("down 7").wait(down);
        p.quiet();
        f.ui.keys("up 7");
        assert_eq!(p.recv("Player.PlayPause")["params"]["playerid"], 1);
        p.quiet();
    }
    f.ui.keys("down 7").wait(500);
    screen(&mut f.ui, "hold-to-stop");
    f.ui.wait(250);
    assert_eq!(p.recv("Player.Stop")["params"]["playerid"], 1);
    f.ui.wait(700).keys("up 7").wait(100);
    p.quiet();
    // Space still reacts at once and has no second function.
    f.ui.keys("down space");
    p.recv("Player.PlayPause");
    f.ui.wait(900).keys("up space");
    p.quiet();
}

#[test]
fn holding_seven_is_dropped_by_the_menu_and_by_a_kodi_input() {
    let (mut f, _hosts, mut p) = video();
    for held in [100, 900] {
        f.ui.keys("down 7\n8").wait(held).keys("up 7\nesc");
    }
    f.ui.keys("h");
    p.recv("Input.Home"); // Fails on any player command before it.
    f.ui.keys("down 7");
    p.notify("Input.OnInputRequested", json!({"title":"Search"}));
    f.ui.pump(20).wait(900).keys("up 7\nenter");
    assert_eq!(p.recv("Input.SendText")["params"]["text"], "");
    p.quiet();
}

#[test]
fn classic_video_routes_pad_to_seek_and_osd() {
    let (mut f, _hosts, mut p) = video();
    assert!(pad(&mut f.ui));
    assert_eq!(chip_slots(&mut f.ui), [4, 5, 6, 7, 8]);
    sound_row(&mut f.ui);
    screen(&mut f.ui, "classic-video");
    p.notify(
        "Application.OnVolumeChanged",
        json!({"volume":100,"muted":true}),
    );
    f.ui.pump(20);
    screen(&mut f.ui, "classic-muted");
    f.ui.keys("f");
    p.answer("Input.ShowOSD", json!("OK"));
    // Keep Kodi on the video when the normal refresh arrives.
    f.ui.pump(15).wait(130);
    p.gui(12005);
    p.answer(
        "Player.GetActivePlayers",
        json!([{"type":"video","playerid":1}]),
    );
    f.ui.pump(15);
    p.answer(
        "Player.GetProperties",
        json!({"speed":0,"time":{"minutes":7},"totaltime":{"minutes":44}}),
    );
    p.answer("Player.GetItem",json!({"item":{"title":"The most beautiful places in the mountains and valleys","showtitle":"Secrets of the National Parks","season":3,"episode":5}}));
    f.ui.pump(20);
    screen(&mut f.ui, "classic-long");
    for (key, value) in [
        ("d", json!({"seconds":-23})),
        ("g", json!({"seconds":23})),
        ("r", json!({"step":"bigforward"})),
        ("x", json!({"step":"bigbackward"})),
    ] {
        f.ui.keys(key);
        assert_eq!(p.answer("Player.Seek", json!({}))["value"], value);
        f.ui.pump(12);
    }
}

#[test]
fn menu_switches_layout_and_keeps_displaced_commands() {
    let (mut f, hosts) = Hosts::start(&[""], 0);
    let mut p = f.connect();
    f.ui.keys("8\nenter");
    assert_eq!(hosts.saved()["classic"], true);
    f.ui.keys("help");
    screen(&mut f.ui, "classic-help");
    f.ui.keys("esc\n8");
    screen(&mut f.ui, "classic-menu");
    f.ui.keys(&"down\n".repeat(7));
    screen(&mut f.ui, "classic-menu-more");
    f.ui.keys("up\nup\nenter");
    p.answer("Favourites.GetFavourites", json!({"favourites":[]}));
    f.ui.pump(20).keys("esc\n8\nenter");
    assert_eq!(hosts.saved()["classic"], false);
    f.ui.keys("8\n0");
    p.answer("Favourites.GetFavourites", json!({"favourites":[]}));

    for (position, method, field, value) in [
        (6, "Player.SetSubtitle", "subtitle", "off"),
        (7, "GUI.ActivateWindow", "window", "subtitlesearch"),
    ] {
        let (mut f, _hosts, mut p) = video();
        f.ui.keys("8")
            .keys(&"down\n".repeat(position))
            .keys("enter");
        assert_eq!(p.answer(method, json!("OK"))[field], value);
    }
}

#[test]
fn classic_letters_and_tab_stay_local_in_editors_lists_and_panels() {
    let (mut f, hosts) = Hosts::start(&[""], 0);
    let mut p = f.connect();
    f.ui.keys("tab\nt\ntype rdfgxzc\ntab\nenter");
    assert_eq!(p.answer("Input.SendText", json!("OK"))["text"], "rdfgxzc");
    f.ui.keys("p\ntab\nenter\ntab\ntab\ntype RDFGXZC\nenter\nesc");
    assert_eq!(hosts.saved()["instances"][0]["name"], "RDFGXZC");
    f.ui.keys("1\ntab\nx\nr\nz\nq\ntype rdfgxzc\ntab\nesc");
    p.answer("System.GetProperties", json!({}));
    f.ui.keys("e");
    p.video_addons(json!({"addons":[
        {"addonid":"plugin.video.other","name":"Other","enabled":true},
        {"addonid":"plugin.video.match","name":"RDFGXZC","enabled":true}
    ]}));
    f.ui.pump(20).keys("tab\ntab\ntab\nt\ntype rdfgxzc");
    assert!(f
        .ui
        .hits()
        .iter()
        .any(|(_, t)| matches!(t, Target::Row { i: 0, .. })));
    assert!(!f
        .ui
        .hits()
        .iter()
        .any(|(_, t)| matches!(t, Target::Row { i: 1, .. })));
    f.ui.keys("esc\nesc\nf");
    p.answer("Input.Select", json!("OK"));
    assert_eq!(hosts.saved()["classic"], true);
}
