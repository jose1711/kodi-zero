mod art;
mod browser;
mod camera;
mod decode;
mod details;
mod explorer;
mod fanart;
mod favourites;
pub use decode::decode_art;
mod client;
mod config;
mod custom;
mod discover;
mod helper;
mod http;
mod intercom;
mod ir;
mod jump;
mod log;
mod logo;
mod palette;
mod power;
mod programme;
mod protocol;
mod recent;
mod redact;
mod screen;
mod settings;
mod state;
mod tracks;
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
const LEARN_LIST: u32 = 1005;

// One definition for the keyboard, SDK Help and menu.
const KEYS: &[(KeyAction, &str, &str)] = &[
    (Up, "r", "Up / big jump forward"),
    (Down, "x", "Down / big jump back"),
    (Left, "d", "Left / seek back"),
    (Right, "g", "Right / seek forward"),
    (Select, "f Enter", "Select / video controls"),
    (Back, "z Bksp", "Back"),
    (Layout, "Tab", "Show key pad"),
    (Quieter, "v", "Volume down"),
    (Louder, "b", "Volume up"),
    (Mute, "m", "Mute or unmute"),
    (Power, "1", "TV and power"),
    (Browse, "0", "Favourites"),
    (SubOff, "", "Subtitles off"),
    (Download, "", "Find subtitles"),
    (Channels, "9", "Channels"),
    (Home, "h", "Kodi home"),
    (Context, "c", "Context menu"),
    (Info, "i", "Info on what plays"),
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
    (Recent, "Shift+h", "Recently opened"),
    (Previous, "k", "Previous channel or item"),
    (Queue, "Shift+q", "Play queue"),
    (Subtitles, "Shift+n", "Choose subtitles"),
    (Tracks, "Shift+a", "Choose audio track"),
    (Jump, "Shift+j", "Go to time"),
    (Camera, "Shift+c", "Camera to TV"),
    (TvScreen, "Shift+s", "TV screen here"),
    (Explorer, "Shift+r", "RPC explorer"),
    (Intercom, "Shift+t", "Speak on the TV"),
    (Fanart, "Shift+f", "Fanart full screen"),
    (TvLouder, "Shift+b", "TV volume up"),
    (TvQuieter, "Shift+v", "TV volume down"),
    (TvMute, "Shift+m", "TV mute (IR)"),
    (TvPower, "Shift+p", "TV on or off (IR)"),
    (TvInput, "Shift+i", "TV input (IR)"),
    (LearnLouder, "Ctrl+b", "Learn TV volume up"),
    (LearnQuieter, "Ctrl+v", "Learn TV volume down"),
    (LearnMute, "Ctrl+m", "Learn TV mute"),
    (LearnPower, "Ctrl+p", "Learn TV power"),
    (LearnInput, "Ctrl+i", "Learn TV input"),
    (TvOff, "", "TV standby"),
    (SleepTimer, "", "Sleep timer"),
    (Weather, "", "Weather"),
    (Library, "", "Update video library"),
    (CodecInfo, "", "Codec info"),
    (DebugInfo, "", "Debug mode"),
];

/// What 4 to 7 do while a modifier is down: places, the item that plays,
/// tools, the TV, and the functions of Zero itself. The user's own commands
/// may replace any of them.
const LAYERS: [(Layer, [(u32, &str); 4]); 5] = [
    (
        Layer::Shift,
        [
            (Browse as u32, "Favs"),
            (Channels as u32, "TV"),
            (Home as u32, "Home"),
            (Weather as u32, "Weather"),
        ],
    ),
    (
        Layer::Fn,
        [
            (Subtitles as u32, "Subs"),
            (Tracks as u32, "Audio"),
            (Jump as u32, "Time"),
            (Queue as u32, "Queue"),
        ],
    ),
    (
        Layer::Ctrl,
        [
            (DebugInfo as u32, "Debug"),
            (CodecInfo as u32, "Codec"),
            (LOG, "Log"),
            (Library as u32, "Update"),
        ],
    ),
    (
        Layer::Alt,
        [
            (TvOn as u32, "TV on"),
            (TvOff as u32, "TV off"),
            (SleepTimer as u32, "Sleep"),
            (Power as u32, "Power"),
        ],
    ),
    (
        Layer::Sym,
        [
            (Intercom as u32, "Speak"),
            (TvScreen as u32, "Screen"),
            (Explorer as u32, "RPC"),
            (Camera as u32, "Camera"),
        ],
    ),
];

/// The TV button of a key, and whether the key learns or sends it.
fn tv(key: KeyAction) -> Option<(ir::Button, bool)> {
    use ir::Button as B;
    Some(match key {
        TvLouder => (B::Up, false),
        TvQuieter => (B::Down, false),
        TvMute => (B::Mute, false),
        TvPower => (B::Power, false),
        TvInput => (B::Input, false),
        LearnLouder => (B::Up, true),
        LearnQuieter => (B::Down, true),
        LearnMute => (B::Mute, true),
        LearnPower => (B::Power, true),
        LearnInput => (B::Input, true),
        _ => return None,
    })
}

/// A menu row in the settings file. Ids may move with the next version.
fn pin_name(id: u32) -> Option<String> {
    Some(match id {
        FANART => "Fanart".into(),
        LOG => "Log".into(),
        LEARN_LIST => "LearnList".into(),
        _ => {
            let &(key, _, _) = KEYS.iter().find(|(key, _, _)| *key as u32 == id)?;
            format!("{key:?}")
        }
    })
}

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
    // Letters type into the list's filter instead of moving.
    filter: bool,
    client: Client,
    art: art::Art<gh0st_app::gfx::Image>,
    background: art::Art<fanart::Background>,
    gallery: fanart::Gallery,
    scene: art::Art<fanart::Scene>,
    logo: art::Art<logo::Logo>,
    poster: art::Art<logo::Mini>,
    ir: ir::Ir,
    camera: camera::Camera,
    screen: screen::Screen,
    explorer: explorer::Explorer,
    intercom: intercom::Intercom,
    history: recent::History,
    custom: custom::Custom,
    /// The sleep timer was opened from TV and power and goes back there.
    timer_in_power: bool,
    discover: discover::Discover,
    typing_guard: Option<Timer>,
    local_test: Option<wake::LocalTest>,
}

impl Remote {
    fn pinnable(&self, c: Command) -> Command {
        let on = self
            .pin_name(c.id())
            .is_some_and(|name| self.config.pins.contains(&name));
        c.pin(on)
    }

    fn pin_name(&self, id: u32) -> Option<String> {
        self.custom.pin_name(id).or_else(|| pin_name(id))
    }

    /// Override storage for the SDK simulator, whose data_dir uses the real HOME.
    pub fn with_file(file: PathBuf) -> Self {
        let mut screen = screen::Screen::default();
        screen.home = Some(file.with_extension("home"));
        Self {
            screen,
            file: Some(file),
            local_test: Some(Default::default()),
            // Never the real devices of the machine that runs the tests.
            ir: ir::Ir::with(Default::default(), Default::default()),
            ..Self::default()
        }
        .with_video_devices(Default::default())
        .with_discovery(0)
    }

    /// The simulator runs inside a test harness rather than the app executable.
    pub fn with_image_helper(mut self, binary: PathBuf) -> Self {
        self.background.helper = Some(binary.clone());
        self.gallery.art.helper = Some(binary.clone());
        self.scene.helper = Some(binary.clone());
        self.logo.helper = Some(binary.clone());
        self.screen.helper = Some(binary.clone());
        self.poster.helper = Some(binary.clone());
        self.art.helper = Some(binary);
        self
    }

    /// Stand in for the receiver and the transmitter in a simulator run.
    pub fn with_ir(mut self, receiver: PathBuf, transmitter: PathBuf) -> Self {
        self.ir = ir::Ir::with(receiver, transmitter);
        self
    }

    /// Stand in for the camera's helper in a simulator run.
    pub fn with_camera(mut self, program: Vec<String>) -> Self {
        self.camera.program = Some(program);
        self
    }

    /// Stand in for the program that owns the microphone.
    pub fn with_intercom(mut self, program: Vec<String>) -> Self {
        self.intercom.program = Some(program);
        self
    }

    /// Stand in for the kernel's list of video devices in a simulator run.
    pub fn with_video_devices(mut self, devices: PathBuf) -> Self {
        self.camera.devices = Some(devices);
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
                self.gallery.clear(cx);
                self.scene.clear(cx);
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
            Panel::Recent if state.online => state
                .recent
                .selected()
                .map_or(&[], |item| std::slice::from_ref(&item.thumbnail)),
            Panel::Favourites => state
                .favourites
                .selected()
                .map_or(&[], |item| std::slice::from_ref(&item.thumbnail)),
            Panel::Details => state.player.as_ref().map_or(&[], |p| &p.art),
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
        let peer =
            if state.online && (!urls.is_empty() || !backgrounds.is_empty() || !logos.is_empty()) {
                self.client.http_peer()
            } else {
                None
            };
        self.logo.want(peer.clone(), logos, cx);
        let channels = matches!(self.panel, Panel::Channels);
        self.poster
            .want(peer.clone(), if channels { urls } else { &[] }, cx);
        if channels
            || (matches!(self.panel, Panel::Remote | Panel::Details)
                && !logos.is_empty()
                && !self.logo.failed())
        {
            self.art.want(None, &[], cx);
        } else {
            self.art.want(peer.clone(), urls, cx);
        }
        self.background.want(peer, backgrounds, cx);
        // Not the picture that already stands there as the cover.
        let logo = !logos.is_empty() && !self.logo.failed();
        let player = state.player.as_ref().filter(|_| state.online);
        let scene = player
            .filter(|_| matches!(self.panel, Panel::Details))
            .and_then(|p| {
                p.fanart
                    .first()
                    .filter(|url| logo || p.art.first() != Some(url))
            });
        let peer = scene.and_then(|_| self.client.http_peer());
        self.scene
            .want(peer, scene.map_or(&[], std::slice::from_ref), cx);
        self.gallery_want(cx);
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
            Panel::Addons | Panel::Edit(_) | Panel::Favourites | Panel::Recent | Panel::Channels
        ) || (matches!(self.panel, Panel::Explorer) && self.explorer.listing())
            || (matches!(self.panel, Panel::Remote) && self.client.state.input.is_some())
    }

    // A list whose letters move until T starts its filter.
    fn listing(&self) -> bool {
        match self.panel {
            Panel::Addons => self.client.state.input.is_none(),
            Panel::Favourites | Panel::Recent | Panel::Channels => true,
            Panel::Explorer => self.explorer.listing(),
            _ => false,
        }
    }

    fn search(&self) -> Option<&Search> {
        let state = &self.client.state;
        match self.panel {
            Panel::Addons if self.waiting_folder() => Some(&state.browser.filter),
            Panel::Addons => state.browser.visible().map(|list| &list.search),
            Panel::Channels => Some(&state.channels.list.search),
            Panel::Favourites => Some(&state.favourites.search),
            Panel::Recent => Some(&state.recent.search),
            Panel::Explorer => Some(&self.explorer.list.search),
            _ => None,
        }
    }

    fn filtering(&self) -> bool {
        self.filter && self.listing() && self.search().is_some()
    }

    fn clear_filter(&mut self) {
        let state = &mut self.client.state;
        match self.panel {
            Panel::Addons => state.browser.clear_filter(),
            Panel::Channels => state.channels.list.clear_filter(),
            Panel::Favourites => state.favourites.clear_filter(),
            Panel::Recent => state.recent.clear_filter(),
            Panel::Explorer => self.explorer.list.clear_filter(),
            _ => {}
        }
    }

    /// Starts or ends the filter. True when the key did only that.
    fn filter_key(&mut self, key: Key, cx: &mut Cx) -> bool {
        if !self.listing() {
            return false;
        }
        let on = self.filtering();
        match key {
            Key::Char('t' | 'T') if !on => self.filter = self.search().is_some(),
            Key::Char('q' | 'Q') if !on && !matches!(self.panel, Panel::Explorer) => {
                cx.reset_interaction();
                self.enqueue(cx);
                return true;
            }
            Key::Enter if on => self.filter = false,
            Key::Char(c) => return !on && !c.is_ascii_digit(),
            _ => return false,
        }
        // The held key must not go on in the other mode.
        cx.reset_interaction();
        true
    }

    fn list_bars(&self, action: &str) -> Bars {
        let bars = Bars::top().no_menu();
        let Some(search) = self.search() else {
            return bars.hints([("Z", "back")]);
        };
        if self.filtering() {
            return bars
                .search(search)
                .hints([("Esc", "clear"), ("Enter", "done")]);
        }
        let mut label: String = search.query().chars().take(13).collect();
        if label.is_empty() {
            label.push_str("filter");
        } else if label.len() < search.query().len() {
            label.push('…');
        }
        bars.hints([("Z", "back"), ("F", action), ("T", &label)])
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
        } else if matches!(self.panel, Panel::Learn | Panel::Buttons(_)) {
            "TV remote"
        } else if matches!(self.panel, Panel::Screen) {
            "TV screen"
        } else if matches!(self.panel, Panel::Fanart) {
            "Fanart"
        } else if matches!(self.panel, Panel::Explorer) {
            "RPC explorer"
        } else if matches!(self.panel, Panel::Intercom) {
            "Intercom"
        } else if matches!(self.panel, Panel::Camera) {
            "Camera to TV"
        } else if matches!(self.panel, Panel::Recent) {
            "Recently opened"
        } else if let (Panel::Pick, Some(picker)) = (&self.panel, &self.client.state.picker) {
            picker.what.title()
        } else if matches!(self.panel, Panel::Details) {
            "Now playing"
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
        concat!("Kodi Zero ", env!("CARGO_PKG_VERSION"), ". R/X move up/down, D/G left/right, F is OK and Z goes back. The same keys work on the remote, in lists and in the log. Menu 8 uses the arrows printed on F/X/Z/C, Enter picks and Esc closes. 4 there finds a row by its name: type, Enter runs it and Esc shows the whole menu again. 6 pins a row, and holding 8 shows only the pinned ones. The camera screen moves with F/X and Enter picks too. Enter and Bksp also work. C opens the context menu. Hold a direction to repeat. In lists D/G page up/down. T starts a filter, Enter keeps it and Esc clears it. Digits filter at once. Tab switches between the cover and the key pad. In full-screen video D/G seek and F opens the controls. In full-screen PVR TV or radio visualization, R/X change stations once per press. V/B change volume, M toggles mute. Both act in Kodi. For the TV itself Shift+B/V/M/P/I send volume up, down, mute, power and input over infrared. Until learned, Shift+B/V go through Kodi over HDMI-CEC. Ctrl with the same letter learns the button from the TV remote. 7 plays or pauses, hold it to stop. Shift, Fn, Ctrl, Alt and Sym put other actions on 4 to 7, as the bottom line shows. Tap Shift, Fn, Ctrl or Sym first, or hold it. Alt has to be held. 0 opens favourites. Shift+H lists what you opened here, K goes back to the previous channel or item. Q in a list adds the item to the play queue, Shift+Q shows it. Shift+N and Shift+A choose subtitles and audio, Shift+J goes to a time. I shows the cast, plot or lyrics of what plays here, and once more Kodi's info on the TV. Shift+S shows Kodi's screen here. The usual keys control it, 1 to 9 enlarge a part and 0 shows all. A there keeps the picture fresh and S saves it. Shift+F shows the fanart of what plays on the whole screen. Shift+T is an intercom: hold F, speak, and the TV plays it and then goes back to what it played. Shift+R lists the JSON-RPC methods of Kodi and runs them. Shift+C shows the camera on the TV, with sound or a shorter delay if you switch them on first, until S or until you leave the app. 5 or E opens video and music plug-ins. Tab there shows all, music or video. Q searches YouTube. Both need Kodi HTTP control. 9 opens channels via HTTP. Tab switches TV and radio. The strip shows what is on now in local time. Type a channel number and press F. T sends text to Kodi. N picks the next subtitle, Y/U adjust its delay. Menu 8 has subtitle search, subtitles off, the Kodi log and the fanart background. 1 opens TV and power. 2 turns on the TV. 3 wakes offline Kodi. W switches Kodi. P manages connections. Adding one lists every Kodi that announces itself on this network. Use a trusted network. Keys and text go over plain TCP.")
    }

    fn status(&self) -> Option<(&str, Tone)> {
        Some(
            if self.camera_live() == Some(true) || self.intercom.speaking() {
                ("On air", Tone::Critical)
            } else if self.client.state.online {
                ("Online", Tone::Ok)
            } else if self.client.connecting() {
                ("Linking", Tone::Info)
            } else {
                ("Offline", Tone::Warning)
            },
        )
    }

    fn start(&mut self, cx: &mut Cx) {
        let path = self
            .file
            .get_or_insert_with(|| cx.data_dir().join("settings.json"));
        self.config = Config::load(path).unwrap_or_default();
        self.history = recent::History::load(path);
        self.camera.look();
        self.load_custom(cx);
        if self.config.current().is_some() {
            self.connect(cx);
        } else {
            self.setup(cx);
        }
    }

    fn stop(&mut self, cx: &mut Cx) {
        self.camera_off(cx);
        self.intercom_off(cx);
        self.art.clear(cx);
        self.logo.clear(cx);
        self.poster.clear(cx);
        self.background.clear(cx);
        self.gallery.clear(cx);
        self.scene.clear(cx);
        self.client.end_wake(cx);
        self.screen.stop(cx);
        self.explorer.stop(cx);
        self.client.stop(cx);
        self.ir.stop(cx);
        self.discover.stop(cx);
    }

    fn front(&mut self, front: bool, cx: &mut Cx) {
        if front {
            if self.typing_guard.is_some() {
                self.guard(cx);
            }
            self.camera.look();
            self.load_custom(cx);
            self.connect(cx);
            if matches!(self.panel, Panel::Found) {
                self.find_again(cx);
            }
        } else {
            if let Some(t) = self.typing_guard {
                cx.cancel(t);
            }
            if matches!(self.panel, Panel::Learn | Panel::Camera | Panel::Intercom) {
                self.close_panel(cx);
            }
            self.art.clear(cx);
            self.logo.clear(cx);
            self.poster.clear(cx);
            self.background.clear(cx);
            self.gallery.clear(cx);
            self.scene.clear(cx);
            self.client.end_wake(cx);
            self.screen.stop(cx);
            self.explorer.stop(cx);
            self.client.stop(cx);
            self.discover.stop(cx);
        }
    }

    fn ready(&mut self, w: Watch, cx: &mut Cx) {
        if self.ir_ready(w, cx)
            || self.camera_ready(w, cx)
            || self.intercom_ready(w, cx)
            || self.discover.ready(w, cx)
            || self.screen_ready(w, cx)
            || self.explorer_ready(w, cx)
        {
            return;
        }
        if self.logo.ready(w, cx) {
            // A missing or corrupt icon unlocks the programme thumbnail.
            self.update_art(cx);
            return;
        }
        if self.art.ready(w, cx)
            || self.poster.ready(w, cx)
            || self.background.ready(w, cx)
            || self.gallery.art.ready(w, cx)
            || self.scene.ready(w, cx)
        {
            return;
        }
        if let Some(k) = self.config.instances.get_mut(self.config.active) {
            if self.client.log.ready(w, &mut k.log_home, cx) {
                return;
            }
        }
        let online = self.client.state.online;
        let was_editing = self.editing();
        self.client.ready(w, cx);
        if std::mem::take(&mut self.client.state.refused) {
            self.history.undo();
            self.camera_refused(cx);
            self.intercom_refused();
        }
        if online && !self.client.state.online {
            // Nothing comes by itself now, so the display may go dark.
            self.screen_auto(false, cx);
        }
        if !online && self.client.state.online {
            self.learn_mac(cx);
            if matches!(self.panel, Panel::Screen) {
                self.screen_take(cx);
            }
            if matches!(self.panel, Panel::Explorer) {
                self.explorer_load(cx);
            }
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
        // Kodi asks for text, which is typed on the remote.
        let asks = matches!(self.panel, Panel::Screen) && self.client.state.input.is_some();
        if asks || self.client.state.tune == state::Tune::Opened {
            self.close_panel(cx);
        } else if was_editing && !self.editing() {
            self.guard(cx);
        } else if self.editing() {
            if let Some(t) = self.typing_guard.take() {
                cx.cancel(t);
            }
        }
        self.follow_details(cx);
        self.intercom_check(cx);
        self.update_art(cx);
    }

    fn timer(&mut self, t: Timer, cx: &mut Cx) {
        if self.typing_guard == Some(t) {
            self.typing_guard = None;
        } else if !self.discover.timer(t, cx) && !self.screen_timer(t, cx) {
            self.client
                .timer(t, &self.config, matches!(self.panel, Panel::Channels), cx);
            self.camera_check(cx);
            self.intercom_check(cx);
            self.update_art(cx);
            self.art.timer(t, cx);
            self.logo.timer(t, cx);
            self.poster.timer(t, cx);
            self.background.timer(t, cx);
            self.gallery.art.timer(t, cx);
            self.scene.timer(t, cx);
        }
    }

    fn typing(&self) -> bool {
        // The camera screen reads the arrows printed on F and X itself.
        self.typing_guard.is_some()
            || self.camera_asks()
            || (self.editing() && (!self.listing() || self.filtering()))
    }

    fn digits_type(&self) -> bool {
        self.listing() || matches!(self.panel, Panel::Screen | Panel::Fanart)
    }

    fn raw_keys(&self) -> bool {
        matches!(self.panel, Panel::Intercom)
    }

    fn raw(&mut self, key: &gh0st_app::RawKey, cx: &mut Cx) {
        self.intercom_key(key, cx);
        self.update_art(cx);
    }

    /// Help came over the page, so the end of the key will not come.
    fn covered(&mut self, cx: &mut Cx) {
        self.intercom_back(cx);
    }

    fn can_back(&self) -> bool {
        // Without any Kodi the form goes back to the list of found ones.
        matches!(self.panel, Panel::Edit(_))
            || (self.config.current().is_some()
                && (!matches!(self.panel, Panel::Remote) || self.editing()))
    }

    fn back(&mut self, cx: &mut Cx) -> bool {
        if !self.can_back() {
            return true;
        }
        if self.filtering() {
            self.filter = false;
            self.clear_filter();
            cx.reset_interaction();
        } else if matches!(self.panel, Panel::Addons) {
            self.browser_back(cx);
        } else if !self.details_back() && !self.explorer_back(cx) && !self.intercom_back(cx) {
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
            let mut bars = Bars::top();
            for (layer, chips) in LAYERS {
                for (key, (id, word)) in (4..).zip(chips) {
                    bars = bars.layer_chip(layer, key, Chip::new("", word).runs(id));
                }
            }
            return self
                .custom_chips(bars)
                .chip(4, Chip::new("arrow-left", "Back").runs(Back as u32))
                .chip(5, Chip::new("layout-grid", "Addons").runs(Addons as u32))
                .chip(6, Chip::new("house", "Home").runs(Home as u32))
                .chip(7, play.runs(Play as u32).hold_runs(Stop as u32));
        }
        if matches!(self.panel, Panel::Log) {
            return log::bars();
        }
        if matches!(self.panel, Panel::Details) {
            return self.details_bars();
        }
        if matches!(self.panel, Panel::Screen) {
            return self.screen_bars();
        }
        if matches!(self.panel, Panel::Fanart) {
            return self.gallery_bars();
        }
        if matches!(self.panel, Panel::Explorer) && !self.explorer.listing() {
            return self.explorer_bars();
        }
        if matches!(self.panel, Panel::Intercom) {
            return self.intercom_bars();
        }
        if matches!(self.panel, Panel::Learn) {
            return Bars::top().no_menu().hints([("Z", "cancel")]);
        }
        if self.camera_asks() {
            return Bars::top().no_menu().hints([
                ("Z", "back"),
                ("F X", "move"),
                ("Enter", "select"),
            ]);
        }
        if matches!(self.panel, Panel::Camera) {
            return Bars::top().no_menu().hints([("S", "turn off")]);
        }
        if matches!(
            self.panel,
            Panel::Power(_) | Panel::Timer(_) | Panel::Buttons(_) | Panel::Pick
        ) {
            return Bars::top()
                .no_menu()
                .hints([("Z", "back"), ("R X", "move"), ("F", "select")]);
        }
        if matches!(self.panel, Panel::Addons) && self.client.state.input.is_none() {
            return self.list_bars("open");
        }
        if matches!(self.panel, Panel::Channels) {
            self.list_bars("play")
        } else if matches!(
            self.panel,
            Panel::Favourites | Panel::Recent | Panel::Explorer
        ) {
            self.list_bars("open")
        } else if matches!(self.panel, Panel::Switch(_)) {
            Bars::top()
                .no_menu()
                .hints([("Z", "cancel"), ("R X", "move"), ("F", "switch")])
        } else if matches!(self.panel, Panel::Edit(_)) {
            if self.config.current().is_some() {
                Bars::top().hints([("Esc", "cancel"), ("Tab", "next"), ("Enter", "save")])
            } else {
                Bars::top().hints([("Esc", "back"), ("Tab", "next"), ("Enter", "connect")])
            }
        } else if matches!(self.panel, Panel::Found) {
            if self.can_back() {
                Bars::top()
                    .no_menu()
                    .hints([("Z", "back"), ("R X", "move"), ("F", "select")])
            } else {
                Bars::top()
                    .no_menu()
                    .hints([("R X", "move"), ("F", "select")])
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
                        .keys("f Enter")
                        .keys_only(),
                );
                return;
            }
            Panel::Manage(_) => return self.management_commands(c),
            Panel::Details | Panel::Screen | Panel::Fanart => {
                let keys = match self.panel {
                    Panel::Details => &details::KEYS[..],
                    Panel::Fanart => &fanart::KEYS,
                    _ => &screen::KEYS,
                };
                for &(key, spec, label) in KEYS {
                    if keys.contains(&key) {
                        let cmd = Command::action(key as u32, label).keys(spec).keys_only();
                        c.add(if key.repeats() { cmd.repeats() } else { cmd });
                    }
                }
                return;
            }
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
            // The pad changes the picture only. Every key stays the same.
            let label = if key == Layout && self.config.classic {
                "Show cover"
            } else {
                label
            };
            if key == Channels {
                c.add(self.pinnable(
                    Command::toggle(FANART, "Fanart background", self.config.fanart).closes(),
                ));
            }
            if key == Home {
                c.add(self.pinnable(Command::action(LOG, "Kodi log").opens()));
            }
            if key == TvLouder {
                c.add(self.pinnable(Command::action(LEARN_LIST, "Learn TV buttons").opens()));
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
            let cmd = self.pinnable(cmd);
            c.add(match key {
                // The key stays and says why.
                Camera if self.camera.absent => cmd.keys_only(),
                Text | Power | Settings | Switch | Browse | Download | Addons | Youtube
                | Channels | Recent | Queue | Subtitles | Tracks | Jump | Camera | TvScreen
                | Explorer | Intercom | Fanart | SleepTimer => cmd.opens(),
                Layout | Home | Quieter | Louder | Mute | Play | TvOn | Wake | Earlier | Later
                | TvLouder | TvQuieter | TvMute | TvPower | TvInput | Previous | TvOff
                | Weather | Library | CodecInfo | DebugInfo => cmd,
                Info | Osd | Context | Subtitle | SubOff | Audio => cmd,
                _ => cmd.keys_only(),
            });
        }
        // Information only, so the row is dimmed and Enter does nothing.
        c.add(
            Command::action(VERSION, concat!("Kodi Zero ", env!("CARGO_PKG_VERSION")))
                .enabled(false),
        );
        self.custom_commands(c);
    }

    fn pin(&mut self, id: u32, on: bool, cx: &mut Cx) {
        let Some(name) = self.pin_name(id) else {
            return;
        };
        let mut next = self.config.clone();
        // A renamed row leaves a pin that no key could remove.
        next.pins.retain(|p| *p != name && self.custom.knows(p));
        if on {
            next.pins.push(name);
        }
        // Nothing else changes, so the menu stays as it is.
        if self.file.as_ref().is_some_and(|p| next.save(p).is_ok()) {
            self.config = next;
        } else {
            cx.toast_tone(Tone::Critical, "Could not save settings");
        }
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
        if matches!(self.panel, Panel::Details) {
            if let Some(key) = details::KEYS.into_iter().find(|key| *key as u32 == id) {
                if key == Fanart {
                    return self.gallery(cx);
                }
                // Kodi's own window needs the remote.
                if key == Info {
                    self.close_panel(cx);
                }
                self.client.press(key, self.config.step, cx);
                self.update_art(cx);
            }
            return;
        }
        if matches!(self.panel, Panel::Screen) {
            if let Some(key) = screen::KEYS.into_iter().find(|key| *key as u32 == id) {
                self.client.press(key, self.config.step, cx);
                self.screen_soon(cx);
            }
            return;
        }
        if matches!(self.panel, Panel::Fanart) {
            if let Some(key) = fanart::KEYS.into_iter().find(|key| *key as u32 == id) {
                self.client.press(key, self.config.step, cx);
            }
            return;
        }
        if (!matches!(self.panel, Panel::Remote) && !self.waiting_folder())
            || self.typing_guard.is_some()
            || (self.editing() && id != Switch as u32)
        {
            return;
        }
        if self.custom_chip(id, cx) || self.run_custom(id, cx) {
            return;
        }
        if id == LOG {
            self.panel = Panel::Log;
            self.client.load_log(&self.config, cx);
            self.update_art(cx);
            return;
        }
        if id == LEARN_LIST {
            cx.reset_interaction();
            self.panel = Panel::Buttons(List::new());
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
        self.filter = false;
        if let Some((button, learn)) = tv(key) {
            return if learn {
                self.learn(button, cx)
            } else {
                self.send_button(button, cx)
            };
        }
        match key {
            Recent => self.recent(cx),
            Previous => self.previous(cx),
            Queue => self.pick(tracks::What::Queue, cx),
            Subtitles => self.pick(tracks::What::Subtitles, cx),
            Tracks => self.pick(tracks::What::Audio, cx),
            Jump => self.jump(cx),
            Info if self.details(cx) => {}
            Camera => self.camera(cx),
            TvScreen => self.screen(cx),
            Explorer => self.explorer(cx),
            Intercom => self.intercom(cx),
            Fanart => self.gallery(cx),
            Layout => {
                let mut next = self.config.clone();
                next.classic = !next.classic;
                self.save(next, false, cx);
            }
            Power => self.power_panel(cx),
            TvOn => self.client.event(power::Event::On, cx),
            TvOff => self.client.event(power::Event::Off, cx),
            SleepTimer => self.timer_panel(cx),
            DebugInfo => self.client.debug(cx),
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
            Settings => self.setup(cx),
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
        if self.explorer_answer(id, &answer, cx) {
        } else if matches!(self.panel, Panel::Manage(_)) {
            self.settings_answer(id, answer, cx);
        } else if matches!(self.panel, Panel::Power(_)) {
            self.power_answer(id, answer, cx);
        } else if id == custom::CONFIRM {
            self.custom_answer(answer, cx);
        } else if id == jump::JUMP {
            self.jump_answer(answer, cx);
        } else {
            self.browser_answer(id, answer, cx);
        }
    }

    fn key(&mut self, key: Key, cx: &mut Cx) {
        if self.typing_guard.is_some() {
            self.guard(cx);
        } else if self.filter_key(key, cx) {
        } else if matches!(self.panel, Panel::Log) {
            self.client.log.scroll(key, cx.theme());
        } else if matches!(self.panel, Panel::Power(_) | Panel::Timer(_)) {
            self.power_key(key, cx);
        } else if matches!(self.panel, Panel::Buttons(_)) {
            self.buttons_key(key, cx);
        } else if matches!(self.panel, Panel::Camera) {
            self.camera_key(key, cx);
        } else if matches!(self.panel, Panel::Pick) {
            self.pick_key(key, cx);
        } else if matches!(self.panel, Panel::Details) {
            self.details_key(key, cx);
        } else if matches!(self.panel, Panel::Screen) {
            self.screen_key(key, cx);
        } else if matches!(self.panel, Panel::Fanart) {
            self.gallery_key(key, cx);
        } else if matches!(self.panel, Panel::Explorer) {
            self.explorer_key(key, cx);
        } else if matches!(self.panel, Panel::Recent) {
            let list = &mut self.client.state.recent;
            if list.key(key) {
                if let Some(entry) = list.selected().cloned() {
                    self.reopen(&entry, cx);
                }
            }
        } else if matches!(self.panel, Panel::Addons) {
            self.browser_key(key, cx);
        } else if matches!(self.panel, Panel::Channels) {
            if key == Key::Tab {
                cx.reset_interaction();
                self.filter = false;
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
                let Some(entry) = list.selected().cloned() else {
                    return;
                };
                let request = entry.request();
                if self.client.launch(protocol::Call::Tune, request, cx) {
                    self.remember(&entry);
                    self.client.state.tune = state::Tune::Opening;
                }
            }
        } else if matches!(self.panel, Panel::Favourites) {
            let fav = &mut self.client.state.favourites;
            if fav.key(key) {
                let Some(entry) = fav.selected().cloned() else {
                    return;
                };
                let request = entry.request();
                if self.client.launch(protocol::Call::Launch, request, cx) {
                    self.remember(&entry);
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
    fn letters_mean_the_same_with_the_cover_and_with_the_pad() {
        for classic in [false, true] {
            let log = Rc::new(RefCell::new(Vec::new()));
            let mut d = Driver::new(Probe(log.clone(), classic));
            d.keys("r\nx\nd\ng\nf\nz\nc\nfn+f\nfn+x\nfn+z\nfn+c\nup\ndown\nleft\nright");
            d.keys("enter\nbackspace\nk\ntab\n0\n9\n4\n5\n6\n7\n8");
            assert!(d.menu_open());
            let mut expected = vec![Up, Down, Left, Right, Select, Back, Context];
            expected.extend([Up, Down, Left, Right].repeat(2));
            expected.extend([Select, Back, Previous, Layout, Browse, Channels]);
            expected.extend([Back, Addons, Home, Play]);
            assert_eq!(
                *log.borrow(),
                expected.into_iter().map(|k| k as u32).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn no_key_has_two_actions() {
        let mut seen = std::collections::HashSet::new();
        for key in KEYS.iter().flat_map(|k| k.1.split(' ')) {
            assert!(key.is_empty() || seen.insert(key), "{key}");
        }
        // The chips and the menu own these.
        assert!(["4", "5", "6", "7", "8"].iter().all(|k| !seen.contains(k)));
    }

    #[test]
    fn sdk_only_repeats_movement_volume_and_seek() {
        for &(key, spec, _) in KEYS {
            for name in spec
                .split(' ')
                .filter(|s| !s.is_empty() && !s.contains('+'))
            {
                let name = match name {
                    "Bksp" => "backspace".into(),
                    _ => name.to_ascii_lowercase(),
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
                assert_eq!(count > 1, "rxdgjlvbyu".contains(&name), "{name}");
                d.wait(1000);
                assert_eq!(log.borrow().len(), count);
            }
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
