mod client;
mod config;
mod palette;
mod protocol;
mod state;
mod ui;

use client::Client;
use config::Config;
use gh0st_app::prelude::*;
use protocol::KeyAction::{self, *};
use state::Input;
use std::path::PathBuf;

// One definition for the keyboard, SDK Help and menu.
const KEYS: &[(KeyAction, &str, &str)] = &[
    (Up, "f", "Up / big jump forward"),
    (Down, "x", "Down / big jump back"),
    (Left, "z", "Left / seek back"),
    (Right, "c", "Right / seek forward"),
    (Select, "Enter", "Select / video controls"),
    (Back, "Bksp", "Back"),
    (Home, "h", "Home"),
    (Context, "k", "Context menu"),
    (Info, "i", "Info"),
    (Osd, "o", "Video controls"),
    (Play, "Space", "Play or pause"),
    (Stop, "s", "Stop"),
    (Rewind, "j", "Seek back"),
    (Forward, "l", "Seek forward"),
    (Quieter, "v", "Volume down"),
    (Louder, "b", "Volume up"),
    (Mute, "m", "Mute or unmute"),
    (Subtitle, "n", "Next subtitle"),
    (SubOff, "d", "Subtitles off"),
    (Audio, "a", "Next audio track"),
    (Text, "t", "Send text"),
    (Settings, "p", "Settings"),
];

struct Setup {
    fields: [TextField; 3],
    focus: usize,
}

impl Setup {
    fn new(cfg: &Config) -> Self {
        let mut fields = [TextField::new(), TextField::new(), TextField::new()];
        fields[0].set(&cfg.host);
        fields[1].set(&cfg.port.to_string());
        fields[2].set(&cfg.step.to_string());
        Self { fields, focus: 0 }
    }

    fn key(&mut self, key: Key, cx: &mut Cx) -> Option<Config> {
        if key == Key::Tab {
            self.focus = (self.focus + 1) % 3;
        } else if edit(&mut self.fields[self.focus], key) {
            let [host, port, step] = &self.fields;
            match Config::parse(host.text(), port.text(), step.text()) {
                Ok(cfg) => return Some(cfg),
                Err((n, msg)) => {
                    self.focus = n;
                    cx.toast_tone(Tone::Warning, msg);
                }
            }
        }
        None
    }
}

fn edit(field: &mut TextField, key: Key) -> bool {
    if matches!(key, Key::Char(_)) && field.text().len() >= 16384 {
        return false;
    }
    field.key(key) == Some(Edit::Submit)
}

#[derive(Default)]
pub struct Remote {
    config: Config,
    file: Option<PathBuf>,
    setup: Option<Setup>,
    client: Client,
    typing_guard: Option<Timer>,
}

impl Remote {
    /// Override storage for the SDK simulator, whose data_dir uses the real HOME.
    pub fn with_file(file: PathBuf) -> Self {
        Self {
            file: Some(file),
            ..Self::default()
        }
    }

    // Keep SDK text routing until even a held key has gone quiet. The SDK
    // starts repeating after 500 ms, so the first repeat must land inside it.
    fn guard(&mut self, cx: &mut Cx) {
        if let Some(t) = self.typing_guard.replace(cx.after(650)) {
            cx.cancel(t);
        }
    }

    fn editing(&self) -> bool {
        self.setup.is_some() || self.client.state.input.is_some()
    }

    fn connect(&mut self, cx: &mut Cx) {
        self.client.start(&self.config, cx);
    }
}

impl Page for Remote {
    fn app_palette(&self) -> Option<gh0st_app::gfx::theme::Palette> {
        Some(palette::KODI)
    }

    fn title(&self) -> &str {
        if self.setup.is_some() {
            "Kodi setup"
        } else if self.editing() {
            "Kodi text"
        } else {
            "Kodi Zero"
        }
    }

    fn icon(&self) -> &str {
        "monitor"
    }

    fn about(&self) -> &str {
        "Keys and text go to Kodi over plain TCP. Use a trusted network. Arrows also work with Fn. In full-screen video they seek."
    }

    fn status(&self) -> Option<(&str, Tone)> {
        Some(if self.client.state.online {
            ("Online", Tone::Ok)
        } else if self.client.connecting() {
            ("Linking", Tone::Info)
        } else {
            ("Offline", Tone::Warning)
        })
    }

    fn start(&mut self, cx: &mut Cx) {
        let path = self
            .file
            .get_or_insert_with(|| cx.data_dir().join("settings.json"));
        if let Some(cfg) = Config::load(path) {
            self.config = cfg;
            self.connect(cx);
        } else {
            self.setup = Some(Setup::new(&self.config));
        }
    }

    fn stop(&mut self, cx: &mut Cx) {
        self.client.stop(cx);
    }

    fn front(&mut self, front: bool, cx: &mut Cx) {
        if front {
            if self.typing_guard.is_some() {
                self.guard(cx);
            }
            self.connect(cx);
        } else {
            if let Some(t) = self.typing_guard {
                cx.cancel(t);
            }
            self.client.stop(cx);
        }
    }

    fn ready(&mut self, w: Watch, cx: &mut Cx) {
        let was_editing = self.editing();
        self.client.ready(w, cx);
        if was_editing && !self.editing() {
            self.guard(cx);
        } else if self.editing() {
            if let Some(t) = self.typing_guard.take() {
                cx.cancel(t);
            }
        }
    }

    fn timer(&mut self, t: Timer, cx: &mut Cx) {
        if self.typing_guard == Some(t) {
            self.typing_guard = None;
        } else {
            self.client.timer(t, &self.config, cx);
        }
    }

    fn typing(&self) -> bool {
        self.editing() || self.typing_guard.is_some()
    }

    fn can_back(&self) -> bool {
        self.editing() && !self.config.host.is_empty()
    }

    fn back(&mut self, _: &mut Cx) -> bool {
        if !self.can_back() {
            return true;
        }
        if self.setup.is_some() {
            self.setup = None;
        } else {
            self.client.state.input = None;
        }
        false
    }

    fn bars(&self) -> Bars {
        if self.setup.is_some() {
            if self.can_back() {
                Bars::top().hints([("Esc", "cancel"), ("Tab", "next"), ("Enter", "save")])
            } else {
                Bars::top().hints([("Tab", "next"), ("Enter", "connect")])
            }
        } else if self.editing() {
            Bars::top().hints([("Esc", "cancel"), ("Enter", "send")])
        } else {
            Bars::top()
        }
    }

    fn commands(&self, c: &mut Commands) {
        if self.typing() {
            return;
        }
        for &(key, spec, label) in KEYS {
            let mut cmd = Command::action(key as u32, label).keys(spec);
            if key.repeats() {
                cmd = cmd.repeats();
            }
            c.add(match key {
                Text => cmd.opens().chip(5, "keyboard", "Text"),
                Home => cmd.chip(6, "house", "Home"),
                Settings => cmd.opens(),
                Play if self.client.state.playing() => cmd.chip(7, "pause", "Pause"),
                Play => cmd.chip(7, "play", "Play"),
                Info | Osd | Context | Subtitle | SubOff | Audio => cmd,
                _ => cmd.keys_only(),
            });
        }
    }

    fn command(&mut self, id: u32, _: Step, cx: &mut Cx) {
        if self.typing() {
            return;
        }
        let Some(&(key, _, _)) = KEYS.iter().find(|(key, _, _)| *key as u32 == id) else {
            return;
        };
        match key {
            Settings => self.setup = Some(Setup::new(&self.config)),
            Text => self.client.state.input = Some(Input::manual()),
            _ => self.client.press(key, self.config.step, cx),
        }
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if self.typing_guard.is_some() {
            self.guard(cx);
        } else if let Some(setup) = &mut self.setup {
            if let Some(cfg) = setup.key(key, cx) {
                if !self.file.as_ref().is_some_and(|p| cfg.save(p).is_ok()) {
                    cx.toast_tone(Tone::Critical, "Could not save settings");
                    return;
                }
                let changed =
                    (cfg.host.as_str(), cfg.port) != (self.config.host.as_str(), self.config.port);
                self.config = cfg;
                self.setup = None;
                if changed || !self.client.state.online {
                    self.connect(cx);
                }
            }
        } else if let Some(input) = &mut self.client.state.input {
            if edit(&mut input.field, key) {
                self.client.submit(cx);
            }
        }
    }

    fn draw(&self, ui: &mut Ui) {
        ui::draw(self, ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh0st_app::testing::Driver;
    use std::{cell::RefCell, rc::Rc};

    struct Probe(Rc<RefCell<Vec<u32>>>);
    impl Page for Probe {
        fn title(&self) -> &str {
            "Keys"
        }
        fn draw(&self, _: &mut Ui) {}
        fn commands(&self, c: &mut Commands) {
            Remote::default().commands(c);
        }
        fn command(&mut self, id: u32, _: Step, _: &mut Cx) {
            self.0.borrow_mut().push(id);
        }
    }

    #[test]
    fn sdk_bare_and_fn_arrows_and_reserved_keys() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut d = Driver::new(Probe(log.clone()));
        d.keys("f\nx\nz\nc\nfn+f\nfn+x\nfn+z\nfn+c\nup\ndown\nleft\nright\ntab\n4\n5\n6\n7\n8");
        assert!(d.menu_open());
        let mut expected = [Up, Down, Left, Right].repeat(3);
        expected.extend([Text, Home, Play]);
        assert_eq!(
            *log.borrow(),
            expected.into_iter().map(|k| k as u32).collect::<Vec<_>>()
        );
    }

    #[test]
    fn sdk_only_repeats_movement_volume_and_seek() {
        for &(key, spec, _) in KEYS {
            let name = if key == Back {
                "backspace".into()
            } else {
                spec.to_ascii_lowercase()
            };
            let log = Rc::new(RefCell::new(Vec::new()));
            let mut d = Driver::new(Probe(log.clone()));
            d.keys(&format!("down {name}"))
                .wait(900)
                .keys(&format!("up {name}"));
            let count = log.borrow().len();
            assert!(
                count >= 1 && log.borrow().iter().all(|&id| id == key as u32),
                "{name}"
            );
            assert_eq!(count > 1, "fxzcjlvb".contains(&name), "{name}");
            d.wait(1000);
            assert_eq!(log.borrow().len(), count);
        }
    }

    #[test]
    fn slovak_letters_are_baked_into_both_content_fonts() {
        let fonts = gh0st_app::gfx::Theme::default().f;
        for c in "áäčďéíĺľňóôŕšťúýžÁÄČĎÉÍĹĽŇÓÔŔŠŤÚÝŽ".chars() {
            assert!(fonts.body.has(c) && fonts.title.has(c), "{c}");
        }
    }
}
