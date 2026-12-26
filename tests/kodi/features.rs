use super::*;

const GET: &str = "Favourites.GetFavourites";
const POSTER: &[u8] = include_bytes!("../data/sunset.jpg");
const WIDE: &[u8] = include_bytes!("../data/ridge.jpg");

fn sample() -> Value {
    json!({"favourites":[
        {"title":" [B]Červené údolie[/B]","type":"media","path":"plugin://demo/1","thumbnail":"https://example.invalid/sunset.jpg"},
        {"title":"[COLOR=orange]Filmové novinky[/COLOR]","type":"window","window":"videos","windowparameter":"plugin://demo/films"},
        {"title":"Šíry svet hôr","type":"media","path":"plugin://demo/2","thumbnail":"image://ridge/"},
        {"title":"[I]Červené leto[/I]","type":"media","path":"plugin://demo/3"},
        {"title":"Detské rozprávky","type":"window","window":"addonbrowser"}
    ]})
}

pub(super) fn body(ui: &mut Driver) -> Vec<u16> {
    ui.frame().pixels()[18 * 320..150 * 320].to_vec()
}

#[test]
fn large_split_favourites_type_while_loading_and_slow_launch() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("0\nt\ntype fox");
    assert_eq!(f.ui.title(), "Favourites");
    let req = p.recv(GET);
    assert_eq!(
        req["params"]["properties"],
        json!(["window", "path", "thumbnail", "windowparameter"])
    );
    let mut rows =
        vec![json!({"type":"media","title":"Červená líška","path":"x".repeat(420)}); 334];
    rows.push(json!({"type":"media","title":"Fox","path":"https://example.invalid/fox"}));
    let data = json!({"id":req["id"],"result":{"favourites":rows}}).to_string();
    assert!(data.len() > 128 * 1024);
    for chunk in data.as_bytes().chunks(7777) {
        p.write(chunk);
        f.ui.pump(4);
    }
    f.ui.pump(30).keys("enter\nenter");
    assert_eq!(f.ui.title(), "Kodi Zero");
    let open = p.recv("Player.Open");
    assert_eq!(
        open["params"],
        json!({"item":{"file":"https://example.invalid/fox"}})
    );
    p.keep_alive(&mut f.ui, 16);
    f.ui.keys("h");
    assert_eq!(f.ui.status().as_deref(), Some("Online"));
    p.answer("Input.Home", json!("OK"));
    f.ui.pump(20).keys("0\nenter");
    p.recv(GET);
    assert_eq!(f.ui.toast(), Some("Already opening a favourite"));
    p.quiet();
    p.write(
        json!({"id":open["id"],"result":"OK"})
            .to_string()
            .as_bytes(),
    );
    f.ui.pump(20);
}

#[test]
fn cached_selection_survives_reorder_and_window_failure_is_private() {
    let mut f = Fake::new();
    let mut p = f.connect();
    let mut items = sample();
    items["favourites"][0]["thumbnail"] = Value::Null;
    f.ui.keys("0");
    p.answer(GET, items.clone());
    f.ui.pump(20).keys("fn+x\nesc\n0");
    let before = body(&mut f.ui);
    items["favourites"].as_array_mut().unwrap().reverse();
    p.answer(GET, items);
    f.ui.pump(20);
    assert!(body(&mut f.ui) != before);
    f.ui.keys("enter");
    let req = p.recv("GUI.ActivateWindow");
    assert_eq!(
        req["params"],
        json!({"window":"videos","parameters":["plugin://demo/films","return"]})
    );
    p.write(
        json!({"id":req["id"],"error":{"message":"plugin://private:secret@demo"}})
            .to_string()
            .as_bytes(),
    );
    f.ui.pump(20);
    assert_eq!(f.ui.toast(), Some("Cannot open favourite. Check add-on"));
}

#[test]
fn switch_during_refresh_drops_old_cache_and_pending_reply() {
    let (mut f, hosts) = Hosts::start(&[LIVING, STUDY], 0);
    let mut first = f.connect();
    f.ui.keys("0");
    first.answer(GET, sample());
    f.ui.pump(10).keys("esc\n0");
    first.recv(GET);
    f.ui.keys("esc\nw");
    first.closed_without_more_requests();
    let mut second = hosts.connect(&mut f, 1);
    f.ui.keys("0\nenter");
    second.recv(GET);
    second.quiet();
    assert_eq!(f.ui.title(), STUDY);
}

#[test]
fn empty_loading_and_offline_favourites() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("0");
    screen(&mut f.ui, "favourites-loading");
    p.answer(GET, json!({"favourites":[]}));
    f.ui.pump(20);
    screen(&mut f.ui, "favourites-empty");
    drop(p);
    f.ui.pump(20);
    screen(&mut f.ui, "favourites-offline");
    f.ui.wait(1100);
    let mut p = f.connect();
    p.recv(GET);
}

fn video(f: &mut Fake, p: &mut Peer, art: Value) {
    p.notify("Player.OnPlay", json!({}));
    f.ui.pump(20).wait(150);
    p.gui(12005);
    p.answer(
        "Player.GetActivePlayers",
        json!([{"type":"video","playerid":1}]),
    );
    f.ui.pump(20);
    p.answer(
        "Player.GetProperties",
        json!({"speed":0,"time":{"minutes":34},"totaltime":{"hours":1,"minutes":29}}),
    );
    let params=p.answer("Player.GetItem",json!({"item":{"type":"episode","showtitle":"Cesty Slovenskom a príbehy z horských dolín","season":2,"episode":5,"title":"Údolie pod štítmi","art":art}}));
    for field in ["art", "thumbnail", "fanart"] {
        assert!(params["properties"]
            .as_array()
            .unwrap()
            .contains(&json!(field)));
    }
    f.ui.pump(20);
}

#[test]
fn subtitle_shortcuts_require_video_and_throttle_delay() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("y\nu");
    assert_eq!(f.ui.toast(), Some("Play a video first"));
    p.quiet();
    video(&mut f, &mut p, json!({}));
    f.ui.keys("down y").wait(720).keys("up y");
    assert_eq!(
        p.recv("Input.ExecuteAction")["params"]["action"],
        "subtitledelayminus"
    );
    p.quiet();
    f.ui.keys("8").keys(&"down\n".repeat(7)).keys("enter");
    assert_eq!(
        p.recv("GUI.ActivateWindow")["params"],
        json!({"window":"subtitlesearch"})
    );
    let mut other = Fake::new();
    let mut p = other.connect();
    video(&mut other, &mut p, json!({}));
    other.ui.keys("u");
    assert_eq!(
        p.recv("Input.ExecuteAction")["params"]["action"],
        "subtitledelayplus"
    );
}

pub(super) struct Web(pub(super) TcpListener);
impl Web {
    pub(super) fn new() -> (Fake, Hosts, Peer, Self) {
        let web = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        web.set_nonblocking(true).unwrap();
        let (mut f, hosts) =
            Hosts::with_http(&[LIVING, STUDY], 0, web.local_addr().unwrap().port());
        let p = f.connect();
        (f, hosts, p, Self(web))
    }
    pub(super) fn accept(&self) -> (String, BufReader<TcpStream>) {
        let start = Instant::now();
        let socket = loop {
            if let Ok((s, _)) = self.0.accept() {
                break s;
            }
            assert!(
                start.elapsed() < Duration::from_secs(2),
                "missing HTTP request"
            );
            std::thread::sleep(Duration::from_millis(5));
        };
        socket
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        let mut reader = BufReader::new(socket);
        let mut header = String::new();
        while !header.ends_with("\r\n\r\n") {
            assert_ne!(reader.read_line(&mut header).unwrap(), 0);
        }
        (header, reader)
    }
    pub(super) fn post(&self, method: &str) -> (Value, TcpStream) {
        use std::io::Read;
        let (header, mut reader) = self.accept();
        assert!(header.starts_with("POST /jsonrpc HTTP/1.1\r\n"));
        assert!(header.contains("Content-Type: application/json\r\n"));
        assert!(header.contains(&format!("Host: {}\r\n", self.0.local_addr().unwrap())));
        let len = header
            .lines()
            .find_map(|s| s.strip_prefix("Content-Length: "))
            .unwrap()
            .parse()
            .unwrap();
        let mut bytes = vec![0; len];
        reader.read_exact(&mut bytes).unwrap();
        let req: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(req["jsonrpc"], "2.0");
        assert_eq!(req["method"], method);
        assert!(req["id"].is_u64());
        (req, reader.into_inner())
    }
    pub(super) fn answer(&self, method: &str, result: Value) -> Value {
        let (req, stream) = self.post(method);
        respond(
            stream,
            json!({"id":req["id"],"result":result})
                .to_string()
                .as_bytes(),
        );
        req["params"].clone()
    }
    pub(super) fn request(&self, expected: &str) -> TcpStream {
        let (header, reader) = self.accept();
        assert!(header.starts_with("GET /image/image%3A%2F%2F"));
        assert!(header.contains(expected));
        reader.into_inner()
    }
}
pub(super) fn respond(mut stream: TcpStream, bytes: &[u8]) {
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        bytes.len()
    )
    .unwrap();
    stream.write_all(bytes).unwrap();
}

pub(super) fn wait_change(ui: &mut Driver, before: &[u16]) {
    let end = Instant::now() + Duration::from_secs(2);
    while body(ui) == before {
        assert!(Instant::now() < end, "art did not appear");
        ui.pump(15);
    }
}

#[test]
fn youtube_query_edits_at_cursor_then_results_page_to_only_the_final_preview() {
    let (mut f, _hosts, mut p, web) = Web::new();
    f.ui.keys("q\ntype ac\nfn+z\nb\nright\nd\nenter");
    p.video_addons(json!({"addons":[
        {"addonid":"plugin.video.youtube","enabled":true,"name":"YouTube"}
    ]}));
    f.ui.pump(20);
    let files: Vec<_> = (0..20).map(|i|json!({
        "label": format!("Hory a doliny na Slovensku počas všetkých ročných období {i}"),
        "filetype":"file", "file":format!("plugin://plugin.video.youtube/play/?video_id={i}"),
        "thumbnail":format!("image://film{i}/")
    })).collect();
    let params = web.answer("Files.GetDirectory", json!({"files":files}));
    assert_eq!(
        params["directory"],
        "plugin://plugin.video.youtube/kodion/search/query/?q=abcd"
    );
    f.ui.pump(20).keys("t\ntype hory\nenter").wait(170);
    let before = body(&mut f.ui);
    respond(web.request("film0%2F HTTP"), WIDE);
    wait_change(&mut f.ui, &before);
    let n = super::paging::page(&mut f.ui, 0);
    assert!(n > 1);
    super::paging::page(f.ui.keys("fn+c\nright"), 2 * n);
    f.ui.wait(170);
    respond(web.request(&format!("film{}%2F HTTP", 2 * n)), WIDE);
    f.ui.pump(60);
    assert!(web.0.accept().is_err());
    f.ui.keys("enter");
    assert_eq!(
        web.post("Player.Open").0["params"]["item"]["file"],
        format!("plugin://plugin.video.youtube/play/?video_id={}", 2 * n)
    );
}

#[test]
fn favourites_preview_search_and_latest_only() {
    let (mut f, _hosts, mut p, web) = Web::new();
    f.ui.keys("0");
    p.answer(GET, sample());
    f.ui.pump(20).wait(170);
    let first = web.request("sunset.jpg");
    f.ui.keys("fn+x");
    screen(&mut f.ui, "favourites-plain");
    f.ui.keys("fn+x\nfn+f\nfn+x").wait(170);
    let before = body(&mut f.ui);
    assert!(web.0.accept().is_err());
    respond(first, POSTER);
    f.ui.pump(90);
    assert!(body(&mut f.ui) == before);
    respond(web.request("ridge%2F HTTP"), WIDE);
    wait_change(&mut f.ui, &before);
    screen(&mut f.ui, "favourites-preview");
    f.ui.keys("t\ntype cervene");
    screen(&mut f.ui, "favourites-filter");
    f.ui.keys("type xxx");
    screen(&mut f.ui, "favourites-no-match");
}

#[test]
fn switch_during_download_rejects_late_image_even_for_same_url() {
    let (mut f, hosts, mut p, web) = Web::new();
    f.ui.keys("0");
    p.answer(GET, sample());
    f.ui.pump(20).wait(170);
    let first = web.request("sunset.jpg");
    f.ui.keys("esc\nw");
    let mut next = hosts.connect(&mut f, 1);
    f.ui.keys("0");
    next.answer(GET, sample());
    f.ui.pump(20).wait(170);
    let before = body(&mut f.ui);
    respond(first, POSTER);
    f.ui.pump(90);
    assert!(body(&mut f.ui) == before);
    respond(web.request("sunset.jpg"), WIDE);
    wait_change(&mut f.ui, &before);
}

#[test]
fn classic_pad_skips_cover_download_until_standard_layout_returns() {
    let (mut f, _hosts, mut p, web) = Web::new();
    f.ui.keys("tab");
    video(&mut f, &mut p, json!({"poster":"portrait"}));
    f.ui.wait(200).pump(20);
    assert!(web.0.accept().is_err());
    f.ui.keys("tab").wait(170);
    let before = body(&mut f.ui);
    respond(web.request("portrait"), POSTER);
    wait_change(&mut f.ui, &before);
}

#[test]
fn covers_use_poster_then_thumb_then_fanart_and_fail_quietly() {
    let (mut f, _hosts, mut p, web) = Web::new();
    video(&mut f, &mut p, json!({"icon":"image://DefaultVideo.png/"}));
    screen(&mut f.ui, "no-cover");
    let before = body(&mut f.ui);
    video(&mut f, &mut p, json!({"poster":"portrait","thumb":"other"}));
    f.ui.wait(170);
    respond(web.request("portrait"), POSTER);
    wait_change(&mut f.ui, &before);
    screen(&mut f.ui, "portrait");
    let sound = sound_row(&mut f.ui);
    p.notify(
        "Application.OnVolumeChanged",
        json!({"volume":100,"muted":true}),
    );
    f.ui.pump(20);
    assert!(sound_row(&mut f.ui) != sound);
    screen(&mut f.ui, "muted");
    p.notify(
        "Application.OnVolumeChanged",
        json!({"volume":65,"muted":false}),
    );
    video(
        &mut f,
        &mut p,
        json!({"poster":"missing","thumb":"broken","fanart":"wide"}),
    );
    f.ui.wait(170);
    web.request("missing")
        .write_all(b"HTTP/1.1 404 Missing\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    respond(web.request("broken%2F HTTP"), &[255, 216, 1, 2, 255, 217]);
    respond(
        web.request("broken%2F?width=168&height=168 HTTP"),
        b"broken again",
    );
    // The volume and mute hints already changed. Wait for the cover itself.
    let before = body(&mut f.ui);
    respond(web.request("wide%2F HTTP"), WIDE);
    wait_change(&mut f.ui, &before);
    let middle = 46 * 320 + 260..46 * 320 + 310;
    assert_ne!(before[middle.clone()], body(&mut f.ui)[middle]);
    assert_eq!(f.ui.toast(), None);
    screen(&mut f.ui, "landscape");
}

#[test]
fn http_port_edit_validates_and_keeps_rpc_session() {
    let (mut f, hosts) = Hosts::start(&[LIVING, STUDY], 0);
    let mut p = f.connect();
    f.ui.keys("p\nenter\ntab\ntab\ntab\nbackspace\nbackspace\nbackspace\nbackspace\ntype 0\nenter");
    assert_eq!(f.ui.toast(), Some("HTTP port must be 1 to 65535"));
    f.ui.keys("backspace\ntype 8181\nenter\nesc\nh");
    p.answer("Input.Home", json!("OK"));
    assert_eq!(hosts.saved()["instances"][0]["http_port"], 8181);
    assert_eq!(hosts.saved()["instances"][1]["http_port"], 8080);
}

#[test]
fn audio_is_not_a_video_even_if_player_id_is_one() {
    let mut f = Fake::new();
    let mut p = f.connect();
    p.notify("Player.OnPlay", json!({}));
    f.ui.pump(20).wait(150);
    p.gui(12006);
    p.answer(
        "Player.GetActivePlayers",
        json!([{"type":"audio","playerid":1}]),
    );
    f.ui.pump(20);
    p.answer("Player.GetProperties", json!({"speed":1}));
    p.answer("Player.GetItem", json!({"item":{"title":"Song"}}));
    f.ui.pump(20).keys("y\nu");
    assert_eq!(f.ui.toast(), Some("Play a video first"));
    p.quiet();
}

#[test]
fn cached_image_reappears_without_a_second_http_request() {
    let (mut f, _hosts, mut p, web) = Web::new();
    f.ui.keys("0");
    p.answer(GET, sample());
    f.ui.pump(20).wait(170);
    let before = body(&mut f.ui);
    respond(web.request("sunset.jpg%2F HTTP"), POSTER);
    wait_change(&mut f.ui, &before);
    assert!(web.0.accept().is_err());
    let painted = body(&mut f.ui);
    f.ui.keys("down\nup").wait(200).pump(20);
    assert!(body(&mut f.ui) == painted);
    assert!(web.0.accept().is_err());
}

#[test]
fn addon_logo_layout_and_fallback() {
    let (mut f, _hosts, mut p, web) = Web::new();
    f.ui.keys("e");
    let params = p.video_addons(
        json!({"addons":[
            {"addonid":"plugin.video.demo","name":"Televízny archív","enabled":true,"thumbnail":"image://demo%2Ficon.png/"},
            {"addonid":"plugin.video.cinema","name":"Kino","enabled":true},
            {"addonid":"plugin.video.live","name":"Naživo","enabled":true,"thumbnail":"image://bad/"},
            {"addonid":"plugin.video.docs","name":"Dokumentárne filmy","enabled":true},
            {"addonid":"plugin.video.shows","name":"Seriály","enabled":true}
        ]}),
    );
    assert_eq!(
        params["properties"],
        json!(["name", "enabled", "thumbnail"])
    );
    // Four of the five rows fit, so reach the row the way the check below does.
    f.ui.pump(20).keys("up");
    body(&mut f.ui);
    f.ui.keys("down\ndown");
    let plain = body(&mut f.ui);
    f.ui.keys("up\nup").wait(170);
    let before = body(&mut f.ui);
    respond(web.request("demo%252Ficon.png%2F HTTP"), PNG);
    wait_change(&mut f.ui, &before);
    let after = body(&mut f.ui);
    // The transparent square PNG changes the right side only. All visible
    // labels, including the selected one, must still fit in their rows.
    for (a, b) in before.chunks(320).zip(after.chunks(320)) {
        assert_eq!(&a[..200], &b[..200]);
    }
    assert_ne!(before[66 * 320 + 272], after[66 * 320 + 272]);
    assert_eq!(
        f.ui.hits()
            .iter()
            .filter(|(_, t)| matches!(t, Target::Row { .. }))
            .count(),
        4
    );
    screen(&mut f.ui, "addons-logo");

    f.ui.keys("down\ndown").wait(170);
    assert!(body(&mut f.ui) == plain);
    assert!(web.0.accept().is_err());
    f.ui.keys("down").wait(170);
    let before = body(&mut f.ui);
    respond(web.request("bad%2F HTTP"), b"broken");
    respond(web.request("bad%2F?width=168&height=168 HTTP"), b"broken");
    f.ui.pump(100);
    assert!(body(&mut f.ui) == before);
    assert_eq!(f.ui.toast(), None);
    f.ui.keys("enter");
    assert_eq!(
        web.post("Files.GetDirectory").0["params"]["directory"],
        "plugin://plugin.video.live/"
    );
}

#[test]
fn addon_list_uses_thumbnail_cache_and_preserves_selection() {
    let (mut f, _hosts, mut p, web) = Web::new();
    f.ui.keys("q\ntype tatry\nenter");
    p.video_addons(
        json!({"addons":[{"addonid":"plugin.video.youtube","name":"YouTube","enabled":true}]}),
    );
    f.ui.pump(20);
    web.answer("Files.GetDirectory",json!({"files":[
        {"filetype":"directory","label":"Playlisty","file":"plugin://plugin.video.youtube/lists/"},
        {"filetype":"file","label":"Na hrebeni Tatier – zimný prechod cez dolinu a návrat po západe slnka s Ľubošom","file":"plugin://plugin.video.youtube/play/?video_id=top","thumbnail":"image://ridge/"},
        {"filetype":"file","label":"Zima v horách","file":"plugin://plugin.video.youtube/play/?video_id=snow"},
        {"filetype":"directory","label":"Kanály","file":"plugin://plugin.video.youtube/channels/"},
        {"filetype":"file","label":"Štrbské pleso z výšky – čo všetko uvidíte na chodníku pred príchodom prvých lúčov ranného slnka?","file":"plugin://plugin.video.youtube/play/?video_id=lake","thumbnail":"image://ridge/"}
    ]}));
    f.ui.pump(15).keys("down").wait(170);
    let before = body(&mut f.ui);
    respond(web.request("ridge%2F HTTP"), WIDE);
    wait_change(&mut f.ui, &before);
    screen(&mut f.ui, "youtube-preview");
    f.ui.keys("up\nup").wait(180).pump(20);
    screen(&mut f.ui, "youtube-long");
    f.ui.keys("down\ndown").wait(180).pump(20);
    assert!(web.0.accept().is_err());
    f.ui.keys("enter");
    assert_eq!(
        web.post("Player.Open").0["params"]["item"]["file"],
        "plugin://plugin.video.youtube/play/?video_id=top"
    );
}

const OVERSIZE: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Length: 1488912\r\n\r\n";
const PNG: &[u8] = include_bytes!("../../icon.png");

fn preview() -> (Fake, Hosts, Peer, Web, TcpStream) {
    let (mut f, hosts, mut p, web) = Web::new();
    f.ui.keys("0");
    p.answer(GET, sample());
    f.ui.pump(20).wait(170);
    let original = web.request("sunset.jpg%2F HTTP");
    (f, hosts, p, web, original)
}

fn resized(web: &Web) -> TcpStream {
    web.request("https%253A%252F%252Fexample.invalid%252Fsunset.jpg%2F?width=168&height=168 HTTP")
}

#[test]
fn oversized_header_alone_triggers_one_resized_png_and_displays_it() {
    use std::io::Read;
    let (mut f, _hosts, _p, web, mut original) = preview();
    let before = body(&mut f.ui);
    // Keep the connection open and withhold the body. The client must close first.
    original.write_all(OVERSIZE).unwrap();
    assert_eq!(original.read(&mut [0]).unwrap(), 0);
    respond(resized(&web), PNG);
    wait_change(&mut f.ui, &before);
    assert!(web.0.accept().is_err());
}

#[test]
fn forbidden_dimensions_request_a_smaller_copy_before_the_next_cover() {
    let (mut f, _hosts, mut p, web) = Web::new();
    video(
        &mut f,
        &mut p,
        json!({"poster":"image://large/","thumb":"other"}),
    );
    f.ui.wait(170);
    let before = body(&mut f.ui);
    let mut huge = PNG.to_vec();
    huge[16..20].copy_from_slice(&4097u32.to_be_bytes());
    respond(web.request("large%2F HTTP"), &huge);
    respond(web.request("large%2F?width=168&height=168 HTTP"), PNG);
    wait_change(&mut f.ui, &before);
    assert!(web.0.accept().is_err());
}

#[test]
fn missing_and_unauthorized_images_never_request_a_resize() {
    for status in ["404 Missing", "401 Unauthorized"] {
        let (mut f, _hosts, _p, web, mut original) = preview();
        let before = body(&mut f.ui);
        write!(
            original,
            "HTTP/1.1 {status}\r\nContent-Length: 1488912\r\n\r\n"
        )
        .unwrap();
        f.ui.pump(100);
        assert!(body(&mut f.ui) == before);
        assert!(web.0.accept().is_err());
    }
}

#[test]
fn oversized_or_corrupt_resized_copy_stops_after_one_attempt() {
    for too_big in [true, false] {
        let (mut f, _hosts, _p, web, mut original) = preview();
        let before = body(&mut f.ui);
        original.write_all(OVERSIZE).unwrap();
        let mut smaller = resized(&web);
        if too_big {
            smaller.write_all(OVERSIZE).unwrap();
        } else {
            respond(smaller, b"not an image");
        }
        f.ui.pump(100);
        assert!(body(&mut f.ui) == before);
        assert_eq!(f.ui.toast(), None);
        assert!(web.0.accept().is_err());
    }
}

#[test]
fn scrolling_before_the_header_skips_resize_for_the_old_row() {
    let (mut f, _hosts, _p, web, mut original) = preview();
    f.ui.keys("down\ndown").wait(170);
    let before = body(&mut f.ui);
    original.write_all(OVERSIZE).unwrap();
    f.ui.pump(40);
    respond(web.request("ridge%2F HTTP"), WIDE);
    wait_change(&mut f.ui, &before);
    assert!(web.0.accept().is_err());
}

#[test]
fn late_resized_image_is_discarded_after_scrolling() {
    let (mut f, _hosts, _p, web, mut original) = preview();
    original.write_all(OVERSIZE).unwrap();
    let smaller = resized(&web);
    f.ui.keys("down\ndown").wait(170);
    let before = body(&mut f.ui);
    respond(smaller, PNG);
    f.ui.pump(50);
    assert!(body(&mut f.ui) == before);
    respond(web.request("ridge%2F HTTP"), WIDE);
    wait_change(&mut f.ui, &before);
}

#[path = "fanart.rs"]
mod fanart;
