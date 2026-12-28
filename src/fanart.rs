//! Prepare a single opaque display-sized background inside the decoder.
//! The SDK clips the row copies to the page, leaving both bars intact.
//! The gallery shows the same pictures alone, in full colour.
use crate::{
    art::{image_path, isolated, Art, Artwork},
    http::{self, Peer},
    palette::KODI,
    protocol::KeyAction,
    screen::{fit, pixels, shrink, LIMIT},
    settings::Panel,
    Remote,
};
use gh0st_app::gfx::{color::blend, Canvas, Image};
use gh0st_app::prelude::*;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 170;

pub struct Background(pub Vec<u16>);

impl Background {
    pub fn draw(&self, canvas: &mut Canvas) {
        canvas.blit565(0, 0, WIDTH as i32, HEIGHT as i32, WIDTH, &self.0);
    }
}

// One scale for both axes. Sample pixel centres and keep the upper
// part of portrait posters, where faces and titles are more likely.
fn crop(w: usize, h: usize) -> impl Fn(usize, usize) -> usize {
    let scale = (w as f32 / WIDTH as f32).min(h as f32 / HEIGHT as f32);
    let left = (w as f32 - scale * WIDTH as f32) * 0.5;
    let top = (h as f32 - scale * HEIGHT as f32) * if h > w { 0.2 } else { 0.5 };
    move |x, y| {
        let sx = (left + (x as f32 + 0.5) * scale) as usize;
        let sy = (top + (y as f32 + 0.5) * scale) as usize;
        sy.min(h - 1) * w + sx.min(w - 1)
    }
}

pub fn render(image: &Image) -> Vec<u8> {
    let at = crop(image.w as usize, image.h as usize);
    let mut bytes = Vec::with_capacity(WIDTH * HEIGHT * 2);
    for y in 0..HEIGHT {
        // Fade into the blue base behind the two rows of key hints.
        let opacity = 56 - y.saturating_sub(88).min(60) * 32 / 60;
        for x in 0..WIDTH {
            let i = at(x, y);
            let alpha = (image.alpha[i] as usize * opacity / 255) as u8;
            let pixel = blend(KODI.bg, image.px[i], alpha);
            bytes.extend(pixel.to_le_bytes());
        }
    }
    bytes
}

/// The keys that keep their meaning over the picture.
pub const KEYS: [KeyAction; 7] = [
    KeyAction::Play,
    KeyAction::Stop,
    KeyAction::Rewind,
    KeyAction::Forward,
    KeyAction::Quieter,
    KeyAction::Louder,
    KeyAction::Mute,
];

pub struct Full {
    w: usize,
    h: usize,
    px: Vec<u16>,
}

/// Fills the display when little is cut off. A poster is shown whole.
fn full((w, h, px): (usize, usize, Vec<u16>)) -> Full {
    let (mut cw, mut ch) = (w, h);
    if w * 10 >= h * 14 && w * 10 <= h * 24 {
        if w * HEIGHT > h * WIDTH {
            cw = h * WIDTH / HEIGHT;
        } else {
            ch = w * HEIGHT / WIDTH;
        }
    }
    let to = if (cw, ch) == (w, h) {
        fit(w, h, (WIDTH, HEIGHT))
    } else {
        (WIDTH, HEIGHT)
    };
    let (left, top) = ((w - cw) / 2, (h - ch) / 2);
    let rows = px.chunks_exact(w).skip(top).take(ch);
    let cut: Vec<_> = rows.flat_map(|r| &r[left..left + cw]).copied().collect();
    Full {
        w: to.0,
        h: to.1,
        px: shrink(&cut, cw, ch, to),
    }
}

/// Asks Kodi for a copy that fits into a square.
fn picture(
    peer: &Peer,
    url: &str,
    side: usize,
    exe: &Path,
    deadline: Instant,
    stale: &AtomicBool,
) -> Option<(usize, usize, Vec<u16>)> {
    let live = || !stale.load(Ordering::Relaxed) && Instant::now() < deadline;
    let path = format!("{}?width={side}&height={side}", image_path(url));
    let bytes = http::get(peer, &path, deadline, live).ok()?;
    if !live() {
        return None;
    }
    let size = LIMIT * LIMIT * 2 + 4;
    let data = isolated(exe, "--decode-screen", &bytes, deadline, size).ok()?;
    pixels(&data)
}

impl Artwork for Full {
    // Going back and forth between the pictures needs no new request.
    const HISTORY: usize = 4;
    const DELAY: u64 = 1;

    fn load(
        peer: &Peer,
        url: &str,
        exe: &Path,
        deadline: Instant,
        stale: &AtomicBool,
    ) -> Option<Self> {
        picture(peer, url, LIMIT, exe, deadline, stale).map(full)
    }
}

/// Beside the facts, small enough to stand under a cover.
pub struct Scene(pub Image);

impl Artwork for Scene {
    const HISTORY: usize = 1;
    // The cover goes first.
    const DELAY: u64 = 250;

    fn load(
        peer: &Peer,
        url: &str,
        exe: &Path,
        deadline: Instant,
        stale: &AtomicBool,
    ) -> Option<Self> {
        let (w, h, px) = picture(peer, url, 320, exe, deadline, stale)?;
        let to = fit(w, h, (76, 84));
        let mut image = Image {
            w: to.0 as i32,
            h: to.1 as i32,
            px: shrink(&px, w, h, to),
            alpha: vec![255; to.0 * to.1],
        };
        image.round(4);
        Some(Self(image))
    }
}

/// The pictures of what plays: fanart, thumbnail and poster.
#[derive(Default)]
pub struct Gallery {
    pub art: Art<Full>,
    at: usize,
    // The line with the keys is hidden.
    bare: bool,
}

impl Gallery {
    pub fn clear(&mut self, cx: &mut Cx) {
        self.at = 0;
        self.art.clear(cx);
    }
}

impl Remote {
    pub(crate) fn gallery(&mut self, cx: &mut Cx) {
        let pictures = self.pictures().len();
        if pictures == 0 {
            cx.toast(if self.client.state.player.is_none() {
                "Nothing playing"
            } else {
                "Kodi has no fanart for this"
            });
            return;
        }
        if self.client.http_peer().is_none() {
            cx.toast("Set the HTTP port first");
            return;
        }
        cx.reset_interaction();
        self.gallery.at = 0;
        self.gallery.bare = false;
        self.panel = Panel::Fanart;
        self.update_art(cx);
        cx.redraw();
    }

    fn pictures(&self) -> &[String] {
        let state = &self.client.state;
        let player = state.player.as_ref().filter(|_| state.online);
        player.map_or(&[], |p| &p.fanart)
    }

    pub(crate) fn gallery_want(&mut self, cx: &mut Cx) {
        let mut urls = Vec::new();
        if matches!(self.panel, Panel::Fanart) {
            // The next one steps in for a picture that Kodi cannot give.
            let pictures = self.pictures();
            let at = self.gallery.at.min(pictures.len().saturating_sub(1));
            urls = pictures[at..].to_vec();
            self.gallery.at = at;
        }
        let peer = self.client.http_peer().filter(|_| !urls.is_empty());
        self.gallery.art.want(peer, &urls, cx);
    }

    pub(crate) fn gallery_key(&mut self, key: Key, cx: &mut Cx) {
        let pictures = self.pictures().len();
        let gallery = &mut self.gallery;
        match key {
            Key::Right | Key::Down if pictures > 0 => gallery.at = (gallery.at + 1) % pictures,
            Key::Left | Key::Up if pictures > 0 => {
                gallery.at = (gallery.at + pictures - 1) % pictures;
            }
            Key::Char('0') => gallery.bare = !gallery.bare,
            _ => return,
        }
        // update_art() follows every key.
        cx.redraw();
    }

    pub(crate) fn gallery_bars(&self) -> Bars {
        if self.gallery.bare && self.gallery.art.image().is_some() {
            return Bars::none().no_menu();
        }
        let mut hints = vec![("Z", "back")];
        if self.pictures().len() > 1 {
            hints.push(("D G", "other"));
        }
        hints.push(("0", "hide"));
        Bars::actions().over().no_menu().hints(hints)
    }

    pub(crate) fn draw_gallery(&self, ui: &mut Ui) {
        let Some(p) = self.gallery.art.image() else {
            ui.space(ui.theme().m.margin_v);
            ui.heading(if !self.client.state.online {
                "Offline"
            } else if self.client.state.player.is_none() {
                "Nothing playing"
            } else if self.pictures().is_empty() || self.gallery.art.failed() {
                "No picture"
            } else {
                "Loading…"
            });
            return;
        };
        let area = ui.area();
        let c = ui.canvas();
        c.fill(area, 0);
        let (w, h) = (p.w as i32, p.h as i32);
        let (x, y) = (area.x + (area.w - w) / 2, area.y + (area.h - h) / 2);
        c.blit565(x, y, w, h, p.w, &p.px);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh0st_app::gfx::color::contrast;

    #[test]
    fn fills_screen_and_crops_at_pixel_centres_without_stretching() {
        let wide = crop(400, 170);
        assert_eq!(wide(0, 0), 40);
        assert_eq!(wide(319, 169), 169 * 400 + 359);
        let landscape = crop(320, 180);
        assert_eq!(landscape(0, 0), 5 * 320);
        let poster = crop(320, 480);
        assert_eq!(poster(0, 0), 62 * 320);
        assert_eq!(poster(319, 169), 231 * 320 + 319);
        let small = crop(160, 90);
        assert_eq!(small(0, 0), small(1, 0));
        assert_eq!(small(2, 0), small(0, 0) + 1);
        assert_eq!(small(0, 2), small(0, 0) + 160);
        assert_eq!(small(319, 169), 87 * 160 + 159);
    }

    #[test]
    fn a_scene_fills_the_display_and_a_poster_stays_whole() {
        let size = |w: usize, h: usize| {
            let p = full((w, h, vec![0x1234; w * h]));
            assert_eq!(p.px, vec![0x1234; p.w * p.h]);
            (p.w, p.h)
        };
        for (w, h) in [(640, 360), (640, 268), (640, 427), (320, 180), (640, 340)] {
            assert_eq!(size(w, h), (320, 170), "{w}x{h}");
        }
        assert_eq!(size(427, 640), (113, 170));
        assert_eq!(size(640, 118), (320, 59));
        assert_eq!(size(1, 1), (170, 170));
        // The middle is kept.
        let px = (0..360).flat_map(|y| vec![y as u16; 640]).collect();
        let p = full((640, 360, px));
        assert!(p.px[0] <= 12 && p.px[169 * 320] >= 340);
    }

    #[test]
    fn white_black_saturated_and_transparent_backdrops_keep_sdk_contrast() {
        // Repeat the colour bars vertically so all of them survive the crop.
        let image = Image {
            w: 8,
            h: 4,
            px: [0xffff, 0, 0xf800, 0x07e0, 0x001f, 0xffe0, 0xf81f, 0xffff].repeat(4),
            alpha: [255, 255, 255, 255, 255, 255, 255, 0].repeat(4),
        };
        let bytes = render(&image);
        let pixels: Vec<_> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| u16::from_le_bytes(*p))
            .collect();
        assert_eq!(pixels.len(), WIDTH * HEIGHT);
        assert_eq!(pixels[319], KODI.bg);
        assert_ne!(pixels[0], pixels[145 * WIDTH]);
        for base in pixels {
            for (ink, min) in [(KODI.fg, 7.0), (KODI.muted, 3.0), (KODI.accent, 3.0)] {
                assert!(contrast(ink, base) >= min);
            }
        }
    }
}
