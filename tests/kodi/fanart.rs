use super::*;

const LIGHT: &[u8] = include_bytes!("../data/snow.png");

fn toggle(ui: &mut Driver) {
    ui.keys("8\ndown\ndown\ndown\ndown\ndown\ndown\ndown\ndown\nenter");
    assert!(!ui.menu_open());
}

#[test]
fn shared_source_slow_background_does_not_hold_up_cover_or_change_bars() {
    let (mut f, _hosts, mut p, web) = Web::new();
    video(&mut f, &mut p, json!({"thumb":"same"}));
    let plain = body(&mut f.ui);
    f.ui.wait(170);
    let cover = web.request("same%2F HTTP");
    f.ui.wait(250);
    let bg = web.request("same%2F?width=320 HTTP");
    respond(cover, POSTER);
    wait_change(&mut f.ui, &plain);
    let before = body(&mut f.ui);
    let frame = f.ui.frame().pixels().to_vec();
    respond(bg, POSTER);
    wait_change(&mut f.ui, &before);
    let after = f.ui.frame().pixels();
    assert_eq!(frame[..18 * 320], after[..18 * 320]);
    assert_eq!(frame[150 * 320..], after[150 * 320..]);
    // The opaque centre of the small cover must stay in front.
    let middle = 64 * 320 + 269..64 * 320 + 300;
    assert_eq!(frame[middle.clone()], after[middle]);
    assert_ne!(frame[60 * 320], after[60 * 320]);
    assert!(web.0.accept().is_err());
}

#[test]
fn paused_long_title_in_both_layouts_and_panels_without_fanart() {
    for (name, data) in [("light", LIGHT), ("dark", WIDE), ("colour", POSTER)] {
        let (mut f, _hosts, mut p, web) = Web::new();
        video(&mut f, &mut p, json!({"poster":"cover","fanart":"scene"}));
        let before = body(&mut f.ui);
        f.ui.wait(170);
        respond(web.request("cover%2F HTTP"), POSTER);
        wait_change(&mut f.ui, &before);
        let covered = body(&mut f.ui);
        f.ui.wait(250);
        respond(web.request("scene%2F?width=320 HTTP"), data);
        wait_change(&mut f.ui, &covered);
        screen(&mut f.ui, &format!("fanart-{name}"));
        f.ui.keys("tab");
        screen(&mut f.ui, &format!("classic-fanart-{name}"));
        let classic = body(&mut f.ui);
        f.ui.keys("p");
        let panel = body(&mut f.ui);
        f.ui.keys("esc");
        assert!(classic == body(&mut f.ui));
        toggle(&mut f.ui);
        assert!(classic != body(&mut f.ui));
        f.ui.keys("p");
        assert!(panel == body(&mut f.ui));
        f.ui.keys("esc\ntab");
        assert!(covered == body(&mut f.ui));
    }
}

#[test]
fn menu_disables_and_restores_background_globally() {
    let (mut f, hosts, mut p, web) = Web::new();
    toggle(&mut f.ui);
    assert_eq!(hosts.saved()["fanart"], false);
    f.ui.keys("tab");
    video(&mut f, &mut p, json!({"fanart":"disabled"}));
    f.ui.wait(420).pump(20);
    assert!(web.0.accept().is_err());
    let plain = body(&mut f.ui);
    screen(&mut f.ui, "classic-fanart-off");
    toggle(&mut f.ui);
    assert_eq!(hosts.saved()["fanart"], true);
    f.ui.wait(420);
    respond(web.request("disabled%2F?width=320 HTTP"), LIGHT);
    wait_change(&mut f.ui, &plain);
    toggle(&mut f.ui);
    assert!(body(&mut f.ui) == plain);
    f.ui.keys("w");
    assert_eq!(hosts.saved()["fanart"], false);
}

#[test]
fn missing_then_broken_then_poster_and_no_picture_when_all_fail() {
    let (mut f, _hosts, mut p, web) = Web::new();
    f.ui.keys("tab");
    video(
        &mut f,
        &mut p,
        json!({"fanart":"missing","thumb":"broken","poster":"fallback"}),
    );
    f.ui.wait(420);
    let plain = body(&mut f.ui);
    web.request("missing%2F?width=320 HTTP")
        .write_all(b"HTTP/1.1 404 Missing\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    respond(web.request("broken%2F?width=320 HTTP"), b"broken");
    respond(web.request("fallback%2F?width=320 HTTP"), POSTER);
    wait_change(&mut f.ui, &plain);
    video(&mut f, &mut p, json!({"fanart":"broken"}));
    assert!(plain == body(&mut f.ui));
    f.ui.wait(420);
    respond(web.request("broken%2F?width=320 HTTP"), b"broken");
    f.ui.pump(80);
    assert!(plain == body(&mut f.ui));
    assert!(web.0.accept().is_err());
    assert_eq!(f.ui.toast(), None);
    screen(&mut f.ui, "classic-fanart-none");
    f.ui.keys("tab");
    screen(&mut f.ui, "fanart-none");
}

#[test]
fn change_and_stop_during_download_reject_even_reused_url() {
    let (mut f, _hosts, mut p, web) = Web::new();
    f.ui.keys("tab");
    let item = json!({"fanart":"same"});
    video(&mut f, &mut p, item.clone());
    f.ui.wait(410);
    let first = web.request("same%2F?width=320 HTTP");
    video(&mut f, &mut p, item);
    let plain = body(&mut f.ui);
    respond(first, LIGHT);
    f.ui.pump(60).wait(410);
    assert!(plain == body(&mut f.ui));
    let second = web.request("same%2F?width=320 HTTP");
    // The two waits crossed the regular one-second GUI poll.
    p.gui(12005);
    p.notify("Player.OnStop", json!({}));
    f.ui.pump(20);
    respond(second, POSTER);
    f.ui.pump(75);
    assert!(plain == body(&mut f.ui));
    f.ui.wait(130);
    p.gui(10000);
    p.answer("Player.GetActivePlayers", json!([]));
    f.ui.pump(20);
    assert_eq!(body(&mut f.ui)[0], hex("#0a1218"));
}

#[test]
fn switch_during_background_request_discards_previous_instance() {
    let (mut f, hosts, mut p, web) = Web::new();
    f.ui.keys("tab");
    video(&mut f, &mut p, json!({"thumb":"same"}));
    f.ui.wait(420);
    let old = web.request("same%2F?width=320 HTTP");
    f.ui.keys("w");
    let mut next = hosts.connect(&mut f, 1);
    video(&mut f, &mut next, json!({"thumb":"same"}));
    f.ui.wait(420);
    let plain = body(&mut f.ui);
    respond(old, LIGHT);
    f.ui.pump(80);
    assert!(plain == body(&mut f.ui));
    respond(web.request("same%2F?width=320 HTTP"), WIDE);
    wait_change(&mut f.ui, &plain);
}

fn running_sync(f: &mut Fake, p: &mut Peer) {
    p.answer(
        "Player.GetActivePlayers",
        json!([{"type":"video","playerid":1}]),
    );
    f.ui.pump(15);
    p.answer(
        "Player.GetProperties",
        json!({"speed":1,"time":{"minutes":7},"totaltime":{"minutes":23}}),
    );
    p.answer(
        "Player.GetItem",
        json!({"item":{"title":"Mountain Sunset","art":{"thumb":"wide","fanart":"colour"}}}),
    );
    f.ui.pump(15);
}

#[test]
fn running_video_uses_one_background_across_syncs_with_no_extra_frames() {
    fn frames(enabled: bool) -> u64 {
        let (mut f, _hosts, mut p, web) = Web::new();
        if !enabled {
            toggle(&mut f.ui);
        }
        p.notify("Player.OnPlay", json!({}));
        f.ui.pump(20).wait(150);
        p.gui(12005);
        running_sync(&mut f, &mut p);
        f.ui.wait(170);
        let blank = body(&mut f.ui);
        respond(web.request("wide%2F HTTP"), WIDE);
        wait_change(&mut f.ui, &blank);
        f.ui.wait(250);
        if enabled {
            let before = body(&mut f.ui);
            respond(web.request("colour%2F?width=320 HTTP"), POSTER);
            wait_change(&mut f.ui, &before);
            screen(&mut f.ui, "fanart-playing");
            f.ui.keys("tab");
            screen(&mut f.ui, "classic-fanart-playing");
            f.ui.keys("tab");
        }
        f.ui.wait(200);
        let start = f.ui.frames();
        for tick in 1..=8 {
            f.ui.wait(1000);
            p.gui(12005);
            if tick % 4 == 0 {
                running_sync(&mut f, &mut p);
            }
            f.ui.pump(10);
            p.quiet();
            assert!(web.0.accept().is_err());
        }
        f.ui.frames() - start
    }
    let baseline = frames(false);
    assert!(baseline >= 8);
    assert_eq!(frames(true), baseline);
}

#[test]
fn music_uses_top_level_fanart_and_disconnect_clears_it() {
    let (mut f, _hosts, mut p, web) = Web::new();
    p.notify("Player.OnPlay", json!({}));
    f.ui.pump(20).wait(150);
    p.gui(12006);
    p.answer(
        "Player.GetActivePlayers",
        json!([{"type":"audio","playerid":0}]),
    );
    f.ui.pump(15);
    p.answer(
        "Player.GetProperties",
        json!({"speed":1,"totaltime":{"minutes":3}}),
    );
    p.answer(
        "Player.GetItem",
        json!({"item":{"title":"Song","fanart":"music","thumbnail":"other"}}),
    );
    f.ui.pump(15).wait(420);
    let plain = body(&mut f.ui);
    respond(web.request("music%2F?width=320 HTTP"), LIGHT);
    wait_change(&mut f.ui, &plain);
    assert_ne!(body(&mut f.ui)[0], hex("#0a1218"));
    drop(p);
    f.ui.pump(30);
    assert_eq!(f.ui.status().as_deref(), Some("Offline"));
    assert_eq!(body(&mut f.ui)[0], hex("#0a1218"));
}

#[test]
fn radio_uses_cover_and_fanart_in_parallel() {
    let (mut f, _hosts, mut p, web) = Web::new();
    p.notify("Player.OnPlay", json!({}));
    f.ui.pump(20).wait(150);
    p.gui(12006);
    p.answer(
        "Player.GetActivePlayers",
        json!([{"type":"audio","playerid":0}]),
    );
    f.ui.pump(20);
    p.answer("Player.GetProperties", json!({"speed":1,"live":true}));
    p.answer(
        "Player.GetItem",
        json!({"item":{"type":"channel","label":"Mountain Radio","thumbnail":"logo","fanart":"hills"}}),
    );
    f.ui.pump(20).wait(170);
    let plain = body(&mut f.ui);
    respond(web.request("logo%2F HTTP"), PNG);
    wait_change(&mut f.ui, &plain);
    let cover = body(&mut f.ui);
    f.ui.wait(250);
    respond(web.request("hills%2F?width=320 HTTP"), WIDE);
    wait_change(&mut f.ui, &cover);
    screen(&mut f.ui, "radio-art");
}

const DARK_MARK: &[u8] = include_bytes!("../data/logo-dark.png");
const LIGHT_MARK: &[u8] = include_bytes!("../data/logo-light.png");

fn station(name: &str, icon: &str, photo: &str) -> Value {
    json!({"item":{"type":"channel","channel":name,"art":{"icon":icon,"thumb":icon},"thumbnail":photo}})
}

fn station_sync(f: &mut Fake, p: &mut Peer, radio: bool, item: Value) {
    let (kind, id) = if radio { ("audio", 0) } else { ("video", 1) };
    p.answer(
        "Player.GetActivePlayers",
        json!([{"type":kind,"playerid":id}]),
    );
    f.ui.pump(15);
    p.answer("Player.GetProperties", json!({"speed":1,"live":true}));
    assert_eq!(p.answer("Player.GetItem", item)["playerid"], id);
    f.ui.pump(20);
}

fn start_station(f: &mut Fake, p: &mut Peer, radio: bool, item: Value) {
    p.notify("Player.OnPlay", json!({}));
    f.ui.pump(20).wait(150);
    p.gui(if radio { 12006 } else { 12005 });
    station_sync(f, p, radio, item);
}

#[test]
fn station_logos_contrast_and_leave_name_and_keys_readable() {
    for (case, radio, title, mark) in [
        ("tv", false, "City One", DARK_MARK),
        ("radio", true, "Mountain Radio", LIGHT_MARK),
        (
            "long",
            false,
            "Documentary channel – Stories from faraway lands",
            DARK_MARK,
        ),
    ] {
        let (mut f, _hosts, mut p, web) = Web::new();
        start_station(
            &mut f,
            &mut p,
            radio,
            station(title, "image://mark/", "http://demo.invalid/show.jpg"),
        );
        let plain = body(&mut f.ui);
        f.ui.wait(170);
        respond(web.request("mark%2F HTTP"), mark);
        wait_change(&mut f.ui, &plain);
        let covered = body(&mut f.ui);
        f.ui.wait(250);
        respond(
            web.request("http%253A%252F%252Fdemo.invalid%252Fshow.jpg%2F?width=320 HTTP"),
            POSTER,
        );
        wait_change(&mut f.ui, &covered);
        let standard = body(&mut f.ui);
        let base = if radio {
            hex("#13212b")
        } else {
            hex("#eef6fa")
        };
        assert_eq!(standard[46 * 320 + 234], base);
        screen(&mut f.ui, &format!("station-{case}"));
        f.ui.keys("tab");
        let classic = body(&mut f.ui);
        assert!(classic != standard);
        assert!(sound_row(&mut f.ui) == standard[112 * 320..]);
        assert!(classic
            .chunks(320)
            .take(54)
            .any(|line| line[..190].windows(12).any(|w| w == [base; 12])));
        screen(&mut f.ui, &format!("station-{case}-classic"));
        f.ui.keys("tab");
        assert!(body(&mut f.ui) == standard);
        assert!(web.0.accept().is_err());
    }
}

#[test]
fn classic_only_logo_leaves_plain_background_and_avoids_thumbnail_request() {
    let (mut f, _hosts, mut p, web) = Web::new();
    f.ui.keys("tab");
    start_station(&mut f, &mut p, false, station("Channel 2", "icon", "icon"));
    let plain = body(&mut f.ui);
    f.ui.wait(170);
    respond(web.request("icon%2F HTTP"), DARK_MARK);
    wait_change(&mut f.ui, &plain);
    f.ui.wait(300);
    let after = body(&mut f.ui);
    assert_eq!(after[0], hex("#0a1218"));
    assert!(after[56 * 320..] == plain[56 * 320..]);
    assert!(web.0.accept().is_err());
    screen(&mut f.ui, "station-logo-only");
}

#[test]
fn scheduled_item_refresh_replaces_programme_but_keeps_station_logo() {
    let (mut f, _hosts, mut p, web) = Web::new();
    start_station(&mut f, &mut p, false, station("Hills", "mark", "first"));
    let plain = body(&mut f.ui);
    f.ui.wait(170);
    respond(web.request("mark%2F HTTP"), DARK_MARK);
    wait_change(&mut f.ui, &plain);
    let logo = body(&mut f.ui);
    f.ui.wait(250);
    respond(web.request("first%2F?width=320 HTTP"), POSTER);
    wait_change(&mut f.ui, &logo);
    let first = body(&mut f.ui);
    for _ in 0..4 {
        f.ui.wait(1000);
        p.gui(12005);
        f.ui.pump(10);
    }
    station_sync(&mut f, &mut p, false, station("Hills", "mark", "second"));
    assert!(body(&mut f.ui) == logo);
    p.quiet();
    f.ui.wait(420);
    respond(web.request("second%2F?width=320 HTTP"), LIGHT);
    wait_change(&mut f.ui, &logo);
    assert!(body(&mut f.ui) != first);
    p.gui(12005); // The next one-second GUI poll.
    p.quiet();
    assert!(web.0.accept().is_err());
}

#[test]
fn switching_station_rejects_late_logo_and_programme() {
    let (mut f, _hosts, mut p, web) = Web::new();
    start_station(&mut f, &mut p, false, station("One", "old", "scene"));
    f.ui.wait(170);
    let old = web.request("old%2F HTTP");
    f.ui.wait(250);
    let scene = web.request("scene%2F?width=320 HTTP");
    start_station(&mut f, &mut p, false, station("Two", "new", ""));
    let before = body(&mut f.ui);
    respond(old, DARK_MARK);
    respond(scene, POSTER);
    f.ui.pump(80).wait(180);
    assert!(body(&mut f.ui) == before);
    respond(web.request("new%2F HTTP"), LIGHT_MARK);
    wait_change(&mut f.ui, &before);
    assert_eq!(body(&mut f.ui)[0], hex("#0a1218"));
    p.notify("Player.OnPlay", json!({}));
    f.ui.pump(25);
    assert!(body(&mut f.ui) == before);
}

#[test]
fn broken_station_icon_falls_back_to_thumbnail_in_standard_layout() {
    let (mut f, _hosts, mut p, web) = Web::new();
    toggle(&mut f.ui);
    start_station(&mut f, &mut p, false, station("One", "missing", "show"));
    let plain = body(&mut f.ui);
    f.ui.wait(170);
    web.request("missing%2F HTTP")
        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    f.ui.pump(30).wait(175);
    respond(web.request("show%2F HTTP"), POSTER);
    wait_change(&mut f.ui, &plain);
    assert!(web.0.accept().is_err());
}

#[test]
fn compact_classic_logo_yields_to_long_station_name_and_menu() {
    for (name, long) in [
        ("City One", false),
        ("Documentary channel – Stories from faraway lands", true),
    ] {
        let (mut f, _hosts, mut p, web) = Web::new();
        f.ui.keys("tab");
        p.notify("Player.OnPlay", json!({}));
        f.ui.pump(20).wait(150);
        p.gui(10000);
        station_sync(&mut f, &mut p, false, station(name, "mark", ""));
        let plain = body(&mut f.ui);
        f.ui.wait(170);
        respond(web.request("mark%2F HTTP"), DARK_MARK);
        if long {
            f.ui.pump(80);
            assert!(plain == body(&mut f.ui));
            screen(&mut f.ui, "station-compact-long");
        } else {
            wait_change(&mut f.ui, &plain);
            let after = body(&mut f.ui);
            assert!(after[..44 * 320] == plain[..44 * 320]);
            assert!(after[90 * 320..] == plain[90 * 320..]);
            screen(&mut f.ui, "station-compact");
        }
        // Switching to standard proves the short and long cases both loaded.
        f.ui.keys("tab");
        assert_eq!(body(&mut f.ui)[46 * 320 + 234], hex("#eef6fa"));
    }
}

#[test]
fn playing_station_has_programme_line_below_name_in_both_layouts() {
    let (mut f, _hosts, mut peer, web) = Web::new();
    let mut item = station("City One", "station", "");
    item["item"]["title"] = json!("A Magical Christmas in the Old Town");
    start_station(&mut f, &mut peer, false, item);
    let before = body(&mut f.ui);
    f.ui.wait(170);
    respond(web.request("station%2F HTTP"), DARK_MARK);
    wait_change(&mut f.ui, &before);
    for name in ["now-playing", "now-playing-classic"] {
        screen(&mut f.ui, name);
        assert!(hint(&mut f.ui, codes::X));
        sound_row(&mut f.ui);
        assert!(body(&mut f.ui)[55 * 320..68 * 320]
            .chunks(320)
            .any(|line| line[..180].contains(&hex("#8fa9b8"))));
        f.ui.keys("tab");
    }
}

#[test]
fn shift_f_shows_the_pictures_of_what_plays_alone() {
    let (mut f, _hosts, mut p, web) = Web::new();
    toggle(&mut f.ui);
    // Nothing plays yet.
    f.ui.keys("shift+f");
    assert_eq!(f.ui.toast(), Some("Nothing playing"));
    f.ui.keys("tab");
    video(&mut f, &mut p, json!({"fanart":"scene","poster":"cover"}));
    let remote = body(&mut f.ui);
    f.ui.keys("shift+f").wait(10);
    let loading = body(&mut f.ui);
    respond(web.request("scene%2F?width=640&height=640 HTTP"), WIDE);
    wait_change(&mut f.ui, &loading);
    shot(&mut f.ui, "gallery-scene");
    let scene = body(&mut f.ui);

    // 0 hides the keys, and the same picture is there without them.
    f.ui.keys("0");
    shot(&mut f.ui, "gallery-bare");
    f.ui.keys("0");
    assert!(scene == body(&mut f.ui));

    f.ui.keys("g").wait(10);
    let loading = body(&mut f.ui);
    respond(web.request("cover%2F?width=640&height=640 HTTP"), POSTER);
    wait_change(&mut f.ui, &loading);
    shot(&mut f.ui, "gallery-poster");
    // Both are kept, and the last leads to the first.
    f.ui.keys("g").wait(10);
    assert!(scene == body(&mut f.ui));
    f.ui.keys("d\nd").wait(10);
    assert!(scene == body(&mut f.ui));
    assert!(web.0.accept().is_err());

    f.ui.keys("z");
    assert!(remote == body(&mut f.ui));
}

/// I on the remote, with Kodi's answers.
fn details(f: &mut Fake, p: &mut Peer) -> Vec<u16> {
    f.ui.keys("i").pump(20);
    let item = json!({"title":"The Long Valley","year":2014,"rating":8.7,"runtime":10140,
        "genre":["Science fiction","Drama"],"director":["Jane Example"],
        "cast":[{"name":"Actor Number 1"},{"name":"Actor Number 2"}],"plot":"A valley."});
    p.answer("Player.GetItem", json!({"item":item}));
    p.answer("XBMC.GetInfoLabels", json!({}));
    f.ui.pump(20);
    body(&mut f.ui)
}

#[test]
fn the_details_show_the_fanart_under_the_cover() {
    let (mut f, _hosts, mut p, web) = Web::new();
    toggle(&mut f.ui);
    video(&mut f, &mut p, json!({"poster":"cover","fanart":"scene"}));
    let before = body(&mut f.ui);
    f.ui.wait(170);
    respond(web.request("cover%2F HTTP"), POSTER);
    wait_change(&mut f.ui, &before);
    let cover = details(&mut f, &mut p);
    f.ui.wait(260);
    respond(web.request("scene%2F?width=320&height=320 HTTP"), WIDE);
    wait_change(&mut f.ui, &cover);
    screen(&mut f.ui, "details-fanart");
    let both = body(&mut f.ui);
    // The cast has the whole width, and both are still there after it.
    f.ui.keys("x\nz");
    assert!(both == body(&mut f.ui));
    assert!(web.0.accept().is_err());
}

#[test]
fn a_tall_programme_picture_fits_under_a_smaller_logo() {
    let (mut f, _hosts, mut p, web) = Web::new();
    toggle(&mut f.ui);
    start_station(
        &mut f,
        &mut p,
        false,
        station("City One", "image://mark/", "http://demo.invalid/show.jpg"),
    );
    let plain = body(&mut f.ui);
    f.ui.wait(170);
    respond(web.request("mark%2F HTTP"), DARK_MARK);
    wait_change(&mut f.ui, &plain);
    let logo = details(&mut f, &mut p);
    f.ui.wait(260);
    respond(web.request("show.jpg%2F?width=320&height=320 HTTP"), POSTER);
    wait_change(&mut f.ui, &logo);
    screen(&mut f.ui, "details-station");
}

#[test]
fn a_picture_that_is_the_cover_already_is_not_shown_twice() {
    let (mut f, _hosts, mut p, web) = Web::new();
    toggle(&mut f.ui);
    video(&mut f, &mut p, json!({"thumb":"same"}));
    let before = body(&mut f.ui);
    f.ui.wait(170);
    respond(web.request("same%2F HTTP"), POSTER);
    wait_change(&mut f.ui, &before);
    details(&mut f, &mut p);
    f.ui.wait(300).pump(20);
    assert!(web.0.accept().is_err());
}

#[test]
fn a_picture_that_fails_gives_way_to_the_next() {
    let (mut f, _hosts, mut p, web) = Web::new();
    toggle(&mut f.ui);
    f.ui.keys("tab");
    video(&mut f, &mut p, json!({"fanart":"broken","poster":"cover"}));
    f.ui.keys("shift+f").wait(10);
    let loading = body(&mut f.ui);
    respond(
        web.request("broken%2F?width=640&height=640 HTTP"),
        b"nonsense",
    );
    respond(web.request("cover%2F?width=640&height=640 HTTP"), POSTER);
    wait_change(&mut f.ui, &loading);
}
