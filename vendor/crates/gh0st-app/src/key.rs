//! Keys as an app reads them. The SDK turns raw evdev codes into these, with
//! the CardputerZero's layers already applied.

use gh0st_core::keys::{self, State, code};

/// The input code of digit key `n` (0 to 9), as a chip's key sends it.
pub(crate) fn digit_code(n: u8) -> u16 {
    match n {
        0 => 11,
        n => n as u16 + 1,
    }
}

/// The number key 4 to 8 a code stands for. The driver turns Fn and a digit
/// into F1 to F10, so F4 to F8 count too.
pub(crate) fn chip_key(code: u16) -> Option<u8> {
    match code {
        5..=9 => Some(code as u8 - 1),
        62..=66 => Some(code as u8 - 58),
        _ => None,
    }
}

/// The number key 4 to 8 that the driver sends as a symbol under Sym.
pub(crate) fn sym_digit(code: u16) -> Option<u8> {
    [40, 41, 43, 51, 52]
        .iter()
        .position(|&c| c == code)
        .map(|n| n as u8 + 4)
}

/// F4 to F8, which only Fn and a digit type.
pub(crate) fn fn_digit(code: u16) -> bool {
    (62..=66).contains(&code)
}

/// Movement a press means: the arrow codes and Fn+F/X/Z/C always, and the
/// letters around F where `letters` move. R is up, X down, D left, G right.
pub(crate) fn nav(k: &keys::Key, letters: bool) -> Option<keys::Nav> {
    if let Some(nav) = k.nav(false) {
        return Some(nav);
    }
    if !letters || k.ctrl || k.alt {
        return None;
    }
    match keys::base_char(k.code)? {
        'r' => Some(keys::Nav::Up),
        'x' => Some(keys::Nav::Down),
        'd' => Some(keys::Nav::Left),
        'g' => Some(keys::Nav::Right),
        _ => None,
    }
}

/// Movement in the menu: the arrows printed on F, X, Z and C work without Fn.
/// R, D and G move too, as everywhere else.
pub(crate) fn menu_nav(k: &keys::Key) -> Option<keys::Nav> {
    let printed = (!k.ctrl && !k.alt).then(|| k.nav(true)).flatten();
    printed.or_else(|| nav(k, true))
}

/// Enter, or F in the middle of the letters that move.
pub(crate) fn is_ok(k: &keys::Key) -> bool {
    k.code == code::ENTER || bare(k, code::F)
}

/// Esc, or Z beside the letters that move.
pub(crate) fn is_back(k: &keys::Key) -> bool {
    k.code == code::ESC || bare(k, code::Z)
}

/// The letter `c` without Fn, Ctrl or Alt.
pub(crate) fn bare(k: &keys::Key, c: u16) -> bool {
    k.code == c && !k.fn_ && !k.ctrl && !k.alt
}

/// One key press. Held keys repeat as more presses of the same key; the SDK
/// sends releases to no one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Key {
    /// Fn+F, or R when the page is not typing.
    Up,
    /// Fn+X, or X when the page is not typing.
    Down,
    /// Fn+Z, or D when the page is not typing.
    Left,
    /// Fn+C, or G when the page is not typing.
    Right,
    /// Enter, or F when the page is not typing.
    Enter,
    /// Esc, or Z or 4 when not typing, as template apps have it. The SDK goes
    /// back a page on it unless [`Page::back`] says no. It never closes the
    /// first page: Esc held 3 s, the shell closes the app.
    ///
    /// [`Page::back`]: crate::Page::back
    Back,
    Tab,
    Backspace,
    Delete,
    /// A number key 5 to 7 under a chip the page shows.
    Soft(u8),
    /// A typed character, with Shift, Caps and the Sym layer applied.
    Char(char),
    /// Ctrl and a letter or digit: `Ctrl('s')`.
    Ctrl(char),
    /// Alt and a letter or digit.
    Alt(char),
    /// Any other key, by Linux input code. The brightness and volume keys
    /// arrive here after the OS has acted on them, and Alt on its own while
    /// the page is typing: it shows or hides a password.
    Other(u16),
}

/// Input codes for [`Key::Other`].
pub use gh0st_core::keys::code as codes;

/// Maps a raw key to what the page sees. `typing` keeps letters and digits as
/// characters; `digits` keeps only the digits. `chips` says which of keys 4 to
/// 7 have a chip. Without one, 4 is Back, as in the template.
pub(crate) fn map(raw: &keys::Key, typing: bool, digits: bool, chips: [bool; 4]) -> Option<Key> {
    if raw.state == State::Release {
        return None;
    }
    if matches!(raw.code, code::LEFTALT | code::RIGHTALT) {
        let bare = raw.state == State::Press && !raw.ctrl && !raw.fn_;
        return (typing && bare).then_some(Key::Other(raw.code));
    }
    if is_modifier(raw.code) {
        return None;
    }
    let repeat = raw.state == State::Repeat;
    if let Some(nav) = nav(raw, !typing) {
        return Some(match nav {
            keys::Nav::Up => Key::Up,
            keys::Nav::Down => Key::Down,
            keys::Nav::Left => Key::Left,
            keys::Nav::Right => Key::Right,
        });
    }
    if !typing && bare(raw, code::F) {
        return (!repeat).then_some(Key::Enter);
    }
    if !typing && bare(raw, code::Z) {
        return (!repeat).then_some(Key::Back);
    }
    // A key script's Fn and a letter stand for the driver's key.
    let key = match keys::layered(raw) {
        code::ESC => Key::Back,
        code::ENTER => Key::Enter,
        code::TAB => Key::Tab,
        code::BACKSPACE => Key::Backspace,
        code::DELETE => Key::Delete,
        c if c != raw.code => Key::Other(c),
        c if raw.ctrl => Key::Ctrl(keys::base_char(c)?),
        c if raw.alt => Key::Alt(keys::base_char(c)?),
        c => match raw.ch {
            Some(d @ '4'..='7') if !typing && chips[(d as u8 - b'4') as usize] => {
                Key::Soft(d as u8 - b'0')
            }
            Some('4') if !typing && !digits => Key::Back,
            Some(ch) => Key::Char(ch),
            None => Key::Other(c),
        },
    };
    let repeats = matches!(key, Key::Backspace | Key::Delete | Key::Char(_));
    (!repeat || repeats).then_some(key)
}

fn is_modifier(c: u16) -> bool {
    matches!(
        c,
        code::LEFTSHIFT
            | code::RIGHTSHIFT
            | code::LEFTCTRL
            | code::RIGHTCTRL
            | code::LEFTALT
            | code::RIGHTALT
            | code::CAPSLOCK
            | code::FN
            | code::FN_M5
            | code::SYM_M5
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh0st_core::keys::Keyboard;

    fn press(kb: &mut Keyboard, c: u16) -> keys::Key {
        kb.event(c, 1, 0).unwrap()
    }

    #[test]
    fn alt_alone_reaches_a_typing_page_only() {
        let mut kb = Keyboard::new(Vec::new());
        let alt = press(&mut kb, code::LEFTALT);
        assert_eq!(
            map(&alt, true, false, [false; 4]),
            Some(Key::Other(code::LEFTALT))
        );
        assert_eq!(map(&alt, false, false, [false; 4]), None);
        let x = press(&mut kb, code::X);
        assert_eq!(map(&x, true, false, [false; 4]), Some(Key::Alt('x')));
    }

    #[test]
    fn a_scripts_fn_letter_is_the_drivers_key_on_a_typing_page() {
        let mut kb = Keyboard::new(Vec::new());
        kb.event(code::FN, 1, 0);
        let n = press(&mut kb, 49);
        assert_eq!(
            map(&n, true, false, [false; 4]),
            Some(Key::Other(code::END))
        );
        let bksp = press(&mut kb, code::BACKSPACE);
        assert_eq!(map(&bksp, true, false, [false; 4]), Some(Key::Delete));
        let z = press(&mut kb, code::Z);
        assert_eq!(map(&z, true, false, [false; 4]), Some(Key::Left));
        // The device's own Fn+K: Home, with Fn still down.
        let home = press(&mut kb, code::HOME);
        assert_eq!(
            map(&home, true, false, [false; 4]),
            Some(Key::Other(code::HOME))
        );
        assert_eq!(
            map(&home, false, false, [false; 4]),
            Some(Key::Other(code::HOME))
        );
    }

    #[test]
    fn letters_move_unless_typing() {
        let mut kb = Keyboard::new(Vec::new());
        for (c, want) in [
            ('r', Key::Up),
            ('x', Key::Down),
            ('d', Key::Left),
            ('g', Key::Right),
            ('f', Key::Enter),
            ('z', Key::Back),
            ('c', Key::Char('c')),
        ] {
            let k = press(&mut kb, keys::code_for_char(c).unwrap());
            assert_eq!(map(&k, false, false, [false; 4]), Some(want), "{c}");
            assert_eq!(map(&k, true, false, [false; 4]), Some(Key::Char(c)));
        }
    }

    #[test]
    fn printed_fn_arrows_stay_arrows() {
        let mut kb = Keyboard::new(Vec::new());
        kb.event(code::FN, 1, 0);
        for (c, want) in [('f', Key::Up), ('z', Key::Left)] {
            let k = press(&mut kb, keys::code_for_char(c).unwrap());
            assert_eq!(map(&k, false, false, [false; 4]), Some(want));
        }
    }

    #[test]
    fn a_held_ok_or_back_letter_acts_once() {
        let mut kb = Keyboard::new(Vec::new());
        for c in ['f', 'z'] {
            press(&mut kb, keys::code_for_char(c).unwrap());
            let again = kb.repeat_due(1000).unwrap();
            assert_eq!(map(&again, false, false, [false; 4]), None);
            assert!(map(&again, true, false, [false; 4]).is_some());
        }
    }

    #[test]
    fn digits_run_chips_only_where_one_shows_and_four_is_esc() {
        let mut kb = Keyboard::new(Vec::new());
        let six = press(&mut kb, 7);
        let chips = [false, false, true, false];
        assert_eq!(map(&six, false, false, chips), Some(Key::Soft(6)));
        assert_eq!(map(&six, true, false, chips), Some(Key::Char('6')));
        let five = press(&mut kb, 6);
        assert_eq!(map(&five, false, false, chips), Some(Key::Char('5')));
        let four = press(&mut kb, 5);
        assert_eq!(map(&four, false, false, chips), Some(Key::Back));
        assert_eq!(map(&four, true, false, chips), Some(Key::Char('4')));
        assert_eq!(map(&four, false, true, chips), Some(Key::Char('4')));
        // A page with a chip on 4 takes the key; Esc stays Back.
        let chips = [true, false, true, false];
        assert_eq!(map(&four, false, false, chips), Some(Key::Soft(4)));
    }

    #[test]
    fn ctrl_letters_and_esc() {
        let mut kb = Keyboard::new(Vec::new());
        press(&mut kb, code::LEFTCTRL);
        let s = press(&mut kb, 31);
        assert_eq!(map(&s, false, false, [false; 4]), Some(Key::Ctrl('s')));
        let esc = press(&mut kb, code::ESC);
        assert_eq!(map(&esc, false, false, [false; 4]), Some(Key::Back));
    }
}
