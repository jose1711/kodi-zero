use crate::{protocol::rpc, settings::Panel, Remote};
use gh0st_app::prelude::*;
use serde_json::{json, Value};
use std::net::{SocketAddr, UdpSocket};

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
    Cancel,
}

const TIMERS: [(Event, &str); 5] = [
    (Event::Minutes15, "15 minutes"),
    (Event::Minutes30, "30 minutes"),
    (Event::Minutes60, "60 minutes"),
    (Event::Minutes90, "90 minutes"),
    (Event::Cancel, "Cancel timer"),
];

// Kodi executes one builtin per alarm. Reusing the two names replaces
// both halves of a previous timer. Only literal commands reach UDP.
impl Event {
    fn commands(self) -> &'static [&'static str] {
        match self {
            Self::On => &["CECActivateSource"],
            Self::Off => &["CECStandby"],
            Self::Toggle => &["CECToggleState"],
            Self::Minutes15 => &[
                r#"AlarmClock(kzstop,"PlayerControl(Stop)",15,silent)"#,
                r#"AlarmClock(kztv,"CECStandby",15,silent)"#,
            ],
            Self::Minutes30 => &[
                r#"AlarmClock(kzstop,"PlayerControl(Stop)",30,silent)"#,
                r#"AlarmClock(kztv,"CECStandby",30,silent)"#,
            ],
            Self::Minutes60 => &[
                r#"AlarmClock(kzstop,"PlayerControl(Stop)",60,silent)"#,
                r#"AlarmClock(kztv,"CECStandby",60,silent)"#,
            ],
            Self::Minutes90 => &[
                r#"AlarmClock(kzstop,"PlayerControl(Stop)",90,silent)"#,
                r#"AlarmClock(kztv,"CECStandby",90,silent)"#,
            ],
            Self::Cancel => &["CancelAlarm(kzstop,true)", "CancelAlarm(kztv,true)"],
        }
    }

    pub fn send(self, addr: SocketAddr) -> std::io::Result<()> {
        let socket = UdpSocket::bind(if addr.is_ipv4() {
            "0.0.0.0:0"
        } else {
            "[::]:0"
        })?;
        socket.set_nonblocking(true)?;
        for command in self.commands() {
            socket.send_to(&packet(command), addr)?;
        }
        Ok(())
    }
}

// EventServer v2, one PT_ACTION fragment, UID zero as in kodi-send.
// The payload is ACTION_EXECBUILTIN followed by a NUL-terminated command.
fn packet(command: &'static str) -> Vec<u8> {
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
                let Some(Action::Open(i)) = list.key(key) else {
                    return;
                };
                items.into_iter().nth(i).map(|(_, item)| item)
            }
            Panel::Timer(list) => {
                list.set_len(TIMERS.len());
                let Some(Action::Open(i)) = list.key(key) else {
                    return;
                };
                TIMERS.get(i).map(|(ev, _)| Item::Event(*ev))
            }
            _ => return,
        };
        match item {
            Some(Item::Wake) => self.wake(cx),
            Some(Item::Timer) => {
                cx.reset_interaction();
                self.panel = Panel::Timer(List::new());
            }
            Some(Item::Event(event)) => {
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
            (Event::On.commands()[0],"58424d430200000a000000010000000100130000000000000000000000000000014345434163746976617465536f7572636500"),
            (Event::Off.commands()[0],"58424d430200000a0000000100000001000c0000000000000000000000000000014345435374616e64627900"),
            (Event::Toggle.commands()[0],"58424d430200000a00000001000000010010000000000000000000000000000001434543546f67676c65537461746500"),
            (Event::Minutes15.commands()[0],"58424d430200000a00000001000000010034000000000000000000000000000001416c61726d436c6f636b286b7a73746f702c22506c61796572436f6e74726f6c2853746f7029222c31352c73696c656e742900"),
            (Event::Cancel.commands()[1],"58424d430200000a0000000100000001001800000000000000000000000000000143616e63656c416c61726d286b7a74762c747275652900")
        ]{
            let hex:String=packet(command).iter().map(|b|format!("{b:02x}")).collect();
            assert_eq!(hex,expected);
        }
    }
}
