use super::*;
use gh0st_app::prelude::*;

// Count rendered rows, not headings or the preview column. Also check that
// the selected row is on screen after scrolling.
pub(super) fn page(ui: &mut Driver, expected: usize) -> usize {
    let mut visible = 0;
    let mut found = false;
    for (_, target) in ui.hits() {
        if let Target::Row { i, at, .. } = target {
            assert_eq!(at, expected);
            visible += 1;
            found |= i == at;
        }
    }
    assert!(found, "row {expected} not visible");
    visible
}

#[test]
fn favourites_page_by_visible_rows_repeat_and_stop_at_edges() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("r");
    let rows: Vec<_> = (0..43).map(|i| json!({"title":format!("Film {i}"),"type":"media","path":format!("plugin://demo/{i}")})).collect();
    p.answer("Favourites.GetFavourites", json!({"favourites":rows}));
    f.ui.pump(20);
    let n = page(&mut f.ui, 0);
    assert!(n > 1);
    page(f.ui.keys("left\nfn+z"), 0);
    page(f.ui.keys("down\nfn+c"), n + 1);
    page(f.ui.keys("right"), 2 * n + 1);
    page(f.ui.keys("fn+z"), n + 1);
    page(f.ui.keys("left"), 1);
    page(f.ui.keys("down right").wait(1100).keys("up right"), 42);
    page(f.ui.keys("right\nright"), 42);
    page(f.ui.keys("down left").wait(1100).keys("up left"), 0);
}

#[test]
fn filter_appends_and_erases_at_end_even_while_loading_or_empty() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("e\ntype zc\nfn+z\na");
    p.answer(
        "Addons.GetAddons",
        json!({"addons":[
            {"addonid":"plugin.video.one","name":"Zca","enabled":true},
            {"addonid":"plugin.video.two","name":"Zcab","enabled":true},
            {"addonid":"plugin.video.three","name":"Other","enabled":true}
        ]}),
    );
    f.ui.pump(20);
    assert_eq!(page(&mut f.ui, 0), 2);
    page(f.ui.keys("fn+c\nright"), 1);
    assert_eq!(page(f.ui.keys("left\nleft\nb"), 0), 1);
    f.ui.keys("x\nright\nleft\nenter");
    assert!(!f
        .ui
        .hits()
        .iter()
        .any(|(_, t)| matches!(t, Target::Row { .. })));
    assert_eq!(page(f.ui.keys("backspace"), 0), 1);
    assert_eq!(page(f.ui.keys("backspace\nright"), 1), 2);
    f.ui.keys("esc\nh");
    p.recv("Input.Home");
}

#[test]
fn setup_and_switch_use_their_own_page_size_and_plain_letters() {
    let (mut f, hosts) = Hosts::start(&["Room"; 12], 0);
    let _peer = f.connect();
    for open in ["p", "w"] {
        let n = page(f.ui.keys(open), 0);
        assert!(n > 1 && n < 11);
        page(f.ui.keys("c"), n);
        page(f.ui.keys("right\nright\nright"), 11);
        page(f.ui.keys("z"), 11 - n);
        page(f.ui.keys("fn+z\nleft\nleft"), 0);
        f.ui.keys("esc");
    }
    assert_eq!(hosts.saved()["active"], 0);
}

#[test]
fn power_and_timer_page_without_running_actions() {
    let mut f = Fake::new();
    let mut p = f.connect();
    f.ui.keys("1");
    p.answer(
        "System.GetProperties",
        json!({"cansuspend":true,"canshutdown":true,"canreboot":true}),
    );
    f.ui.pump(15);
    let n = page(&mut f.ui, 0);
    page(f.ui.keys("c"), n);
    page(f.ui.keys("fn+c"), 6);
    page(f.ui.keys("z\nz"), 0);
    f.ui.keys("x\nx\nx\nenter");
    assert_eq!(f.ui.title(), "Sleep timer");
    page(&mut f.ui, 0);
    page(f.ui.keys("right\nc"), 4);
    page(f.ui.keys("fn+z"), 0);
    p.quiet();
}

#[test]
fn menu_pages_in_both_layouts_and_remote_still_sends_directions() {
    let (mut f, _hosts) = Hosts::start(&[""], 0);
    let mut p = f.connect();
    for setup in ["8", "tab\n8"] {
        let n = page(f.ui.keys(setup), 0);
        page(f.ui.keys("z"), 0);
        page(f.ui.keys("c"), n);
        page(f.ui.keys("fn+c"), 2 * n);
        page(f.ui.keys("left"), n);
        page(f.ui.keys("right"), 2 * n);
        page(f.ui.keys("down z").wait(650).keys("up z"), 0);
        f.ui.keys("esc\nfn+c");
        p.answer("Input.Right", json!("OK"));
        f.ui.pump(15);
    }
}

#[test]
fn sdk_value_rows_and_choice_picker_keep_their_controls() {
    use std::{cell::RefCell, rc::Rc};
    struct OptionsPage(Rc<RefCell<Vec<(u32, Step)>>>);
    impl Page for OptionsPage {
        fn title(&self) -> &str {
            "Options"
        }
        fn draw(&self, _: &mut Ui) {}
        fn commands(&self, c: &mut Commands) {
            c.group("Controls")
                .add(Command::choice(1, "Size", "Small").options(["Small", "Large"]))
                .add(Command::toggle(2, "Show title", true));
            c.group("Actions");
            for i in 3..16 {
                c.add(Command::action(i, "Open"));
            }
        }
        fn command(&mut self, id: u32, step: Step, _: &mut Cx) {
            self.0.borrow_mut().push((id, step));
        }
    }
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut ui = Driver::new(OptionsPage(log.clone()));
    page(ui.keys("8\nright\nleft"), 0);
    page(ui.keys("down\nc"), 1);
    assert_eq!(
        *log.borrow(),
        [(1, Step::Next), (1, Step::Prev), (2, Step::Next)]
    );
    ui.keys("up\nenter\ndown\nleft\nenter");
    assert_eq!(log.borrow().last(), Some(&(1, Step::Nth(1))));
    let n = page(ui.keys("8\ndown\ndown"), 2);
    page(ui.keys("right"), 2 + n);
    page(ui.keys("down left").wait(800).keys("up left"), 0);
    assert_eq!(log.borrow().len(), 4);
    ui.keys("left");
    assert_eq!(log.borrow().last(), Some(&(1, Step::Prev)));
}

#[test]
fn editor_and_kodi_text_arrows_still_move_the_caret() {
    let (mut f, hosts) = Hosts::start(&[""], 0);
    let mut p = f.connect();
    f.ui.keys("p\na\ntype deo\nfn+z\nm\nfn+c\ntype .invalid")
        .keys("tab\nleft\nbackspace\n1\ntab\ntype ac\nleft\nb\nright\nd\nenter\nesc");
    let saved = hosts.saved();
    assert_eq!(saved["instances"][1]["host"], "demo.invalid");
    assert_eq!(saved["instances"][1]["port"], 9010);
    assert_eq!(saved["instances"][1]["name"], "abcd");
    f.ui.keys("t\ntype ac\nfn+z\nb\nfn+c\nd\nenter");
    assert_eq!(p.answer("Input.SendText", json!("OK"))["text"], "abcd");
}
