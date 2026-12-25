use crate::{
    protocol::VIDEO_WINDOW,
    settings::{Editor, Panel},
    state::Playback,
    Remote,
};
use gh0st_app::gfx::{Color, Font, Rect};
use gh0st_app::prelude::*;

fn line(ui: &mut Ui, font: Font, h: i32, color: Color, text: &str) {
    let (x, w) = ui.column();
    let y = ui.take(h).y + (h + font.cap()) / 2;
    font.draw_elided(ui.canvas(), x, y, text, w, color);
}

fn settings(s: &Editor, count: usize, ui: &mut Ui) {
    let first = count == 0;
    ui.note(if first {
        "Kodi host"
    } else if s.index == count {
        "Add Kodi · Host"
    } else {
        "Edit Kodi · Host"
    });
    ui.field(&s.fields[0], "Host name or IP address", s.focus == 0);
    let r = ui.take(ui.theme().m.note_h + ui.theme().m.field_h + ui.theme().m.field_gap);
    let port = if first { r.w / 2 } else { 84 };
    let name_width = r.w - 2 * port;
    let columns: &[_] = if first {
        &[(1, "TCP port", port), (2, "Seek step (s)", r.w - port)]
    } else {
        &[
            (1, "TCP port", port),
            (2, "Name", name_width),
            (3, "HTTP", port),
        ]
    };
    let mut x = r.x;
    for &(i, label, w) in columns {
        ui.region(Rect::new(x, r.y, w, r.h), |ui| {
            ui.note(label);
            ui.field(&s.fields[i], "", s.focus == i);
        });
        x += w;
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

fn playing(p: &Playback, ui: &mut Ui, compact: bool) {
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
    let title = if p.media.title.is_empty() {
        "Unknown title"
    } else {
        &p.media.title
    };
    if compact {
        line(ui, t.f.body, t.m.text_h, t.c.muted, title);
    } else {
        ui.space(t.m.gap);
        line(ui, t.f.title, t.m.head_h, t.c.fg, title);
        line(ui, t.f.body, t.m.head_h, t.c.muted, &p.media.detail);
    }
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

fn beside_art(app: &Remote, ui: &mut Ui, bottom: i32, draw: impl FnOnce(&mut Ui)) {
    if let Some(img) = app.art.image() {
        let r = ui.area();
        let h = r.h - bottom;
        let margin = ui.theme().m.margin;
        ui.canvas()
            .image(r.x + r.w - img.w - margin, r.y + (h - img.h) / 2, img);
        ui.region(Rect::new(r.x, r.y, r.w - img.w - margin, h), draw);
    } else {
        draw(ui);
    }
}

fn favourites(app: &Remote, ui: &mut Ui) {
    let state = &app.client.state;
    let fav = &state.favourites;
    if !state.online {
        ui.heading("Offline");
        ui.note("Waiting for Kodi");
        return;
    }
    if fav.selected().is_none() {
        ui.heading(if fav.empty() && fav.loading {
            "Loading favourites…"
        } else if fav.empty() && fav.failed {
            "Cannot load favourites"
        } else if fav.empty() {
            "No favourites yet"
        } else {
            "No matches"
        });
        return;
    }
    let rows: Vec<_> = fav
        .rows()
        .map(|f| Row::text(&f.title).icon(if f.folder() { "folder" } else { "play" }))
        .collect();
    beside_art(app, ui, 0, |ui| ui.list(&fav.list, &rows));
}

pub fn draw(app: &Remote, ui: &mut Ui) {
    let state = &app.client.state;
    let t = *ui.theme();
    let cfg = &app.config;
    match &app.panel {
        Panel::Favourites => return favourites(app, ui),
        Panel::Edit(form) => return settings(form, cfg.instances.len(), ui),
        Panel::Switch(list) => {
            let rows: Vec<_> = cfg
                .instances
                .iter()
                .enumerate()
                .map(|(i, k)| Row::pick(k.label(), i == cfg.active))
                .collect();
            ui.note("Switch Kodi");
            return ui.list(list, &rows);
        }
        Panel::Manage(list) => {
            let rows: Vec<_> = cfg
                .instances
                .iter()
                .enumerate()
                .map(|(i, k)| {
                    let row = Row::link(k.label());
                    if i == cfg.active {
                        row.value("Active")
                    } else {
                        row
                    }
                })
                .collect();
            ui.note(&format!("Enter to edit   ·   Seek step {} s", cfg.step));
            return ui.list(list, &rows);
        }
        Panel::Remote => {}
    }
    let Some(active) = cfg.current() else { return };
    if let Some(input) = &state.input {
        ui.space(t.m.margin_v);
        line(ui, t.f.title, t.m.head_h, t.c.fg, &input.title);
        ui.space(t.m.gap);
        ui.field(&input.field, "Type here", true);
        ui.note(if !state.online {
            "Offline. Retry with Enter when online"
        } else if input.field.is_masked() {
            "Password sent over plain TCP"
        } else if input.active(&state.gui) {
            "Kodi is waiting for input"
        } else {
            "Open a text field in Kodi first"
        });
        return;
    }
    let full = state.gui.id == Some(VIDEO_WINDOW);
    let media_view = full || state.gui.id == Some(12006);
    let media = state.player.as_ref().filter(|_| media_view);
    let space = KeyHint::new("Space", if state.playing() { "pause" } else { "play" });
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
            &format!("{}  ·  {}", active.host, active.port),
        );
        ui.note("Commands are dropped while offline");
    } else {
        beside_art(app, ui, t.m.pill_h + 2 * t.m.margin_v, |ui| {
            if let Some(player) = media {
                playing(player, ui, false);
            } else {
                let gui = &state.gui;
                let window = if gui.window.is_empty() {
                    "Kodi"
                } else {
                    &gui.window
                };
                let control = if gui.control.is_empty() {
                    "No selection"
                } else {
                    &gui.control
                };
                if let Some(player) = &state.player {
                    line(ui, t.f.small_bold, t.m.note_h, t.c.accent, window);
                    line(ui, t.f.title, t.m.head_h, t.c.fg, control);
                    ui.space(t.m.margin_v);
                    playing(player, ui, true);
                } else {
                    ui.space(t.m.margin_v);
                    line(ui, t.f.body_bold, t.m.head_h, t.c.accent, window);
                    ui.space(t.m.gap);
                    ui.text_max(control, 2);
                }
            }
        });
    }
    ui.space((ui.rest().h - t.m.pill_h - 2 * t.m.margin_v).max(0));
    if !state.online {
        let extra = if cfg.instances.len() > 1 {
            KeyHint::new("w", "switch")
        } else {
            KeyHint::new("Fn h", "help")
        };
        ui.keys(&[KeyHint::new("p", "settings"), extra]);
    } else if full {
        ui.keys(&[
            space,
            KeyHint::new("z c", "seek"),
            KeyHint::new("Enter", "OSD"),
        ]);
    } else if media.is_some() {
        ui.keys(&[
            space,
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
