use crate::{
    protocol::{Kind, VIDEO_WINDOW, VISUALISATION},
    settings::{Editor, Panel, MAC, PASSWORD, USER},
    state::Playback,
    Remote,
};
use gh0st_app::gfx::{
    icon::{self, IconSize},
    Color, Font, Image, Rect,
};
use gh0st_app::prelude::*;

pub fn line(ui: &mut Ui, font: Font, h: i32, color: Color, text: &str) {
    let (x, w) = ui.column();
    let y = ui.take(h).y + (h + font.cap()) / 2;
    font.draw_elided(ui.canvas(), x, y, text, w, color);
}

fn settings(s: &Editor, count: usize, ui: &mut Ui) {
    let first = count == 0;
    if matches!(s.focus, USER | PASSWORD) {
        ui.note("Kodi web server · User name");
        ui.field(&s.fields[USER], "kodi", s.focus == USER);
        ui.note("Password");
        ui.field(
            &s.fields[PASSWORD],
            "Empty if Kodi has none",
            s.focus == PASSWORD,
        );
        ui.note("Sent without encryption. Tab continues to wake MAC.");
        return;
    }
    if s.focus == MAC {
        ui.note("Wake on LAN · MAC address");
        ui.field(&s.fields[MAC], "Optional · 12 hex digits", true);
        ui.note("Learned automatically on a local network. Tab returns to host.");
        return;
    }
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
    ui.note(if first {
        "Use a trusted network. No encryption."
    } else {
        "Tab after HTTP: login and wake MAC"
    });
}

fn clock(seconds: f64) -> String {
    let s = seconds as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn playing(p: &Playback, ui: &mut Ui, compact: bool, logo: Option<&Image>) {
    let t = *ui.theme();
    let (x, w) = ui.column();
    if p.channel || p.radio() {
        let status = if p.speed == 0 {
            "Paused"
        } else if p.radio() {
            "Live radio"
        } else {
            "Live TV"
        };
        let top = ui.rest().y;
        line(ui, t.f.small_bold, t.m.note_h, t.c.accent, status);
        let (font, height, ink) = if compact {
            (t.f.body, t.m.text_h, t.c.muted)
        } else {
            ui.space(t.m.gap);
            (t.f.title, t.m.head_h, t.c.fg)
        };
        let row = ui.take(height);
        let mut inset = 0;
        if let Some(img) = logo {
            // Never shorten the station name for the logo. In full screen
            // there is also room beside the status, above the title.
            if img.w + t.m.gap + font.measure(&p.media.title) <= w {
                let offset = (height - img.h) / 2 + if compact { t.m.gap / 2 } else { 0 };
                ui.canvas().image(x, row.y + offset, img);
                inset = img.w + t.m.gap;
            } else if !compact && t.f.small_bold.measure(status) + t.m.gap + img.w <= w {
                ui.canvas().image(x + w - img.w, top - t.m.gap, img);
            }
        }
        let y = row.y + (height + font.cap()) / 2;
        font.draw_elided(ui.canvas(), x + inset, y, &p.media.title, w - inset, ink);
        if !compact {
            if p.channel && !p.media.detail.is_empty() {
                line(ui, t.f.small, t.m.note_h - 2, t.c.muted, &p.media.detail);
            }
            ui.space(t.m.gap);
        }
        return;
    }
    let elapsed = p.elapsed();
    let status = match p.speed {
        0 => "Paused".into(),
        1 if p.live => "Live TV".into(),
        1 => "Playing".into(),
        rate => format!("Playing {rate}×"),
    };
    let time = if !p.timed() {
        String::new()
    } else if p.total > 0. {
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
    let status_width = left - x - t.m.gap;
    if status_width < t.f.small_bold.measure(&status) && matches!(p.speed, 0 | 1) && !p.live {
        let name = if p.speed == 0 { "pause" } else { "play" };
        icon::draw(
            ui.canvas(),
            name,
            IconSize::Bar,
            x,
            y - (16 + t.f.small.cap()) / 2,
            t.c.accent,
        );
    } else {
        t.f.small_bold
            .draw_elided(ui.canvas(), x, y, &status, status_width, t.c.accent);
    }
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
        line(ui, t.f.body, t.m.text_h, t.c.muted, &p.media.detail);
        ui.space(t.m.gap);
    }
    if !p.timed() {
        return;
    }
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

fn classic_pad(ui: &mut Ui, right: i32, center: i32) -> i32 {
    use crate::protocol::KeyAction::*;
    const W: i32 = 36;
    const H: i32 = 24;
    const GAP: i32 = 3;
    let w = 3 * W + 2 * GAP;
    let top = center - (3 * H + 2 * GAP) / 2;
    let t = *ui.theme();
    let font = t.f.small_bold;
    for (col, row, action, letter, symbol) in [
        (1, 0, Up, "R", "chevron-up"),
        (0, 1, Left, "D", "chevron-left"),
        (1, 1, Select, "F", "OK"),
        (2, 1, Right, "G", "chevron-right"),
        (0, 2, Back, "Z", "corner-down-left"),
        (1, 2, Down, "X", "chevron-down"),
        (2, 2, Context, "C", "menu"),
    ] {
        let x = right - w + col * (W + GAP);
        let y = top + row * (H + GAP);
        let tile = Rect::new(x, y, W, H);
        let (bg, ink) = match action {
            Select => (t.c.accent, t.c.accent_fg),
            Back | Context => (t.c.surface, t.c.fg),
            _ => (t.c.border, t.c.fg),
        };
        let baseline = y + (H + font.cap()) / 2;
        let c = ui.canvas();
        c.round_rect(tile, t.m.radius, bg);
        font.draw(c, x + 4, baseline, letter, ink);
        if action == Select {
            font.draw(c, x + 16, baseline, symbol, ink);
        } else {
            icon::draw(
                c,
                symbol,
                IconSize::Bar,
                x + 16,
                y + (H - 16) / 2,
                t.c.accent,
            );
        }
        ui.hit(tile, Target::Command(action as u32));
    }
    w
}

pub fn beside_preview(app: &Remote, ui: &mut Ui, bottom: i32, draw: impl FnOnce(&mut Ui)) {
    let r = ui.area();
    let h = r.h - bottom;
    let right = r.right() - ui.theme().m.margin;
    let remote = matches!(app.panel, Panel::Remote);
    let details = matches!(app.panel, Panel::Details);
    let logo = app.logo.image().filter(|_| remote || details);
    let width = if app.config.classic && remote {
        classic_pad(ui, right, r.y + h / 2)
    } else if let Some(scene) = app.scene.image().filter(|_| details) {
        const GAP: i32 = 4;
        let (scene, room) = (&scene.0, h - scene.0.h - GAP);
        let cover = match logo {
            // The mark of a station is known by its small size too.
            Some(l) if l.full.h > room => Some(&l.small),
            Some(l) => Some(&l.full),
            None => app.art.image(),
        };
        let above = cover.filter(|c| c.h <= room);
        // Without room for both, the cover alone.
        let column: Vec<_> = match (above, cover) {
            (None, Some(cover)) => vec![cover],
            _ => above.into_iter().chain([scene]).collect(),
        };
        let width = column.iter().map(|i| i.w).max().unwrap_or(0);
        let tall: i32 = column.iter().map(|i| i.h + GAP).sum::<i32>() - GAP;
        let mut y = r.y + (h - tall) / 2;
        for img in column {
            ui.canvas().image(right - (width + img.w) / 2, y, img);
            y += img.h + GAP;
        }
        width
    } else if let Some(img) = logo.map(|l| &l.full).or_else(|| app.art.image()) {
        ui.canvas().image(right - img.w, r.y + (h - img.h) / 2, img);
        img.w
    } else {
        return draw(ui);
    };
    ui.region(Rect::new(r.x, r.y, right - width - r.x, h), draw);
}

fn channels(app: &Remote, ui: &mut Ui) {
    let state = &app.client.state;
    let list = &state.channels.list;
    let radio = state.channels.kind == Kind::Audio;
    if state.online && state.tune != crate::state::Tune::Opening && !list.failed {
        if let Some(selected) = list.selected() {
            let now = app.client.now();
            let t = *ui.theme();
            let area = ui.area();
            let h = 4 * t.m.row_h;
            ui.region(Rect::new(area.x, area.y, area.w, h), |ui| {
                let rows: Vec<_> = list.rows().map(|e| Row::text(&e.title)).collect();
                ui.list(&list.list, &rows);
                // SDK row_body with no icon places the label 9 px inside
                // the row. Only use space left after its full measured width.
                let first = list.list.first();
                let right = area.right() - t.m.margin - t.m.scrollbar_w - 8;
                for (n, item) in list.rows().skip(first).take(4).enumerate() {
                    let Some(show) = item.current(now) else {
                        continue;
                    };
                    let font = if first + n == list.list.selected() {
                        t.f.body_bold
                    } else {
                        t.f.body
                    };
                    let x = area.x + t.m.margin + 9 + font.measure(&item.title) + 12;
                    if right - x >= t.f.body.measure("A…") {
                        let y = area.y + n as i32 * t.m.row_h + (t.m.row_h + t.f.body.cap()) / 2;
                        t.f.body
                            .draw_elided(ui.canvas(), x, y, &show.title, right - x, t.c.muted);
                    }
                }
            });
            let strip = Rect::new(area.x, area.y + h, area.w, area.h - h);
            let image = app
                .poster
                .image()
                .filter(|_| selected.picture(now).is_some());
            ui.region(strip, |ui| {
                programme_strip(ui, selected.current(now), now, image.map(|i| &i.0), radio)
            });
            return;
        }
    }
    ui.note(match (app.config.instances.len() > 1, radio) {
        (true, true) => "Radio    Tab to TV",
        (true, false) => "TV channels    Tab to Radio",
        (false, true) => "Tab to TV    F to play",
        (false, false) => "Tab to Radio    F to play",
    });
    if !state.online {
        ui.heading("Offline");
        ui.note("Waiting for Kodi");
    } else if state.tune == crate::state::Tune::Opening {
        ui.heading("Opening channel…");
        ui.note("Esc to return to the remote");
    } else if list.failed {
        ui.heading("Channels unavailable");
        ui.note("Check Kodi PVR and HTTP control");
    } else if list.empty() && list.loading {
        ui.heading("Loading channels…");
        ui.note("Type now. Press Enter when listed.");
    } else if list.empty() {
        ui.heading(if radio {
            "No radio stations"
        } else {
            "No TV channels"
        });
        ui.note("Check PVR in Kodi");
    } else {
        ui.heading("No matching channel");
        ui.note("Try another number or name");
    }
}

fn programme_strip(
    ui: &mut Ui,
    show: Option<&crate::programme::Programme>,
    now: i64,
    image: Option<&Image>,
    radio: bool,
) {
    let t = *ui.theme();
    let area = ui.area();
    let mut x = area.x + t.m.margin;
    let right = area.right() - t.m.margin;
    let c = ui.canvas();
    c.fill(area, t.c.surface);
    if let Some(img) = image {
        c.image(x, area.y + (area.h - img.h) / 2, img);
        x += img.w + 2 * t.m.gap;
    }
    let tab = if radio { "Tab to TV" } else { "Tab to Radio" };
    let f = t.f.small;
    let tab_x = right - f.measure(tab);
    if let Some(p) = show {
        let y = area.bottom() - 1;
        t.f.small_bold
            .draw_elided(c, x, y - 14, &p.title, right - x, t.c.fg);
        let times = p.times();
        f.draw(c, x, y, &times, t.c.muted);
        x += f.measure(&times) + 8;
        let width = tab_x - 8 - x;
        let bar = Rect::new(x, y - 6, width, 3);
        c.fill(bar, t.c.border);
        c.fill(
            Rect::new(x, bar.y, p.progress(now, width), bar.h),
            t.c.accent,
        );
        f.draw(c, tab_x, y, tab, t.c.accent);
    } else {
        let y = area.y + (area.h + f.cap()) / 2;
        f.draw(
            c,
            x,
            y,
            if radio {
                "Radio   F to play"
            } else {
                "TV   F to play"
            },
            t.c.muted,
        );
        f.draw(c, tab_x, y, tab, t.c.accent);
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
    catalogue(app, ui, fav, None);
}

fn recent(app: &Remote, ui: &mut Ui) {
    let list = &app.client.state.recent;
    if list.selected().is_some() {
        catalogue(app, ui, list, None);
    } else if list.empty() {
        ui.heading("Nothing here yet");
        ui.note("Shows what you open from this app");
    } else {
        ui.heading("No matches");
    }
}

fn catalogue(app: &Remote, ui: &mut Ui, fav: &crate::favourites::Catalogue, youtube: Option<bool>) {
    let rows: Vec<_> = fav
        .rows()
        .map(|f| {
            let icon = if f.kind() == Kind::Audio && app.client.state.browser.at_root() {
                "music"
            } else if f.folder() {
                "folder"
            } else if youtube.is_some_and(|yt| f.confirm(yt)) {
                "triangle-alert"
            } else {
                "play"
            };
            let row = Row::text(&f.title).icon(icon);
            if youtube.is_some() {
                row.plain()
            } else {
                row
            }
        })
        .collect();
    let r = ui.area();
    let t = *ui.theme();
    let image = app.art.image();
    let title = fav.selected().map_or("", |item| item.title.as_str());
    // SDK row_body: 4 px before the icon, 9 before the label, 8 on the right.
    let label_width = r.w
        - image.map_or(0, |img| img.w + t.m.margin)
        - 2 * t.m.margin
        - t.m.scrollbar_w
        - t.m.row_icon
        - (4 + 9 + 8);
    if t.f.body_bold.measure(title) <= label_width {
        return beside_preview(app, ui, 0, |ui| ui.list(&fav.list, &rows));
    }

    // Keep the full height of the list. The static caption also works with
    // system animations disabled and when Kodi has no thumbnail.
    let width = r.w / 2 - t.m.margin;
    let x = r.x + r.w - width - t.m.margin;
    ui.region(Rect::new(r.x, r.y, x - r.x, r.h), |ui| {
        ui.list(&fav.list, &rows)
    });
    let font = t.f.small;
    let pitch = font.cap() + 5;
    let art_h = image.map_or(0, |img| img.h + 4);
    let count = ((r.h - art_h - 4) / pitch).max(1) as usize;
    let mut lines: Vec<_> = font
        .wrap(title, width)
        .iter()
        .flat_map(|line| font.wrap_chars(line, width))
        .take(count + 1)
        .collect();
    if lines.len() > count {
        lines.truncate(count);
        lines[count - 1].push('…');
    }
    let mut y = r.y + (r.h - art_h - lines.len() as i32 * pitch) / 2;
    if let Some(img) = image {
        ui.canvas().image(x + (width - img.w) / 2, y, img);
        y += art_h;
    }
    for line in lines {
        font.draw_elided(
            ui.canvas(),
            x,
            y + (pitch + font.cap()) / 2,
            &line,
            width,
            t.c.fg,
        );
        y += pitch;
    }
}

fn addons(app: &Remote, ui: &mut Ui) {
    let browser = &app.client.state.browser;
    let t = *ui.theme();
    if let Some(message) = browser.error {
        ui.heading("Unavailable");
        ui.note(message);
        return;
    }
    // Same split as the channel list: four rows and one line about Tab.
    let area = ui.area();
    let tab = browser.tab();
    let h = tab.map_or(area.h, |_| 4 * t.m.row_h);
    ui.region(Rect::new(area.x, area.y, area.w, h), |ui| {
        if browser.loading.is_some() {
            line(ui, t.f.title, t.m.head_h, t.c.fg, browser.title());
            ui.space(t.m.gap);
            ui.progress("Loading…", None, browser.phase);
            ui.note("T to filter while loading");
        } else if let Some(list) = browser.visible() {
            if list.selected().is_some() {
                return catalogue(app, ui, list, browser.current().map(|l| l.youtube));
            }
            let kind = browser.kind.filter(|_| tab.is_some());
            ui.heading(match kind {
                _ if list.empty() && tab.is_some() => "No add-ons enabled",
                _ if list.empty() => "Empty folder",
                Some(Kind::Audio) if list.kind_empty() => "No music add-ons",
                Some(Kind::Video) if list.kind_empty() => "No video add-ons",
                _ => "No matches",
            });
            match kind {
                Some(Kind::Audio) => ui.note("Press Tab twice for all add-ons"),
                Some(Kind::Video) => ui.note("Press Tab for all add-ons"),
                None => {}
            }
        }
    });
    if let Some((shown, next)) = tab {
        let strip = Rect::new(area.x, area.y + h, area.w, area.h - h);
        let f = t.f.small;
        let y = strip.y + (strip.h + f.cap()) / 2;
        let c = ui.canvas();
        c.fill(strip, t.c.surface);
        f.draw(c, strip.x + t.m.margin, y, shown, t.c.muted);
        let x = strip.right() - t.m.margin - f.measure(next);
        f.draw(c, x, y, next, t.c.accent);
    }
}

pub fn draw(app: &Remote, ui: &mut Ui) {
    let state = &app.client.state;
    let t = *ui.theme();
    let cfg = &app.config;
    match &app.panel {
        Panel::Power(list) | Panel::Timer(list) => return app.draw_power(list, ui),
        Panel::Addons if state.input.is_none() => return addons(app, ui),
        Panel::Favourites => return favourites(app, ui),
        Panel::Channels => return channels(app, ui),
        Panel::Learn => return app.draw_learn(ui),
        Panel::Camera => return app.draw_camera(ui),
        Panel::Buttons(list) => return app.draw_buttons(list, ui),
        Panel::Pick => return app.draw_pick(ui),
        Panel::Details => return app.draw_details(ui),
        Panel::Screen => return app.draw_screen(ui),
        Panel::Explorer => return app.draw_explorer(ui),
        Panel::Intercom => return app.draw_intercom(ui),
        Panel::Fanart => return app.draw_gallery(ui),
        Panel::Recent => return recent(app, ui),
        Panel::Log => return app.client.log.draw(state.online, ui),
        Panel::Found => return app.discover.draw(cfg, ui),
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
            ui.note(&format!("F to edit   ·   Seek step {} s", cfg.step));
            return ui.list(list, &rows);
        }
        Panel::Remote | Panel::Addons => {}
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
    let media_view = full || state.gui.id == Some(VISUALISATION);
    let media = state.player.as_ref().filter(|_| media_view);
    let space = KeyHint::new("Space", if state.playing() { "pause" } else { "play" });
    if !state.online {
        let bottom = t.m.pill_h + 2 * t.m.margin_v;
        // A host that is only waking up refuses for a while, too.
        let refused = app.client.refused() && !app.client.waking();
        beside_preview(app, ui, bottom, |ui| {
            ui.space(t.m.margin_v);
            ui.heading(if app.client.waking() {
                "Waiting for Kodi…"
            } else if refused {
                "Connection refused"
            } else if app.client.connecting() {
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
            ui.note(if refused && cfg.classic {
                "Allow control from other systems in Kodi"
            } else if refused {
                "Is Kodi running? Allow control from other systems in its settings"
            } else if cfg.classic {
                "Offline. Keys dropped"
            } else {
                "Commands are dropped while offline"
            });
        });
        ui.space((ui.rest().h - bottom).max(0));
        let extra = if cfg.instances.len() > 1 {
            KeyHint::new("w", "switch")
        } else {
            KeyHint::new("Fn h", "help")
        };
        if active.mac.is_some() && !app.client.waking() {
            ui.keys(&[
                KeyHint::new("3", "wake Kodi"),
                KeyHint::new("p", "settings"),
                extra,
            ]);
        } else {
            ui.keys(&[KeyHint::new("p", "settings"), extra]);
        }
        return;
    }
    if let Some(background) = app.background.image() {
        background.draw(ui.canvas());
    }
    let hints_h = 2 * (t.m.pill_h + t.m.margin_v);
    let logo = app.logo.image().filter(|_| cfg.classic).map(|l| &l.small);
    beside_preview(app, ui, hints_h, |ui| {
        if let Some(player) = media {
            playing(player, ui, false, logo);
            if state.full_channel() {
                ui.keys(&[KeyHint::new(
                    "r x",
                    if player.radio() {
                        "station +/-"
                    } else {
                        "channel +/-"
                    },
                )]);
            }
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
                line(ui, t.f.title, t.m.text_h, t.c.fg, control);
                playing(player, ui, true, logo);
            } else {
                ui.space(t.m.margin_v);
                line(ui, t.f.body_bold, t.m.head_h, t.c.accent, window);
                ui.space(t.m.gap);
                ui.text_max(control, 2);
            }
        }
    });
    ui.space((ui.rest().h - hints_h).max(0));
    if full {
        ui.keys(&[space, KeyHint::new("d g", "seek"), KeyHint::new("f", "OSD")]);
    } else if media.is_some_and(Playback::radio) {
        ui.keys(&[space, KeyHint::new("s", "stop"), KeyHint::new("f", "OK")]);
    } else if media.is_some() {
        ui.keys(&[space, KeyHint::new("j l", "seek"), KeyHint::new("f", "OK")]);
    } else if cfg.classic {
        ui.keys(&[
            KeyHint::new("0", "favourites"),
            KeyHint::new("Tab", "cover"),
        ]);
    } else {
        ui.keys(&[
            KeyHint::new("r x d g", "move"),
            KeyHint::new("f", "OK"),
            KeyHint::new("z", "back"),
            KeyHint::new("0", "fav"),
        ]);
    }
    let volume = state.volume.map(|n| format!("volume {n}%"));
    ui.keys(&[
        KeyHint::new("v b", volume.as_deref().unwrap_or("volume")),
        KeyHint::new("m", if state.muted { "MUTED" } else { "mute" }),
        KeyHint::new("1", "TV"),
        KeyHint::new("9", "CH"),
    ]);
}
