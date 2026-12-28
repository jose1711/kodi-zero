//! The OS bars a page asks for. The page draws in what is left.

use crate::search::Search;
use gh0st_ui::widgets::Look;
use gh0st_ui::{Rect, Theme};

/// An action over one of the number keys 5, 6 or 7: an icon and one short
/// word. Pressing the key runs it. docs/design.md says when to use each
/// look; a chip never repeats Enter or Esc.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub(crate) icon: String,
    pub(crate) word: String,
    pub(crate) look: Look,
    /// A command it runs, instead of `Key::Soft`.
    pub(crate) command: Option<u32>,
    /// It runs only after its key is held, filling red: for loss of data.
    pub(crate) hold: bool,
    /// A second command for a held key. A tap then runs on release.
    pub(crate) hold_command: Option<u32>,
}

impl Chip {
    /// An icon and a word. Five letters or fewer keep the icon on a full
    /// bar. Icons are the Lucide names gh0st has built in.
    pub fn new(icon: &str, word: &str) -> Chip {
        Chip {
            icon: icon.into(),
            word: word.into(),
            look: Look::Normal,
            command: None,
            hold: false,
            hold_command: None,
        }
    }

    /// Runs the command `id` when pressed, as its keys and menu row do.
    pub fn runs(mut self, id: u32) -> Chip {
        self.command = Some(id);
        self
    }

    /// Takes something away: a red edge.
    pub fn danger(mut self) -> Chip {
        self.look = Look::Danger;
        self
    }

    /// Loses data that can't come back: red, and it runs only after its key
    /// is held 0.7 s, filling as it goes.
    pub fn hold(mut self) -> Chip {
        self.look = Look::Danger;
        self.hold = true;
        self
    }

    /// Runs the command `id` once its key is held 0.7 s. A shorter press runs
    /// the chip itself when the key comes up, so only one of the two runs.
    pub fn hold_runs(mut self, id: u32) -> Chip {
        self.hold_command = Some(id);
        self
    }

    /// Armed: pressing it again does it. Filled red.
    pub fn armed(mut self, on: bool) -> Chip {
        if on {
            self.look = Look::DangerMain;
        }
        self
    }

    /// The page's main action, when it is not on Enter.
    pub fn main(mut self) -> Chip {
        self.look = Look::Main;
        self
    }

    /// A toggle that is on.
    pub fn on(mut self, on: bool) -> Chip {
        if on {
            self.look = Look::On;
        }
        self
    }

    /// Can't be used now: drawn faint, and its key does nothing.
    pub fn disabled(mut self, off: bool) -> Chip {
        if off {
            self.look = Look::Disabled;
        }
        self
    }

    /// Working on it: "…" after the word, and no second press.
    pub fn busy(mut self, busy: bool) -> Chip {
        if busy {
            self.look = Look::Busy;
        }
        self
    }

    /// Icon, word and look, as the action bar draws them: for mockups.
    pub fn parts(&self) -> (&str, &str, Look) {
        (&self.icon, &self.word, self.look)
    }

    pub(crate) fn runs_key(&self) -> bool {
        !matches!(self.look, Look::Disabled | Look::Busy)
    }
}

/// A modifier that puts other chips over keys 4 to 7 while it is down. The
/// keyboard driver keeps a tapped Shift, Fn, Ctrl or Sym down until the next
/// key, so a tap is enough for those.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Shift,
    Fn,
    Ctrl,
    Alt,
    Sym,
}

impl Layer {
    pub const ALL: [Layer; 5] = [
        Layer::Shift,
        Layer::Fn,
        Layer::Ctrl,
        Layer::Alt,
        Layer::Sym,
    ];

    /// As printed on its key.
    pub fn name(self) -> &'static str {
        match self {
            Layer::Shift => "Shift",
            Layer::Fn => "Fn",
            Layer::Ctrl => "Ctrl",
            Layer::Alt => "Alt",
            Layer::Sym => "Sym",
        }
    }

    /// The one modifier that is down. Two at once are no layer.
    /// A key does not carry Sym, so the caller keeps track of it.
    pub(crate) fn held(k: &gh0st_core::keys::Key, sym: bool) -> Option<Layer> {
        match (k.shift, k.fn_, k.ctrl, k.alt, sym) {
            (true, false, false, false, false) => Some(Layer::Shift),
            (false, true, false, false, false) => Some(Layer::Fn),
            (false, false, true, false, false) => Some(Layer::Ctrl),
            (false, false, false, true, false) => Some(Layer::Alt),
            (false, false, false, false, true) => Some(Layer::Sym),
            _ => None,
        }
    }
}

/// Which OS bars a page shows. The top bar says where you are and shows the
/// device. The action bar under the screen has the page's chips over keys 5
/// to 7 and the menu on 8; while the page is typing it shows key hints
/// instead. Every bar left out gives its rows to the page.
///
/// ```
/// use gh0st_app::{Bars, Chip};
///
/// let list = Bars::top().chip(5, Chip::new("search", "Find"));
/// let form = Bars::top().hints([("Esc", "cancel"), ("Enter", "save")]);
/// let camera = Bars::actions()
///     .chip(5, Chip::new("zoom-out", "Out"))
///     .chip(6, Chip::new("zoom-in", "In"));
/// let game = Bars::none();
/// # let _ = (list, form, camera, game);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bars {
    pub(crate) top: bool,
    pub(crate) bottom: bool,
    /// Keys 4 to 7. A chip on 4 takes it from Back; Esc stays Back.
    pub(crate) chips: [Option<Chip>; 4],
    /// What stands there instead while a modifier is down, by [`Layer`].
    pub(crate) layers: [[Option<Chip>; 4]; 5],
    /// The menu chip on 8.
    pub(crate) menu: bool,
    /// The hint bar while typing.
    pub(crate) hints: Vec<(String, String)>,
    /// The query and its caret, while a search is active: it takes the
    /// hint bar's place.
    pub(crate) search: Option<(String, usize)>,
    /// The menu chip alone, in the bottom right corner of a full screen.
    pub(crate) corner: bool,
    /// The action bar lies over the page, which keeps the whole height.
    pub(crate) over: bool,
}

impl Bars {
    /// No bars: the page has the whole 320x170 screen. Esc, Enter and Fn+H
    /// still work; with no chip on 8, Help then 8 opens the menu.
    pub fn none() -> Bars {
        Bars {
            top: false,
            bottom: false,
            chips: [None, None, None, None],
            layers: Default::default(),
            menu: true,
            hints: Vec::new(),
            search: None,
            corner: false,
            over: false,
        }
    }

    /// The whole screen, as [`none`](Bars::none), but 8 opens the menu and
    /// its chip stands over the right rail's foot (`rail_w` wide). For a
    /// viewfinder or a game that keeps that corner for it.
    pub fn full() -> Bars {
        Bars {
            corner: true,
            ..Bars::none()
        }
    }

    /// The top bar and the action bar, with the menu on 8. The default.
    pub fn top() -> Bars {
        Bars {
            top: true,
            bottom: true,
            ..Bars::none()
        }
    }

    /// The top bar alone: a page that takes every key, as a terminal does.
    pub fn top_only() -> Bars {
        Bars {
            top: true,
            ..Bars::none()
        }
    }

    /// The action bar alone, for a full-screen page with actions.
    pub fn actions() -> Bars {
        Bars {
            bottom: true,
            ..Bars::none()
        }
    }

    /// A chip over key 5, 6 or 7. Key 4 is Back unless a page puts a chip
    /// there, for a page whose Esc is enough: the camera's Photos.
    pub fn chip(mut self, key: u8, chip: Chip) -> Bars {
        if let Some(slot) = (4..=7)
            .contains(&key)
            .then(|| &mut self.chips[(key - 4) as usize])
        {
            *slot = Some(chip);
        }
        self
    }

    /// A chip over key 4 to 7 while `layer`'s modifier is down. It runs its
    /// command at once, so give it one with [`Chip::runs`]. The menu stays on
    /// 8. While the page is typing the modifiers only type.
    pub fn layer_chip(mut self, layer: Layer, key: u8, chip: Chip) -> Bars {
        if (4..=7).contains(&key) {
            self.layers[layer as usize][(key - 4) as usize] = Some(chip);
        }
        self
    }

    /// The chips of a layer, if it has any.
    pub(crate) fn layer(&self, layer: Layer) -> Option<&[Option<Chip>; 4]> {
        Some(&self.layers[layer as usize]).filter(|l| l.iter().any(Option::is_some))
    }

    /// The action bar over the page instead of below it, on a translucent
    /// strip: the page keeps all 170 rows and must leave the foot's 20
    /// for the chips to read. For a viewfinder.
    pub fn over(mut self) -> Bars {
        self.over = true;
        self
    }

    /// No menu chip on 8, for a page under its own menu.
    pub fn no_menu(mut self) -> Bars {
        self.menu = false;
        self
    }

    /// Key hints shown while the page is typing, when digits type and no chip
    /// can run: `("Esc", "cancel"), ("Enter", "save")`. Enter's pill is
    /// filled. Without these the bar names Esc and Enter plainly. A page
    /// with hints and no chips shows them too: a mode, such as moving a row.
    pub fn hints<'a>(mut self, hints: impl IntoIterator<Item = (&'a str, &'a str)>) -> Bars {
        self.hints = hints
            .into_iter()
            .map(|(k, l)| (k.to_string(), l.to_string()))
            .collect();
        self
    }

    /// While `search` is active the action bar shows its query, a caret and
    /// how to leave. The page must be typing then. Its `hints`, if any, go
    /// on the bar's right in place of `Esc cancel`: a find's next and back.
    pub fn search(mut self, search: &Search) -> Bars {
        self.search = search
            .active()
            .then(|| (search.query().to_string(), search.caret()));
        self
    }

    /// Where the page draws: the screen minus the bars.
    pub fn content(&self, t: &Theme) -> Rect {
        let top = if self.top { t.m.bar_h } else { 0 };
        let bottom = if self.bottom && !self.over {
            t.m.hint_h
        } else {
            0
        };
        Rect::new(0, top, t.m.width, t.m.height - top - bottom)
    }
}

impl Default for Bars {
    fn default() -> Bars {
        Bars::top()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_bar_left_out_gives_its_rows_to_the_page() {
        let t = Theme::default();
        let h = t.m.height;
        assert_eq!(Bars::none().content(&t).h, h);
        assert_eq!(Bars::top_only().content(&t).h, h - t.m.bar_h);
        assert_eq!(
            Bars::top().content(&t),
            Rect::new(0, t.m.bar_h, 320, h - t.m.bar_h - t.m.hint_h)
        );
        let actions = Bars::actions();
        assert_eq!(actions.content(&t).y, 0);
        assert_eq!(actions.content(&t).h, h - t.m.hint_h);
    }

    #[test]
    fn a_full_page_keeps_every_row_and_the_menu() {
        let t = Theme::default();
        let b = Bars::full();
        assert_eq!(b.content(&t), Rect::new(0, 0, t.m.width, t.m.height));
        assert!(b.menu && b.corner && !b.bottom);
    }

    #[test]
    fn chips_go_on_four_to_seven_and_eight_stays_the_menu() {
        let b = Bars::top()
            .chip(6, Chip::new("camera", "Shoot"))
            .chip(8, Chip::new("x", "Menu"))
            .chip(3, Chip::new("x", "Three"));
        let words: Vec<_> = b
            .chips
            .iter()
            .map(|c| c.as_ref().map(|c| c.word.as_str()))
            .collect();
        assert_eq!(words, [None, None, Some("Shoot"), None]);
        let b = Bars::top().chip(4, Chip::new("images", "Photos"));
        assert_eq!(b.chips[0].as_ref().map(|c| c.word.as_str()), Some("Photos"));
    }
}
