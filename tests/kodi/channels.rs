use super::features::{respond, Web};
use super::paging::page;
use super::*;

const GET: &str = "PVR.GetChannels";
const OPEN: &str = "Player.Open";

fn sample() -> Value {
    let rows: Vec<_> = (1..=134).rev().map(|n| {
        let name = match n {
            1 => "Jednotka".into(),
            2 => "Dvojka".into(),
            3 => "Šport".into(),
            4 => "Novinky".into(),
            5 => "Detský svet".into(),
            17 => "ČT24".into(),
            24 => "Príroda HD".into(),
            _ => format!("Kanál {n}"),
        };
        json!({"channelnumber":n,"subchannelnumber":0,"channelid":600+n,"label":name,"hidden":false})
    }).collect();
    json!({"channels": rows})
}

fn start() -> (Fake, Peer, Web) {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    l.set_nonblocking(true).unwrap();
    let mut f = Fake::with_http(l.local_addr().unwrap().port());
    let p = f.connect();
    (f, p, Web(l))
}

fn loaded(f: &mut Fake, web: &Web) {
    assert_eq!(
        web.answer(GET, sample()),
        json!({"channelgroupid":"alltv","properties":["channelnumber","subchannelnumber","thumbnail","hidden"]})
    );
    f.ui.pump(30);
}

fn tune(f: &mut Fake, web: &Web, number: u32) {
    f.ui.keys("enter");
    assert_eq!(
        web.answer(OPEN, json!("OK")),
        json!({"item":{"channelid":600+number}})
    );
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "Kodi Zero");
}

#[test]
fn rapid_digits_during_loading_include_chips_and_never_auto_tune() {
    for number in [1, 2, 3, 4, 5, 6, 7, 8, 9, 24, 134] {
        let (mut f, mut p, web) = start();
        let digits = number
            .to_string()
            .chars()
            .map(|c| format!("\n{c}"))
            .collect::<String>();
        f.ui.keys(&format!("9{digits}\nenter"));
        assert_eq!(f.ui.title(), "Channels");
        assert!(!f.ui.menu_open());
        loaded(&mut f, &web);
        assert_eq!(f.ui.title(), "Channels");
        f.ui.wait(420).pump(10);
        assert!(web.0.accept().is_err());
        p.quiet();
        if number == 2 {
            screen(&mut f.ui, "channels-number");
        }
        tune(&mut f, &web, number);
    }
}

#[test]
fn names_prefix_order_pages_and_empty_filter() {
    let (mut f, mut p, web) = start();
    f.ui.keys("9");
    loaded(&mut f, &web);
    screen(&mut f.ui, "channels");
    let n = page(&mut f.ui, 0);
    page(f.ui.keys("fn+c"), n);
    page(f.ui.keys("fn+z"), 0);
    f.ui.keys("2\nfn+x\nfn+f\nfn+x");
    page(&mut f.ui, 1);
    tune(&mut f, &web, 20);
    p.quiet();

    let (mut f, _peer, web) = start();
    f.ui.keys("9\ntype ct24");
    loaded(&mut f, &web);
    screen(&mut f.ui, "channels-name");
    assert_eq!(page(&mut f.ui, 0), 1);
    tune(&mut f, &web, 17);
}

#[test]
fn missing_hidden_and_radio_have_no_action() {
    for number in ["99", "12", "7"] {
        let (mut f, mut p, web) = start();
        f.ui.keys("9");
        web.answer(
            GET,
            json!({"channels":[
                {"channelnumber":1,"channelid":99,"label":"Channel 99"},
                {"channelnumber":12,"channelid":3,"label":"Hidden","hidden":true},
                {"channelnumber":7,"channelid":4,"label":"Radio","channeltype":"radio"},
                null,{"channelnumber":99}
            ]}),
        );
        f.ui.pump(20).keys(&format!("type {number}\nenter"));
        assert!(!f
            .ui
            .hits()
            .iter()
            .any(|(_, t)| matches!(t, Target::Row { .. })));
        if number == "99" {
            screen(&mut f.ui, "channels-no-match");
        }
        f.ui.pump(30);
        assert!(web.0.accept().is_err());
        p.quiet();
        f.ui.keys("esc");
        assert_eq!(f.ui.title(), "Kodi Zero");
    }
}

#[test]
fn channel_menu_in_classic_and_standard_and_no_pvr() {
    for layout in ["", "tab"] {
        let (mut f, _p, web) = start();
        f.ui.keys(layout)
            .keys("8")
            .keys(&"down\n".repeat(9))
            .keys("enter");
        assert_eq!(f.ui.title(), "Channels");
        let (req, s) = web.post(GET);
        respond(
            s,
            json!({"id":req["id"],"error":{"code":-32100}})
                .to_string()
                .as_bytes(),
        );
        f.ui.pump(20);
        screen(&mut f.ui, "channels-unavailable");
        f.ui.keys("enter\nesc\n9");
        web.answer(GET, json!({"channels":[]}));
        f.ui.pump(20).keys("enter");
        assert!(web.0.accept().is_err());
        screen(&mut f.ui, "channels-empty");
    }
}

#[test]
fn failed_open_stays_in_list_and_does_not_repeat_or_block_tcp() {
    let (mut f, mut p, web) = start();
    f.ui.keys("tab\n9\n2\n4");
    loaded(&mut f, &web);
    f.ui.keys("enter\nenter");
    let (req, s) = web.post(OPEN);
    assert_eq!(req["params"]["item"], json!({"channelid":624}));
    f.ui.wait(1000);
    p.gui(10000);
    respond(
        s,
        json!({"id":req["id"],"error":{"message":"secret"}})
            .to_string()
            .as_bytes(),
    );
    f.ui.pump(30);
    assert_eq!(f.ui.toast(), Some("Cannot open TV channel"));
    assert_eq!(f.ui.title(), "Channels");
    assert!(web.0.accept().is_err());
    tune(&mut f, &web, 24);
}

#[test]
fn offline_digits_stay_local_across_reconnect_and_need_enter_again() {
    let (mut f, p, web) = start();
    drop(p);
    f.ui.pump(30).keys("9\n1\n2\n3\nenter");
    assert_eq!(f.ui.status().as_deref(), Some("Offline"));
    assert_eq!(f.ui.title(), "Channels");
    assert!(web.0.accept().is_err());
    f.ui.wait(1000);
    let mut next = f.connect();
    loaded(&mut f, &web);
    assert!(web.0.accept().is_err());
    next.quiet();
    tune(&mut f, &web, 123);
}

#[test]
fn refresh_keeps_filter_and_switch_forgets_cache_and_pending_reply() {
    let (mut f, hosts, mut old, web) = Web::new();
    f.ui.keys("9");
    loaded(&mut f, &web);
    f.ui.keys("esc\n9\n2\n4");
    let (req, s) = web.post(GET);
    assert_eq!(page(&mut f.ui, 0), 1);
    f.ui.keys("esc\nw");
    old.closed_without_more_requests();
    let mut next = hosts.connect(&mut f, 1);
    f.ui.keys("9\n2\n4");
    respond(
        s,
        json!({"id":req["id"],"result":sample()})
            .to_string()
            .as_bytes(),
    );
    f.ui.pump(30).keys("enter");
    assert!(!f
        .ui
        .hits()
        .iter()
        .any(|(_, t)| matches!(t, Target::Row { .. })));
    web.answer(
        GET,
        json!({"channels":[{"label":"Another","channelnumber":24,"channelid":1010}]}),
    );
    f.ui.pump(30).keys("enter");
    assert_eq!(web.answer(OPEN, json!("OK"))["item"]["channelid"], 1010);
    f.ui.pump(20);
    assert_eq!(f.ui.title(), STUDY);
    next.quiet();
}

#[test]
fn esc_during_open_does_not_close_reopened_panel_or_replay() {
    let (mut f, mut p, web) = start();
    f.ui.keys("9\n1");
    loaded(&mut f, &web);
    f.ui.keys("enter\nesc\nh");
    let (req, s) = web.post(OPEN);
    p.recv("Input.Home");
    f.ui.keys("9\ntype ct24");
    loaded(&mut f, &web);
    respond(
        s,
        json!({"id":req["id"],"result":"OK"}).to_string().as_bytes(),
    );
    f.ui.pump(30);
    assert_eq!(f.ui.title(), "Channels");
    assert_eq!(page(&mut f.ui, 0), 1);
    assert!(web.0.accept().is_err());
}

#[test]
fn selected_channel_uses_the_existing_preview() {
    use super::features::{body, wait_change};
    let (mut f, _hosts, _p, web) = Web::new();
    f.ui.keys("9");
    let mut channels = sample();
    channels["channels"][133]["thumbnail"] = json!("image://station/");
    web.answer(GET, channels);
    f.ui.pump(25).wait(175);
    let before = body(&mut f.ui);
    respond(
        web.request("station%2F HTTP"),
        include_bytes!("../../icon.png"),
    );
    wait_change(&mut f.ui, &before);
    screen(&mut f.ui, "channels-logo");
    f.ui.keys("fn+x");
    assert!(web.0.accept().is_err());
}

fn fullscreen(classic: bool, kind: &str, live: bool) -> (Fake, Peer) {
    let mut f = Fake::new();
    let mut p = f.connect();
    if classic {
        f.ui.keys("tab");
    }
    p.notify("Player.OnPlay", json!({}));
    f.ui.pump(20).wait(150);
    p.gui(12005);
    p.answer(
        "Player.GetActivePlayers",
        json!([{"type":"video","playerid":1}]),
    );
    f.ui.pump(20);
    p.answer("Player.GetProperties", json!({"speed":1,"live":live}));
    p.answer(
        "Player.GetItem",
        json!({"item":{"type":kind,"channel":"ČT24","title":"ČT24"}}),
    );
    f.ui.pump(20);
    (f, p)
}

#[test]
fn channel_up_down_do_not_repeat_and_fn_arrows_work_in_both_layouts() {
    for classic in [false, true] {
        let up = if classic { "r" } else { "f" };
        for (key, action) in [(up, "channelup"), ("x", "channeldown")] {
            let (mut f, mut p) = fullscreen(classic, "channel", true);
            assert!(hint(&mut f.ui, 10)); // Linux key 9
            assert!(hint(&mut f.ui, codes::X));
            sound_row(&mut f.ui);
            screen(
                &mut f.ui,
                if classic {
                    "channels-live-classic"
                } else {
                    "channels-live"
                },
            );
            f.ui.keys(&format!("down {key}"));
            assert_eq!(
                p.answer("Input.ExecuteAction", json!("OK"))["action"],
                action
            );
            f.ui.pump(15).wait(640).keys(&format!("up {key}"));
            p.gui(12005);
            p.recv("Player.GetActivePlayers");
            p.quiet();
        }
        let (mut f, mut p) = fullscreen(classic, "channel", true);
        f.ui.keys("fn+f");
        assert_eq!(
            p.answer("Input.ExecuteAction", json!("OK"))["action"],
            "channelup"
        );
        f.ui.pump(10).keys("fn+x");
        assert_eq!(
            p.answer("Input.ExecuteAction", json!("OK"))["action"],
            "channeldown"
        );
    }
}

#[test]
fn live_addon_and_movie_still_seek_and_overlay_navigates() {
    for classic in [false, true] {
        let up = if classic { "r" } else { "f" };
        for (kind, live) in [("movie", false), ("unknown", true)] {
            let (mut f, mut p) = fullscreen(classic, kind, live);
            f.ui.keys(up);
            assert_eq!(
                p.answer("Player.Seek", json!({}))["value"]["step"],
                "bigforward"
            );
            f.ui.pump(10).keys("x");
            assert_eq!(
                p.recv("Player.Seek")["params"]["value"]["step"],
                "bigbackward"
            );
        }
        let (mut f, mut p) = fullscreen(classic, "channel", true);
        f.ui.keys("fn+c");
        assert_eq!(p.answer("Player.Seek", json!({}))["value"]["seconds"], 20);
        f.ui.pump(10).wait(140);
        p.gui(12901);
        p.recv("Player.GetActivePlayers");
        f.ui.pump(15).keys(up);
        p.answer("Input.Up", json!("OK"));
        f.ui.pump(10).keys("x");
        p.recv("Input.Down");
    }
}

#[test]
fn missing_exact_number_never_tunes_a_longer_suggestion_by_itself() {
    let (mut f, mut p, web) = start();
    f.ui.keys("9\n1\n2");
    web.answer(
        GET,
        json!({"channels":[
            {"channelid":612,"channelnumber":12,"hidden":true,"label":"Hidden"},
            {"channelid":720,"channelnumber":120,"label":"Music"}
        ]}),
    );
    f.ui.pump(20);
    assert_eq!(page(&mut f.ui, 0), 1);
    f.ui.keys("enter").pump(20);
    assert!(!f
        .ui
        .hits()
        .iter()
        .any(|(_, t)| matches!(t, Target::Row { .. })));
    p.quiet();
    assert!(web.0.accept().is_err());
    f.ui.keys("0");
    tune(&mut f, &web, 120);
}
