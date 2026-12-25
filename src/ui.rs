use crate::{protocol::VIDEO_WINDOW, state::Playback, Remote, Setup};
use gh0st_app::gfx::{Color, Font, Rect};
use gh0st_app::prelude::*;

fn line(ui: &mut Ui, font: Font, h: i32, color: Color, text: &str) {
    let (x, w) = ui.column();
    let y = ui.take(h).y + (h + font.cap()) / 2;
    font.draw_elided(ui.canvas(), x, y, text, w, color);
}

fn settings(s: &Setup, ui: &mut Ui) {
    ui.note("Kodi host");
    ui.field(&s.fields[0], "Host name or IP address", s.focus == 0);
    let r = ui.take(ui.theme().m.note_h + ui.theme().m.field_h + ui.theme().m.field_gap);
    for (i, label) in [(1, "TCP port"), (2, "Seek step (s)")] {
        let x = if i == 1 { r.x } else { r.x + r.w / 2 };
        ui.region(Rect::new(x, r.y, r.w / 2, r.h), |ui| {
            ui.note(label);
            ui.field(&s.fields[i], "", s.focus == i);
        });
    }
    ui.space(ui.theme().m.gap);
    ui.note("Use a trusted network. No encryption.");
}

fn clock(seconds: f64) -> String {
    let s = seconds as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn playing(p: &Playback, ui: &mut Ui) {
    let t = *ui.theme();
    let (x, w) = ui.column();
    let elapsed = p.elapsed();
    let status = match p.speed {
        0 => "Paused".into(),
        1 if p.live => "Live TV".into(),
        1 => "Playing".into(),
        rate => format!("Playing {rate}×"),
    };
    let time = if p.total > 0. {
        format!(
            "{}   -{}",
            clock(elapsed),
            clock((p.total - elapsed).ceil())
        )
    } else {
        clock(elapsed)
    };
    let y = ui.take(t.m.note_h).y + (t.m.note_h + t.f.small.cap()) / 2;
    let left = x + w - t.f.small.measure(&time);
    t.f.small_bold
        .draw_elided(ui.canvas(), x, y, &status, left - x - t.m.gap, t.c.accent);
    t.f.small.draw(ui.canvas(), left, y, &time, t.c.fg);
    ui.space(t.m.gap);
    let title = if p.media.title.is_empty() {
        "Unknown title"
    } else {
        &p.media.title
    };
    line(ui, t.f.title, t.m.head_h, t.c.fg, title);
    line(ui, t.f.body, t.m.head_h, t.c.muted, &p.media.detail);
    ui.space(t.m.gap);
    let bar = ui.take(t.m.gap + t.m.radius_small);
    let fraction = if p.total > 0. {
        elapsed / p.total
    } else {
        p.percent / 100.
    };
    let width = (fraction * f64::from(w)).round() as i32;
    ui.canvas()
        .round_rect(Rect::new(x, bar.y, w, bar.h), t.m.radius_small, t.c.border);
    if width > 0 {
        ui.canvas().round_rect(
            Rect::new(x, bar.y, width, bar.h),
            t.m.radius_small,
            t.c.accent,
        );
    }
}

pub fn draw(app: &Remote, ui: &mut Ui) {
    let state = &app.client.state;
    let t = *ui.theme();
    if let Some(setup) = &app.setup {
        return settings(setup, ui);
    }
    if let Some(input) = &state.input {
        ui.space(t.m.margin_v);
        line(ui, t.f.title, t.m.head_h, t.c.fg, &input.title);
        ui.space(t.m.gap);
        ui.field(&input.field, "Type here", true);
        ui.note(if input.field.is_masked() {
            "Password sent over plain TCP"
        } else if input.requested {
            "Kodi is waiting for input"
        } else {
            "Open a text field in Kodi first"
        });
        return;
    }
    let full = state.gui.id == Some(VIDEO_WINDOW);
    if !state.online {
        ui.space(t.m.margin_v);
        ui.heading(if app.client.connecting() {
            "Connecting…"
        } else {
            "Reconnecting…"
        });
        line(
            ui,
            t.f.body,
            t.m.head_h,
            t.c.muted,
            &format!("{}  ·  {}", app.config.host, app.config.port),
        );
        ui.note("Commands are dropped while offline");
    } else if let Some(player) = &state.player {
        playing(player, ui);
    } else {
        let gui = &state.gui;
        ui.space(t.m.margin_v);
        let window = if gui.window.is_empty() {
            "Kodi"
        } else {
            &gui.window
        };
        line(ui, t.f.body_bold, t.m.head_h, t.c.accent, window);
        ui.space(t.m.gap);
        let control = if gui.control.is_empty() {
            "No selection"
        } else {
            &gui.control
        };
        ui.text_max(control, 2);
    }
    ui.space((ui.rest().h - t.m.pill_h - 2 * t.m.margin_v).max(0));
    if !state.online {
        ui.keys(&[KeyHint::new("p", "settings"), KeyHint::new("Fn h", "help")]);
    } else if full {
        ui.keys(&[
            KeyHint::new("z c", "seek"),
            KeyHint::new("f x", "jump"),
            KeyHint::new("Enter", "OSD"),
        ]);
    } else if let Some(player) = &state.player {
        ui.keys(&[
            KeyHint::new("Space", if player.speed == 0 { "play" } else { "pause" }),
            KeyHint::new("j l", "seek"),
            KeyHint::new("v b", "vol"),
        ]);
    } else {
        ui.keys(&[
            KeyHint::new("f x z c", "move"),
            KeyHint::new("Enter", "OK"),
            KeyHint::new("Bksp", "back"),
        ]);
    }
}
