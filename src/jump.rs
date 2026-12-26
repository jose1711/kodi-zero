//! Go to a typed time in the current video.
use crate::{
    protocol::{rpc, Call, KeyAction},
    Remote,
};
use gh0st_app::prelude::*;
use serde_json::json;

pub const JUMP: u32 = 203;
const HOUR: u32 = 3600;

/// Two numbers are hours and minutes in a video of an hour or more, and
/// minutes and seconds in a shorter one. A single number is minutes.
fn parse(text: &str, total: u32) -> Result<u32, &'static str> {
    const USE: &str = "Use numbers, for example 1:23";
    let parts: Result<Vec<u32>, _> = text
        .split(|c: char| ":., -".contains(c))
        .filter(|p| !p.is_empty())
        .map(|p| p.parse::<u16>().map(u32::from))
        .collect();
    let (h, m, s) = match parts.map_err(|_| USE)?.as_slice() {
        [m] => (0, *m, 0),
        [h, m] if total >= HOUR => (*h, *m, 0),
        [m, s] => (0, *m, *s),
        [h, m, s] => (*h, *m, *s),
        _ => return Err(USE),
    };
    let time = h * HOUR + m * 60 + s;
    if time >= total {
        return Err("That is past the end");
    }
    Ok(time)
}

fn dialog(total: u32) -> Dialog {
    let (example, length) = if total >= HOUR {
        (
            "hours:minutes",
            format!("{}:{:02}", total / HOUR, total / 60 % 60),
        )
    } else {
        (
            "minutes:seconds",
            format!("{}:{:02}", total / 60, total % 60),
        )
    };
    Dialog::text(&format!("Go to time (of {length})"), example).yes("go")
}

impl Remote {
    fn length(&self) -> Option<(u8, u32)> {
        let p = self.client.state.player.as_ref()?;
        (p.total >= 1. && !p.live && !p.channel).then_some((p.id, p.total as u32))
    }

    pub(crate) fn jump(&mut self, cx: &mut Cx) {
        match self.length() {
            Some((_, total)) => {
                cx.reset_interaction();
                cx.ask(JUMP, dialog(total));
            }
            None => cx.toast("Needs a video with a known length"),
        }
    }

    pub(crate) fn jump_answer(&mut self, answer: Answer, cx: &mut Cx) {
        let Answer::Yes(text) = answer else { return };
        let Some((id, total)) = self.length() else {
            cx.toast("Nothing playing");
            return;
        };
        match parse(&text, total) {
            Ok(t) => {
                let time = json!({"hours":t / HOUR,"minutes":t / 60 % 60,"seconds":t % 60,"milliseconds":0});
                let request = rpc("Player.Seek", json!({"playerid":id,"value":{"time":time}}));
                self.client
                    .command(Call::Press(KeyAction::Jump), request, cx);
            }
            Err(why) => cx.ask(JUMP, dialog(total).value(&text).error(why)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_numbers_follow_the_length_of_the_video() {
        let film = 2 * HOUR;
        for (text, total, want) in [
            ("1:23", film, Ok(4980)),
            ("1 23", film, Ok(4980)),
            ("1:23", 1800, Ok(83)),
            ("83", film, Ok(4980)),
            ("0:05:30", film, Ok(330)),
            ("2:00", film, Err("That is past the end")),
            ("99999:1", film, Err("Use numbers, for example 1:23")),
            ("", film, Err("Use numbers, for example 1:23")),
            ("1:2:3:4", film, Err("Use numbers, for example 1:23")),
            ("abc", film, Err("Use numbers, for example 1:23")),
        ] {
            assert_eq!(parse(text, total), want, "{text}");
        }
    }
}
