use serde_json::{json, Value};
use std::io::{self, ErrorKind};

// Kodi concatenates JSON objects. Only ASCII syntax matters until a frame is complete.
const LIMIT: usize = 1024 * 1024;
#[derive(Default)]
pub struct Frames {
    bytes: Vec<u8>,
    depth: usize,
    string: bool,
    escape: bool,
}

impl Frames {
    pub fn feed(&mut self, data: &[u8], out: &mut Vec<Value>) -> io::Result<()> {
        for &b in data {
            if self.depth == 0 && b.is_ascii_whitespace() {
                continue;
            }
            if self.depth == 0 && b != b'{' {
                return Err(ErrorKind::InvalidData.into());
            }
            if self.bytes.len() >= LIMIT {
                return Err(ErrorKind::FileTooLarge.into());
            }
            self.bytes.push(b);
            if self.string {
                if self.escape {
                    self.escape = false;
                } else if b == b'\\' {
                    self.escape = true;
                } else if b == b'"' {
                    self.string = false;
                }
            } else {
                match b {
                    b'"' => self.string = true,
                    b'{' => self.depth += 1,
                    b'}' => {
                        self.depth -= 1;
                        if self.depth == 0 {
                            out.push(serde_json::from_slice(&self.bytes)?);
                            self.bytes.clear();
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum KeyAction {
    Up,
    Down,
    Left,
    Right,
    Select,
    Back,
    Home,
    Context,
    Info,
    Osd,
    Play,
    Stop,
    Rewind,
    Forward,
    Quieter,
    Louder,
    Mute,
    Subtitle,
    SubOff,
    Audio,
    Text,
    Settings,
    Switch,
    Browse,
    Channels,
    Addons,
    Youtube,
    Earlier,
    Later,
    Download,
    Power,
    TvOn,
    Wake,
    Layout,
    Camera,
    TvLouder,
    TvQuieter,
    TvMute,
    TvPower,
    TvInput,
    LearnLouder,
    LearnQuieter,
    LearnMute,
    LearnPower,
    LearnInput,
    Recent,
    Previous,
    Jump,
    Subtitles,
    Tracks,
    Queue,
    Weather,
    CodecInfo,
    DebugInfo,
    Library,
    TvOff,
    SleepTimer,
    TvScreen,
    Explorer,
    Intercom,
    Fanart,
}

impl KeyAction {
    pub fn repeats(self) -> bool {
        use KeyAction::*;
        matches!(
            self,
            Up | Down
                | Left
                | Right
                | Rewind
                | Forward
                | Quieter
                | Louder
                | Earlier
                | Later
                | TvLouder
                | TvQuieter
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    #[default]
    Video,
    Audio,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Call {
    Subscribe,
    Volume,
    Capabilities,
    Check(crate::power::Event, crate::power::Check),
    /// Kodi's debug mode: read it, then set the opposite.
    Debug(Option<bool>),
    System,
    Favourites,
    Channels(Kind),
    Tune,
    Launch,
    OpenFile,
    Addons(Kind),
    Directory,
    Gui,
    Players,
    Item(u8),
    Time(u8),
    Press(KeyAction),
    Text,
    Pick(crate::tracks::What),
    Details,
    Labels(Kind),
    Queue,
    Custom,
    /// Player.Open from the user's file.
    CustomOpen,
}

const DEBUG: &str = "debug.showloginfo";

pub const VIDEO_WINDOW: i64 = 12005;
pub const VISUALISATION: i64 = 12006;

const VOLUME_STEP: u8 = 5;

pub fn route(
    action: KeyAction,
    window: Option<i64>,
    player: Option<u8>,
    step: i32,
    full_channel: bool,
    volume: Option<u8>,
) -> Option<Value> {
    use KeyAction::*;
    let full = window == Some(VIDEO_WINDOW);
    let seek = |seconds| {
        Some(rpc(
            "Player.Seek",
            json!({"playerid":player?, "value":{"seconds":seconds}}),
        ))
    };
    let input = match action {
        Left if full => return seek(-step),
        Right if full => return seek(step),
        Up | Down if full_channel => {
            let action = if action == Up {
                "channelup"
            } else {
                "channeldown"
            };
            return Some(rpc("Input.ExecuteAction", json!({"action":action})));
        }
        Up | Down if full => {
            let jump = if action == Up {
                "bigforward"
            } else {
                "bigbackward"
            };
            return Some(rpc(
                "Player.Seek",
                json!({"playerid":player?, "value":{"step":jump}}),
            ));
        }
        Select if full => "Input.ShowOSD",
        Up => "Input.Up",
        Down => "Input.Down",
        Left => "Input.Left",
        Right => "Input.Right",
        Select => "Input.Select",
        Back => "Input.Back",
        Home => "Input.Home",
        Info => "Input.Info",
        Context => "Input.ContextMenu",
        Osd => "Input.ShowOSD",
        Rewind => return seek(-step),
        Forward => return seek(step),
        // A level and not "increment": Kodi would pass that on to the TV over
        // HDMI-CEC and draw its own level, which then stands still.
        Quieter | Louder => {
            let steps = (volume? + VOLUME_STEP / 2) / VOLUME_STEP;
            let steps = if action == Louder {
                steps + 1
            } else {
                steps.saturating_sub(1)
            };
            let level = (steps * VOLUME_STEP).min(100);
            return Some(rpc("Application.SetVolume", json!({"volume":level})));
        }
        Mute => return Some(rpc("Application.SetMute", json!({"mute":"toggle"}))),
        Play if player.is_none() => {
            return Some(rpc("Input.ExecuteAction", json!({"action":"playpause"})))
        }
        Play => return Some(rpc("Player.PlayPause", json!({"playerid":player?}))),
        Stop => return Some(rpc("Player.Stop", json!({"playerid":player?}))),
        Subtitle => {
            return Some(rpc(
                "Player.SetSubtitle",
                json!({"playerid":player?,"subtitle":"next","enable":true}),
            ))
        }
        SubOff => {
            return Some(rpc(
                "Player.SetSubtitle",
                json!({"playerid":player?,"subtitle":"off"}),
            ))
        }
        Audio => {
            return Some(rpc(
                "Player.SetAudioStream",
                json!({"playerid":player?,"stream":"next"}),
            ))
        }
        Earlier | Later => {
            let action = if action == Earlier {
                "subtitledelayminus"
            } else {
                "subtitledelayplus"
            };
            return Some(rpc("Input.ExecuteAction", json!({"action":action})));
        }
        Download => {
            return Some(rpc(
                "GUI.ActivateWindow",
                json!({"window":"subtitlesearch"}),
            ))
        }
        Weather => return Some(rpc("GUI.ActivateWindow", json!({"window":"weather"}))),
        CodecInfo => {
            return Some(rpc(
                "Input.ExecuteAction",
                json!({"action":"playerprocessinfo"}),
            ))
        }
        Library => "VideoLibrary.Scan",
        DebugInfo | TvOff | SleepTimer | Layout | Power | TvOn | Wake | Text | Settings
        | Switch | Browse | Channels | Addons | Youtube | TvLouder | TvQuieter | LearnLouder
        | LearnQuieter | TvMute | TvPower | TvInput | LearnMute | LearnPower | LearnInput
        | Recent | Previous | Jump | Subtitles | Tracks | Queue | Camera | TvScreen | Explorer
        | Intercom | Fanart => return None,
    };
    Some(rpc(input, json!({})))
}

pub fn send_text(text: &str) -> Value {
    rpc("Input.SendText", json!({"text":text,"done":true}))
}

pub fn rpc(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","method":method,"params":params})
}

impl Call {
    pub fn repeats(self) -> bool {
        matches!(self, Self::Press(k) if k.repeats())
    }

    pub fn launch(self) -> bool {
        matches!(
            self,
            Self::Launch | Self::OpenFile | Self::Tune | Self::CustomOpen
        )
    }

    /// From the user's file, so it may be anything and take any time.
    pub fn custom(self) -> bool {
        matches!(self, Self::Custom | Self::CustomOpen)
    }

    pub fn query(self) -> Value {
        match self {
            Self::Capabilities => rpc(
                "System.GetProperties",
                json!({"properties":["cansuspend","canshutdown","canreboot"]}),
            ),
            Self::Check(_, check) => check.request(),
            Self::Debug(None) => rpc("Settings.GetSettingValue", json!({"setting":DEBUG})),
            Self::Debug(Some(on)) => rpc(
                "Settings.SetSettingValue",
                json!({"setting":DEBUG,"value":on}),
            ),
            Self::Subscribe => rpc(
                "JSONRPC.SetConfiguration",
                json!({"notifications":{"player":true,"input":true,"application":true}}),
            ),
            Self::Volume => rpc(
                "Application.GetProperties",
                json!({"properties":["volume","muted"]}),
            ),
            Self::Gui => rpc(
                "GUI.GetProperties",
                json!({"properties":["currentwindow","currentcontrol"]}),
            ),
            Self::Players => rpc("Player.GetActivePlayers", json!({})),
            Self::Time(id) => rpc(
                "Player.GetProperties",
                json!({"playerid":id,"properties":["speed","time","totaltime","live","percentage","position"]}),
            ),
            Self::Item(id) => rpc(
                "Player.GetItem",
                json!({"playerid":id,"properties":["title","showtitle","season","episode","artist","channel","art","thumbnail","fanart","file","mediapath"]}),
            ),
            Self::Channels(kind) => rpc(
                "PVR.GetChannels",
                json!({"channelgroupid":if kind == Kind::Audio {"allradio"} else {"alltv"},"properties":["channelnumber","subchannelnumber","thumbnail","hidden","broadcastnow"]}),
            ),
            Self::Favourites => rpc(
                "Favourites.GetFavourites",
                json!({"properties":["window","path","thumbnail","windowparameter"]}),
            ),
            Self::Addons(kind) => rpc(
                "Addons.GetAddons",
                json!({"type":if kind == Kind::Audio {"xbmc.addon.audio"} else {"xbmc.addon.video"},"properties":["name","enabled","thumbnail"]}),
            ),
            Self::Labels(kind) => crate::details::labels(kind),
            Self::System
            | Self::Details
            | Self::Tune
            | Self::Launch
            | Self::OpenFile
            | Self::Directory
            | Self::Pick(_)
            | Self::Queue
            | Self::Custom
            | Self::CustomOpen
            | Self::Press(_)
            | Self::Text => Value::Null,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_split_of_escaped_utf8_and_adjacent_frames() {
        let a = json!({"label":"Crème brûlée } \" { \\", "data":[{"b":"é"}]});
        let data = format!(" {a}{{}}\n{a}");
        for i in 0..=data.len() {
            let mut f = Frames::default();
            let mut out = vec![];
            f.feed(&data.as_bytes()[..i], &mut out).unwrap();
            f.feed(&data.as_bytes()[i..], &mut out).unwrap();
            assert_eq!(out, [a.clone(), json!({}), a.clone()]);
        }
    }
    #[test]
    fn garbage_is_not_an_oversized_reply() {
        let err = Frames::default().feed(b"  HTTP", &mut vec![]).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidData);
    }
    #[test]
    fn invalid_or_unbounded_frames_fail_closed() {
        for data in [
            b"}".to_vec(),
            b"{bad}".to_vec(),
            vec![b'{'; LIMIT + 1],
            b"{\"x\":\"\xff\"}".to_vec(),
        ] {
            assert!(Frames::default().feed(&data, &mut vec![]).is_err());
        }
    }
    #[test]
    fn fullscreen_only_seeks_without_overlay() {
        use KeyAction::*;
        for (key, method, value) in [
            (Up, "Input.Up", json!({"step":"bigforward"})),
            (Down, "Input.Down", json!({"step":"bigbackward"})),
            (Left, "Input.Left", json!({"seconds":-15})),
            (Right, "Input.Right", json!({"seconds":15})),
            (Select, "Input.Select", Value::Null),
        ] {
            for id in [None, Some(12901), Some(10000)] {
                assert_eq!(
                    route(key, id, Some(1), 15, false, Some(50)).unwrap()["method"],
                    method
                );
            }
            let v = route(key, Some(12005), Some(1), 15, false, Some(50)).unwrap();
            assert_eq!(
                v["method"],
                if key == Select {
                    "Input.ShowOSD"
                } else {
                    "Player.Seek"
                }
            );
            assert_eq!(v["params"]["value"], value);
        }
        assert!(route(Forward, None, None, 10, false, Some(50)).is_none());
    }
}
