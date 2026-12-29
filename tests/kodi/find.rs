//! The search in menu 8.
use super::features::body;
use super::*;

#[test]
fn four_finds_a_menu_row_and_enter_runs_it() {
    let mut f = Fake::new();
    let mut p = f.connect();
    let full = body(f.ui.keys("8"));
    screen(&mut f.ui, "menu");
    // Nothing typed yet hides nothing.
    f.ui.keys("down 4").wait(1500).keys("up 4");
    assert!(body(&mut f.ui) == full, "a held 4 types nothing");
    // Letters that move or run a row elsewhere only type here.
    f.ui.keys("type ho");
    screen(&mut f.ui, "menu-find");
    assert!(f.ui.menu_open());
    p.no_command();
    f.ui.keys("enter");
    p.recv("Input.Home");
    assert!(!f.ui.menu_open());
    // The next menu is whole again.
    assert!(body(f.ui.keys("8")) == full);
}

#[test]
fn esc_ends_the_search_on_the_found_row() {
    let mut f = Fake::new();
    let mut p = f.connect();
    let full = body(f.ui.keys("8"));
    f.ui.keys("4\ntype 86zz");
    screen(&mut f.ui, "menu-find-nothing");
    f.ui.keys("enter\ndown\nup");
    assert!(f.ui.menu_open(), "8 and 6 type during a search");
    f.ui.keys("backspace\nbackspace\nbackspace\nbackspace\ntype sub");
    let first = body(&mut f.ui);
    assert!(body(f.ui.keys("down")) != first);
    assert!(body(f.ui.keys("up")) == first);
    f.ui.keys("backspace\nbackspace\nbackspace\ntype home\nesc");
    screen(&mut f.ui, "menu-found");
    assert!(f.ui.menu_open());
    assert!(body(&mut f.ui) != full, "on the row, not at the top");
    p.no_command();
    f.ui.keys("enter");
    p.recv("Input.Home");
}

#[test]
fn a_search_survives_a_dark_screen() {
    let (mut f, hosts, _p, _web) = features::Web::new();
    f.ui.keys("8\n4\ntype home");
    f.ui.pause().wait(3000).resume();
    let mut p = hosts.connect(&mut f, 0);
    assert!(f.ui.menu_open());
    f.ui.keys("enter");
    p.recv("Input.Home");
}
