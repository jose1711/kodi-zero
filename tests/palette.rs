use gh0st_app::gfx::{color::hex, theme::Palette};
use gh0st_app::prelude::*;
use gh0st_app::testing::Driver;
use kodi_zero::Remote;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

fn assert_blue(d: &mut Driver) {
    let frame = d.frame();
    for y in [0, frame.height() / 2, frame.height() - 1] {
        assert_eq!(frame.row(y)[0], hex("#0a1218"));
    }
    let top = &frame.pixels()[..18 * frame.width() as usize];
    assert!(top.contains(&hex("#17b2e7")), "missing blue status icon");
    assert!(frame.pixels().contains(&hex("#eef6fa")));
}

fn snapshot(path: &Path) -> (Vec<u8>, u64, std::time::SystemTime) {
    let m = fs::metadata(path).unwrap();
    (fs::read(path).unwrap(), m.ino(), m.modified().unwrap())
}

#[test]
fn startup_and_resume_leave_system_config_untouched() {
    for (initial, changed) in [("Phantom", "Mint"), ("Mint", "Phantom")] {
        let dir = std::env::temp_dir().join(format!("kodi-theme-{}-{initial}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.json");
        let system = |name, sounds| {
            let settings = serde_json::json!({
                "brightness": 63,
                "gh0st": {"palette":name,"clock":"12h","sounds":sounds},
            });
            fs::write(&file, serde_json::to_vec_pretty(&settings).unwrap()).unwrap();
            snapshot(&file)
        };
        let original = system(initial, false);
        let mut d = Driver::with_config(Remote::with_file(dir.join("app.json")), &file);
        assert_blue(&mut d);
        d.listen().shell_hello(&["5", "bar", "keys"]);
        assert_blue(&mut d);
        d.keys("enter");
        let messages = d.heard();
        assert!(messages.iter().any(|m| m == "bar 0"));
        assert!(!messages
            .iter()
            .any(|m| m.starts_with("bar 1") || m.starts_with("sound ")));
        assert_eq!(snapshot(&file), original);

        d.pause();
        let updated = system(changed, true);
        d.resume().wait(3000);
        assert_blue(&mut d);
        d.keys("enter");
        assert!(d.heard().iter().any(|m| m.starts_with("sound ")));
        d.terminate();
        assert_eq!(snapshot(&file), updated);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    }
}

#[test]
fn live_palette_switch_does_not_change_frames() {
    let mut d = Driver::new(Remote::with_file(
        std::env::temp_dir().join("kodi-theme-missing.json"),
    ));
    for key in ["", "help", "esc\nenter"] {
        d.keys(key);
        let expected = d.frame().pixels().to_vec();
        // Driver::palette simulates the OS changing its private test config.
        for name in ["Phantom", "Mint", "Paper"] {
            d.palette(name);
            assert!(d.frame().pixels() == expected, "{name} changed {key} frame");
        }
    }
}

struct DialogPage;
impl Page for DialogPage {
    fn title(&self) -> &str {
        "Kodi Zero"
    }
    fn app_palette(&self) -> Option<Palette> {
        Remote::default().app_palette()
    }
    fn start(&mut self, cx: &mut Cx) {
        cx.ask(1, Dialog::text("Kodi host", "Host name"));
    }
    fn draw(&self, _: &mut Ui) {}
}

#[test]
fn sdk_dialog_keeps_app_palette() {
    let mut d = Driver::new(DialogPage);
    assert!(d.dialog().is_some());
    let expected = d.frame().pixels().to_vec();
    assert!(expected.contains(&hex("#17b2e7")));
    d.palette("Phantom");
    assert!(d.frame().pixels() == expected);
    assert!(d.lint().is_empty());
    if std::env::var_os("KODI_SHOTS").is_some() {
        let dir = Path::new("dist/shots");
        fs::create_dir_all(dir).unwrap();
        d.save(&dir.join("dialog.png")).unwrap();
    }
}
