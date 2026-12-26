//! Prepare a single opaque display-sized background inside the decoder.
//! The SDK clips the row copies to the page, leaving both bars intact.
use crate::palette::KODI;
use gh0st_app::gfx::{color::blend, Canvas, Image};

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
