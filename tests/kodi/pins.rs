//! Pinned rows of menu 8.
use super::features::body;
use super::*;

fn hold(d: &mut Driver) {
    d.keys("down 8").wait(900).keys("up 8");
}

/// Where the app of [`Fake`] saves. The test removes it again.
struct File(std::path::PathBuf);

impl File {
    fn new(f: &Fake) -> Self {
        let port = f.listener.local_addr().unwrap().port();
        let name = format!("loopback-{}-{port}.json", std::process::id());
        Self(std::env::temp_dir().join(name))
    }

    fn read(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(&self.0).unwrap()).unwrap()
    }
}

impl Drop for File {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn six_pins_menu_rows_and_eight_held_shows_only_those() {
    let mut f = Fake::new();
    let mut p = f.connect();
    let _file = File::new(&f);
    f.ui.keys("8");
    let full = body(&mut f.ui);
    f.ui.keys("esc");
    // Nothing is pinned: the whole menu stays and says how.
    hold(&mut f.ui);
    assert!(f.ui.menu_open());
    assert_eq!(f.ui.toast(), Some("Nothing pinned yet. 6 pins a row"));
    f.ui.wait(6000);
    assert!(body(&mut f.ui) == full);
    // The first row, the third one, and back off again.
    f.ui.keys("6\nx\nx\n6");
    screen(&mut f.ui, "menu-pin");
    f.ui.keys("esc");
    hold(&mut f.ui);
    screen(&mut f.ui, "menu-pinned");
    let short = body(&mut f.ui);
    assert!(short != full);
    // Two rows and no more: the arrows go round.
    assert!(body(f.ui.keys("x")) != short);
    assert!(body(f.ui.keys("x")) == short);
    // Letting one go keeps it in sight, to take that back.
    f.ui.keys("6\n6");
    assert!(body(&mut f.ui) == short);
    f.ui.keys("6\n8");
    assert!(!f.ui.menu_open());
    hold(&mut f.ui);
    let one = body(&mut f.ui);
    assert!(body(f.ui.keys("x")) == one);
    f.ui.keys("esc");
    p.no_command();
}

#[test]
fn a_tap_or_a_key_meanwhile_leaves_the_whole_menu() {
    let mut f = Fake::new();
    let _file = File::new(&f);
    let mut p = f.connect();
    f.ui.keys("8\n6\nesc\n8");
    let full = body(&mut f.ui);
    assert!(body(f.ui.wait(1500)) == full);
    f.ui.keys("esc\ndown 8").wait(300).keys("x").wait(900);
    let moved = body(&mut f.ui);
    f.ui.keys("up 8\nf");
    assert!(moved != full && body(&mut f.ui) == full);
    // The held key neither closes nor reopens it.
    assert!(f.ui.menu_open());
    f.ui.keys("esc");
    p.no_command();
}

#[test]
fn a_pinned_command_runs_and_pins_are_kept_in_the_settings() {
    let mut f = Fake::new();
    let mut p = f.connect();
    let file = File::new(&f);
    f.ui.keys("8\n6").keys(&"x\n".repeat(11)).keys("6\nesc");
    let mut saved = file.read();
    assert_eq!(saved["pins"], json!(["Layout", "Home"]));
    // The rest of the settings is still there.
    assert_eq!(saved["step"], 20);
    hold(&mut f.ui);
    f.ui.keys("x\nenter");
    p.recv("Input.Home");
    assert!(!f.ui.menu_open());
    // Another start reads them. A name it does not know does no harm.
    saved["pins"] = json!(["Home", "Gone", 7]);
    fs::write(&file.0, saved.to_string()).unwrap();
    f.ui = Driver::new(Remote::with_file(file.0.clone()));
    let mut p = f.connect();
    hold(&mut f.ui);
    f.ui.keys("enter");
    p.recv("Input.Home");
}
