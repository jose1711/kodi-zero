use super::features::{respond, Web};
use super::paging::page;
use super::*;

const DIR: &str = "Files.GetDirectory";
const YT: &str = "plugin://plugin.video.youtube/";

fn addon(id: &str, name: &str) -> Value {
    json!({"addonid":id,"name":name,"enabled":true})
}

fn video() -> Value {
    json!({"addons":[
        addon("plugin.video.movies", "Movies"),
        addon("plugin.video.shows", "Series"),
        addon("plugin.video.youtube", "YouTube")
    ]})
}

fn music() -> Value {
    json!({"addons":[
        addon("plugin.audio.jukebox", "Jukebox"),
        addon("plugin.audio.radio", "Movies on air"),
        addon("plugin.audio.news", "Sport news")
    ]})
}

fn start() -> (Fake, Peer, Web) {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    l.set_nonblocking(true).unwrap();
    let mut f = Fake::with_http(l.local_addr().unwrap().port());
    let p = f.connect();
    (f, p, Web(l))
}

fn load(f: &mut Fake, p: &mut Peer, video: Value, music: Value) {
    p.answer("Addons.GetAddons", video);
    p.answer("Addons.GetAddons", music);
    f.ui.pump(20);
}

fn no_rows(ui: &mut Driver) -> bool {
    !ui.hits()
        .iter()
        .any(|(_, t)| matches!(t, Target::Row { .. }))
}

fn frame(ui: &mut Driver) -> Vec<u16> {
    ui.frame().pixels()[18 * 320..].to_vec()
}

#[test]
fn tab_cycles_kinds_and_keeps_text_and_selection_across_a_folder() {
    let (mut f, mut p, web) = start();
    f.ui.keys("e");
    load(&mut f, &mut p, video(), music());
    // Jukebox, Movies, Movies on air, Series, Sport news, YouTube
    assert_eq!(page(f.ui.keys("down\ndown"), 2), 4);
    screen(&mut f.ui, "addons-all");
    assert_eq!(page(f.ui.keys("tab"), 1), 3); // still Movies on air
    screen(&mut f.ui, "addons-music");
    assert_eq!(page(f.ui.keys("tab"), 0), 3); // Movies, not in Music
    screen(&mut f.ui, "addons-video");
    page(f.ui.keys("tab"), 1);

    assert_eq!(page(f.ui.keys("t\ntype movies\nenter"), 0), 2);
    assert_eq!(page(f.ui.keys("tab"), 0), 1);
    let root = frame(&mut f.ui);
    p.quiet();
    assert!(web.0.accept().is_err());
    f.ui.keys("enter");
    let params = web.answer(
        DIR,
        json!({"files":[{"filetype":"directory","label":"Rock","file":"next"}]}),
    );
    assert_eq!(params["directory"], "plugin://plugin.audio.radio/");
    f.ui.pump(20);
    let folder = frame(&mut f.ui);
    assert!(frame(f.ui.keys("tab\ntab")) == folder);
    f.ui.keys("esc");
    assert!(frame(&mut f.ui) == root);
    assert_eq!(
        page(
            f.ui.keys("backspace\nbackspace\nbackspace\nbackspace\nbackspace\nbackspace"),
            0
        ),
        3
    );
    // The kind also survives leaving and loading the root again.
    f.ui.keys("esc\ne");
    load(&mut f, &mut p, video(), music());
    f.ui.keys("enter");
    assert_eq!(
        web.post(DIR).0["params"]["directory"],
        "plugin://plugin.audio.jukebox/"
    );
}

#[test]
fn tab_while_loading_applies_with_the_text_and_sends_nothing() {
    let (mut f, mut p, web) = start();
    f.ui.keys("e\ntab\nt\ntype sp");
    assert_eq!(f.ui.title(), "Add-ons");
    screen(&mut f.ui, "addons-loading-music");
    load(&mut f, &mut p, video(), music());
    assert_eq!(page(&mut f.ui, 0), 1);
    p.quiet();
    f.ui.keys("enter\nenter\ntab\ntab");
    let (req, stream) = web.post(DIR);
    assert_eq!(req["params"]["directory"], "plugin://plugin.audio.news/");
    respond(
        stream,
        json!({"id":req["id"],"result":{"files":[]}})
            .to_string()
            .as_bytes(),
    );
    // Tab during a folder is idle, so the root is still Music.
    f.ui.pump(20).keys("esc\nbackspace\nbackspace");
    assert_eq!(page(&mut f.ui, 0), 3);
}

#[test]
fn empty_kind_says_so_and_tab_leads_back() {
    let (mut f, mut p, web) = start();
    f.ui.keys("e");
    load(&mut f, &mut p, video(), json!({"addons":[]}));
    f.ui.keys("tab");
    assert!(no_rows(&mut f.ui));
    screen(&mut f.ui, "addons-no-music");
    f.ui.keys("enter\ntab\nt\ntype xyz");
    assert!(no_rows(&mut f.ui));
    screen(&mut f.ui, "addons-video-no-match");
    f.ui.keys("backspace\nbackspace\nbackspace\ntab");
    assert_eq!(page(&mut f.ui, 0), 3);
    p.quiet();
    assert!(web.0.accept().is_err());
}

#[test]
fn quick_search_finds_youtube_from_music_and_never_fills_the_history() {
    let (mut f, mut p, web) = start();
    f.ui.keys("e");
    load(&mut f, &mut p, video(), music());
    f.ui.keys("tab");
    let root = frame(&mut f.ui);
    // More searches than the history holds levels.
    for i in 0..14 {
        if i == 0 {
            // Opening an item is the way back to the remote with a history.
            f.ui.keys("enter");
            web.answer(
                DIR,
                json!({"files":[{"filetype":"file","label":"Song","file":"plugin://a/1"}]}),
            );
        } else {
            f.ui.keys(&format!("q\ntype fox{i}\nenter"));
            let params = web.answer(
                DIR,
                json!({"files":[{"filetype":"file","label":"Fox","file":format!("{YT}play/?video_id={i}")}]}),
            );
            assert_eq!(
                params["directory"],
                format!("{YT}kodion/search/query/?q=fox{i}")
            );
        }
        f.ui.pump(20).keys("enter");
        web.answer("Player.Open", json!("OK"));
        f.ui.pump(20);
        assert_eq!(f.ui.title(), "Kodi Zero");
    }
    f.ui.keys("e");
    for _ in 0..12 {
        if f.ui.title() == "Add-ons" {
            break;
        }
        f.ui.keys("esc");
    }
    assert!(frame(&mut f.ui) == root);
}

#[test]
fn switching_kodi_starts_again_from_all() {
    let (mut f, hosts) = Hosts::start(&[LIVING, STUDY], 0);
    let mut old = f.connect();
    f.ui.keys("e");
    load(&mut f, &mut old, video(), music());
    assert_eq!(page(f.ui.keys("tab"), 0), 3);
    f.ui.keys("esc\nw");
    let mut next = hosts.connect(&mut f, 1);
    f.ui.keys("e");
    load(&mut f, &mut next, video(), music());
    assert_eq!(page(&mut f.ui, 0), 4);
}

#[test]
fn version_is_the_last_row_of_the_app_and_only_informs() {
    let mut f = Fake::new();
    let mut p = f.connect();
    for (i, layout) in ["", "tab"].into_iter().enumerate() {
        // Up wraps to Close app. The SDK adds that row and Help.
        f.ui.keys(layout).keys("8\nup\nup\nup");
        screen(&mut f.ui, &format!("menu-version-{i}"));
        let last = frame(&mut f.ui);
        f.ui.keys("enter").pump(10);
        assert!(f.ui.menu_open() && frame(&mut f.ui) == last);
        p.quiet();
        f.ui.keys("down\ndown\ndown\nesc");
    }
}
