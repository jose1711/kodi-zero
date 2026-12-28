//! Recently opened items, track lists, the queue, time jumps and the timer
//! that waits for the end.
use super::*;
use features::Web;

pub(super) const OPEN: &str = "Player.Open";
const PROPS: &str = "Player.GetProperties";

fn channel(f: &mut Fake, web: &Web, number: u32) {
    f.ui.keys(&format!("9\n{number}"));
    web.answer(
        "PVR.GetChannels",
        json!({"channels":[
            {"channelnumber":1,"channelid":71,"label":"City One"},
            {"channelnumber":2,"channelid":72,"label":"City Two"}
        ]}),
    );
    f.ui.pump(20).keys("f");
    assert_eq!(opened(f, web)["channelid"], 70 + number);
}

fn opened(f: &mut Fake, web: &Web) -> Value {
    let item = web.answer(OPEN, json!("OK"))["item"].clone();
    f.ui.pump(20);
    item
}

/// A Kodi that keeps answering the regular reads about what it plays.
pub(super) struct Player {
    pub(super) p: Peer,
    pub(super) props: Value,
    pub(super) title: &'static str,
    pub(super) item: Option<Value>,
}

impl Player {
    pub(super) fn new(p: Peer) -> Self {
        Self {
            p,
            props: Value::Null,
            title: "",
            item: None,
        }
    }

    pub(super) fn reply(&mut self, v: &Value, result: Value) {
        self.p
            .write(json!({"id":v["id"],"result":result}).to_string().as_bytes());
    }

    pub(super) fn poll(&mut self, v: &Value) -> bool {
        let result = match v["method"].as_str().unwrap() {
            "GUI.GetProperties" => json!({"currentwindow":{"id":10025,"label":"Films"}}),
            "Player.GetActivePlayers" if self.props.is_null() => json!([]),
            "Player.GetActivePlayers" => json!([{"playerid":1,"type":"video"}]),
            PROPS if v["params"]["properties"][0] == "speed" => self.props.clone(),
            "Player.GetItem" => {
                let item = self.item.clone();
                json!({"item":item.unwrap_or_else(|| json!({"title":self.title}))})
            }
            _ => return false,
        };
        self.reply(v, result);
        true
    }

    pub(super) fn next(&mut self) -> Value {
        serde_json::Deserializer::from_reader(&mut self.p.0)
            .into_iter()
            .next()
            .expect("EOF")
            .unwrap()
    }

    pub(super) fn answer(&mut self, f: &mut Fake, method: &str, result: Value) -> Value {
        loop {
            f.ui.pump(5);
            let v = self.next();
            if !self.poll(&v) {
                assert_eq!(v["method"], method);
                self.reply(&v, result);
                f.ui.pump(20);
                return v["params"].clone();
            }
        }
    }

    /// Announces a change and answers until the app has read all of it.
    pub(super) fn plays(&mut self, f: &mut Fake, props: Value, title: &'static str) {
        self.idle(f);
        (self.props, self.title) = (props, title);
        self.p.notify("Player.OnPropertyChanged", json!({}));
        f.ui.pump(10).wait(150);
        while {
            f.ui.pump(5);
            let v = self.next();
            assert!(self.poll(&v), "{v}");
            v["method"] != "Player.GetItem"
        } {}
        self.idle(f);
    }

    /// Nothing but regular reads has arrived.
    pub(super) fn idle(&mut self, f: &mut Fake) {
        loop {
            f.ui.pump(15);
            self.p.0.get_ref().set_nonblocking(true).unwrap();
            let more = self.p.0.fill_buf().is_ok_and(|b| !b.is_empty());
            self.p.0.get_ref().set_nonblocking(false).unwrap();
            if !more {
                return;
            }
            let v = self.next();
            assert!(self.poll(&v), "unexpected {v}");
        }
    }
}

pub(super) fn film(seconds: u32, speed: i32) -> Value {
    json!({"speed":speed,"position":0,
        "time":{"hours":seconds / 3600,"minutes":seconds / 60 % 60,"seconds":seconds % 60},
        "totaltime":{"hours":2,"minutes":0}})
}

#[test]
fn k_swaps_the_last_two_channels_and_the_list_survives_a_restart() {
    use std::os::unix::fs::PermissionsExt;
    let (mut f, hosts, p, web) = Web::new();
    f.ui.keys("k");
    assert_eq!(f.ui.toast(), Some("Nothing opened from here before"));
    f.ui.keys("shift+h");
    screen(&mut f.ui, "recent-empty");
    f.ui.keys("z");
    channel(&mut f, &web, 1);
    channel(&mut f, &web, 2);
    let mut p = Player::new(p);
    p.plays(&mut f, json!({"speed":1}), "City Two");
    for id in [71, 72, 71] {
        f.ui.keys("k");
        assert_eq!(opened(&mut f, &web)["channelid"], id);
    }
    let file = hosts.file.with_extension("recent.json");
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );

    // Again in a new run. With nothing playing K opens the latest.
    f.ui = Driver::new(Remote::with_file(hosts.file.clone()));
    let mut p = f.connect();
    f.ui.keys("k");
    assert_eq!(opened(&mut f, &web)["channelid"], 71);
    f.ui.keys("shift+h");
    screen(&mut f.ui, "recent");
    paging::page(&mut f.ui, 0);
    f.ui.keys("t\ntype two\nenter\nf");
    assert_eq!(opened(&mut f, &web)["channelid"], 72);
    p.no_command();
}

#[test]
fn history_keeps_videos_but_no_folders_or_confirmed_actions() {
    let (mut f, hosts, mut p, web) = Web::new();
    f.ui.keys("0");
    p.answer(
        "Favourites.GetFavourites",
        json!({"favourites":[
            {"title":"Folder","type":"window","window":"videos"},
            {"title":"[B]Mountain Film[/B]","type":"media","path":"plugin://demo/film"},
            {"title":"Sign out","type":"media","path":"plugin://plugin.video.youtube/sign/out/"}
        ]}),
    );
    f.ui.pump(20).keys("f");
    p.answer("GUI.ActivateWindow", json!("OK"));
    f.ui.pump(20);
    let saved = |hosts: &Hosts| -> Value {
        fs::read(hosts.file.with_extension("recent.json"))
            .map_or(Value::Null, |b| serde_json::from_slice(&b).unwrap())
    };
    assert_eq!(saved(&hosts), Value::Null);
    f.ui.keys("0");
    p.recv("Favourites.GetFavourites");
    f.ui.keys("x\nf");
    assert_eq!(opened(&mut f, &web)["file"], "plugin://demo/film");
    // The earlier request still waits, so the list is not read again.
    f.ui.keys("0\nx\nf");
    let action = opened(&mut f, &web)["file"].clone();
    assert_eq!(action, "plugin://plugin.video.youtube/sign/out/");
    let all = saved(&hosts);
    let items = all.as_object().unwrap().values().next().unwrap();
    assert_eq!(items[0]["title"], "Mountain Film");
    assert_eq!(items.as_array().unwrap().len(), 1);

    // Deleting the Kodi deletes its history.
    f.ui.keys("p\n7\nenter");
    assert_eq!(saved(&hosts), json!({}));
}

#[test]
fn subtitles_and_audio_are_picked_from_a_list() {
    let (mut f, _hosts, p, _web) = Web::new();
    let mut p = Player::new(p);
    f.ui.keys("shift+n");
    assert_eq!(f.ui.toast(), Some("Nothing playing"));
    p.plays(&mut f, film(600, 1), "Film");
    let subs = json!({"subtitleenabled":true,"currentsubtitle":{"index":1},"subtitles":[
        {"index":0,"language":"eng","name":"English"},
        {"index":1,"language":"fre","name":"Français"},
        {"index":2,"language":"cze","name":"","isforced":true}
    ]});
    f.ui.keys("shift+n");
    p.answer(&mut f, PROPS, subs.clone());
    f.ui.pump(20);
    paging::page(&mut f.ui, 2);
    screen(&mut f.ui, "pick-subtitles");
    f.ui.keys("x\nf");
    assert_eq!(
        p.answer(&mut f, "Player.SetSubtitle", json!("OK")),
        json!({"playerid":1,"subtitle":2,"enable":true})
    );
    f.ui.pump(20).keys("shift+n");
    p.answer(&mut f, PROPS, subs);
    f.ui.pump(20).keys("r\nr\nf");
    assert_eq!(
        p.answer(&mut f, "Player.SetSubtitle", json!("OK")),
        json!({"playerid":1,"subtitle":"off"})
    );
    f.ui.pump(20).keys("shift+a");
    p.answer(
        &mut f,
        PROPS,
        json!({"currentaudiostream":{"index":0},"audiostreams":[
            {"index":0,"language":"slo","name":"AC3 5.1","channels":6},
            {"index":1,"language":"eng","name":"AAC","channels":2}
        ]}),
    );
    f.ui.pump(20);
    screen(&mut f.ui, "pick-audio");
    f.ui.keys("x\nf");
    assert_eq!(
        p.answer(&mut f, "Player.SetAudioStream", json!("OK")),
        json!({"playerid":1,"stream":1})
    );
    f.ui.pump(20).keys("shift+n");
    p.answer(&mut f, PROPS, json!({"subtitles":[]}));
    f.ui.pump(20);
    screen(&mut f.ui, "pick-none");
    f.ui.keys("f\nz");
    p.idle(&mut f);
}

#[test]
fn q_adds_to_the_queue_and_the_queue_plays_a_chosen_item() {
    let (mut f, _hosts, p, web) = Web::new();
    let mut p = Player::new(p);
    let list = json!({"favourites":[
        {"title":"Part Two","type":"media","path":"plugin://demo/2"},
        {"title":"Folder","type":"window","window":"videos"}
    ]});
    f.ui.keys("0");
    p.answer(&mut f, "Favourites.GetFavourites", list.clone());
    f.ui.pump(20).keys("q");
    assert_eq!(f.ui.toast(), Some("Nothing playing. Press F to open it"));
    f.ui.keys("x\nq");
    assert_eq!(f.ui.toast(), Some("Only a video or a song can be queued"));
    f.ui.keys("z");
    p.plays(&mut f, film(60, 1), "Part One");
    f.ui.keys("0");
    p.answer(&mut f, "Favourites.GetFavourites", list);
    f.ui.pump(20).keys("d\nq");
    assert_eq!(
        p.answer(&mut f, "Playlist.Add", json!("OK")),
        json!({"playlistid":1,"item":{"file":"plugin://demo/2"}})
    );
    f.ui.pump(20);
    screen(&mut f.ui, "queue-added");
    f.ui.keys("z\nshift+q");
    p.answer(
        &mut f,
        "Playlist.GetItems",
        json!({"items":[
            {"title":"Part One","label":"Part One","file":"plugin://demo/1"},
            {"title":"","label":"2","file":"plugin://demo/2"}
        ]}),
    );
    f.ui.pump(20);
    paging::page(&mut f.ui, 0);
    screen(&mut f.ui, "queue");
    f.ui.keys("x\nf");
    assert_eq!(opened(&mut f, &web), json!({"playlistid":1,"position":1}));
    p.idle(&mut f);
}

#[test]
fn a_typed_time_is_checked_and_sought() {
    let (mut f, _hosts, p, _web) = Web::new();
    let mut p = Player::new(p);
    f.ui.keys("shift+j");
    assert_eq!(f.ui.toast(), Some("Needs a video with a known length"));
    p.plays(&mut f, film(600, 1), "Film");
    f.ui.keys("shift+j");
    screen(&mut f.ui, "jump");
    f.ui.keys("type 2:30\nenter");
    screen(&mut f.ui, "jump-error");
    p.idle(&mut f);
    f.ui.keys("backspace\nbackspace\nbackspace\nbackspace\ntype 1:23\nenter");
    assert_eq!(
        p.answer(&mut f, "Player.Seek", json!({})),
        json!({"playerid":1,"value":{"time":{"hours":1,"minutes":23,"seconds":0,"milliseconds":0}}})
    );
}

fn panel(f: &mut Fake, p: &mut Player) {
    p.idle(f);
    f.ui.keys("1");
    p.answer(
        f,
        "System.GetProperties",
        json!({"cansuspend":true,"canshutdown":true,"canreboot":true}),
    );
}

fn alarm(s: &std::net::UdpSocket) -> u32 {
    let stop = power::action(s);
    let time = stop
        .strip_prefix(r#"AlarmClock(kzstop,"PlayerControl(Stop)","#)
        .and_then(|t| t.strip_suffix(",silent)"))
        .unwrap_or_else(|| panic!("{stop}"));
    assert_eq!(
        power::action(s),
        format!(r#"AlarmClock(kztv,"CECStandby",{time},silent)"#)
    );
    time.split(':')
        .fold(0, |sum, n| sum * 60 + n.parse::<u32>().unwrap())
}

fn cancelled(s: &std::net::UdpSocket) {
    assert_eq!(power::action(s), "CancelAlarm(kzstop,true)");
    assert_eq!(power::action(s), "CancelAlarm(kztv,true)");
}

fn near(got: u32, want: u32) {
    assert!(got.abs_diff(want) <= 3, "{got} is not about {want}");
}

#[test]
fn timer_for_the_end_follows_pause_seek_and_stop() {
    for ended in [false, true] {
        let (mut f, _hosts, p, _web) = Web::new();
        let mut p = Player::new(p);
        let s = power::udp();
        panel(&mut f, &mut p);
        f.ui.keys("x\nx\nx\nf\nd\nx\nx\nx\nx");
        f.ui.keys("f");
        assert_eq!(f.ui.toast(), Some("Needs a playing video with a known end"));
        f.ui.keys("z\nz");
        p.plays(&mut f, film(3600, 1), "Film");
        panel(&mut f, &mut p);
        f.ui.keys("x\nx\nx\nf\nd\nx\nx\nx\nx");
        if ended {
            screen(&mut f.ui, "timer-end");
        }
        f.ui.keys("f");
        for value in [
            json!(true),
            json!(true),
            json!(s.local_addr().unwrap().port()),
        ] {
            p.answer(&mut f, "Settings.GetSettingValue", json!({"value":value}));
        }
        near(alarm(&s), 3620);
        assert_eq!(f.ui.toast(), Some("TV turns off when this ends"));
        p.plays(&mut f, film(3602, 1), "Film");
        power::quiet(&s);
        p.plays(&mut f, film(3602, 0), "Film");
        cancelled(&s);
        p.plays(&mut f, film(3602, 0), "Film");
        power::quiet(&s);
        p.plays(&mut f, film(3602, 1), "Film");
        near(alarm(&s), 3618);
        p.plays(&mut f, film(6600, 1), "Film");
        near(alarm(&s), 620);
        if ended {
            // A stop far from the end, even one that Kodi calls an end, must
            // not leave the alarm to the next video.
            let short = json!({"speed":1,"time":{"minutes":1,"seconds":30},
                "totaltime":{"minutes":1,"seconds":50}});
            p.plays(&mut f, short, "Film");
            near(alarm(&s), 40);
        }
        p.p.notify(
            "Player.OnStop",
            json!({"end":ended,"item":{"type":"movie"}}),
        );
        f.ui.pump(20);
        if ended {
            // The alarm itself turns the TV off.
            power::quiet(&s);
        } else {
            cancelled(&s);
            assert_eq!(f.ui.toast(), Some("Sleep timer cancelled"));
        }
        p.plays(&mut f, film(5, 1), "Next film");
        power::quiet(&s);
    }
}

fn end_timer(f: &mut Fake, p: &mut Player, s: &std::net::UdpSocket) {
    panel(f, p);
    f.ui.keys("x\nx\nx\nf\nd\nx\nx\nx\nx\nf");
    for value in [
        json!(true),
        json!(true),
        json!(s.local_addr().unwrap().port()),
    ] {
        p.answer(f, "Settings.GetSettingValue", json!({"value":value}));
    }
    f.ui.keys("z");
}

#[test]
fn end_timer_never_outlives_what_it_waits_for() {
    // Stopped near the end by hand, then stopped or replaced while the app
    // was away, and last the switch to another Kodi.
    for case in 0..4 {
        let (mut f, hosts, p, _web) = Web::new();
        let mut p = Player::new(p);
        let s = power::udp();
        let near_end = json!({"speed":1,"time":{"minutes":1,"seconds":30},
            "totaltime":{"minutes":1,"seconds":50}});
        let props = if case == 0 { near_end } else { film(3600, 1) };
        p.plays(&mut f, props, "Film");
        end_timer(&mut f, &mut p, &s);
        alarm(&s);
        match case {
            0 => {
                p.p.notify("Player.OnStop", json!({"end":false}));
                f.ui.pump(20);
            }
            3 => {
                f.ui.keys("w");
            }
            _ => {
                f.ui.pause().wait(1000).resume();
                p.p = hosts.connect(&mut f, 0);
                if case == 1 {
                    p.props = Value::Null;
                } else {
                    p.title = "Another film";
                }
                for _ in 0..6 {
                    p.idle(&mut f);
                    f.ui.wait(1000);
                }
            }
        }
        cancelled(&s);
        if matches!(case, 0 | 3) {
            assert_eq!(f.ui.toast(), Some("Sleep timer cancelled"));
        }
    }
}

#[test]
fn end_timer_refuses_the_edge_of_a_possible_live_stream() {
    let (mut f, _hosts, p, _web) = Web::new();
    let mut p = Player::new(p);
    let props = json!({"speed":1,"time":{"minutes":33,"seconds":7},
        "totaltime":{"minutes":33,"seconds":40}});
    p.plays(&mut f, props, "Channel");
    panel(&mut f, &mut p);
    f.ui.keys("x\nx\nx\nf\nd\nx\nx\nx\nx\nf");
    assert_eq!(f.ui.toast(), Some("Needs a playing video with a known end"));
    p.idle(&mut f);
}

#[test]
fn k_returns_to_the_last_item_when_something_else_plays_or_the_launch_failed() {
    let (mut f, _hosts, p, web) = Web::new();
    channel(&mut f, &web, 1);
    channel(&mut f, &web, 2);
    let mut p = Player::new(p);
    let other = json!({"title":"Film","file":"/media/film.mkv","mediapath":"/media/film.mkv"});
    let two = json!({"type":"channel","id":72,"channel":"City Two","title":"News"});
    p.item = Some(other);
    p.plays(&mut f, film(60, 1), "");
    f.ui.keys("k");
    assert_eq!(opened(&mut f, &web)["channelid"], 72);
    // Channel 2 plays now. Kodi refuses channel 1, twice.
    p.item = Some(two);
    p.p.notify("Player.OnPlay", json!({"player":{"playerid":1}}));
    p.plays(&mut f, json!({"speed":1}), "");
    for _ in 0..2 {
        f.ui.keys("k");
        assert_eq!(web.answer(OPEN, Value::Null)["item"]["channelid"], 71);
        f.ui.pump(20);
        assert_eq!(f.ui.toast(), Some("Cannot open item. Check add-on"));
    }
}

#[test]
fn recent_add_on_items_open_without_http() {
    let (mut f, _hosts, mut p, web) = Web::new();
    drop(web);
    f.ui.keys("0");
    p.answer(
        "Favourites.GetFavourites",
        json!({"favourites":[{"title":"Film","type":"media","path":"plugin://demo/film"}]}),
    );
    f.ui.pump(20).keys("f").pump(60);
    let file = json!({"item":{"file":"plugin://demo/film"}});
    assert_eq!(p.answer(OPEN, json!("OK")), file);
    f.ui.pump(20).keys("k").pump(60);
    assert_eq!(p.answer(OPEN, json!("OK")), file);
}

#[test]
fn queue_is_read_around_the_current_item() {
    let (mut f, _hosts, p, web) = Web::new();
    let mut p = Player::new(p);
    let mut props = film(60, 1);
    props["position"] = json!(250);
    p.plays(&mut f, props, "Song 251");
    f.ui.keys("shift+q");
    let items: Vec<_> = (230..330)
        .map(|i| json!({"title":format!("Song {}", i + 1),"file":format!("/m/{i}.mp3")}))
        .collect();
    let asked = p.answer(&mut f, "Playlist.GetItems", json!({"items":items}));
    assert_eq!(asked["limits"], json!({"start":230,"end":330}));
    paging::page(&mut f.ui, 20);
    screen(&mut f.ui, "queue-long");
    f.ui.keys("x\nf");
    assert_eq!(opened(&mut f, &web)["position"], 251);
}

#[test]
fn menu_keeps_its_place_through_a_dark_screen() {
    let (mut f, hosts, _p, _web) = Web::new();
    f.ui.keys("8").keys(&"x\n".repeat(11));
    f.ui.pause().wait(3000).resume();
    let mut p = hosts.connect(&mut f, 0);
    assert!(f.ui.menu_open());
    screen(&mut f.ui, "menu-after-dark");
    f.ui.keys("enter");
    p.recv("Input.Home");
    assert!(!f.ui.menu_open());
}

#[test]
fn volume_keys_set_a_level_so_that_kodi_shows_it() {
    let mut f = Fake::new();
    let mut p = f.before_volume();
    // Not known yet: nothing to count from.
    f.ui.pump(20).keys("v");
    assert_eq!(f.ui.toast(), Some("Reading the volume. Try again"));
    p.volume(100, false);
    p.volume(100, false);
    f.ui.pump(20);
    for (from, key, to) in [
        (100, "b", 100),
        (100, "v", 95),
        (95, "v", 90),
        (63, "v", 60),
        (63, "b", 70),
        (2, "v", 0),
        (0, "v", 0),
        (0, "b", 5),
        (98, "b", 100),
    ] {
        let event = json!({"volume":from,"muted":false});
        p.notify("Application.OnVolumeChanged", event);
        f.ui.pump(20).keys(key);
        let asked = p.answer("Application.SetVolume", json!(to));
        assert_eq!(asked, json!({"volume":to}), "{key} at {from}");
        f.ui.pump(20);
    }
    // A key also ends a mute, whoever keeps it.
    f.ui.keys("m");
    p.answer("Application.SetMute", json!(true));
    let event = json!({"volume":100,"muted":true});
    p.notify("Application.OnVolumeChanged", event);
    f.ui.pump(20).keys("v");
    let unmute = p.answer("Application.SetMute", json!(false));
    assert_eq!(unmute, json!({"mute":false}));
    let asked = p.answer("Application.SetVolume", json!(95));
    assert_eq!(asked, json!({"volume":95}));
    f.ui.pump(20);
    p.quiet();
}

#[test]
fn tv_volume_goes_over_cec_until_learned_and_stops_without_cec() {
    let mut f = Fake::new();
    let mut p = f.connect();
    for (key, action, toast) in [
        ("shift+v", "volumedown", "TV volume down"),
        ("shift+b", "volumeup", "TV volume up"),
    ] {
        f.ui.keys(key);
        let asked = p.answer("Input.ExecuteAction", json!("OK"));
        assert_eq!(asked, json!({"action":action}));
        assert_eq!(f.ui.toast(), Some(toast));
        f.ui.pump(20);
    }
    // Kodi had nobody to pass it on to.
    let event = json!({"volume":60,"muted":false});
    p.notify("Application.OnVolumeChanged", event);
    f.ui.pump(20);
    let hint = Some("No HDMI-CEC. Ctrl+B/V learns the TV");
    assert_eq!(f.ui.toast(), hint);
    screen(&mut f.ui, "no-cec");
    f.ui.keys("shift+b").pump(20);
    assert_eq!(f.ui.toast(), Some("Press Ctrl+B to learn TV volume up"));
    p.no_command();
}
