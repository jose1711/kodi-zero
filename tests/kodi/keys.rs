//! One set of keys everywhere: R/X/D/G move, F is OK and Z goes back.
use super::{features::body, paging::page, *};

const GET: &str = "Favourites.GetFavourites";

fn films(f: &mut Fake, p: &mut Peer) {
    f.ui.keys("0");
    let rows: Vec<_> = (0..20)
        .map(|i| json!({"title":format!("Film {i}"),"type":"media","path":format!("https://example.invalid/{i}")}))
        .collect();
    p.answer(GET, json!({ "favourites": rows }));
    f.ui.pump(20);
}

#[test]
fn list_letters_move_and_only_t_starts_the_filter() {
    let mut f = Fake::new();
    let mut p = f.connect();
    films(&mut f, &mut p);
    let n = page(&mut f.ui, 0);
    page(f.ui.keys("x\nx\nr"), 1);
    page(f.ui.keys("g"), n + 1);
    page(f.ui.keys("d"), 1);
    screen(&mut f.ui, "list-keys");
    // Apart from Q no other letter does anything, not even one that is busy on the remote.
    let before = body(&mut f.ui);
    f.ui.keys("a\nb\nc\ne\ns\nw\np\nspace");
    assert!(body(&mut f.ui) == before);
    p.no_command();
    f.ui.keys("t\ntype film 1");
    screen(&mut f.ui, "list-typing");
    page(&mut f.ui, 0);
    // Enter only ends typing. The filter stays and the letters move again.
    page(f.ui.keys("enter\nx\nx"), 2);
    p.no_command();
    screen(&mut f.ui, "list-filtered");
    f.ui.keys("f");
    assert_eq!(
        p.recv("Player.Open")["params"]["item"]["file"],
        "https://example.invalid/11"
    );
    assert_eq!(f.ui.title(), "Kodi Zero");
}

#[test]
fn esc_clears_the_filter_and_keeps_the_row_then_z_leaves() {
    let mut f = Fake::new();
    let mut p = f.connect();
    films(&mut f, &mut p);
    f.ui.keys("t\ntype film 17\nesc");
    assert_eq!(f.ui.title(), "Favourites");
    page(&mut f.ui, 17);
    // Typing again starts empty and Z is a letter there.
    f.ui.keys("t\nz\nbackspace\nenter");
    page(&mut f.ui, 0);
    f.ui.keys("z");
    assert_eq!(f.ui.title(), "Kodi Zero");
    p.no_command();
}

#[test]
fn held_letters_never_act_in_the_mode_they_opened() {
    let mut f = Fake::new();
    let mut p = f.connect();
    films(&mut f, &mut p);
    let before = body(&mut f.ui);
    // T must not type itself, nor Enter open the row it kept.
    f.ui.keys("down t").wait(900).keys("up t");
    assert!(body(&mut f.ui) == before);
    f.ui.keys("down enter").wait(900).keys("up enter");
    p.no_command();
    // Z leaves the list once and does not go back in Kodi too.
    f.ui.keys("down z").wait(900).keys("up z");
    assert_eq!(f.ui.title(), "Kodi Zero");
    p.no_command();
    // F opens the editor from a list and must not type into the host.
    f.ui.keys("p\ndown f").wait(900).keys("up f");
    let form = body(&mut f.ui);
    f.ui.keys("esc\nenter");
    assert!(body(&mut f.ui) == form);
}

#[test]
fn menu_uses_the_printed_arrows_and_help_the_letters() {
    let mut f = Fake::new();
    let mut p = f.connect();
    let top = body(f.ui.keys("8"));
    // F is up here, not OK, and Z and C are left and right.
    assert!(body(f.ui.keys("x\nx\nf")) != top);
    assert!(body(f.ui.keys("f")) == top);
    assert!(body(f.ui.keys("c")) != top);
    assert!(body(f.ui.keys("z")) == top);
    assert!(f.ui.menu_open());
    f.ui.keys("esc");
    assert!(!f.ui.menu_open());
    p.no_command();
    f.ui.keys("8\nf\nf\n8\nt\nesc\nhelp\nx\ng\nz\nh");
    p.recv("Input.Home");
}

#[test]
fn channel_number_types_at_once_and_f_tunes_or_letters_pick() {
    for (number, pick, id) in [("4\n2", "", 42), ("4", "x\nx", 41)] {
        let (mut f, _hosts, _p, web) = features::Web::new();
        f.ui.keys("9").keys(number);
        let rows: Vec<_> = [4, 40, 41, 42]
            .into_iter()
            .map(|n| json!({"channelnumber":n,"channelid":n,"label":format!("Channel {n}")}))
            .collect();
        web.answer("PVR.GetChannels", json!({ "channels": rows }));
        f.ui.pump(20);
        if id == 42 {
            screen(&mut f.ui, "channels-number");
        }
        f.ui.keys(pick).keys("f");
        assert_eq!(
            web.answer("Player.Open", json!("OK"))["item"]["channelid"],
            id
        );
    }
}
