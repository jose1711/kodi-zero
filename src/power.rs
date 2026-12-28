use crate::{
    protocol::rpc,
    settings::Panel,
    state::{Media, Playback},
    Remote,
};
use gh0st_app::prelude::*;
use serde_json::{json, Value};
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

const CONFIRM: u32 = 300;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum System {
    Suspend,
    Shutdown,
    Reboot,
}
impl System {
    fn detail(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Suspend => ("cansuspend", "Suspend Kodi", "System.Suspend"),
            Self::Shutdown => ("canshutdown", "Shut down Kodi", "System.Shutdown"),
            Self::Reboot => ("canreboot", "Reboot Kodi", "System.Reboot"),
        }
    }
    pub fn allowed(v: &Value) -> Vec<Self> {
        [Self::Suspend, Self::Shutdown, Self::Reboot]
            .into_iter()
            .filter(|s| v[s.detail().0] == true)
            .collect()
    }
    pub fn request(self) -> Value {
        rpc(self.detail().2, json!({}))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    On,
    Off,
    Toggle,
    Minutes15,
    Minutes30,
    Minutes60,
    Minutes90,
    // Seconds until both alarms.
    Ending(u32),
    Cancel,
    // The command itself waits in the state.
    Builtin,
}

const TIMERS: [(Event, &str); 6] = [
    (Event::Minutes15, "15 minutes"),
    (Event::Minutes30, "30 minutes"),
    (Event::Minutes60, "60 minutes"),
    (Event::Minutes90, "90 minutes"),
    (Event::Ending(0), "When this ends"),
    (Event::Cancel, "Cancel timer"),
];

// Kodi executes one builtin per alarm. Reusing the two names replaces
// both halves of a previous timer. Only literals, numbers and what the user
// wrote into the file of custom commands reach UDP.
impl Event {
    fn commands(self) -> Vec<String> {
        let alarms = |time: String| {
            [("kzstop", "PlayerControl(Stop)"), ("kztv", "CECStandby")]
                .map(|(name, run)| format!(r#"AlarmClock({name},"{run}",{time},silent)"#))
                .into()
        };
        match self {
            Self::On => vec!["CECActivateSource".into()],
            Self::Off => vec!["CECStandby".into()],
            Self::Toggle => vec!["CECToggleState".into()],
            Self::Minutes15 => alarms("15".into()),
            Self::Minutes30 => alarms("30".into()),
            Self::Minutes60 => alarms("60".into()),
            Self::Minutes90 => alarms("90".into()),
            Self::Ending(s) => alarms(format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)),
            Self::Cancel => vec![
                "CancelAlarm(kzstop,true)".into(),
                "CancelAlarm(kztv,true)".into(),
            ],
            Self::Builtin => vec![],
        }
    }

    /// Replaces or clears a running timer.
    pub fn timer(self) -> bool {
        !matches!(self, Self::On | Self::Off | Self::Toggle | Self::Builtin)
    }

    pub fn send(self, addr: SocketAddr) -> std::io::Result<()> {
        send(&self.commands(), addr)
    }
}

pub fn send(commands: &[String], addr: SocketAddr) -> std::io::Result<()> {
    let socket = UdpSocket::bind(if addr.is_ipv4() {
        "0.0.0.0:0"
    } else {
        "[::]:0"
    })?;
    socket.set_nonblocking(true)?;
    for command in commands {
        socket.send_to(&packet(command), addr)?;
    }
    Ok(())
}

// EventServer v2, one PT_ACTION fragment, UID zero as in kodi-send.
// The payload is ACTION_EXECBUILTIN followed by a NUL-terminated command.
fn packet(command: &str) -> Vec<u8> {
    let mut bytes = vec![0; 32];
    bytes[..8].copy_from_slice(b"XBMC\x02\0\0\x0a");
    bytes[11] = 1;
    bytes[15] = 1;
    bytes[16..18].copy_from_slice(&((command.len() + 2) as u16).to_be_bytes());
    bytes.push(1);
    bytes.extend_from_slice(command.as_bytes());
    bytes.push(0);
    bytes
}

// Let the credits finish, and allow for a clock a few seconds off.
const AFTER_END: f64 = 20.;
const DRIFT: Duration = Duration::from_secs(15);

/// The timer "When this ends". Kodi holds the alarm, so it also works while
/// this app sleeps. In front the app moves it after a pause or a seek.
pub struct Sleep {
    addr: SocketAddr,
    media: Media,
    // When the alarm goes off. None while paused.
    due: Option<Instant>,
}

fn remaining(p: &Playback) -> Option<f64> {
    (p.total > 0. && p.speed > 0 && !p.live && !p.channel)
        .then(|| (p.total - p.elapsed()).max(0.) / f64::from(p.speed) + AFTER_END)
}

impl Sleep {
    /// The event to send for what is playing now.
    pub fn event(p: &Playback) -> Option<Event> {
        remaining(p)
            .filter(|_| p.timed())
            .map(|s| Event::Ending(s.ceil() as u32))
    }

    pub fn start(event: Event, addr: SocketAddr, p: Option<&Playback>) -> Option<Self> {
        let (Event::Ending(s), Some(p)) = (event, p) else {
            return None;
        };
        Some(Self {
            addr,
            media: p.media.clone(),
            due: Some(Instant::now() + Duration::from_secs(s.into())),
        })
    }

    /// False once something else plays.
    pub fn follow(&mut self, p: &Playback, cx: &mut Cx) -> bool {
        if p.media.title.is_empty() || p.total == 0. {
            return true; // not known yet
        }
        if p.media != self.media || p.live {
            self.cancel(cx);
            return false;
        }
        if !p.timed() {
            return true; // its length may still change
        }
        let due = remaining(p).map(|s| Instant::now() + Duration::from_secs_f64(s));
        let moved = match (self.due, due) {
            (Some(a), Some(b)) => a.max(b) - a.min(b) > DRIFT,
            (a, b) => a.is_some() != b.is_some(),
        };
        if moved {
            let _ = Self::event(p).unwrap_or(Event::Cancel).send(self.addr);
            self.due = due;
        }
        true
    }

    /// The item stopped or another one started. The alarm stays only if the
    /// item ended by itself about when it should.
    pub fn changed(self, ended: bool, cx: &mut Cx) {
        let near = Duration::from_secs(45);
        let left = self
            .due
            .map(|t| t.saturating_duration_since(Instant::now()));
        if !ended || left.is_none_or(|t| t > near) {
            self.cancel(cx);
        }
    }

    fn cancel(&self, cx: &mut Cx) {
        let _ = Event::Cancel.send(self.addr);
        cx.toast("Sleep timer cancelled");
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Check {
    Enabled,
    Interfaces,
    Port,
}
impl Check {
    pub fn request(self) -> Value {
        let name = match self {
            Self::Enabled => "services.esenabled",
            Self::Interfaces => "services.esallinterfaces",
            Self::Port => "services.esport",
        };
        rpc("Settings.GetSettingValue", json!({"setting":name}))
    }

    pub fn advice(self) -> &'static str {
        match self {
            Self::Enabled => "Enable Kodi EventServer in Settings > Services > Control",
            Self::Interfaces => "Allow remote control from other systems in Kodi",
            Self::Port => "Check Kodi EventServer port",
        }
    }
}

enum Item {
    Event(Event),
    Timer,
    System(System),
    Wake,
}
fn menu(state: &crate::state::State) -> Vec<(&'static str, Item)> {
    if !state.online {
        return vec![("Wake Kodi", Item::Wake)];
    }
    let mut rows = vec![
        ("TV on · switch to Kodi", Item::Event(Event::On)),
        ("TV standby", Item::Event(Event::Off)),
        ("Toggle TV", Item::Event(Event::Toggle)),
        ("Sleep timer", Item::Timer),
    ];
    rows.extend(
        state
            .system
            .iter()
            .map(|&s| (s.detail().1, Item::System(s))),
    );
    rows
}

impl Remote {
    pub(crate) fn power_panel(&mut self, cx: &mut Cx) {
        cx.reset_interaction();
        self.panel = Panel::Power(List::new());
        if self.client.state.online {
            self.client.capabilities(cx);
        }
    }

    pub(crate) fn timer_panel(&mut self, cx: &mut Cx) {
        cx.reset_interaction();
        self.panel = Panel::Timer(List::new());
        self.timer_in_power = false;
    }

    pub(crate) fn draw_power(&self, list: &List, ui: &mut Ui) {
        let rows: Vec<_> = if matches!(self.panel, Panel::Timer(_)) {
            TIMERS.iter().map(|(_, label)| Row::text(label)).collect()
        } else {
            menu(&self.client.state)
                .into_iter()
                .map(|(label, item)| match item {
                    Item::Event(_) => Row::text(label).icon("monitor"),
                    Item::Timer => Row::link(label).icon("timer"),
                    Item::System(_) => Row::link(label).icon("power"),
                    Item::Wake => Row::text(label).icon("power"),
                })
                .collect()
        };
        ui.list(list, &rows);
    }

    pub(crate) fn power_key(&mut self, key: Key, cx: &mut Cx) {
        let item = match &mut self.panel {
            Panel::Power(list) => {
                let items = menu(&self.client.state);
                list.set_len(items.len());
                let Some(i) = crate::list_key(list, key) else {
                    return;
                };
                items.into_iter().nth(i).map(|(_, item)| item)
            }
            Panel::Timer(list) => {
                list.set_len(TIMERS.len());
                let Some(i) = crate::list_key(list, key) else {
                    return;
                };
                TIMERS.get(i).map(|(ev, _)| Item::Event(*ev))
            }
            _ => return,
        };
        match item {
            Some(Item::Wake) => self.wake(cx),
            Some(Item::Timer) => {
                self.timer_panel(cx);
                self.timer_in_power = true;
            }
            Some(Item::Event(mut event)) => {
                if let Event::Ending(_) = event {
                    let player = self.client.state.player.as_ref();
                    let Some(ending) = player.and_then(Sleep::event) else {
                        cx.toast("Needs a playing video with a known end");
                        return;
                    };
                    event = ending;
                }
                self.close_panel(cx);
                self.client.event(event, cx);
            }
            Some(Item::System(system)) => {
                self.client.state.confirm = Some(system);
                let note = if system == System::Shutdown {
                    "Wake on LAN may not work after shutdown. Suspend instead to wake later."
                } else {
                    "This will disconnect the remote."
                };
                cx.ask(
                    CONFIRM,
                    Dialog::confirm(&format!("{}?", system.detail().1), note)
                        .yes("confirm")
                        .danger(),
                );
            }
            None => {}
        }
    }

    pub(crate) fn power_answer(&mut self, id: u32, answer: Answer, cx: &mut Cx) {
        if id != CONFIRM {
            return;
        }
        if let (Some(system), Answer::Yes(_)) = (self.client.state.confirm.take(), answer) {
            if self.client.state.system.contains(&system) {
                self.close_panel(cx);
                self.client.system(system, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bytes_match_xbmcclient_packetaction_execbuiltin_uid_zero() {
        // Golden datagrams from PacketACTION(..., ACTION_EXECBUILTIN)
        // with uid = 0 and get_udp_message(), including its 32-byte header.
        for (command,expected) in [
            (Event::On.commands()[0].clone(),"58424d430200000a000000010000000100130000000000000000000000000000014345434163746976617465536f7572636500"),
            (Event::Off.commands()[0].clone(),"58424d430200000a0000000100000001000c0000000000000000000000000000014345435374616e64627900"),
            (Event::Toggle.commands()[0].clone(),"58424d430200000a00000001000000010010000000000000000000000000000001434543546f67676c65537461746500"),
            (Event::Minutes15.commands()[0].clone(),"58424d430200000a00000001000000010034000000000000000000000000000001416c61726d436c6f636b286b7a73746f702c22506c61796572436f6e74726f6c2853746f7029222c31352c73696c656e742900"),
            (Event::Cancel.commands()[1].clone(),"58424d430200000a0000000100000001001800000000000000000000000000000143616e63656c416c61726d286b7a74762c747275652900")
        ]{
            let hex:String=packet(&command).iter().map(|b|format!("{b:02x}")).collect();
            assert_eq!(hex,expected);
        }
    }
}
