use crate::{
    config::{Config, Instance, DEFAULT_PORT, HTTP_PORT, LIMIT},
    discover::Found,
    edit, Remote,
};
use gh0st_app::prelude::*;

const ADD: u32 = 100;
const STEP: u32 = 101;
const DELETE: u32 = 102;

#[derive(Default)]
pub enum Panel {
    #[default]
    Remote,
    Favourites,
    Recent,
    Channels,
    Pick,
    Details,
    Screen,
    Explorer,
    Intercom,
    Fanart,
    Log,
    Learn,
    Camera,
    Buttons(List),
    Addons,
    Power(List),
    Timer(List),
    Switch(List),
    Manage(List),
    Found,
    Edit(Box<Editor>),
}

fn list(cfg: &Config, index: usize) -> List {
    let mut list = List::new();
    list.set_len(cfg.instances.len());
    list.select(index);
    list
}

pub const USER: usize = 4;
pub const PASSWORD: usize = 5;
pub const MAC: usize = 6;

pub struct Editor {
    pub fields: [TextField; 7],
    pub focus: usize,
    pub index: usize,
    // The first form has no room for the name and HTTP port of a found Kodi.
    found: Option<Instance>,
}

impl Editor {
    fn open(cfg: &Config, index: usize) -> Panel {
        let mut fields = std::array::from_fn(|i| {
            if i == PASSWORD {
                TextField::masked()
            } else {
                TextField::new()
            }
        });
        let item = cfg.instances.get(index);
        fields[1].set(&item.map_or(DEFAULT_PORT, |k| k.port).to_string());
        fields[3].set(&item.map_or(HTTP_PORT, |k| k.http_port).to_string());
        if let Some(k) = item {
            fields[0].set(&k.host);
            fields[2].set(&k.name);
            fields[USER].set(&k.user);
            fields[PASSWORD].set(&k.password);
            if let Some(mac) = k.mac {
                fields[MAC].set(&mac.text());
            }
        } else if cfg.instances.is_empty() {
            fields[2].set(&cfg.step.to_string());
        }
        Panel::Edit(Box::new(Self {
            fields,
            focus: 0,
            index,
            found: None,
        }))
    }

    /// The form of a new Kodi, filled in if it was found on the network.
    pub fn add(cfg: &Config, found: Option<Found>, http: u16) -> Panel {
        let mut panel = Self::open(cfg, cfg.instances.len());
        if let (Panel::Edit(form), Some(f)) = (&mut panel, found) {
            let (host, port) = (f.ip.to_string(), f.port.to_string());
            form.fields[0].set(&host);
            form.fields[1].set(&port);
            form.fields[3].set(&http.to_string());
            if !cfg.instances.is_empty() {
                form.fields[2].set(&f.name);
            }
            form.found = Instance::parse(&host, &port, &f.name).ok().map(|mut k| {
                k.http_port = http;
                k
            });
        }
        panel
    }

    fn candidate(&self, cfg: &Config) -> Result<Config, (usize, &'static str)> {
        let [host, port, last, http, user, password, mac] = &self.fields;
        if cfg.instances.is_empty() {
            let mut next = Config::parse(host.text(), port.text(), last.text())?;
            next.classic = cfg.classic;
            next.fanart = cfg.fanart;
            let item = &mut next.instances[0];
            // Another host typed over the found one is another Kodi.
            if let Some(found) = self.found.as_ref().filter(|f| f.host == item.host) {
                item.name.clone_from(&found.name);
                item.http_port = found.http_port;
            }
            return Ok(next);
        }
        let mut item = Instance::parse(host.text(), port.text(), last.text())?;
        item.http_port = if http.text().is_empty() {
            HTTP_PORT
        } else {
            http.text()
                .parse()
                .ok()
                .filter(|&p| p > 0)
                .ok_or((3, "HTTP port must be 1 to 65535"))?
        };
        item.login(user.text(), password.text())
            .map_err(|(name, msg)| (if name { USER } else { PASSWORD }, msg))?;
        if !mac.text().trim().is_empty() {
            item.mac = Some(
                crate::wake::Mac::parse(mac.text())
                    .ok_or((MAC, "Use 12 hexadecimal digits for MAC"))?,
            );
        }
        let mut next = cfg.clone();
        if let Some(old) = next.instances.get_mut(self.index) {
            if old.host != item.host && old.mac == item.mac {
                item.mac = None;
            }
            // Another host must not get a password that was typed for this one,
            // not even under a new name.
            if old.host != item.host && old.password == item.password {
                item.password.clear();
                if old.user == item.user {
                    item.user.clear();
                }
            }
            if old.host == item.host && old.http_port == item.http_port && old.port == item.port {
                item.log_home = old.log_home.take();
            }
            item.ir = std::mem::take(&mut old.ir);
            *old = item;
        } else {
            next.instances.push(item);
        }
        Ok(next)
    }
}

fn step_dialog(value: &str) -> Dialog {
    Dialog::text("Seek step in seconds", "1 to 600")
        .value(value)
        .yes("save")
}

impl Remote {
    pub(crate) fn setup(&mut self, cx: &mut Cx) {
        if self.config.current().is_none() {
            self.find(cx);
        } else {
            self.panel = Panel::Manage(list(&self.config, self.config.active));
        }
    }

    // Only commit a new target after the complete file has been saved. Even
    // two profiles sharing a network address must never share a draft/session.
    pub(crate) fn save(&mut self, next: Config, switched: bool, cx: &mut Cx) -> bool {
        if !self.file.as_ref().is_some_and(|p| next.save(p).is_ok()) {
            cx.toast_tone(Tone::Critical, "Could not save settings");
            return false;
        }
        fn endpoint(k: &Instance) -> (&str, u16) {
            (&k.host, k.port)
        }
        fn web(k: &Instance) -> (u16, &str, &str) {
            (k.http_port, &k.user, &k.password)
        }
        let reconnect =
            switched || self.config.current().map(endpoint) != next.current().map(endpoint);
        if reconnect || self.config.current().map(web) != next.current().map(web) {
            self.art.clear(cx);
            self.logo.clear(cx);
            self.poster.clear(cx);
            self.background.clear(cx);
            self.gallery.clear(cx);
            self.scene.clear(cx);
            if let Some(k) = next.current() {
                self.client.http_changed(k, cx);
            }
        }
        self.config = next;
        self.history.keep(&self.config.instances);
        cx.reset_interaction();
        if reconnect {
            self.client.change_target(&self.config, cx);
        }
        true
    }

    fn select(&mut self, index: usize, cx: &mut Cx) {
        if index != self.config.active {
            let mut next = self.config.clone();
            next.active = index;
            if !self.save(next, true, cx) {
                return;
            }
        } else {
            cx.reset_interaction();
        }
        self.panel = Panel::Remote;
    }

    pub(crate) fn switch(&mut self, cx: &mut Cx) {
        match self.config.instances.len() {
            0 | 1 => cx.toast("Press P, then Add to set up another Kodi"),
            2 => self.select(1 - self.config.active, cx),
            _ => self.panel = Panel::Switch(list(&self.config, self.config.active)),
        }
    }

    pub(crate) fn management_commands(&self, c: &mut Commands) {
        c.add(
            Command::action(ADD, "Add Kodi")
                .keys("a")
                .opens()
                .chip(5, "plus", "Add")
                .enabled(self.config.instances.len() < LIMIT),
        );
        c.add(
            Command::action(STEP, "Seek step")
                .keys("s")
                .opens()
                .chip(6, "timer", "Step"),
        );
        c.add(
            Command::action(DELETE, "Delete Kodi")
                .opens()
                .chip(7, "trash-2", "Delete"),
        );
    }

    pub(crate) fn manage(&mut self, id: u32, cx: &mut Cx) {
        let Panel::Manage(list) = &self.panel else {
            return;
        };
        match id {
            ADD if self.config.instances.len() < LIMIT => self.find(cx),
            STEP => cx.ask(STEP, step_dialog(&self.config.step.to_string())),
            DELETE => {
                let item = &self.config.instances[list.selected()];
                cx.ask(
                    DELETE,
                    Dialog::confirm("Delete this Kodi?", item.label())
                        .danger()
                        .yes("delete"),
                );
            }
            _ => {}
        }
    }

    pub(crate) fn settings_answer(&mut self, id: u32, answer: Answer, cx: &mut Cx) {
        let (Panel::Manage(list), Answer::Yes(value)) = (&self.panel, answer) else {
            return;
        };
        let mut next = self.config.clone();
        match id {
            DELETE => {
                let index = list.selected();
                next.remove(index);
                if self.save(next, index == self.config.active, cx) {
                    self.setup(cx);
                }
            }
            STEP => match Config::parse_step(&value) {
                Ok(step) => {
                    next.step = step;
                    if !self.save(next, false, cx) {
                        cx.ask(STEP, step_dialog(&value).error("Could not save settings"));
                    }
                }
                Err(msg) => cx.ask(STEP, step_dialog(&value).error(msg)),
            },
            _ => {}
        }
    }

    pub(crate) fn settings_key(&mut self, key: Key, cx: &mut Cx) {
        match &mut self.panel {
            Panel::Found => self.found_key(key, cx),
            Panel::Manage(rows) => {
                if let Some(i) = crate::list_key(rows, key) {
                    cx.reset_interaction();
                    self.panel = Editor::open(&self.config, i);
                }
            }
            Panel::Switch(rows) => {
                if let Some(i) = crate::list_key(rows, key) {
                    self.select(i, cx);
                }
            }
            Panel::Edit(form) => {
                if key == Key::Tab {
                    form.focus = (form.focus + 1)
                        % if self.config.current().is_none() {
                            3
                        } else {
                            form.fields.len()
                        };
                } else if edit(&mut form.fields[form.focus], key) {
                    let index = form.index;
                    let first = self.config.instances.is_empty();
                    match form.candidate(&self.config) {
                        Ok(next) => {
                            let dropped = self.config.instances.get(index).is_some_and(|old| {
                                let new = &next.instances[index];
                                let lost = |old: &str, new: &str| !old.is_empty() && new.is_empty();
                                old.host != new.host
                                    && (lost(&old.password, &new.password)
                                        || lost(&old.user, &new.user))
                            });
                            if self.save(next, false, cx) {
                                if dropped {
                                    cx.toast("New host. Enter its HTTP login again");
                                }
                                self.panel = if first {
                                    Panel::Remote
                                } else {
                                    Panel::Manage(list(&self.config, index))
                                };
                            }
                        }
                        Err((n, msg)) => {
                            form.focus = n;
                            cx.toast_tone(Tone::Warning, msg);
                        }
                    }
                }
            }
            Panel::Power(_)
            | Panel::Timer(_)
            | Panel::Remote
            | Panel::Log
            | Panel::Learn
            | Panel::Camera
            | Panel::Buttons(_)
            | Panel::Recent
            | Panel::Pick
            | Panel::Details
            | Panel::Screen
            | Panel::Explorer
            | Panel::Intercom
            | Panel::Fanart
            | Panel::Channels
            | Panel::Favourites
            | Panel::Addons => {}
        }
    }

    pub(crate) fn close_panel(&mut self, cx: &mut Cx) {
        cx.reset_interaction();
        self.filter = false;
        self.panel = match &self.panel {
            Panel::Timer(_) if self.timer_in_power => {
                let mut list = List::new();
                list.set_len(4);
                list.select(3);
                Panel::Power(list)
            }
            Panel::Edit(form) if form.index >= self.config.instances.len() => {
                return self.find_again(cx);
            }
            Panel::Edit(form) => Panel::Manage(list(&self.config, form.index)),
            Panel::Found => {
                self.discover.stop(cx);
                Panel::Manage(list(&self.config, self.config.active))
            }
            Panel::Log => {
                self.client.log.close(cx);
                Panel::Remote
            }
            Panel::Learn => {
                self.ir.stop(cx);
                self.ir.listed.take().map_or(Panel::Remote, |row| {
                    let mut list = List::new();
                    list.set_len(row + 1);
                    list.select(row);
                    Panel::Buttons(list)
                })
            }
            Panel::Camera => {
                self.camera_off(cx);
                Panel::Remote
            }
            Panel::Intercom => {
                self.intercom_off(cx);
                Panel::Remote
            }
            Panel::Explorer => {
                self.explorer.stop(cx);
                Panel::Remote
            }
            Panel::Screen => {
                self.screen.close(cx);
                Panel::Remote
            }
            // It was opened from the details or from the remote.
            Panel::Fanart if self.client.state.details.is_some() => {
                self.panel = Panel::Details;
                return self.follow_details(cx);
            }
            Panel::Details => {
                self.client.state.details = None;
                Panel::Remote
            }
            Panel::Pick => {
                self.client.state.picker = None;
                Panel::Remote
            }
            Panel::Channels => {
                self.client.state.tune = crate::state::Tune::Idle;
                Panel::Remote
            }
            Panel::Remote => {
                self.client.state.input = None;
                Panel::Remote
            }
            _ => Panel::Remote,
        }
    }
}
