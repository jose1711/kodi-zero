//! Other actions over 4 to 7 while Shift, Fn, Ctrl or Alt is down.
use super::power::{action, quiet, udp};
use super::*;

/// Linux input codes, as the keyboard driver sends them.
const FN: u16 = 389;
const F4: u16 = 62;
const SYM: u16 = 383;
/// What the driver sends for 4 to 8 under Sym.
const SYMBOLS: [u16; 5] = [40, 41, 43, 51, 52];

fn bar(ui: &mut Driver) -> Vec<u16> {
    ui.frame().pixels()[150 * 320..].to_vec()
}

fn eventserver(f: &mut Fake, p: &mut Peer, s: &std::net::UdpSocket) {
    let port = s.local_addr().unwrap().port();
    for value in [json!(true), json!(true), json!(port)] {
        quiet(s);
        p.answer("Settings.GetSettingValue", json!({"value":value}));
        f.ui.pump(12);
    }
}

#[test]
fn the_bar_changes_with_the_modifier_and_comes_back() {
    let mut f = Fake::new();
    let mut p = f.connect();
    let plain = bar(&mut f.ui);
    let mut seen = vec![plain.clone()];
    for name in ["shift", "fn", "ctrl", "alt"] {
        f.ui.keys(&format!("down {name}"));
        assert_eq!(chip_slots(&mut f.ui), [4, 5, 6, 7, 8]);
        let now = bar(&mut f.ui);
        assert!(!seen.contains(&now), "{name}");
        seen.push(now);
        screen(&mut f.ui, &format!("layer-{name}"));
        f.ui.keys(&format!("up {name}"));
        assert!(bar(&mut f.ui) == plain, "{name}");
    }
    // Two modifiers at once are no set.
    f.ui.keys("down shift\ndown ctrl");
    assert!(bar(&mut f.ui) == plain);
    f.ui.keys("up ctrl\nup shift");
    p.quiet();
}

#[test]
fn each_set_runs_its_actions_once() {
    for (key, method, params) in [
        ("shift+4", "Favourites.GetFavourites", None),
        ("shift+6", "Input.Home", Some(json!({}))),
        (
            "shift+7",
            "GUI.ActivateWindow",
            Some(json!({"window":"weather"})),
        ),
        (
            "ctrl+5",
            "Input.ExecuteAction",
            Some(json!({"action":"playerprocessinfo"})),
        ),
        ("ctrl+7", "VideoLibrary.Scan", Some(json!({}))),
        ("alt+7", "System.GetProperties", None),
    ] {
        let mut f = Fake::new();
        let mut p = f.connect();
        let (name, digit) = key.split_once('+').unwrap();
        f.ui.keys(&format!("down {name}\ndown {digit}"))
            .wait(800)
            .keys(&format!("up {digit}\nup {name}"))
            .pump(20);
        let v = p.recv(method);
        if let Some(params) = params {
            assert_eq!(v["params"], params, "{key}");
        }
        p.no_command();
    }
    for (key, title) in [
        ("shift+5", "TV channels"),
        ("ctrl+6", "Kodi log"),
        ("alt+6", "Sleep timer"),
        ("alt+7", "TV and power"),
    ] {
        let mut f = Fake::new();
        let _p = f.connect();
        f.ui.keys(key);
        assert_eq!(f.ui.title(), title, "{key}");
    }
}

#[test]
fn the_tv_goes_through_eventserver() {
    for (key, run) in [("alt+4", "CECActivateSource"), ("alt+5", "CECStandby")] {
        let mut f = Fake::new();
        let mut p = f.connect();
        let s = udp();
        f.ui.keys(key);
        eventserver(&mut f, &mut p, &s);
        assert_eq!(action(&s), run);
        quiet(&s);
    }
}

#[test]
fn debug_mode_is_read_and_reversed_over_the_main_connection() {
    let setting = "debug.showloginfo";
    for (was, said) in [(false, "Debug mode on"), (true, "Debug mode off")] {
        let mut f = Fake::new();
        let mut p = f.connect();
        // A second press before the answer must not undo the first.
        f.ui.keys("ctrl+4\nctrl+4").pump(20);
        let v = p.answer("Settings.GetSettingValue", json!({"value":was}));
        assert_eq!(v, json!({"setting":setting}));
        f.ui.pump(12);
        assert_eq!(f.ui.toast(), None);
        let v = p.answer("Settings.SetSettingValue", json!(true));
        assert_eq!(v, json!({"setting":setting,"value":!was}));
        f.ui.pump(12);
        assert_eq!(f.ui.toast(), Some(said));
        p.no_command();
    }
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("ctrl+4").pump(20);
    p.answer("Settings.GetSettingValue", json!({"value":false}));
    f.ui.pump(12);
    p.answer("Settings.SetSettingValue", json!(false));
    f.ui.pump(12);
    assert_eq!(f.ui.toast(), Some("Kodi cannot switch debug mode"));
}

#[test]
fn a_lost_connection_leaves_debug_mode_unconfirmed() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("ctrl+4").pump(20);
    p.recv("Settings.GetSettingValue");
    drop(p);
    f.ui.pump(40);
    assert_eq!(f.ui.toast(), Some("Disconnected. Command unconfirmed"));
}

#[test]
fn the_sleep_timer_goes_back_to_where_it_was_opened() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("alt+6");
    assert_eq!(f.ui.title(), "Sleep timer");
    f.ui.keys("z");
    assert_eq!(f.ui.title(), "Kodi Zero");
    p.quiet();
    f.ui.keys("1");
    p.answer("System.GetProperties", json!({}));
    f.ui.pump(20).keys("up\nenter");
    assert_eq!(f.ui.title(), "Sleep timer");
    f.ui.keys("z");
    assert_eq!(f.ui.title(), "TV and power");
}

#[test]
fn a_tapped_fn_and_the_drivers_function_keys_work() {
    // Tapped, Fn stays down until the next key: Fn down, F4 down, Fn up, F4 up.
    for n in 0..4 {
        let mut f = Fake::new();
        let mut p = f.connect();
        f.ui.listen().shell_hello(&["5", "keys"]);
        let plain = bar(&mut f.ui);
        f.ui.shell_key(FN, 1);
        assert!(bar(&mut f.ui) != plain);
        f.ui.shell_key(F4 + n, 1)
            .shell_key(FN, 0)
            .shell_key(F4 + n, 0);
        let said = if n == 2 {
            "Needs a video with a known length"
        } else {
            "Nothing playing"
        };
        assert_eq!(f.ui.toast(), Some(said), "{n}");
        assert!(bar(&mut f.ui) == plain);
        p.quiet();
        // The menu stays on 8.
        f.ui.shell_key(FN, 1).shell_key(F4 + 4, 1);
        f.ui.shell_key(FN, 0).shell_key(F4 + 4, 0);
        assert!(f.ui.menu_open());
    }
    // With another modifier it is no set, as the bottom line shows.
    for other in [42, 29, 56] {
        let mut f = Fake::new();
        let mut p = f.connect();
        f.ui.listen().shell_hello(&["5", "keys"]);
        f.ui.shell_key(other, 1).shell_key(FN, 1).shell_key(F4, 1);
        assert_eq!(f.ui.toast(), None, "{other}");
        f.ui.shell_key(F4, 0).shell_key(FN, 0).shell_key(other, 0);
        p.quiet();
    }
    for name in ["shift", "ctrl", "alt"] {
        let mut f = Fake::new();
        let _p = f.connect();
        f.ui.keys(&format!("{name}+8"));
        assert!(f.ui.menu_open(), "{name}");
    }
}

#[test]
fn sym_brings_the_functions_of_zeros_own_screen() {
    for (n, said) in [(0, None), (2, Some("RPC explorer"))] {
        let mut f = Fake::new();
        let mut p = f.connect();
        f.ui.listen().shell_hello(&["5", "keys"]);
        let plain = bar(&mut f.ui);
        // Tapped, it stays down until the next key.
        f.ui.shell_key(SYM, 1);
        assert!(bar(&mut f.ui) != plain);
        screen(&mut f.ui, "layer-sym");
        f.ui.shell_key(SYMBOLS[n], 1)
            .shell_key(SYM, 0)
            .shell_key(SYMBOLS[n], 0);
        match said {
            Some(title) => assert_eq!(f.ui.title(), title),
            // Without a player it is Kodi's own info.
            None => {
                assert!(bar(&mut f.ui) == plain);
                assert_eq!(p.recv("Input.Info")["params"], json!({}));
            }
        }
        p.quiet();
    }
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.listen().shell_hello(&["5", "keys"]);
    f.ui.shell_key(SYM, 1).shell_key(SYMBOLS[4], 1);
    f.ui.shell_key(SYM, 0).shell_key(SYMBOLS[4], 0);
    assert!(f.ui.menu_open());
    // Without Sym the same codes are only symbols, also in a text field.
    f.ui.keys("esc")
        .shell_key(SYMBOLS[1], 1)
        .shell_key(SYMBOLS[1], 0);
    assert_eq!(f.ui.title(), "Kodi Zero");
    f.ui.keys("t");
    f.ui.shell_key(SYM, 1).shell_key(SYMBOLS[1], 1);
    f.ui.shell_key(SYM, 0)
        .shell_key(SYMBOLS[1], 0)
        .keys("enter");
    assert_eq!(p.recv("Input.SendText")["params"]["text"], "%");
    p.quiet();
}

#[test]
fn letters_with_a_modifier_and_typing_stay_as_they_were() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("shift+h");
    assert_eq!(f.ui.title(), "Recently opened");
    f.ui.keys("z\nt");
    let typing = bar(&mut f.ui);
    f.ui.keys("down shift");
    assert!(bar(&mut f.ui) == typing);
    f.ui.keys("a\nup shift\n4\n7\nenter");
    assert_eq!(p.recv("Input.SendText")["params"]["text"], "A47");
    p.quiet();
}

#[test]
fn offline_the_sets_are_not_offered() {
    let mut f = Fake::new();
    let p = f.connect();
    drop(p);
    f.ui.pump(20);
    let plain = bar(&mut f.ui);
    f.ui.keys("down ctrl");
    assert!(bar(&mut f.ui) == plain);
    f.ui.keys("4\n6\nup ctrl");
    assert_eq!(f.ui.title(), "Kodi Zero");
}

#[test]
fn seven_held_for_stop_is_not_mixed_up_with_a_set() {
    let mut f = Fake::new();
    let mut p = f.connect();
    // Let go under Ctrl, 7 still means play.
    f.ui.keys("down 7\ndown ctrl\nup 7\nup ctrl");
    p.answer("Input.ExecuteAction", json!("OK"));
    p.no_command();
}
