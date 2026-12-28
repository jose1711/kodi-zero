//! Rows of menu 8 from the user's own file.
use super::extras::OPEN;
use super::features::{respond, Web};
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
        let _ = fs::remove_file(self.0.with_extension("recent.json"));
    }
}

/// Without a web server, so methods take the TCP channel.
fn start(commands: &Value) -> (Fake, Peer, Files) {
    start_with(commands, 1)
}

fn start_web(commands: &Value) -> (Fake, Peer, Files, Web) {
    let web = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    web.set_nonblocking(true).unwrap();
    let (f, p, files) = start_with(commands, web.local_addr().unwrap().port());
    (f, p, files, Web(web))
}

fn start_with(commands: &Value, http: u16) -> (Fake, Peer, Files) {
    let mut f = Fake::new();
    // The app without the file has connected already.
    f.accept();
    let addr = f.listener.local_addr().unwrap();
    let name = format!("custom-{}-{}.json", std::process::id(), addr.port());
    let files = Files(std::env::temp_dir().join(name));
    let settings = json!({"host":addr.ip().to_string(),"port":addr.port(),"http_port":http});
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
        {"name":"Run a script","method":"Addons.ExecuteAddon",
         "params":{"addonid":"script.demo","params":{"a":"1"}}},
        {"name":"Clean library","method":"VideoLibrary.Clean","confirm":true},
        {"name":"Update library","method":"VideoLibrary.Scan"},
    ]));
    f.ui.keys(LAST);
    screen(&mut f.ui, "menu-custom");
    f.ui.keys("enter");
    assert!(!f.ui.menu_open());
    f.ui.pump(60);
    assert_eq!(p.answer("VideoLibrary.Scan", json!("OK")), json!({}));
    f.ui.pump(20);
    assert_eq!(f.ui.toast(), Some("Kodi accepted the command"));
    // The first Enter only asks.
    f.ui.keys(LAST).keys("up\nenter");
    assert!(f.ui.menu_open());
    p.no_command();
    f.ui.keys("enter").pump(60);
    p.answer("VideoLibrary.Clean", json!("OK"));
    f.ui.pump(20).keys(LAST).keys("up\nup\nenter").pump(60);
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
fn a_command_takes_a_place_in_the_bottom_line() {
    let (mut f, mut p, _files) = start(&json!([
        {"name":"Show notification","method":"A.Show","key":"Ctrl+7"},
        {"name":"Clean","method":"VideoLibrary.Clean","confirm":true,"key":"shift+4"},
    ]));
    f.ui.keys("down ctrl");
    screen(&mut f.ui, "layer-custom");
    f.ui.keys("7\nup ctrl").pump(60);
    p.answer("A.Show", json!("OK"));
    f.ui.pump(20).keys("shift+4");
    assert_eq!(f.ui.dialog().unwrap().0, "Clean?");
    screen(&mut f.ui, "layer-custom-confirm");
    f.ui.keys("esc\nshift+4").pump(20);
    p.no_command();
    f.ui.keys("enter").pump(60);
    p.answer("VideoLibrary.Clean", json!("OK"));
    // The other places keep their own actions.
    f.ui.pump(20).keys("shift+6");
    p.answer("Input.Home", json!("OK"));
}

#[test]
fn a_builtin_goes_through_eventserver_after_its_check() {
    let run = r#"RunScript(script.demo,"é b")"#;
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
    f.ui.keys("down 8").wait(900).keys("up 8\nenter").pump(60);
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
    f.ui.keys("enter").pump(60);
    p.answer("A.New", json!("OK"));
}

#[test]
fn a_slow_method_leaves_the_remote_free_and_reports_its_end() {
    let (mut f, mut p, _files, web) = start_web(&json!([
        {"name":"Slow","method":"Addons.ExecuteAddon"},
        {"name":"Quick","method":"VideoLibrary.Scan"},
    ]));
    f.ui.keys(LAST).keys("up\nenter");
    let (slow, stream) = web.post("Addons.ExecuteAddon");
    p.keep_alive(&mut f.ui, 15);
    f.ui.keys("h");
    p.answer("Input.Home", json!("OK"));
    // Another one need not wait for it either.
    f.ui.keys(LAST).keys("enter");
    web.answer("VideoLibrary.Scan", json!("OK"));
    f.ui.pump(30);
    assert_eq!(f.ui.toast(), Some("Kodi accepted the command"));
    let error = json!({"id":slow["id"],"error":{"code":-32602,"message":"Invalid params."}});
    respond(stream, error.to_string().as_bytes());
    f.ui.pump(30);
    assert_eq!(f.ui.toast(), Some("Kodi: Invalid params."));
    // Cut off after it was sent: never sent again over TCP.
    f.ui.keys(LAST).keys("enter");
    drop(web.post("VideoLibrary.Scan"));
    f.ui.pump(30);
    let unsure = "No answer from Kodi. Command unconfirmed";
    assert_eq!(f.ui.toast(), Some(unsure));
    p.no_command();
}

#[test]
fn a_slow_method_over_tcp_is_waited_for() {
    let (mut f, mut p, _files) = start(&json!([{"name":"Slow","method":"A.Slow"}]));
    f.ui.keys(LAST).keys("enter").pump(60);
    let v = p.recv("A.Slow");
    for _ in 0..60 {
        f.ui.wait(1000);
    }
    assert_eq!(f.ui.status().as_deref(), Some("Online"));
    p.write(json!({"id":v["id"],"result":"OK"}).to_string().as_bytes());
    f.ui.pump(20);
    assert_eq!(f.ui.toast(), Some("Kodi accepted the command"));
    // Not for ever.
    f.ui.wait(200).keys(LAST).keys("enter").pump(60);
    for _ in 0..95 {
        f.ui.wait(1000);
    }
    assert_ne!(f.ui.status().as_deref(), Some("Online"));
}

#[test]
fn a_custom_open_is_confirmed_and_leaves_the_history_alone() {
    let open = json!({"item":{"file":"/films/one.mkv"}});
    // Kodi takes the name in any case.
    let (mut f, mut p, files, web) = start_web(&json!([
        {"name":"Film","method":"player.open","params":open},
    ]));
    f.ui.keys(LAST).keys("enter");
    assert_eq!(web.answer("player.open", json!("OK")), open);
    f.ui.pump(30);
    assert_eq!(f.ui.toast(), Some("Kodi accepted the command"));
    let recent = || fs::read_to_string(files.0.with_extension("recent.json")).unwrap();
    f.ui.keys("0");
    p.answer(
        "Favourites.GetFavourites",
        json!({"favourites":[{"title":"Clip","type":"media","path":"plugin://demo/clip"}]}),
    );
    f.ui.pump(20).keys("f");
    let (first, stream) = web.post(OPEN);
    assert!(recent().contains("plugin://demo/clip"));
    // Turned down, because the first one is still being opened.
    f.ui.keys(LAST).keys("enter");
    assert_eq!(f.ui.toast(), Some("Already opening an item"));
    let error = json!({"id":first["id"],"error":{"code":-32100,"message":"Failed"}});
    respond(stream, error.to_string().as_bytes());
    f.ui.pump(30);
    assert!(!recent().contains("plugin://demo/clip"));
}

#[test]
fn a_pin_without_a_row_goes_with_the_next_change() {
    let row = |name: &str| json!({"name":name,"method":"A.B"});
    let (mut f, _p, files) = start(&json!([row("Old"), row("Last")]));
    let pins = || {
        let saved: Value = serde_json::from_str(&fs::read_to_string(&files.0).unwrap()).unwrap();
        saved["pins"].clone()
    };
    f.ui.keys(LAST).keys("up\n6\nesc");
    assert_eq!(pins(), json!(["Custom:Old"]));
    // The row may only be misspelt just now.
    files.write(&json!([{"name":"Old"}, row("Last")]).to_string());
    f.ui.pause().resume();
    let _p = f.connect();
    f.ui.keys(LAST).keys("6\nesc");
    assert_eq!(pins(), json!(["Custom:Old", "Custom:Last"]));
    files.write(&json!([row("New"), row("Last")]).to_string());
    f.ui.pause().resume();
    let _p = f.connect();
    f.ui.keys(LAST).keys("up\n6\nesc");
    assert_eq!(pins(), json!(["Custom:Last", "Custom:New"]));
}
