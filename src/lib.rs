mod art;
mod browser;
mod decode;
mod fanart;
mod favourites;
pub use decode::decode_art;
mod client;
mod config;
mod http;
mod log;
mod logo;
mod palette;
mod power;
mod programme;
mod protocol;
mod redact;
mod settings;
mod state;
mod ui;
mod wake;

use client::Client;
use config::Config;
use gh0st_app::prelude::*;
use protocol::KeyAction::{self, *};
use settings::Panel;
use std::path::PathBuf;

const FANART: u32 = 1000;
const LOG: u32 = 1001;
const FILTER_LOG: u32 = 1002;
const REFRESH_LOG: u32 = 1003;
const VERSION: u32 = 1004;

// One definition for the keyboard, SDK Help and menu.
const KEYS: &[(KeyAction, &str, &str)] = &[
    (Up, "f", "Up / big jump forward"),
    (Down, "x", "Down / big jump back"),
    (Left, "z", "Left / seek back"),
    (Right, "c", "Right / seek forward"),
    (Select, "Enter", "Select / video controls"),
    (Back, "Bksp", "Back"),
    (Layout, "Tab", "Use classic layout"),
    (Quieter, "v", "Volume down"),
    (Louder, "b", "Volume up"),
    (Mute, "m", "Mute or unmute"),
    (Power, "1", "TV and power"),
    (Browse, "r", "Favourites"),
    (SubOff, "d", "Subtitles off"),
    (Download, "g", "Find subtitles"),
    (Channels, "9", "Channels"),
    (Home, "h", "Home"),
    (Context, "k", "Context menu"),
    (Info, "i", "Info"),
    (Osd, "o", "Video controls"),
    (Play, "Space", "Play or pause"),
    (Stop, "s", "Stop"),
    (Rewind, "j", "Seek back"),
    (Forward, "l", "Seek forward"),
    (Addons, "e", "Add-ons"),
    (Youtube, "q", "Search YouTube"),
    (Earlier, "y", "Subtitle delay -"),
    (Later, "u", "Subtitle delay +"),
    (Subtitle, "n", "Next subtitle"),
    (Audio, "a", "Next audio track"),
    (Text, "t", "Send text"),
    (Switch, "w", "Switch Kodi"),
    (Settings, "p", "Manage Kodi / seek step"),
    (TvOn, "2", "TV on and switch to Kodi"),
    (Wake, "3", "Wake Kodi over LAN"),
];

fn edit(field: &mut TextField, key: Key) -> bool {
    if matches!(key, Key::Char(_)) && field.text().len() >= 16384 {
        return false;
    }
    field.key(key) == Some(Edit::Submit)
}

// Ui::list records the visible row count for the SDK's page keys.
fn list_key(list: &mut List, key: Key) -> Option<usize> {
    let key = match key {
        Key::Left => Key::Other(gh0st_app::codes::PAGEUP),
        Key::Right => Key::Other(gh0st_app::codes::PAGEDOWN),
        other => other,
    };
    match list.key(key) {
        Some(Action::Open(i)) => Some(i),
        _ => None,
    }
}

#[derive(Default)]
pub struct Remote {
    config: Config,
    file: Option<PathBuf>,
    panel: Panel,
    client: Client,
    art: art::Art<gh0st_app::gfx::Image>,
    background: art::Art<fanart::Background>,
    logo: art::Art<logo::Logo>,
    poster: art::Art<logo::Mini>,
    typing_guard: Option<Timer>,
    local_test: Option<wake::LocalTest>,
}

impl Remote {
    /// Override storage for the SDK simulator, whose data_dir uses the real HOME.
    pub fn with_file(file: PathBuf) -> Self {
        Self {
            file: Some(file),
            local_test: Some(Default::default()),
            ..Self::default()
        }
    }

    /// The simulator runs inside a test harness rather than the app executable.
    pub fn with_image_helper(mut self, binary: PathBuf) -> Self {
        self.background.helper = Some(binary.clone());
        self.logo.helper = Some(binary.clone());
        self.poster.helper = Some(binary.clone());
        self.art.helper = Some(binary);
        self
    }

    /// Provide a repeatable wall clock for SDK simulator runs.
    pub fn with_clock(mut self, clock: fn() -> i64) -> Self {
        self.client.clock = Some(clock);
        self
    }

    fn update_art(&mut self, cx: &mut Cx) {
        if let Some(player) = &mut self.client.state.player {
            if std::mem::take(&mut player.new_item) {
                self.background.clear(cx);
            }
        }
        let state = &self.client.state;
        let logos = state
            .player
            .as_ref()
            .map_or(&[][..], |p| p.logos.as_slice());
        let urls: &[String] = match self.panel {
            Panel::Addons if state.input.is_none() => state
                .browser
                .visible()
                .and_then(|list| list.selected())
                .map_or(&[], |item| std::slice::from_ref(&item.thumbnail)),
            Panel::Channels if state.online && !state.channels.list.failed => state
                .channels
                .list
                .selected()
                .and_then(|item| item.picture(self.client.now()))
                .map_or(&[], std::slice::from_ref),
            Panel::Favourites => state
                .favourites
                .selected()
                .map_or(&[], |item| std::slice::from_ref(&item.thumbnail)),
            Panel::Remote if state.input.is_none() && !self.config.classic => state
                .player
                .as_ref()
                .filter(|p| p.kind == Some(protocol::Kind::Video) || p.radio())
                .map_or(&[], |p| &p.art),
            _ => &[],
        };
        // Keep the current programme across panels and layout changes.
        let backgrounds: &[String] = state
            .player
            .as_ref()
            .filter(|_| self.config.fanart)
            .map_or(&[], |p| &p.fanart);
        let addr =
            if state.online && (!urls.is_empty() || !backgrounds.is_empty() || !logos.is_empty()) {
                self.client.http_peer()
            } else {
                None
            };
        self.logo.want(addr, logos, cx);
        let channels = matches!(self.panel, Panel::Channels);
        self.poster
            .want(addr, if channels { urls } else { &[] }, cx);
        if channels
            || (matches!(self.panel, Panel::Remote) && !logos.is_empty() && !self.logo.failed())
        {
            self.art.want(None, &[], cx);
        } else {
            self.art.want(addr, urls, cx);
        }
        self.background.want(addr, backgrounds, cx);
    }

    // Keep SDK text routing until even a held key has gone quiet. The SDK
    // starts repeating after 500 ms, so the first repeat must land inside it.
    fn guard(&mut self, cx: &mut Cx) {
        if let Some(t) = self.typing_guard.replace(cx.after(650)) {
            cx.cancel(t);
        }
    }

    fn waiting_folder(&self) -> bool {
        matches!(self.panel, Panel::Addons)
            && self.client.state.browser.loading.is_some()
            && self.client.state.input.is_none()
    }

    fn editing(&self) -> bool {
        matches!(
            self.panel,
            Panel::Addons | Panel::Edit(_) | Panel::Favourites | Panel::Channels
        ) || (matches!(self.panel, Panel::Remote) && self.client.state.input.is_some())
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
        if let Some(active) = self
            .config
            .current()
            .filter(|_| self.config.instances.len() > 1)
        {
            active.label()
        } else if matches!(self.panel, Panel::Addons) {
            self.client.state.browser.title()
        } else if matches!(self.panel, Panel::Power(_)) {
            "TV and power"
        } else if matches!(self.panel, Panel::Timer(_)) {
            "Sleep timer"
        } else if matches!(self.panel, Panel::Log) {
            "Kodi log"
        } else if matches!(self.panel, Panel::Channels) {
            self.client.state.channels.title()
        } else if matches!(self.panel, Panel::Favourites) {
            "Favourites"
        } else if !matches!(self.panel, Panel::Remote) {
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
        if self.config.classic {
            concat!("Kodi Zero ", env!("CARGO_PKG_VERSION"), ". Classic remote. Tab switches to standard. R/X move up/down, D/G left/right. F selects, Z goes back, C opens the context menu. Fn arrows still work. In full-screen video arrows seek and F opens the controls. Use menu 8 for favourites, subtitle search and subtitles off. In lists and menu 8, Fn+Z/C or Left/Right page up/down. Hold to repeat. Z/C also work outside filters. Filters edit at the end. V/B change volume, M toggles mute. Menu 8 opens Kodi log. E filters errors and warnings, R refreshes. F/X scroll and Z/C page. Esc returns. 1 opens TV and power. 5 or E opens video and music plug-ins. Tab there shows all, music or video. 7 plays or pauses, hold it to stop. 9 opens channels via HTTP. Tab switches TV and radio. The strip shows what is on now in local time. Type a channel number or station name and press Enter. In full-screen PVR TV or radio visualization, up/down change stations once per press. Toggle the fanart background in menu 8. Use a trusted network. Keys and text go over plain TCP.")
        } else {
            concat!("Kodi Zero ", env!("CARGO_PKG_VERSION"), ". Standard remote. Tab switches to classic. F/X move up/down, Z/C left/right. In lists and menu 8, Fn+Z/C or Left/Right page up/down. Hold to repeat. Z/C also work outside filters. Filters edit at the end. Keys and text go to Kodi over plain TCP. Use a trusted network. V lowers Kodi volume, B raises it. M toggles mute. Menu 8 opens Kodi log. E filters errors and warnings, R refreshes. F/X scroll and Z/C page. Esc returns. 1 opens TV and power. 5 or E opens video and music plug-ins. Tab there shows all, music or video. 7 plays or pauses, hold it to stop. 9 opens channels via HTTP. Tab switches TV and radio. The strip shows what is on now in local time. Type a channel number or station name and press Enter. In full-screen PVR TV or radio visualization, up/down change stations once per press. Menu 8 also has volume, TV controls and a fanart background switch. 4 or Bksp goes back in Kodi. T opens text entry. Q searches YouTube. Both need Kodi HTTP control. R searches favourites. Type to filter even while loading. Esc goes up. Fn+F/X moves, Enter opens. Y/U adjusts subtitle delay. G finds subtitles. 2 turns on the TV. 3 wakes offline Kodi. W switches Kodi. P manages connections. In full-screen video arrows seek.")
        }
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
        self.config = Config::load(path).unwrap_or_default();
        if self.config.current().is_some() {
            self.connect(cx);
        } else {
            self.setup();
        }
    }

    fn stop(&mut self, cx: &mut Cx) {
        self.art.clear(cx);
        self.logo.clear(cx);
        self.poster.clear(cx);
        self.background.clear(cx);
        self.client.end_wake(cx);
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
            self.art.clear(cx);
            self.logo.clear(cx);
            self.poster.clear(cx);
            self.background.clear(cx);
            self.client.end_wake(cx);
            self.client.stop(cx);
        }
    }

    fn ready(&mut self, w: Watch, cx: &mut Cx) {
        if self.logo.ready(w, cx) {
            // A missing or corrupt icon unlocks the programme thumbnail.
            self.update_art(cx);
            return;
        }
        if self.art.ready(w, cx) || self.poster.ready(w, cx) || self.background.ready(w, cx) {
            return;
        }
        if let Some(k) = self.config.instances.get_mut(self.config.active) {
            if self.client.log.ready(w, &mut k.log_root, cx) {
                return;
            }
        }
        let online = self.client.state.online;
        let was_editing = self.editing();
        self.client.ready(w, cx);
        if !online && self.client.state.online {
            self.learn_mac(cx);
            if matches!(self.panel, Panel::Channels) {
                self.client.load_channels(cx);
            }
            if matches!(self.panel, Panel::Power(_) | Panel::Timer(_)) {
                self.client.capabilities(cx);
            }
        }
        if !online
            && self.client.state.online
            && !self.client.state.favourites.failed
            && matches!(self.panel, Panel::Favourites)
        {
            self.client.load_favourites(cx);
        }
        if self.client.state.tune == state::Tune::Opened {
            self.close_panel(cx);
        } else if was_editing && !self.editing() {
            self.guard(cx);
        } else if self.editing() {
            if let Some(t) = self.typing_guard.take() {
                cx.cancel(t);
            }
        }
        self.update_art(cx);
    }

    fn timer(&mut self, t: Timer, cx: &mut Cx) {
        if self.typing_guard == Some(t) {
            self.typing_guard = None;
        } else {
            self.client
                .timer(t, &self.config, matches!(self.panel, Panel::Channels), cx);
            self.update_art(cx);
            self.art.timer(t, cx);
            self.logo.timer(t, cx);
            self.poster.timer(t, cx);
            self.background.timer(t, cx);
        }
    }

    fn typing(&self) -> bool {
        self.editing() || self.typing_guard.is_some()
    }

    fn can_back(&self) -> bool {
        self.config.current().is_some() && (!matches!(self.panel, Panel::Remote) || self.editing())
    }

    fn back(&mut self, cx: &mut Cx) -> bool {
        if !self.can_back() {
            return true;
        }
        if matches!(self.panel, Panel::Addons) {
            self.browser_back(cx);
        } else {
            self.close_panel(cx);
        }
        self.update_art(cx);
        false
    }

    fn bars(&self) -> Bars {
        if matches!(self.panel, Panel::Remote) && self.client.state.online && !self.typing() {
            // Bars supports slot 4 independently of Esc. Reuse the same
            // commands as the keyboard so Help also lists their shortcuts.
            let play = if self.client.state.playing() {
                Chip::new("pause", "Pause")
            } else {
                Chip::new("play", "Play")
            };
            return Bars::top()
                .chip(4, Chip::new("arrow-left", "Back").runs(Back as u32))
                .chip(5, Chip::new("layout-grid", "Addons").runs(Addons as u32))
                .chip(6, Chip::new("house", "Home").runs(Home as u32))
                .chip(7, play.runs(Play as u32).hold_runs(Stop as u32));
        }
        if matches!(self.panel, Panel::Log) {
            return log::bars();
        }
        if matches!(self.panel, Panel::Power(_) | Panel::Timer(_)) {
            return Bars::top().no_menu().hints([
                ("Esc", "back"),
                ("F X", "move"),
                ("Enter", "select"),
            ]);
        }
        if matches!(self.panel, Panel::Addons) && self.client.state.input.is_none() {
            let bars = Bars::top().no_menu();
            if let Some(list) = self.client.state.browser.visible() {
                return bars.search(&list.search);
            }
            if self.waiting_folder() {
                return bars.search(&self.client.state.browser.filter);
            }
            return bars.hints([("Esc", "back")]);
        }
        if matches!(self.panel, Panel::Channels) {
            Bars::top()
                .no_menu()
                .search(&self.client.state.channels.list.search)
        } else if matches!(self.panel, Panel::Favourites) {
            Bars::top()
                .no_menu()
                .search(&self.client.state.favourites.search)
        } else if matches!(self.panel, Panel::Switch(_)) {
            Bars::top()
                .no_menu()
                .hints([("Esc", "cancel"), ("F X", "move"), ("Enter", "switch")])
        } else if matches!(self.panel, Panel::Edit(_)) {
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
        match self.panel {
            Panel::Log => {
                c.add(
                    Command::action(FILTER_LOG, "Errors and warnings")
                        .keys("e")
                        .keys_only(),
                );
                c.add(
                    Command::action(REFRESH_LOG, "Refresh log")
                        .keys("r")
                        .keys_only(),
                );
                return;
            }
            Panel::Manage(_) => return self.management_commands(c),
            Panel::Addons if self.waiting_folder() && self.typing_guard.is_none() => {}
            Panel::Remote if self.typing_guard.is_none() => {}
            _ => return,
        }
        if self.editing() {
            if self.config.instances.len() > 1 {
                c.add(
                    Command::action(Switch as u32, "Switch Kodi and discard draft")
                        .keys("Ctrl+w")
                        .keys_only(),
                );
            }
            return;
        }
        for &(key, spec, label) in KEYS {
            // Explicit arrow bindings come first: the SDK also treats the
            // bare F/Z/C bindings below as aliases for those same arrows.
            let (spec, label) = if self.config.classic {
                match key {
                    Up => ("r Up", label),
                    Down => ("x Down", label),
                    Left => ("d Left", label),
                    Right => ("g Right", label),
                    Select => ("Enter f", label),
                    Back => ("Bksp z", label),
                    Context => ("k c", label),
                    Browse | SubOff | Download => ("", label),
                    Layout => ("Tab", "Use standard layout"),
                    _ => (spec, label),
                }
            } else {
                (spec, label)
            };
            if key == Channels {
                c.add(Command::toggle(FANART, "Fanart background", self.config.fanart).closes());
            }
            if key == Home {
                c.add(Command::action(LOG, "Kodi log").opens());
            }
            let channel_key = self.client.state.full_channel() && matches!(key, Up | Down);
            let label = if channel_key {
                if key == Up {
                    "Channel up"
                } else {
                    "Channel down"
                }
            } else {
                label
            };
            let mut cmd = Command::action(key as u32, label).keys(spec);
            if key.repeats() && !channel_key {
                cmd = cmd.repeats();
            }
            c.add(match key {
                Text | Power | Settings | Switch | Browse | Download | Addons | Youtube
                | Channels => cmd.opens(),
                Layout | Home | Quieter | Louder | Mute | Play | TvOn | Wake | Earlier | Later => {
                    cmd
                }
                Info | Osd | Context | Subtitle | SubOff | Audio => cmd,
                _ => cmd.keys_only(),
            });
        }
        // Information only, so the row is dimmed and Enter does nothing.
        c.add(
            Command::action(VERSION, concat!("Kodi Zero ", env!("CARGO_PKG_VERSION")))
                .enabled(false),
        );
    }

    fn command(&mut self, id: u32, _: Step, cx: &mut Cx) {
        if matches!(self.panel, Panel::Manage(_)) {
            return self.manage(id, cx);
        }
        if matches!(self.panel, Panel::Log) {
            match id {
                FILTER_LOG => self.client.log.toggle(cx.theme()),
                REFRESH_LOG => self.client.load_log(&self.config, cx),
                _ => {}
            }
            return;
        }
        if (!matches!(self.panel, Panel::Remote) && !self.waiting_folder())
            || self.typing_guard.is_some()
            || (self.editing() && id != Switch as u32)
        {
            return;
        }
        if id == LOG {
            self.panel = Panel::Log;
            self.client.load_log(&self.config, cx);
            self.update_art(cx);
            return;
        }
        if id == FANART {
            let mut next = self.config.clone();
            next.fanart = !next.fanart;
            self.save(next, false, cx);
            self.update_art(cx);
            return;
        }
        let Some(&(key, _, _)) = KEYS.iter().find(|(key, _, _)| *key as u32 == id) else {
            return;
        };
        match key {
            Layout => {
                let mut next = self.config.clone();
                next.classic = !next.classic;
                self.save(next, false, cx);
            }
            Power => self.power_panel(cx),
            TvOn => self.client.event(power::Event::On, cx),
            Wake => self.wake(cx),
            Addons => self.addons(None, cx),
            Youtube => self.youtube(cx),
            Channels => {
                self.panel = Panel::Channels;
                self.client.state.channels.list.open();
                self.client.load_channels(cx);
            }
            Browse => {
                self.panel = Panel::Favourites;
                self.client.state.favourites.open();
                self.client.load_favourites(cx);
            }
            Settings => self.setup(),
            Switch => {
                if self.waiting_folder() && self.config.instances.len() > 1 {
                    self.client.cancel_folder(cx);
                    self.panel = Panel::Remote;
                }
                self.switch(cx)
            }
            Text => self.client.manual_text(),
            _ => self.client.press(key, self.config.step, cx),
        }
        self.update_art(cx);
    }

    fn answer(&mut self, id: u32, answer: Answer, cx: &mut Cx) {
        if matches!(self.panel, Panel::Manage(_)) {
            self.settings_answer(id, answer, cx);
        } else if matches!(self.panel, Panel::Power(_)) {
            self.power_answer(id, answer, cx);
        } else {
            self.browser_answer(id, answer, cx);
        }
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if self.typing_guard.is_some() {
            self.guard(cx);
        } else if matches!(self.panel, Panel::Log) {
            self.client.log.scroll(key, cx.theme());
        } else if matches!(self.panel, Panel::Power(_) | Panel::Timer(_)) {
            self.power_key(key, cx);
        } else if matches!(self.panel, Panel::Addons) {
            self.browser_key(key, cx);
        } else if matches!(self.panel, Panel::Channels) {
            if key == Key::Tab {
                cx.reset_interaction();
                // A tune already sent may finish, but no longer owns this panel.
                self.client.state.tune = state::Tune::Idle;
                self.client.switch_channels(cx);
                self.update_art(cx);
                return;
            }
            if self.client.state.tune == state::Tune::Opening {
                return;
            }
            let list = &mut self.client.state.channels.list;
            if list.channel_key(key) && self.client.state.online && !list.failed {
                let Some(entry) = list.selected() else { return };
                let request = entry.request();
                if self.client.launch(protocol::Call::Tune, request, cx) {
                    self.client.state.tune = state::Tune::Opening;
                }
            }
        } else if matches!(self.panel, Panel::Favourites) {
            let fav = &mut self.client.state.favourites;
            if fav.key(key) {
                let Some(entry) = fav.selected() else { return };
                let request = entry.request();
                if self.client.launch(protocol::Call::Launch, request, cx) {
                    self.close_panel(cx);
                    cx.toast("Opening favourite…");
                }
            }
        } else if !matches!(self.panel, Panel::Remote) {
            self.settings_key(key, cx);
        } else if let Some(input) = &mut self.client.state.input {
            if edit(&mut input.field, key) {
                self.client.submit(cx);
            }
        }
        self.update_art(cx);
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

    struct Probe(Rc<RefCell<Vec<u32>>>, bool);
    impl Page for Probe {
        fn title(&self) -> &str {
            "Keys"
        }
        fn draw(&self, _: &mut Ui) {}
        fn bars(&self) -> Bars {
            let mut remote = Remote::default();
            remote.client.state.online = true;
            remote.bars()
        }
        fn commands(&self, c: &mut Commands) {
            let mut remote = Remote::default();
            remote.config.classic = self.1;
            remote.commands(c);
        }
        fn command(&mut self, id: u32, _: Step, _: &mut Cx) {
            self.0.borrow_mut().push(id);
        }
    }

    #[test]
    fn sdk_bare_and_fn_arrows_and_reserved_keys() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let mut d = Driver::new(Probe(log.clone(), false));
        d.keys("f\nx\nz\nc\nfn+f\nfn+x\nfn+z\nfn+c\nup\ndown\nleft\nright\ntab\n4\n5\n6\n7\n8");
        assert!(d.menu_open());
        let mut expected = [Up, Down, Left, Right].repeat(3);
        expected.extend([Layout, Back, Addons, Home, Play]);
        assert_eq!(
            *log.borrow(),
            expected.into_iter().map(|k| k as u32).collect::<Vec<_>>()
        );
    }

    #[test]
    fn displaced_menu_actions_only_show_shortcuts_in_standard_layout() {
        let mut remote = Remote::default();
        for classic in [false, true] {
            remote.config.classic = classic;
            let mut commands = Commands::new();
            remote.commands(&mut commands);
            for (action, spec) in [(Browse, "r"), (SubOff, "d"), (Download, "g")] {
                let cmd = commands.iter().find(|c| c.id() == action as u32).unwrap();
                assert_eq!(cmd.keys_text(), if classic { "" } else { spec });
            }
        }
    }

    #[test]
    fn classic_arrows_aliases_and_repeat() {
        for (name, action) in [
            ("r", Up),
            ("x", Down),
            ("d", Left),
            ("g", Right),
            ("f", Select),
            ("z", Back),
            ("c", Context),
            ("enter", Select),
            ("backspace", Back),
            ("k", Context),
            ("up", Up),
            ("down", Down),
            ("left", Left),
            ("right", Right),
            ("fn+f", Up),
            ("fn+x", Down),
            ("fn+z", Left),
            ("fn+c", Right),
        ] {
            let log = Rc::new(RefCell::new(Vec::new()));
            let mut d = Driver::new(Probe(log.clone(), true));
            if name.starts_with("fn+") {
                d.keys(name);
            } else {
                d.keys(&format!("down {name}"))
                    .wait(850)
                    .keys(&format!("up {name}"));
            }
            let events = log.borrow();
            assert!(
                !events.is_empty() && events.iter().all(|&id| id == action as u32),
                "{name}: {events:?}"
            );
            assert_eq!(
                events.len() > 1,
                !name.starts_with("fn+") && matches!(action, Up | Down | Left | Right),
                "{name}"
            );
        }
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
            let mut d = Driver::new(Probe(log.clone(), false));
            d.keys(&format!("down {name}"))
                .wait(900)
                .keys(&format!("up {name}"));
            let count = log.borrow().len();
            assert!(
                count >= 1 && log.borrow().iter().all(|&id| id == key as u32),
                "{name}"
            );
            assert_eq!(count > 1, "fxzcjlvbyu".contains(&name), "{name}");
            d.wait(1000);
            assert_eq!(log.borrow().len(), count);
        }
    }

    #[test]
    fn about_and_package_carry_the_crate_version() {
        let version = env!("CARGO_PKG_VERSION");
        let control = include_str!("../DEBIAN/control");
        assert!(control.lines().any(|l| l == format!("Version: {version}")));
        let mut remote = Remote::default();
        for classic in [false, true] {
            remote.config.classic = classic;
            assert!(remote
                .about()
                .starts_with(&format!("Kodi Zero {version}. ")));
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
