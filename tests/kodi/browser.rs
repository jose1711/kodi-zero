use super::features::{respond, Web};
use super::*;

const ADDONS: &str = "Addons.GetAddons";
const DIR: &str = "Files.GetDirectory";
const YT: &str = "plugin://plugin.video.youtube/";

fn addons(enabled: bool) -> Value {
    json!({"addons":[
        {"addonid":"script.video.news","name":"Script","enabled":true},
        {"addonid":"plugin.program.demo","name":"Program","enabled":true},
        {"addonid":"plugin.video.cinema","name":"[B]Movies[/B]","enabled":true},
        {"addonid":"plugin.video.disabled","name":"Disabled","enabled":false},
        {"addonid":"plugin.video.youtube","name":"YouTube","enabled":enabled},
        {"addonid":"plugin.video.archive","name":"TV archive","enabled":true},
        {"addonid":"plugin.video.docs","name":"Documentaries","enabled":true},
        {"addonid":"plugin.video.shows","name":"Series","enabled":true}
    ]})
}

fn menu() -> Value {
    json!({"files":[
        {"filetype":"directory","label":"New videos","file":format!("{YT}new/")},
        {"filetype":"directory","label":"Liked videos","file":format!("{YT}liked/")},
        {"filetype":"directory","label":"Playlists","file":format!("{YT}playlists/")},
        {"filetype":"file","label":"Switch user","file":format!("{YT}users/switch/")},
        {"filetype":"file","label":"Sign out","file":format!("{YT}sign/out/")}
    ]})
}

fn results() -> Value {
    json!({"files":[
        {"filetype":"directory","label":"Channels","file":format!("{YT}channels/")},
        {"filetype":"directory","label":"Playlists","file":format!("{YT}lists/")},
        {"filetype":"file","label":"[COLOR=red]High Peaks[/COLOR] – a winter crossing of the valley and the way back after sunset","file":format!("{YT}play/?video_id=sample"),"duration":120},
        {"filetype":"file","label":"Crystal Lake from above","file":format!("{YT}play/?video_id=second")},
        {"filetype":"directory","label":"Hikes with Luke","file":format!("{YT}channel/")}
    ]})
}

fn listener() -> Web {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    l.set_nonblocking(true).unwrap();
    Web(l)
}

fn start() -> (Fake, Peer, Web) {
    let web = listener();
    let mut f = Fake::with_http(web.0.local_addr().unwrap().port());
    let p = f.connect();
    (f, p, web)
}

fn root() -> (Fake, Peer, Web) {
    let (mut f, mut p, web) = start();
    f.ui.keys("e");
    assert_eq!(
        p.video_addons(addons(true)),
        json!({"type":"xbmc.addon.video","properties":["name","enabled","thumbnail"]})
    );
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "Add-ons");
    f.ui.keys("up"); // YouTube sorts last.
    (f, p, web)
}

fn list_frame(ui: &mut Driver) -> Vec<u16> {
    ui.frame().pixels()[18 * 320..].to_vec()
}

fn reply((req, stream): (Value, TcpStream), result: Value) {
    respond(
        stream,
        json!({"id":req["id"],"result":result})
            .to_string()
            .as_bytes(),
    );
}

#[test]
fn nested_back_restores_filter_selection_and_launch_resumes() {
    let (mut f, mut p, web) = root();
    screen(&mut f.ui, "addons");
    f.ui.keys("enter");
    assert_eq!(
        web.answer(DIR, menu()),
        json!({"directory":YT,"media":"video","properties":["thumbnail","duration"]})
    );
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "YouTube");
    screen(&mut f.ui, "youtube-menu");
    f.ui.keys("t\ntype videos\nenter\nx");
    let parent = list_frame(&mut f.ui);
    f.ui.keys("enter");
    assert_eq!(
        web.answer(DIR, results())["directory"],
        format!("{YT}liked/")
    );
    f.ui.pump(20).keys("esc");
    assert!(list_frame(&mut f.ui) == parent);
    p.quiet();
    assert!(web.0.accept().is_err());
    f.ui.keys("enter");
    assert_eq!(
        web.answer(DIR, results())["directory"],
        format!("{YT}liked/")
    );
    f.ui.pump(20).keys("t\ntype lake\nenter");
    let selected = list_frame(&mut f.ui);
    f.ui.keys("f");
    assert_eq!(f.ui.title(), "Kodi Zero");
    assert_eq!(
        web.post("Player.Open").0["params"],
        json!({"item":{"file":format!("{YT}play/?video_id=second")}})
    );
    f.ui.keys("e");
    assert_eq!(f.ui.title(), "Liked videos");
    assert!(list_frame(&mut f.ui) == selected);
    f.ui.keys("enter");
    assert_eq!(f.ui.toast(), Some("Already opening an item"));
    f.ui.keys("z\nesc\nz\nh");
    p.recv("Input.Home");
    assert_eq!(f.ui.title(), "Kodi Zero");
}

#[test]
fn cancel_drops_old_response_even_during_another_load() {
    let (mut f, mut p, web) = root();
    f.ui.keys("enter\nenter\nenter");
    let old = web.post(DIR);
    p.quiet();
    assert!(web.0.accept().is_err());
    f.ui.keys("esc\ndown\ndown\nenter");
    let next = web.post(DIR);
    assert_eq!(
        next.0["params"]["directory"],
        "plugin://plugin.video.cinema/"
    );
    reply(old, menu());
    f.ui.pump(15).keys("enter");
    p.quiet();
    assert!(web.0.accept().is_err());
    reply(next, json!({"files":[]}));
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "Movies");
    screen(&mut f.ui, "addon-empty");
    f.ui.keys("enter\nesc\nesc");
    assert_eq!(f.ui.title(), "Kodi Zero");
    p.quiet();
    assert!(web.0.accept().is_err());
}

#[test]
fn slow_directory_allows_remote_and_only_one_request() {
    let (mut f, mut p, web) = root();
    f.ui.keys("enter");
    let req = web.post(DIR);
    p.keep_alive(&mut f.ui, 31);
    f.ui.keys("enter\nt\ntype new videos").wait(1000);
    assert_eq!(f.ui.status().as_deref(), Some("Online"));
    p.gui(10000);
    p.answer("Player.GetActivePlayers", json!([]));
    p.quiet();
    assert!(web.0.accept().is_err());
    screen(&mut f.ui, "addon-loading");
    reply(req, menu());
    f.ui.pump(20).keys("enter\nenter");
    assert_eq!(web.post(DIR).0["params"]["directory"], format!("{YT}new/"));
}

#[test]
fn cancelled_slow_plugin_does_not_cause_reconnect_or_change_screen() {
    let (mut f, mut p, web) = root();
    f.ui.keys("enter");
    let req = web.post(DIR);
    f.ui.keys("esc\nesc");
    p.keep_alive(&mut f.ui, 35);
    f.ui.keys("h");
    p.answer("Input.Home", json!("OK"));
    reply(req, menu());
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "Kodi Zero");
    assert_eq!(f.ui.status().as_deref(), Some("Online"));
}

#[test]
fn youtube_query_sends_only_on_confirmation_and_opens_play_without_dialog() {
    let (mut f, mut p, web) = start();
    f.ui.keys("q\ntype peaks");
    screen(&mut f.ui, "youtube-query");
    p.quiet();
    assert!(web.0.accept().is_err());
    f.ui.keys("esc\nq\ntype peaks");
    p.quiet();
    assert!(web.0.accept().is_err());
    f.ui.keys("enter");
    p.video_addons(addons(true));
    f.ui.pump(20);
    assert_eq!(
        web.answer(DIR, results())["directory"],
        format!("{YT}kodion/search/query/?q=peaks")
    );
    f.ui.pump(20).keys("down\ndown");
    assert_eq!(f.ui.title(), "YouTube results");
    screen(&mut f.ui, "youtube-results");
    f.ui.keys("enter");
    assert!(f.ui.dialog().is_none());
    assert_eq!(
        web.post("Player.Open").0["params"]["item"]["file"],
        format!("{YT}play/?video_id=sample")
    );
    f.ui.keys("h");
    p.recv("Input.Home");
}

#[test]
fn disabled_youtube_and_non_video_plugins_are_excluded() {
    let (mut f, mut p, web) = start();
    f.ui.keys("q\ntype dog\nenter");
    p.video_addons(addons(false));
    f.ui.pump(20);
    screen(&mut f.ui, "youtube-disabled");
    f.ui.keys("esc\ndown\nenter");
    assert_eq!(
        web.post(DIR).0["params"]["directory"],
        "plugin://plugin.video.cinema/"
    );
    f.ui.keys("esc\nt\ntype disabled\nenter\nenter\nesc\nh");
    p.recv("Input.Home");
}

#[test]
fn youtube_action_confirmation_can_be_cancelled() {
    let (mut f, mut p, web) = root();
    f.ui.keys("enter");
    web.answer(DIR, menu());
    f.ui.pump(20).keys("up\nenter");
    assert!(f.ui.dialog().is_some());
    screen(&mut f.ui, "youtube-confirm");
    f.ui.keys("esc");
    p.quiet();
    assert!(web.0.accept().is_err());
    f.ui.keys("enter\nenter");
    assert_eq!(
        web.post("Player.Open").0["params"]["item"]["file"],
        format!("{YT}sign/out/")
    );
    p.quiet();
    assert!(web.0.accept().is_err());
}

#[test]
fn directory_error_does_not_echo_private_data_and_goes_back() {
    let (mut f, _p, web) = root();
    let original = list_frame(&mut f.ui);
    f.ui.keys("enter");
    let (req, stream) = web.post(DIR);
    respond(
        stream,
        json!({"id":req["id"],"error":{"message":"plugin://private:secret@demo"}})
            .to_string()
            .as_bytes(),
    );
    f.ui.pump(20);
    assert_eq!(f.ui.toast(), None);
    screen(&mut f.ui, "addon-error");
    f.ui.keys("esc");
    assert!(original == list_frame(&mut f.ui));
}

#[test]
fn thousand_files_filter_and_launch_last_match() {
    let (mut f, _p, web) = root();
    f.ui.keys("down\ndown\nenter");
    let (req, mut stream) = web.post(DIR);
    let files:Vec<_>=(0..1000).map(|i|json!({"filetype":"file","file":format!("plugin://plugin.video.cinema/play/{i}"),"label":format!("[B]Story number {i}[/B]"),"thumbnail":""})).collect();
    let data = json!({"id":req["id"],"result":{"files":files}}).to_string();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
        data.len()
    )
    .unwrap();
    for piece in data.as_bytes().chunks(8192) {
        stream.write_all(piece).unwrap();
        f.ui.pump(3);
    }
    // The worker parses 1000 rows on its own time. Wait for them.
    let end = Instant::now() + Duration::from_secs(5);
    while !f
        .ui
        .hits()
        .iter()
        .any(|(_, t)| matches!(t, Target::Row { .. }))
    {
        assert!(Instant::now() < end, "folder did not load");
        f.ui.pump(10);
    }
    let page = super::paging::page(&mut f.ui, 0);
    super::paging::page(f.ui.keys("right"), page);
    f.ui.keys("t\ntype 999 story\nenter\nenter");
    assert_eq!(
        web.post("Player.Open").0["params"]["item"]["file"],
        "plugin://plugin.video.cinema/play/999"
    );
}

#[test]
fn tv_keyboard_submits_into_same_pending_folder() {
    let (mut f, mut p, web) = root();
    f.ui.keys("down\ndown\nenter");
    let req = web.post(DIR);
    p.notify(
        "Input.OnInputRequested",
        json!({"title":"Search for a film","value":"Café "}),
    );
    f.ui.pump(20);
    screen(&mut f.ui, "addon-keyboard");
    f.ui.keys("type fox\nenter");
    assert_eq!(
        p.answer("Input.SendText", json!("OK")),
        json!({"text":"Café fox","done":true})
    );
    p.notify("Input.OnInputFinished", Value::Null);
    f.ui.pump(15).wait(300);
    p.gui(10000);
    p.answer("Player.GetActivePlayers", json!([]));
    p.quiet();
    assert!(web.0.accept().is_err());
    reply(req, results());
    f.ui.pump(20).keys("enter");
    assert_eq!(
        web.post(DIR).0["params"]["directory"],
        format!("{YT}channels/")
    );
}

#[test]
fn cancel_tv_keyboard_sends_back_once_and_discards_late_result() {
    let (mut f, mut p, web) = root();
    f.ui.keys("down\ndown\nenter");
    let req = web.post(DIR);
    p.notify("Input.OnInputRequested", json!({"title":"Search"}));
    f.ui.pump(20).keys("type cat\nesc");
    p.answer("Input.Back", json!("OK"));
    p.notify("Input.OnInputFinished", Value::Null);
    reply(req, results());
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "Add-ons");
    p.quiet();
    assert!(web.0.accept().is_err());
}

#[test]
fn switching_hosts_while_loading_clears_all_levels() {
    let web = listener();
    let (mut f, hosts) = Hosts::with_http(&[LIVING, STUDY], 0, web.0.local_addr().unwrap().port());
    let mut old = f.connect();
    f.ui.keys("e");
    old.video_addons(addons(true));
    f.ui.pump(20).keys("enter");
    let late = web.post(DIR);
    f.ui.keys("ctrl+w");
    old.closed_without_more_requests();
    let mut next = hosts.connect(&mut f, 1);
    f.ui.keys("e");
    next.video_addons(addons(false));
    reply(late, menu());
    f.ui.pump(20).keys("down\nenter");
    assert_eq!(
        web.post(DIR).0["params"]["directory"],
        "plugin://plugin.video.cinema/"
    );
}

#[test]
fn keyboard_notification_racing_cancel_closes_once_without_interrupting_a_new_folder() {
    let (mut f, mut p, web) = root();
    f.ui.keys("down\ndown\nenter");
    let old = web.post(DIR);
    f.ui.keys("esc");
    p.notify("Input.OnInputRequested", json!({"title":"Search"}));
    f.ui.pump(15);
    p.answer("Input.Back", json!("OK"));
    p.notify("Input.OnInputFinished", Value::Null);
    f.ui.pump(10).keys("enter");
    web.post(DIR);
    reply(old, menu());
    p.notify("Input.OnInputRequested", json!({"title":"New search"}));
    f.ui.pump(20).keys("type new\nenter");
    assert_eq!(p.recv("Input.SendText")["params"]["text"], "new");
}

#[test]
fn old_filtered_root_does_not_hide_youtube_from_quick_search() {
    let (mut f, _p, web) = root();
    f.ui.keys("t\ntype movies\nenter\nenter");
    web.answer(DIR,json!({"files":[{"filetype":"file","label":"Track","file":"plugin://plugin.video.cinema/play/1"}]}));
    f.ui.pump(20).keys("enter");
    web.answer("Player.Open", json!("OK"));
    f.ui.pump(20).keys("q\ntype fox\nenter");
    assert_eq!(
        web.post(DIR).0["params"]["directory"],
        format!("{YT}kodion/search/query/?q=fox")
    );
}

#[test]
fn depth_limit_keeps_parent_and_prevents_extra_network_call() {
    let (mut f, mut p, web) = root();
    for _ in 1..12 {
        f.ui.keys("enter");
        web.answer(DIR, menu());
        f.ui.pump(10);
    }
    f.ui.keys("enter");
    let error = list_frame(&mut f.ui);
    f.ui.keys("esc");
    assert!(list_frame(&mut f.ui) != error);
    p.quiet();
    assert!(web.0.accept().is_err());
}

#[test]
fn http_unavailable_never_queues_directory_on_tcp() {
    let (mut f, mut p, web) = root();
    drop(web);
    f.ui.keys("enter").pump(50);
    screen(&mut f.ui, "http-disabled");
    f.ui.keys("esc");
    assert_eq!(f.ui.title(), "Add-ons");
    f.ui.keys("esc\nh");
    p.answer("Input.Home", json!("OK"));
}

#[test]
fn unauthorized_oversize_unsupported_and_wrong_id_return_to_parent() {
    let (mut f, mut p, web) = root();
    let parent = list_frame(&mut f.ui);
    for (name, header) in [
        ("http-auth", "401 Unauthorized\r\nContent-Length: 0"),
        ("http-size", "200 OK\r\nContent-Length: 1048577"),
        ("http-chunked", "200 OK\r\nTransfer-Encoding: chunked"),
        ("http-length", "200 OK"),
        ("http-id", ""),
    ] {
        f.ui.keys("enter");
        let (_, mut stream) = web.post(DIR);
        if header.is_empty() {
            respond(stream, br#"{"id":999,"result":{"files":[]}}"#);
        } else {
            write!(stream, "HTTP/1.1 {header}\r\n\r\n").unwrap();
            // The size limit must trip on the header alone, before EOF.
        }
        f.ui.pump(25);
        screen(&mut f.ui, name);
        assert_eq!(f.ui.status().as_deref(), Some("Online"));
        f.ui.keys("esc");
        assert!(list_frame(&mut f.ui) == parent);
        p.quiet();
    }
}

#[test]
fn cancelled_workers_are_bounded_and_slots_are_released() {
    let (mut f, mut p, web) = root();
    let mut held = Vec::new();
    for _ in 0..4 {
        f.ui.keys("enter");
        held.push(web.post(DIR));
        f.ui.keys("esc");
    }
    f.ui.keys("enter").pump(15);
    assert_eq!(f.ui.toast(), Some("HTTP busy. Try again later"));
    assert!(web.0.accept().is_err());
    p.quiet();
    for request in held {
        reply(request, menu());
    }
    f.ui.pump(25).keys("esc\nenter");
    web.answer(DIR, menu());
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "YouTube");
}

#[test]
fn cancelling_does_not_close_a_keyboard_opened_with_select() {
    let (mut f, mut p, web) = root();
    f.ui.keys("enter");
    let late = web.post(DIR);
    f.ui.keys("esc\nesc\nenter");
    p.answer("Input.Select", json!("OK"));
    p.notify("Input.OnInputRequested", json!({"title":"Other field"}));
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "Kodi text");
    p.quiet();
    reply(late, menu());
    f.ui.pump(15).keys("type safe\nenter");
    assert_eq!(p.recv("Input.SendText")["params"]["text"], "safe");
}

#[test]
fn late_keyboard_after_a_poll_still_closes_once() {
    let (mut f, mut p, web) = root();
    f.ui.keys("enter");
    let late = web.post(DIR);
    f.ui.keys("esc");
    p.keep_alive(&mut f.ui, 2);
    p.notify("Input.OnInputRequested", json!({"title":"Search"}));
    f.ui.pump(15);
    p.answer("Input.Back", json!("OK"));
    p.notify("Input.OnInputFinished", Value::Null);
    reply(late, menu());
    f.ui.pump(15);
    p.quiet();
}

#[test]
fn disconnect_and_pause_reject_stale_http_results() {
    for pause in [true, false] {
        let (mut f, p, web) = root();
        f.ui.keys("enter");
        let late = web.post(DIR);
        if pause {
            f.ui.pause().resume();
        } else {
            drop(p);
            f.ui.pump(20).wait(1000);
        }
        let mut next = f.connect();
        f.ui.keys("esc\ndown\ndown\nenter");
        let new = web.post(DIR);
        reply(late, menu());
        f.ui.pump(20);
        reply(new, json!({"files":[]}));
        f.ui.pump(20);
        assert_eq!(f.ui.title(), "Movies");
        next.quiet();
    }
}

fn plugin_favourite(f: &mut Fake, p: &mut Peer) {
    f.ui.keys("0");
    p.answer(
        "Favourites.GetFavourites",
        json!({"favourites":[
            {"type":"media","title":"Clip","path":"plugin://demo/play"}
        ]}),
    );
    f.ui.pump(20).keys("enter");
}

#[test]
fn plugin_favourite_uses_tcp_only_if_connect_failed() {
    let (mut f, mut p, web) = start();
    drop(web);
    plugin_favourite(&mut f, &mut p);
    f.ui.pump(30);
    assert_eq!(
        p.answer("Player.Open", json!("OK"))["item"]["file"],
        "plugin://demo/play"
    );
    f.ui.pump(15);
    p.quiet();
}

#[test]
fn plugin_launch_never_retries_after_post_even_if_reply_is_lost() {
    for auth in [true, false] {
        let (mut f, mut p, web) = start();
        plugin_favourite(&mut f, &mut p);
        let (req, mut socket) = web.post("Player.Open");
        assert_eq!(req["params"]["item"]["file"], "plugin://demo/play");
        f.ui.keys("h");
        p.answer("Input.Home", json!("OK"));
        if auth {
            socket
                .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\n\r\n")
                .unwrap();
        }
        drop(socket);
        f.ui.pump(30);
        let word = if auth { "login" } else { "HTTP" };
        assert!(f.ui.toast().is_some_and(|s| s.contains(word)));
        p.quiet();
        assert!(web.0.accept().is_err());
    }
}

// A single dispatcher owns *all* TCP peers. If GetDirectory goes down
// this path, even a ping on a different socket waits for the release.
// HTTP is handled independently by the test thread.
#[test]
fn shared_tcp_dispatcher_stays_free_during_http_directory() {
    use std::sync::mpsc::channel;
    let (mut f, peer, web) = root();
    let listener = f.listener.try_clone().unwrap();
    let addr = listener.local_addr().unwrap();
    let (seen, requests) = channel();
    let (release, wait) = channel();
    let (stop, done) = channel();
    let timeout = Duration::from_secs(2);
    let mut notifications = peer.0.get_ref().try_clone().unwrap();
    let server = std::thread::spawn(move || {
        peer.0
            .get_ref()
            .set_read_timeout(Some(Duration::from_millis(5)))
            .unwrap();
        let mut peers = vec![peer];
        while matches!(done.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)) {
            while let Ok((socket, _)) = listener.accept() {
                socket
                    .set_read_timeout(Some(Duration::from_millis(5)))
                    .unwrap();
                peers.push(Peer(BufReader::new(socket)));
            }
            for p in &mut peers {
                if !p.0.fill_buf().is_ok_and(|bytes| !bytes.is_empty()) {
                    continue;
                }
                let req = serde_json::Deserializer::from_reader(&mut p.0)
                    .into_iter::<Value>()
                    .next()
                    .unwrap()
                    .unwrap();
                let method = req["method"].as_str().unwrap();
                if method != "Player.GetActivePlayers" {
                    seen.send(req.clone()).unwrap();
                }
                let result = match method {
                    "GUI.GetProperties" => json!({}),
                    "Player.GetActivePlayers" => json!([]),
                    DIR => {
                        wait.recv_timeout(timeout).unwrap();
                        menu()
                    }
                    "JSONRPC.Ping" => json!("pong"),
                    "Input.SendText" => json!("OK"),
                    other => panic!("unexpected TCP method {other}"),
                };
                p.write(
                    json!({"id":req["id"],"result":result})
                        .to_string()
                        .as_bytes(),
                );
            }
        }
    });
    let mut probe = TcpStream::connect(addr).unwrap();
    let ping = br#"{"jsonrpc":"2.0","id":9,"method":"JSONRPC.Ping"}"#;
    // Calibrate the fake against the measured behaviour of Kodi 21.3.
    probe
        .write_all(br#"{"jsonrpc":"2.0","id":8,"method":"Files.GetDirectory"}"#)
        .unwrap();
    assert_eq!(requests.recv_timeout(timeout).unwrap()["method"], DIR);
    let mut second = TcpStream::connect(addr).unwrap();
    second.write_all(ping).unwrap();
    assert!(requests.recv_timeout(Duration::from_millis(60)).is_err());
    release.send(()).unwrap();
    assert_eq!(
        requests.recv_timeout(timeout).unwrap()["method"],
        "JSONRPC.Ping"
    );

    f.ui.keys("down\ndown\nenter");
    let held = web.post(DIR);
    f.ui.wait(1000);
    assert_eq!(
        requests.recv_timeout(Duration::from_millis(500)).unwrap()["method"],
        "GUI.GetProperties"
    );
    probe.write_all(ping).unwrap();
    assert_eq!(
        requests.recv_timeout(timeout).unwrap()["method"],
        "JSONRPC.Ping"
    );
    notifications
        .write_all(br#"{"method":"Input.OnInputRequested","params":{"data":{"title":"Search"}}}"#)
        .unwrap();
    f.ui.pump(40).keys("type fox\nenter");
    let text = requests.recv_timeout(timeout).unwrap();
    assert_eq!(text["method"], "Input.SendText");
    assert_eq!(text["params"], json!({"text":"fox","done":true}));
    reply(held, results());
    f.ui.pump(20);
    assert_eq!(f.ui.title(), "Movies");
    assert!(web.0.accept().is_err());
    stop.send(()).unwrap();
    server.join().unwrap();
}

#[test]
fn typing_ahead_filters_the_new_level_without_sending_stop_or_space() {
    let (mut f, mut peer, web) = root();
    f.ui.keys("down\ndown\nenter\nt\ntype simpsons\nspace\ntype 42");
    let held = web.post(DIR);
    peer.no_command();
    reply(
        held,
        json!({"files":[
            {"filetype":"file","label":"Simpsons 12","file":"plugin://demo/12"},
            {"filetype":"file","label":"42 Simpsons","file":"plugin://demo/42"}
        ]}),
    );
    f.ui.pump(20).keys("enter\nenter");
    assert_eq!(
        web.post("Player.Open").0["params"]["item"]["file"],
        "plugin://demo/42"
    );
    peer.no_command();
}

#[test]
fn early_query_filter_survives_addon_preflight_and_is_not_in_the_url() {
    let (mut f, mut peer, web) = start();
    f.ui.keys("q\ntype trip\nenter\nt\ntype crystal");
    peer.video_addons(addons(true));
    f.ui.pump(20).keys("space\ntype lake");
    let held = web.post(DIR);
    assert_eq!(
        held.0["params"]["directory"],
        format!("{YT}kodion/search/query/?q=trip")
    );
    peer.gui(10000);
    reply(held, results());
    f.ui.pump(20).keys("enter\nenter");
    assert_eq!(
        web.post("Player.Open").0["params"]["item"]["file"],
        format!("{YT}play/?video_id=second")
    );
    peer.quiet();
}

const RADIO: &str = "plugin://plugin.audio.radio/";

fn music() -> Value {
    json!({"addons":[
        {"addonid":"plugin.audio.radio","name":"Radio","enabled":true},
        {"addonid":"plugin.audio.disabled","name":"Off","enabled":false},
        {"addonid":"plugin.picture.demo","name":"Pictures","enabled":true},
        {"addonid":"plugin.program.demo","name":"Program","enabled":true}
    ]})
}

#[test]
fn mixed_addons_merge_sort_deduplicate_and_browse_music() {
    let (mut f, mut peer, web) = start();
    f.ui.keys("5");
    let video = peer.recv(ADDONS);
    let audio = peer.recv(ADDONS);
    assert_eq!(video["params"]["type"], "xbmc.addon.video");
    assert_eq!(audio["params"]["type"], "xbmc.addon.audio");
    // Reverse the replies and include an add-on reported under both types.
    let mut both = music();
    both["addons"].as_array_mut().unwrap().extend([
        json!({"addonid":"plugin.video.cinema","name":"Movies","enabled":true}),
        json!({"addonid":"plugin.video.youtube","name":"YouTube","enabled":true}),
        json!({"addonid":"plugin.audio.music","name":"Jukebox","enabled":true}),
    ]);
    for (req, result) in [(audio, music()), (video, both)] {
        peer.write(
            json!({"id":req["id"],"result":result})
                .to_string()
                .as_bytes(),
        );
    }
    f.ui.pump(25).keys("down\ndown");
    assert_eq!(super::paging::page(&mut f.ui, 2), 4);
    screen(&mut f.ui, "addons-mixed");
    f.ui.keys("enter");
    let params = web.answer(
        DIR,
        json!({"files":[{"filetype":"directory","type":"unknown","label":"Rock","file":"next"}]}),
    );
    assert_eq!(params["media"], "music");
    assert_eq!(params["directory"], RADIO);
    f.ui.pump(20).keys("enter");
    let params = web.answer(
        DIR,
        json!({"files":[{"filetype":"file","label":"Station","file":format!("{RADIO}play/")}]}),
    );
    assert_eq!(params["media"], "music");
    assert_eq!(params["directory"], "next");
    f.ui.pump(20).keys("enter");
    assert_eq!(
        web.answer("Player.Open", json!("OK"))["item"]["file"],
        format!("{RADIO}play/")
    );
    assert_eq!(f.ui.title(), "Kodi Zero");
}

#[test]
fn either_addon_query_can_fail_independently() {
    for video_fails in [false, true] {
        let (mut f, mut p, web) = start();
        f.ui.keys("e");
        for (fail, rows) in [(video_fails, addons(true)), (!video_fails, music())] {
            if fail {
                let req = p.recv(ADDONS);
                p.write(
                    json!({"id":req["id"],"error":{"code":-32100}})
                        .to_string()
                        .as_bytes(),
                );
            } else {
                p.answer(ADDONS, rows);
            }
        }
        f.ui.pump(20);
        let missing = if video_fails { "video" } else { "music" };
        assert_eq!(
            f.ui.toast(),
            Some(format!("Cannot load {missing} add-ons").as_str())
        );
        f.ui.keys("enter");
        assert_eq!(
            web.post(DIR).0["params"]["media"],
            if video_fails { "music" } else { "video" }
        );
    }
}

#[test]
fn audio_search_folder_sends_text_or_cancels_the_same_request() {
    for cancel in [false, true] {
        let (mut f, mut p, web) = start();
        f.ui.keys("e\nt\ntype radio");
        p.answer(ADDONS, addons(true));
        p.answer(ADDONS, music());
        f.ui.pump(20).keys("enter\nenter");
        let path = format!("{RADIO}search/");
        web.answer(
            DIR,
            json!({"files":[{"filetype":"directory","label":"Search","file":path}]}),
        );
        f.ui.pump(20).keys("enter");
        let held = web.post(DIR);
        assert_eq!(held.0["params"]["directory"], path);
        assert_eq!(held.0["params"]["media"], "music");
        p.notify("Input.OnInputRequested", json!({"title":"Search stations"}));
        f.ui.pump(20).keys("type rock");
        if cancel {
            f.ui.keys("esc");
            p.answer("Input.Back", json!("OK"));
        } else {
            f.ui.keys("enter");
            assert_eq!(
                p.answer("Input.SendText", json!("OK")),
                json!({"text":"rock","done":true})
            );
        }
        p.notify("Input.OnInputFinished", Value::Null);
        reply(
            held,
            json!({"files":[{"filetype":"file","label":"Rock","file":format!("{RADIO}rock/")}]}),
        );
        f.ui.pump(25);
        assert_eq!(f.ui.title(), if cancel { "Radio" } else { "Search" });
        assert!(web.0.accept().is_err());
        p.quiet();
    }
}
