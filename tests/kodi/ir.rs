//! TV volume over infrared, with a pipe as receiver and a file as sender.
use super::*;
use std::fs::{File, OpenOptions};
use std::path::PathBuf;

struct Tv {
    receiver: File,
    dir: PathBuf,
}

impl Tv {
    fn new(names: &[&str]) -> (Fake, Hosts, Self) {
        let (mut f, hosts) = Hosts::start(names, 0);
        let dir = hosts.file.with_extension("ir");
        fs::create_dir(&dir).unwrap();
        let path = std::ffi::CString::new(dir.join("rx").to_str().unwrap()).unwrap();
        // SAFETY: a valid C string and a plain call.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        fs::write(dir.join("tx"), []).unwrap();
        drop(f.accept()); // The run without devices.
        f.ui = Self::app(&hosts, &dir);
        let receiver = OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.join("rx"))
            .unwrap();
        (f, hosts, Self { receiver, dir })
    }

    fn app(hosts: &Hosts, dir: &std::path::Path) -> Driver {
        Driver::new(Remote::with_file(hosts.file.clone()).with_ir(dir.join("rx"), dir.join("tx")))
    }

    fn press(&mut self, ui: &mut Driver, frame: &[u32]) {
        let mut raw = vec![500_000];
        raw.extend(
            frame
                .iter()
                .zip([1 << 24, 0].iter().cycle())
                .map(|(n, k)| n | k),
        );
        raw.push(3 << 24 | 12_664);
        let bytes: Vec<u8> = raw.iter().flat_map(|n: &u32| n.to_ne_bytes()).collect();
        // The driver hands edges over as they come.
        for part in bytes.chunks(40) {
            self.receiver.write_all(part).unwrap();
            ui.pump(3);
        }
        ui.pump(10);
    }

    fn sent(&self) -> Vec<u32> {
        // Past the pause the app keeps between two signals.
        std::thread::sleep(Duration::from_millis(45));
        let bytes = fs::read(self.dir.join("tx")).unwrap();
        fs::write(self.dir.join("tx"), []).unwrap();
        bytes
            .chunks(4)
            .map(|b| u32::from_ne_bytes(b.try_into().unwrap()))
            .collect()
    }
}

impl Drop for Tv {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn code(n: u32) -> Vec<u32> {
    let mut f = vec![9000, 4500];
    for bit in 0..16 {
        f.extend([560, if n >> bit & 1 == 1 { 1690 } else { 560 }]);
    }
    f.push(560);
    f
}

#[test]
fn learn_both_buttons_then_shift_sends_them_and_plain_letters_stay_with_kodi() {
    let (mut f, hosts, mut tv) = Tv::new(&[LIVING, STUDY]);
    let mut p = f.connect();
    // Not learned yet: Kodi may reach the TV.
    f.ui.keys("shift+b");
    p.answer("Input.ExecuteAction", json!("OK"));
    f.ui.pump(20);
    assert!(tv.sent().is_empty());
    for (key, n, toast) in [
        ("b", 5, "TV volume up learned. Shift+B sends it"),
        ("v", 9, "TV volume down learned. Shift+V sends it"),
    ] {
        f.ui.keys(&format!("ctrl+{key}"));
        if key == "b" {
            screen(&mut f.ui, "ir-learn");
        }
        tv.press(&mut f.ui, &code(n));
        if key == "b" {
            screen(&mut f.ui, "ir-again");
        }
        tv.press(&mut f.ui, &code(n));
        assert_eq!(f.ui.toast(), Some(toast));
    }
    p.no_command();
    for (key, n) in [("b", 5), ("v", 9), ("b", 5)] {
        f.ui.keys(&format!("shift+{key}"));
        assert_eq!(tv.sent(), code(n));
    }
    screen(&mut f.ui, "ir-sent");
    p.no_command();
    f.ui.keys("b");
    p.recv("Application.SetVolume");
    assert!(tv.sent().is_empty());

    // The other buttons, learned from the list in menu 8.
    f.ui.keys("8\nup\nup\nup\nup\nup\nup\nup\nup\nup");
    screen(&mut f.ui, "menu-tv");
    f.ui.keys("esc");
    for (key, n, name) in [("m", 33, "mute"), ("p", 77, "power"), ("i", 101, "input")] {
        f.ui.keys(&format!("shift+{key}"));
        let want = format!("Press Ctrl+{} to learn TV {name}", key.to_uppercase());
        assert_eq!(f.ui.toast(), Some(want.as_str()));
        f.ui.keys(&format!("ctrl+{key}"));
        tv.press(&mut f.ui, &code(n));
        tv.press(&mut f.ui, &code(n));
        assert_eq!(f.ui.title(), LIVING);
        f.ui.keys(&format!("shift+{key}"));
        assert_eq!(tv.sent(), code(n));
    }
    p.no_command();

    // The codes belong to this Kodi and survive an edit and a restart.
    f.ui.keys("p\nenter\ntab\ntab\ntype X\nenter\nesc");
    assert_eq!(hosts.saved()["instances"][0]["ir"]["up"], json!([code(5)]));
    assert_eq!(hosts.saved()["instances"][1]["ir"]["up"], json!([]));
    f.ui = Tv::app(&hosts, &tv.dir);
    // It needs no connection to Kodi.
    f.ui.keys("shift+v");
    assert_eq!(tv.sent(), code(9));
    f.ui.keys("w\nshift+v");
    assert_eq!(f.ui.toast(), Some("Press Ctrl+V to learn TV volume down"));
}

#[test]
fn toggling_remote_alternates_its_two_frames() {
    let (mut f, _hosts, mut tv) = Tv::new(&[""]);
    let _p = f.connect();
    f.ui.keys("ctrl+b");
    // RC5 volume up, first with the toggle bit off, then on, then off.
    let up = |toggle| -> Vec<u32> {
        let start = if toggle {
            vec![889, 889, 889, 889, 1778]
        } else {
            vec![889, 889, 1778, 889, 889]
        };
        [start, [889].repeat(18)].concat()
    };
    for toggle in [false, true, false] {
        tv.press(&mut f.ui, &up(toggle));
    }
    let mut out = Vec::new();
    for _ in 0..4 {
        f.ui.keys("shift+b");
        out.push(tv.sent());
    }
    assert!(out[0] != out[1] && out[0] == out[2] && out[1] == out[3]);
}

#[test]
fn cancel_same_button_and_missing_devices_change_nothing() {
    let (mut f, hosts, mut tv) = Tv::new(&[""]);
    let mut p = f.connect();
    f.ui.keys("ctrl+b");
    tv.press(&mut f.ui, &code(5));
    f.ui.keys("z\nctrl+b");
    tv.press(&mut f.ui, &code(5));
    assert_eq!(f.ui.title(), "TV remote");
    tv.press(&mut f.ui, &code(5));
    assert_eq!(f.ui.title(), "Kodi Zero");
    f.ui.keys("ctrl+v");
    tv.press(&mut f.ui, &code(5));
    tv.press(&mut f.ui, &code(5));
    assert_eq!(f.ui.title(), "TV remote");
    screen(&mut f.ui, "ir-same");
    f.ui.pause().wait(1000).resume();
    assert_eq!(f.ui.title(), "Kodi Zero");
    p.closed_without_more_requests();
    assert_eq!(hosts.saved()["instances"][0]["ir"]["down"], json!([]));

    fs::remove_dir_all(&tv.dir).unwrap();
    f.ui.keys("shift+b");
    assert_eq!(f.ui.toast(), Some("Cannot use the IR transmitter"));
    f.ui.keys("ctrl+b");
    assert_eq!(f.ui.toast(), Some("Cannot use the IR receiver"));
    assert_eq!(f.ui.title(), "Kodi Zero");
}

#[test]
fn button_list_shows_what_is_learned_and_learning_returns_to_it() {
    let (mut f, hosts, mut tv) = Tv::new(&[""]);
    let _p = f.connect();
    f.ui.keys("ctrl+b");
    tv.press(&mut f.ui, &code(5));
    tv.press(&mut f.ui, &code(5));
    // The five buttons, six rows without a key, Version, Close app and Help
    // follow.
    f.ui.keys("8").keys(&"up\n".repeat(15)).keys("enter");
    assert_eq!(f.ui.title(), "TV remote");
    screen(&mut f.ui, "ir-buttons");
    paging::page(&mut f.ui, 0);
    f.ui.keys("x\nx\nf");
    tv.press(&mut f.ui, &code(9));
    tv.press(&mut f.ui, &code(9));
    assert_eq!(f.ui.toast(), Some("TV mute learned. Shift+M sends it"));
    paging::page(&mut f.ui, 2);
    f.ui.keys("f\nz");
    paging::page(&mut f.ui, 2);
    f.ui.keys("z\nctrl+p\nz");
    assert_eq!(f.ui.title(), "Kodi Zero");
    assert_eq!(
        hosts.saved()["instances"][0]["ir"]["mute"],
        json!([code(9)])
    );
}
