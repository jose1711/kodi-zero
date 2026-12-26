//! The app menu and Help. Key 8 opens the menu in every app, Fn+H opens
//! Help. The SDK builds both from the commands of the page in front, and
//! adds Help, Home and Close app to the menu. The rules are in docs/design.md.

use crate::command::{Command, Commands, Hit, Kind, Step};
use crate::hit::{HitMap, Target};
use crate::key;
use gh0st_core::keys::{Key as RawKey, Nav, State, code};
use gh0st_ui::icon::{self, IconSize};
use gh0st_ui::marquee::Marquee;
use gh0st_ui::widgets::{self, Trailing};
use gh0st_ui::{Canvas, Rect, Theme};
use std::cell::Cell;

/// Ids of the rows the SDK adds. Pages keep their ids below these.
pub(crate) const HELP: u32 = u32::MAX - 1;
pub(crate) const HOME: u32 = u32::MAX - 2;
pub(crate) const CLOSE_APP: u32 = u32::MAX;

/// The list number the menu's rows carry as pointer targets: no page's.
pub(crate) const MENU_LIST: u8 = u8::MAX;
/// An overlay's own ground, as a pointer target: a press there does
/// nothing, where a press off it closes the overlay.
pub(crate) const COVER: u32 = u32::MAX;

/// What a key in the menu asks of the runtime.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Out {
    Nothing,
    Close,
    /// Run a page command; `close` shuts the menu first.
    Run {
        id: u32,
        step: Step,
        close: bool,
    },
    /// Pin a row or let it go. The menu stays.
    Pin {
        id: u32,
        on: bool,
    },
    Help,
    /// Enter on a choice with options: its full list.
    Choose(u32),
    /// Ask the shell to go home, as Fn+Tab does.
    Home,
    Quit,
}

enum Line {
    Head(&'static str),
    /// A menu row, by its place in `rows`.
    Item(usize),
}

pub(crate) struct Menu {
    pub owner: usize,
    /// Close app is offered.
    closable: bool,
    /// Home is offered: the shell takes it.
    home: bool,
    cmds: Commands,
    /// Only the rows that were pinned when it opened.
    only: Option<Vec<u32>>,
    /// The menu's rows in display order, as indices into `cmds`.
    rows: Vec<usize>,
    lines: Vec<Line>,
    sel: usize,
    /// The selected row asks first, and Enter was pressed once.
    armed: bool,
    /// The last row changed in place.
    changed: Option<u32>,
    first: Cell<usize>,
    visible_rows: Cell<usize>,
    paging: bool,
}

impl Menu {
    /// `closable` adds Close app, `home` the Home row a shell takes.
    pub fn new(
        owner: usize,
        cmds: Commands,
        select: Option<u32>,
        closable: bool,
        home: bool,
    ) -> Menu {
        let mut m = Menu {
            owner,
            closable,
            home,
            cmds: Commands::new(),
            only: None,
            rows: Vec::new(),
            lines: Vec::new(),
            sel: 0,
            armed: false,
            changed: None,
            first: Cell::new(0),
            visible_rows: Cell::new(1),
            paging: false,
        };
        m.refresh(cmds);
        if let Some(id) = select {
            m.select_id(id);
        }
        m
    }

    /// Leaves only the pinned rows. False when there are none.
    pub fn pinned_only(&mut self) -> bool {
        let pinned = self.cmds.iter().filter(|c| c.in_menu() && c.pinned == Some(true));
        let ids: Vec<u32> = pinned.map(|c| c.id).collect();
        if ids.is_empty() {
            return false;
        }
        self.only = Some(ids);
        self.sel = 0;
        self.first.set(0);
        self.rest();
        let cmds = std::mem::replace(&mut self.cmds, Commands::new());
        self.show(cmds);
        true
    }

    /// The selected row's pin, if it may have one.
    pub fn pin(&self) -> Option<bool> {
        self.selected().and_then(|c| c.pinned)
    }

    /// New commands from the page, after a change: the selection stays on
    /// the same command.
    pub fn refresh(&mut self, mut cmds: Commands) {
        let keep = self.selected().map(|c| c.id);
        let grouped = cmds.iter().any(|c| c.in_menu() && !c.group.is_empty());
        cmds.group(if grouped { "App" } else { "" });
        cmds.add(Command::action(HELP, "Help").opens());
        if self.home {
            cmds.add(Command::action(HOME, "Home"));
        }
        if self.closable {
            cmds.add(Command::action(CLOSE_APP, "Close app").confirm());
        }
        self.show(cmds);
        if let Some(id) = keep {
            self.select_id(id);
        }
    }

    fn show(&mut self, mut cmds: Commands) {
        if let Some(ids) = &self.only {
            // The page may offer none of them by now. Then show all it has.
            if cmds.iter().any(|c| ids.contains(&c.id)) {
                cmds.list.retain(|c| ids.contains(&c.id));
            } else {
                self.only = None;
            }
        }
        self.cmds = cmds;
        self.rows.clear();
        self.lines.clear();
        let mut groups: Vec<&'static str> = Vec::new();
        for c in self.cmds.iter().filter(|c| c.in_menu()) {
            if !groups.contains(&c.group) {
                groups.push(c.group);
            }
        }
        for g in groups {
            if !g.is_empty() {
                self.lines.push(Line::Head(g));
            }
            for (i, c) in self.cmds.list.iter().enumerate() {
                if c.in_menu() && c.group == g {
                    self.lines.push(Line::Item(self.rows.len()));
                    self.rows.push(i);
                }
            }
        }
        self.sel = self.sel.min(self.rows.len() - 1);
    }

    /// The app leaves the front: a row that asked for a second press asks
    /// again.
    pub fn rest(&mut self) {
        self.armed = false;
        self.paging = false;
    }

    fn select_id(&mut self, id: u32) {
        if let Some(r) = self.rows.iter().position(|&i| self.cmds.list[i].id == id) {
            self.sel = r;
        }
    }

    fn selected(&self) -> Option<&Command> {
        self.rows.get(self.sel).map(|&i| &self.cmds.list[i])
    }

    /// Command `id`, for its full list.
    pub fn command(&self, id: u32) -> Option<&Command> {
        self.cmds.iter().find(|c| c.id == id)
    }

    pub fn selected_id(&self) -> Option<u32> {
        self.selected().map(|c| c.id)
    }

    /// The setting changed in place last, if the selection is still on it.
    pub fn changed(&self) -> Option<u32> {
        self.changed.filter(|&id| self.selected_id() == Some(id))
    }

    pub fn key(&mut self, k: &RawKey) -> Out {
        let out = self.key_inner(k);
        if let Out::Run {
            id, close: false, ..
        } = out
        {
            self.changed = Some(id);
        }
        out
    }

    /// How many rows lie past the selection, down or up: as far as a
    /// wheel goes. The arrows wrap; a wheel stops at the ends.
    pub fn room(&self, down: bool) -> usize {
        match down {
            true => self.rows.len().saturating_sub(self.sel + 1),
            false => self.sel,
        }
    }

    fn key_inner(&mut self, k: &RawKey) -> Out {
        if k.state == State::Release {
            return Out::Nothing;
        }
        // F and Z are arrows here, so only Enter picks and Esc closes.
        let nav = key::menu_nav(k);
        if let Some(nav) = nav {
            let n = self.rows.len();
            match nav {
                Nav::Up => self.sel = (self.sel + n - 1) % n,
                Nav::Down => self.sel = (self.sel + 1) % n,
                Nav::Left | Nav::Right => {
                    // A held page key must not edit a value it lands on.
                    if k.state == State::Press {
                        self.paging = self
                            .selected()
                            .is_some_and(|c| matches!(c.kind, Kind::Action));
                    }
                    if !self.paging {
                        return self.step(if nav == Nav::Left {
                            Step::Prev
                        } else {
                            Step::Next
                        });
                    }
                    let page = self.visible_rows.get();
                    self.sel = if nav == Nav::Left {
                        self.sel.saturating_sub(page)
                    } else {
                        (self.sel + page).min(n - 1)
                    };
                }
            }
            self.armed = false;
            return Out::Nothing;
        }
        if k.state == State::Repeat {
            return Out::Nothing;
        }
        if k.code == code::ESC {
            if self.armed {
                self.armed = false;
                return Out::Nothing;
            }
            return Out::Close;
        }
        if k.code == code::ENTER {
            return self.pick(Step::Run);
        }
        if k.ch == Some('6') && !k.ctrl && !k.alt && !k.fn_ {
            if let Some((c, on)) = self.selected().and_then(|c| Some((c, c.pinned?))) {
                return Out::Pin { id: c.id, on: !on };
            }
        }
        match self.cmds.accelerator(k) {
            Some(hit) => self.accelerate(hit),
            None => Out::Nothing,
        }
    }

    fn accelerate(&mut self, hit: Hit) -> Out {
        if let Some(r) = self.rows.iter().position(|&i| i == hit.index) {
            if r != self.sel {
                self.armed = false;
            }
            self.sel = r;
        }
        self.pick(hit.step)
    }

    /// Left or Right: steps a toggle or a choice in place.
    fn step(&mut self, step: Step) -> Out {
        match self.selected() {
            Some(c) if c.stays() && c.is_on() => Out::Run {
                id: c.id,
                step,
                close: false,
            },
            _ => Out::Nothing,
        }
    }

    /// Enter or a row's key.
    fn pick(&mut self, step: Step) -> Out {
        let Some(c) = self.selected() else {
            return Out::Nothing;
        };
        if !c.is_on() {
            return Out::Nothing;
        }
        let id = c.id;
        let close = !c.stays();
        match c.kind {
            Kind::Action => {
                if c.confirms() && !self.armed {
                    self.armed = true;
                    return Out::Nothing;
                }
                self.armed = false;
                match id {
                    HELP => Out::Help,
                    HOME => Out::Home,
                    CLOSE_APP => Out::Quit,
                    _ => Out::Run {
                        id,
                        step: Step::Run,
                        close: true,
                    },
                }
            }
            Kind::Toggle(_) => Out::Run { id, step, close },
            Kind::Choice(_) if step == Step::Run && !c.options.is_empty() => Out::Choose(id),
            Kind::Choice(_) => Out::Run {
                id,
                step: if step == Step::Run { Step::Next } else { step },
                close,
            },
        }
    }

    fn line_h(&self, t: &Theme, l: &Line) -> i32 {
        match l {
            Line::Head(_) => t.m.menu_head_h,
            Line::Item(_) => t.m.menu_row_h,
        }
    }

    /// The first line to draw, so the selection and its heading show.
    fn scroll(&self, t: &Theme, h: i32) -> usize {
        let at = self
            .lines
            .iter()
            .position(|l| matches!(l, Line::Item(r) if *r == self.sel))
            .unwrap_or(0);
        let mut first = self.first.get().min(at);
        if first == at && first > 0 && matches!(self.lines[first - 1], Line::Head(_)) {
            first -= 1;
        }
        let span = |a: usize| -> i32 { self.lines[a..=at].iter().map(|l| self.line_h(t, l)).sum() };
        while first < at && span(first) > h {
            first += 1;
        }
        // Fill the panel: no gap below the last line.
        loop {
            let below: i32 = self.lines[first..].iter().map(|l| self.line_h(t, l)).sum();
            if first == 0 || below + self.line_h(t, &self.lines[first - 1]) > h {
                break;
            }
            first -= 1;
        }
        self.first.set(first);
        first
    }

    /// The menu over `panel`, with its rows marked in `hits` for a pointer.
    /// Given `slide`, the selected row's label slides once when too long.
    pub fn draw(
        &self,
        c: &mut Canvas,
        t: &Theme,
        panel: Rect,
        hits: &mut HitMap,
        slide: Option<&Marquee>,
    ) {
        let keys: Vec<String> = self
            .rows
            .iter()
            .map(|&i| self.cmds.list[i].keys_text())
            .collect();
        let keys_w = keys
            .iter()
            .map(|k| widgets::pills_w(t, k))
            .max()
            .unwrap_or(0)
            .min(t.m.keys_col_max);
        // A column for the pins, once there is one.
        let pin = |i: usize| self.cmds.list[i].pinned == Some(true);
        let pin_w = if self.rows.iter().any(|&i| pin(i)) { 14 } else { 0 };
        c.set_clip(panel);
        c.fill(panel, t.c.bg);
        let x = panel.x + t.m.margin;
        let w = panel.w - 2 * t.m.margin - t.m.scrollbar_w;
        let (top, h) = (panel.y + 2, panel.h - 4);
        let first = self.scroll(t, h);
        let mut y = top;
        let mut shown = 0;
        let mut rows = 0;
        for line in &self.lines[first..] {
            let lh = self.line_h(t, line);
            if y + lh > top + h {
                break;
            }
            let r = Rect::new(x, y, w, lh);
            match *line {
                Line::Head(g) => widgets::section(c, t, Rect::new(x, y + 2, w, lh - 2), g),
                Line::Item(n) => {
                    rows += 1;
                    let cmd = &self.cmds.list[self.rows[n]];
                    let selected = n == self.sel;
                    let row = self.row(t, cmd, selected);
                    let dim = !cmd.is_on();
                    let side = keys_w + pin_w;
                    widgets::menu_row(c, t, r, &row, &keys[n], side, selected, dim, slide);
                    if pin(self.rows[n]) {
                        let s = IconSize::Tiny as i32;
                        let left = r.right() - 8 - keys_w - pin_w;
                        icon::draw(c, "pin", IconSize::Tiny, left, r.y + (r.h - s) / 2, t.c.accent);
                    }
                    let target = Target::Row {
                        list: MENU_LIST,
                        i: n,
                        at: self.sel,
                    };
                    hits.add(r, target);
                }
            }
            y += lh;
            shown += 1;
        }
        self.visible_rows.set(rows.max(1));
        let track = Rect::new(x, top, w, h);
        widgets::scrollbar(c, t, track, first, shown, self.lines.len());
    }

    fn row<'a>(&self, t: &Theme, cmd: &'a Command, selected: bool) -> widgets::Row<'a> {
        let trailing = match &cmd.kind {
            _ if selected && self.armed => Trailing::Armed,
            Kind::Action if cmd.opening() => Trailing::Chevron,
            Kind::Action => Trailing::None,
            Kind::Toggle(on) => Trailing::Toggle(*on),
            Kind::Choice(v) => Trailing::Choice(v),
        };
        widgets::Row {
            icon: None,
            tint: t.c.accent,
            label: &cmd.label,
            trailing,
        }
    }
}

/// A line of the Keys screen.
enum Entry {
    Head(&'static str),
    Text(String),
    Key {
        keys: String,
        label: String,
        value: String,
    },
}

/// What a key in Help asks.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SheetOut {
    Nothing,
    Back,
    /// 8: the menu, so pages that take every key can still reach it.
    Menu,
}

/// Every key of the page in front, by the mode it works in, and the keys
/// that work everywhere.
pub(crate) struct Sheet {
    lines: Vec<Entry>,
    first: usize,
    visible: Cell<usize>,
    /// The menu it came from, to go back to.
    pub menu: Option<Menu>,
}

/// Keys the OS and the SDK give every app.
const EVERYWHERE: &[(&str, &str)] = &[
    ("Fn Tab", "Switch apps"),
    ("Fn j", "Screenshot"),
    ("Fn Esc", "The Esc key itself"),
    ("Fn h", "This help"),
];

/// The heading over the chips' keys in Help. Only the CardputerZero has
/// them under its screen.
pub(crate) fn chips_head(keys_under: bool) -> &'static str {
    if keys_under {
        "Under the screen"
    } else {
        "Number keys"
    }
}

impl Sheet {
    /// `about`: the page's own words, wrapped. `under`: the chips on screen,
    /// by key, then the menu, under `chips_head`. `keys`: what Esc and Enter
    /// do here. Then the page's commands, then the keys that work everywhere.
    pub fn new<'a>(
        about: Vec<String>,
        chips_head: &'static str,
        under: Vec<(String, String)>,
        keys: Vec<(String, String)>,
        cmds: impl Iterator<Item = &'a Command>,
        menu: Option<Menu>,
    ) -> Sheet {
        let cmds: Vec<&Command> = cmds.filter(|c| !c.keys.is_empty()).collect();
        let section = |c: &Command| if c.mode.is_empty() { c.group } else { c.mode };
        let mut order: Vec<&'static str> = Vec::new();
        for c in &cmds {
            if !order.contains(&section(c)) {
                order.push(section(c));
            }
        }
        let mut lines = Vec::new();
        if about.iter().any(|l| !l.is_empty()) {
            lines.push(Entry::Head("About"));
            lines.extend(about.into_iter().map(Entry::Text));
        }
        for (head, list) in [(chips_head, under), ("Keys", keys)] {
            if list.is_empty() {
                continue;
            }
            lines.push(Entry::Head(head));
            for (keys, label) in list {
                lines.push(Entry::Key {
                    keys,
                    label,
                    value: String::new(),
                });
            }
        }
        for s in order {
            if !s.is_empty() || !lines.is_empty() {
                lines.push(Entry::Head(if s.is_empty() { "Other" } else { s }));
            }
            for c in cmds.iter().filter(|c| section(c) == s) {
                let value = match &c.kind {
                    Kind::Action => String::new(),
                    Kind::Toggle(on) => if *on { "On" } else { "Off" }.to_string(),
                    Kind::Choice(v) => v.to_string(),
                };
                lines.push(Entry::Key {
                    keys: c.keys_text(),
                    label: c.label.to_string(),
                    value,
                });
            }
        }
        lines.push(Entry::Head("Everywhere"));
        for &(keys, label) in EVERYWHERE {
            lines.push(Entry::Key {
                keys: keys.into(),
                label: label.into(),
                value: String::new(),
            });
        }
        Sheet {
            lines,
            first: 0,
            visible: Cell::new(1),
            menu,
        }
    }

    /// What Help says key `keys` does.
    #[cfg(test)]
    pub fn says(&self, keys: &str) -> Option<&str> {
        self.lines.iter().find_map(|e| match e {
            Entry::Key { keys: k, label, .. } if k == keys => Some(label.as_str()),
            _ => None,
        })
    }

    pub fn key(&mut self, k: &RawKey) -> SheetOut {
        if k.state == State::Release {
            return SheetOut::Nothing;
        }
        let page = self.visible.get().saturating_sub(1).max(1);
        let last = self.lines.len().saturating_sub(self.visible.get());
        match key::nav(k, true) {
            Some(Nav::Up) => self.first = self.first.saturating_sub(1),
            Some(Nav::Down) => self.first = (self.first + 1).min(last),
            Some(Nav::Left) => self.first = self.first.saturating_sub(page),
            Some(Nav::Right) => self.first = (self.first + page).min(last),
            None if k.state == State::Press && (key::is_back(k) || key::is_ok(k)) => {
                return SheetOut::Back;
            }
            None if k.state == State::Press && k.ch == Some('8') => return SheetOut::Menu,
            None => {}
        }
        SheetOut::Nothing
    }

    pub fn draw(&self, c: &mut Canvas, t: &Theme, panel: Rect) {
        c.set_clip(panel);
        c.fill(panel, t.c.bg);
        let x = panel.x + t.m.margin;
        let w = panel.w - 2 * t.m.margin - t.m.scrollbar_w;
        let top = panel.y + 3;
        let lh = t.m.keys_line_h;
        let visible = ((panel.h - 6) / lh).max(1) as usize;
        self.visible.set(visible);
        let first = self.first.min(self.lines.len().saturating_sub(visible));
        let keys_w = self
            .lines
            .iter()
            .filter_map(|l| match l {
                Entry::Key { keys, .. } => Some(widgets::pills_w(t, keys)),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            .min(t.m.keys_col_max);
        for (i, line) in self.lines.iter().skip(first).take(visible).enumerate() {
            let r = Rect::new(x, top + i as i32 * lh, w, lh);
            match line {
                Entry::Head(s) => widgets::section(c, t, r, s),
                Entry::Text(s) => {
                    let r = Rect::new(r.x + 9, r.y, r.w - 9, r.h);
                    widgets::text_in(c, t.f.small, r, s, t.c.fg);
                }
                Entry::Key { keys, label, value } => {
                    widgets::keys_line(c, t, r, keys, keys_w, label, value)
                }
            }
        }
        let track = Rect::new(x, top, w, visible as i32 * lh);
        widgets::scrollbar(c, t, track, first, visible, self.lines.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh0st_core::keys::Keyboard;

    fn press(c: u16) -> RawKey {
        Keyboard::new(Vec::new()).event(c, 1, 0).unwrap()
    }

    fn menu() -> Menu {
        let mut cs = Commands::new();
        cs.group("View");
        cs.add(Command::action(1, "Scroll mode"));
        cs.add(Command::choice(2, "Text size", "8x14").keys("q t"));
        cs.add(Command::toggle(3, "Top bar", true).keys("b"));
        cs.add(Command::action(4, "Scroll up").keys("f").keys_only());
        Menu::new(0, cs, None, true, false)
    }

    #[test]
    fn rows_are_grouped_and_end_with_help_and_close() {
        let m = menu();
        let ids: Vec<u32> = m.rows.iter().map(|&i| m.cmds.list[i].id).collect();
        assert_eq!(ids, [1, 2, 3, HELP, CLOSE_APP]);
        assert!(matches!(m.lines[0], Line::Head("View")));
        assert!(matches!(m.lines[4], Line::Head("App")));
    }

    #[test]
    fn choices_step_in_place_and_actions_close() {
        let mut m = menu();
        assert_eq!(
            m.key(&press(16)),
            Out::Run {
                id: 2,
                step: Step::Prev,
                close: false
            }
        );
        assert_eq!(m.selected_id(), Some(2), "a row's key selects it");
        assert_eq!(
            m.key(&press(code::RIGHT)),
            Out::Run {
                id: 2,
                step: Step::Next,
                close: false
            }
        );
        m.key(&press(code::UP));
        assert_eq!(
            m.key(&press(code::ENTER)),
            Out::Run {
                id: 1,
                step: Step::Run,
                close: true
            }
        );
    }

    #[test]
    fn printed_arrows_move_and_enter_picks() {
        let mut m = menu();
        for (c, id) in [('x', 2), ('f', 1), ('x', 2), ('r', 1)] {
            let code = gh0st_core::keys::code_for_char(c).unwrap();
            assert_eq!(m.key(&press(code)), Out::Nothing);
            assert_eq!(m.selected_id(), Some(id));
        }
        assert_eq!(m.key(&press(code::Z)), Out::Nothing);
        assert!(matches!(m.key(&press(code::ENTER)), Out::Run { id: 1, .. }));
        assert_eq!(m.key(&press(code::ESC)), Out::Close);
    }

    #[test]
    fn close_app_asks_first() {
        let mut m = menu();
        m.key(&press(code::UP));
        assert_eq!(m.key(&press(code::ENTER)), Out::Nothing);
        assert!(m.armed);
        assert_eq!(m.key(&press(code::ESC)), Out::Nothing, "Esc disarms");
        assert_eq!(m.key(&press(code::ESC)), Out::Close);
        m.key(&press(code::ENTER));
        assert_eq!(m.key(&press(code::ENTER)), Out::Quit);
    }

    #[test]
    fn the_help_row_opens_help() {
        let mut m = menu();
        m.key(&press(code::UP));
        m.key(&press(code::UP));
        assert_eq!(m.key(&press(code::ENTER)), Out::Help);
    }

    #[test]
    fn help_starts_with_the_chips_and_groups_by_mode() {
        let mut cs = Commands::new();
        cs.group("View");
        cs.add(
            Command::action(1, "Find")
                .keys("n")
                .mode("Scroll mode", false),
        );
        cs.add(
            Command::action(2, "Back")
                .keys("Shift+PgUp")
                .mode("Typing", true),
        );
        cs.add(Command::action(3, "No keys"));
        let under = vec![("5".to_string(), "Find".to_string())];
        let keys = vec![("Esc".to_string(), "Back".to_string())];
        let about = vec!["Where the data comes from.".to_string()];
        let s = Sheet::new(about, chips_head(true), under, keys, cs.iter(), None);
        assert_eq!(chips_head(false), "Number keys", "no keys under a TV");
        let heads: Vec<&str> = s
            .lines
            .iter()
            .filter_map(|l| match l {
                Entry::Head(h) => Some(*h),
                _ => None,
            })
            .collect();
        assert_eq!(
            heads,
            [
                "About",
                "Under the screen",
                "Keys",
                "Scroll mode",
                "Typing",
                "Everywhere"
            ]
        );
    }

    #[test]
    fn the_widest_row_fits() {
        let t = Theme::default();
        let mut c = Canvas::new(t.m.width, t.m.height);
        let mut cs = Commands::new();
        cs.add(Command::choice(1, "Magnify grid", "132x43").keys("r t"));
        let m = Menu::new(0, cs, None, true, false);
        let panel = Rect::new(0, t.m.bar_h, t.m.width, t.m.height - t.m.bar_h - t.m.hint_h);
        m.draw(&mut c, &t, panel, &mut HitMap::default(), None);
        let label = t.f.body_bold.measure("Magnify grid");
        let value = t.f.small.measure("132x43") + 2 * t.f.small_bold.measure("\u{203a}") + 12;
        let row = t.m.width - 2 * t.m.margin - 4 - 9 - 8;
        assert!(label + 8 + value + 6 + widgets::pills_w(&t, "r t") + 6 <= row);
    }
}
