//! What plays on Zero's own screen, opened with I.
use super::features::{body, respond, wait_change, Web};
use super::*;

const POSTER: &[u8] = include_bytes!("../data/sunset.jpg");
const LABELS: &str = "XBMC.GetInfoLabels";

/// Kodi's answers to one periodic read of the player.
fn sync(f: &mut Fake, p: &mut Peer, window: i64, kind: &str, item: Value) {
    p.gui(window);
    let id = u8::from(kind == "video");
    p.answer(
        "Player.GetActivePlayers",
        json!([{"type":kind,"playerid":id}]),
    );
    f.ui.pump(20);
    p.answer(
        "Player.GetProperties",
        json!({"speed":1,"time":{"minutes":34},"totaltime":{"hours":2,"minutes":49}}),
    );
    p.answer("Player.GetItem", json!({"item":item}));
    f.ui.pump(20);
}

fn play(f: &mut Fake, p: &mut Peer, kind: &str, item: Value) {
    p.notify("Player.OnPlay", json!({}));
    f.ui.pump(20).wait(150);
    sync(
        f,
        p,
        if kind == "video" { 12005 } else { 12006 },
        kind,
        item,
    );
}

fn film() -> Value {
    json!({"title":"The Long Valley","file":"/films/valley.mkv","art":{"poster":"cover"}})
}

fn known() -> Value {
    let cast: Vec<_> = (1..=14)
        .map(|n| json!({"name":format!("Actor Number {n}"),"role":format!("Villager {n}")}))
        .collect();
    json!({"item":{"year":2014,"genre":["Science fiction","Drama"],"runtime":10140,"rating":8.68,
        "director":["Jane Example"],"cast":cast,
        "plot":"A farmer leaves the valley. ".repeat(30)}})
}

fn film_labels() -> Value {
    json!({"VideoPlayer.VideoResolution":"1080","VideoPlayer.VideoCodec":"hevc",
        "VideoPlayer.HdrType":"","VideoPlayer.AudioCodec":"dca","VideoPlayer.AudioChannels":"6"})
}

fn open(f: &mut Fake, p: &mut Peer, item: Value, labels: Value) -> Value {
    f.ui.keys("i").pump(20);
    assert_ne!(f.ui.title(), "Kodi Zero");
    let asked = p.answer("Player.GetItem", item);
    p.answer(LABELS, labels);
    f.ui.pump(20);
    asked
}

#[test]
fn a_film_shows_its_facts_cast_and_plot() {
    let mut f = Fake::new();
    let mut p = f.connect();
    play(&mut f, &mut p, "video", film());
    let asked = open(&mut f, &mut p, known(), film_labels());
    assert_eq!(asked["playerid"], 1);
    for field in ["cast", "plot", "director", "rating", "runtime"] {
        assert!(asked["properties"]
            .as_array()
            .unwrap()
            .contains(&json!(field)));
    }
    screen(&mut f.ui, "details-plain");
    let overview = body(&mut f.ui);

    f.ui.keys("x");
    screen(&mut f.ui, "details-cast");
    let top = body(&mut f.ui);
    f.ui.keys("x");
    let next = body(&mut f.ui);
    assert!(top != overview && next != top);
    // The end is the end, and the way back leads to the overview.
    f.ui.keys("g\ng\ng\ng\ng");
    let end = body(&mut f.ui);
    f.ui.keys("x");
    assert!(body(&mut f.ui) == end);
    f.ui.keys("d\nd\nd\nd\nd");
    assert!(body(&mut f.ui) == top);
    f.ui.keys("z");
    assert!(body(&mut f.ui) == overview);

    f.ui.keys("f");
    screen(&mut f.ui, "details-plot");
    let plot = body(&mut f.ui);
    assert!(plot != overview && plot != top);
    f.ui.keys("fn+x");
    assert!(body(&mut f.ui) != plot);
    f.ui.keys("esc");
    assert_eq!(f.ui.title(), "Now playing");
    f.ui.keys("z");
    assert_eq!(f.ui.title(), "Kodi Zero");
    p.no_command();
}

#[test]
fn the_cover_stands_beside_the_facts() {
    let (mut f, _hosts, mut p, web) = Web::new();
    play(&mut f, &mut p, "video", film());
    f.ui.wait(170);
    let before = body(&mut f.ui);
    respond(web.request("cover%2F HTTP"), POSTER);
    wait_change(&mut f.ui, &before);
    open(&mut f, &mut p, known(), film_labels());
    screen(&mut f.ui, "details");
    let with = body(&mut f.ui);
    // The pad belongs to the remote only.
    f.ui.keys("z\ntab\ni").pump(20);
    p.answer("Player.GetItem", known());
    p.answer(LABELS, film_labels());
    f.ui.pump(20).wait(200).pump(20);
    assert!(body(&mut f.ui) == with);
}

#[test]
fn a_second_i_goes_to_the_tv_and_the_first_one_does_without_a_player() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("i");
    p.answer("Input.Info", json!("OK"));
    f.ui.pump(20).wait(150);
    play(&mut f, &mut p, "video", film());
    open(&mut f, &mut p, known(), film_labels());
    f.ui.keys("i");
    assert_eq!(f.ui.title(), "Kodi Zero");
    p.answer("Input.Info", json!("OK"));
    p.no_command();
}

#[test]
fn playback_keys_work_over_the_details() {
    let mut f = Fake::new();
    let mut p = f.connect();
    play(&mut f, &mut p, "video", film());
    open(&mut f, &mut p, known(), film_labels());
    f.ui.keys("space");
    p.answer("Player.PlayPause", json!({"speed":0}));
    f.ui.pump(10).keys("v");
    assert_eq!(
        p.answer("Application.SetVolume", json!(95)),
        json!({"volume":95})
    );
    f.ui.pump(10).keys("l");
    p.answer("Player.Seek", json!({}));
    f.ui.pump(10).keys("s");
    p.answer("Player.Stop", json!("OK"));
    f.ui.pump(10);
    assert_eq!(f.ui.title(), "Now playing");
}

#[test]
fn an_item_without_metadata_offers_no_empty_pages() {
    let mut f = Fake::new();
    let mut p = f.connect();
    play(&mut f, &mut p, "video", film());
    open(
        &mut f,
        &mut p,
        json!({"item":{"cast":[],"plot":"","rating":0.0,"runtime":0,"year":0}}),
        json!({}),
    );
    screen(&mut f.ui, "details-empty");
    let before = f.ui.frame().pixels().to_vec();
    f.ui.keys("x\nr\nf\ng");
    assert!(f.ui.frame().pixels() == before);
    p.no_command();
}

#[test]
fn refused_details_leave_the_title_and_the_streams() {
    let mut f = Fake::new();
    let mut p = f.connect();
    play(&mut f, &mut p, "video", film());
    f.ui.keys("i").pump(20);
    let loading = body(&mut f.ui);
    let id = p.recv("Player.GetItem")["id"].clone();
    p.write(
        json!({"id":id,"error":{"code":-32602}})
            .to_string()
            .as_bytes(),
    );
    p.answer(LABELS, film_labels());
    f.ui.pump(20);
    assert!(body(&mut f.ui) != loading);
    assert_eq!(f.ui.toast(), None);
    assert_eq!(f.ui.title(), "Now playing");
}

#[test]
fn the_next_item_replaces_the_details() {
    let mut f = Fake::new();
    let mut p = f.connect();
    play(&mut f, &mut p, "video", film());
    open(&mut f, &mut p, known(), film_labels());
    f.ui.keys("f");
    let old = body(&mut f.ui);
    play(
        &mut f,
        &mut p,
        "video",
        json!({"title":"Second Film","file":"/films/2.mkv"}),
    );
    // Nothing of the first film is left, not even its pages.
    let loading = body(&mut f.ui);
    assert!(loading != old);
    f.ui.keys("x\nf");
    assert!(body(&mut f.ui) == loading);
    p.answer(
        "Player.GetItem",
        json!({"item":{"year":1999,"plot":"Short."}}),
    );
    p.answer(LABELS, json!({}));
    f.ui.pump(20);
    assert!(body(&mut f.ui) != loading);
    f.ui.keys("f");
    screen(&mut f.ui, "details-short");
}

#[test]
fn streams_are_read_again_and_keep_the_place_in_the_plot() {
    let mut f = Fake::new();
    let mut p = f.connect();
    play(&mut f, &mut p, "video", film());
    open(&mut f, &mut p, known(), json!({}));
    let without = body(&mut f.ui);
    f.ui.keys("f\nx\nx");
    let place = body(&mut f.ui);
    let mut read = 0;
    for tick in 1..=4 {
        f.ui.wait(1000);
        if tick % 4 == 0 {
            sync(&mut f, &mut p, 12005, "video", film());
        } else {
            p.gui(12005);
            if tick == 2 {
                p.answer(LABELS, film_labels());
                read += 1;
            }
            f.ui.pump(10);
        }
    }
    assert_eq!(read, 1);
    assert!(body(&mut f.ui) == place);
    f.ui.keys("z");
    assert!(body(&mut f.ui) != without);
}

#[test]
fn a_song_shows_its_album_and_lyrics() {
    let mut f = Fake::new();
    let mut p = f.connect();
    let song = json!({"title":"Over Hills","artist":["Stephen and Friends"],"file":"/m/1.flac"});
    play(&mut f, &mut p, "audio", song);
    let asked = open(
        &mut f,
        &mut p,
        json!({"item":{"album":"Valleys","year":2003,"genre":["Folk"],"track":4,
            "lyrics":"[00:01.00]Over the hills\n[00:05.00]and far away"}}),
        json!({"MusicPlayer.Codec":"flac","MusicPlayer.Channels":"2",
            "MusicPlayer.SampleRate":"44.1","MusicPlayer.BitRate":"912"}),
    );
    assert_eq!(asked["playerid"], 0);
    screen(&mut f.ui, "details-song");
    let overview = body(&mut f.ui);
    f.ui.keys("x");
    assert!(body(&mut f.ui) == overview);
    f.ui.keys("f");
    assert!(body(&mut f.ui) != overview);
    screen(&mut f.ui, "details-lyrics");
}

#[test]
fn the_end_and_a_reconnect_are_followed() {
    let mut f = Fake::new();
    let mut p = f.connect();
    play(&mut f, &mut p, "video", film());
    open(&mut f, &mut p, known(), film_labels());
    let full = body(&mut f.ui);
    drop(p);
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "Now playing");
    assert!(body(&mut f.ui) != full);
    f.ui.wait(1100);
    let mut p = f.accept();
    p.answer("JSONRPC.SetConfiguration", json!({}));
    p.gui(12005);
    p.answer(
        "Player.GetActivePlayers",
        json!([{"type":"video","playerid":1}]),
    );
    p.volume(100, false);
    f.ui.pump(20);
    p.answer("Player.GetProperties", json!({"speed":1}));
    p.answer("Player.GetItem", json!({"item":film()}));
    f.ui.pump(20);
    p.answer("Player.GetItem", known());
    p.answer(LABELS, film_labels());
    f.ui.pump(20);
    assert!(body(&mut f.ui) == full);

    p.notify("Player.OnStop", json!({"end":true}));
    f.ui.pump(20).wait(150);
    p.gui(10000);
    p.answer("Player.GetActivePlayers", json!([]));
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "Now playing");
    assert!(body(&mut f.ui) != full);
    f.ui.keys("z");
    assert_eq!(f.ui.title(), "Kodi Zero");
}
