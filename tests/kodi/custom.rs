//! Rows of menu 8 from the user's own file.
use super::power::{action, quiet, udp};
use super::*;

/// The settings and the commands beside them, removed after the test.
struct Files(std::path::PathBuf);

impl Files {
    fn write(&self, text: &str) {
        fs::write(self.0.with_extension("commands.json"), text).unwrap();
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_file(self.0.with_extension("commands.json"));
    }
}

fn start(commands: &Value) -> (Fake, Peer, Files) {
    let mut f = Fake::new();
    // The app without the file has connected already.
    f.accept();
    let addr = f.listener.local_addr().unwrap();
    let name = format!("custom-{}-{}.json", std::process::id(), addr.port());
    let files = Files(std::env::temp_dir().join(name));
    let settings = json!({"host":addr.ip().to_string(),"port":addr.port(),"http_port":1});
    fs::write(&files.0, settings.to_string()).unwrap();
    files.write(&commands.to_string());
    f.ui = Driver::new(Remote::with_file(files.0.clone()));
    let p = f.connect();
    (f, p, files)
}

/// Opens the menu on the last custom row. Only Help and Close app follow.
const LAST: &str = "8\nup\nup\nup";

#[test]
fn a_method_runs_from_the_end_of_the_menu_and_an_error_is_shown() {
    let (mut f, mut p, _files) = start(&json!([
        {"name":"Spustiť skript","method":"Addons.ExecuteAddon",
         "params":{"addonid":"script.demo","params":{"a":"1"}}},
        {"name":"Clean library","method":"VideoLibrary.Clean","confirm":true},
        {"name":"Update library","method":"VideoLibrary.Scan"},
    ]));
    f.ui.keys(LAST);
    screen(&mut f.ui, "menu-custom");
    f.ui.keys("enter");
    assert!(!f.ui.menu_open());
    assert_eq!(p.answer("VideoLibrary.Scan", json!("OK")), json!({}));
    f.ui.pump(20);
    assert_eq!(f.ui.toast(), Some("Kodi accepted the command"));
    // The first Enter only asks.
    f.ui.keys(LAST).keys("up\nenter");
    assert!(f.ui.menu_open());
    p.no_command();
    f.ui.keys("enter");
    p.answer("VideoLibrary.Clean", json!("OK"));
    f.ui.pump(20).keys(LAST).keys("up\nup\nenter");
    let v = p.recv("Addons.ExecuteAddon");
    assert_eq!(
        v["params"],
        json!({"addonid":"script.demo","params":{"a":"1"}})
    );
    let error = json!({"id":v["id"],"error":{"code":-32602,"message":"Invalid params."}});
    p.write(error.to_string().as_bytes());
    f.ui.pump(20);
    assert_eq!(f.ui.toast(), Some("Kodi: Invalid params."));
}

#[test]
fn a_builtin_goes_through_eventserver_after_its_check() {
    let run = r#"RunScript(script.demo,"á b")"#;
    let (mut f, mut p, _files) = start(&json!([{"name":"Demo","builtin":run}]));
    let s = udp();
    f.ui.keys(LAST).keys("enter");
    let port = s.local_addr().unwrap().port();
    for value in [json!(true), json!(true), json!(port)] {
        quiet(&s);
        p.answer("Settings.GetSettingValue", json!({"value":value}));
        f.ui.pump(12);
    }
    assert_eq!(f.ui.toast(), Some("Command sent to Kodi"));
    assert_eq!(action(&s), run);
    quiet(&s);
}

#[test]
fn a_changed_file_is_read_on_return_and_pins_follow_the_name() {
    let row = |name: &str, method: &str| json!({"name":name,"method":method});
    let (mut f, _p, files) = start(&json!([row("One", "A.One"), row("Two", "A.Two")]));
    f.ui.keys(LAST).keys("6\nesc");
    let saved: Value = serde_json::from_str(&fs::read_to_string(&files.0).unwrap()).unwrap();
    assert_eq!(saved["pins"], json!(["Custom:Two"]));
    files.write(&json!([row("Two", "A.Second"), row("New", "A.New")]).to_string());
    f.ui.pause().resume();
    let mut p = f.connect();
    f.ui.keys("down 8").wait(900).keys("up 8\nenter");
    p.answer("A.Second", json!("OK"));
    // A broken file is named once, not after every sleep of the display.
    f.ui.pump(20);
    files.write("[\n{\"name\":}]");
    f.ui.pause().resume();
    assert_eq!(f.ui.toast(), Some("Custom commands: error on line 2"));
    f.ui.wait(8000).pause().resume();
    assert_eq!(f.ui.toast(), None);
}

#[test]
fn a_menu_left_open_over_a_change_runs_what_it_shows() {
    let (mut f, _p, files) = start(&json!([{"name":"Old","method":"A.Old"}]));
    f.ui.keys(LAST);
    files.write(&json!([{"name":"New","method":"A.New"}]).to_string());
    f.ui.pause().resume();
    let mut p = f.connect();
    screen(&mut f.ui, "menu-custom-changed");
    // Same place, new row: the old command is gone.
    assert!(f.ui.menu_open());
    f.ui.keys("enter");
    p.answer("A.New", json!("OK"));
}
