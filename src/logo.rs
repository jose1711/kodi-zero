//! Prepare both sizes in the existing artwork worker. A layout change then
//! needs neither a network request nor scaling in the draw loop.
use crate::art::Artwork;
use crate::palette::KODI;
use gh0st_app::gfx::{
    color::{blend, luminance, rgb, to_rgb8},
    Image,
};
use std::{net::SocketAddr, path::Path, sync::atomic::AtomicBool, time::Instant};

pub struct Logo {
    pub full: Image,
    pub small: Image,
}

impl Artwork for Logo {
    const HISTORY: usize = 0;
    const DELAY: u64 = Image::DELAY;

    fn load(
        addr: SocketAddr,
        url: &str,
        exe: &Path,
        deadline: Instant,
        stale: &AtomicBool,
    ) -> Option<Self> {
        Self::prepare(Image::load(addr, url, exe, deadline, stale)?)
    }
}

// A channel list needs only the 28 px version. Do not retain full posters.
pub struct Mini(pub Image);

impl Artwork for Mini {
    const HISTORY: usize = Image::HISTORY;
    const DELAY: u64 = Image::DELAY;

    fn load(
        addr: SocketAddr,
        url: &str,
        exe: &Path,
        deadline: Instant,
        stale: &AtomicBool,
    ) -> Option<Self> {
        Logo::load(addr, url, exe, deadline, stale).map(|logo| Self(logo.small))
    }
}

impl Logo {
    fn prepare(mut full: Image) -> Option<Self> {
        // Transparent pixels often contain black even in a white station mark.
        let mut light = 0.;
        let mut weight = 0.;
        for (&pixel, &alpha) in full.px.iter().zip(&full.alpha) {
            if alpha != 0 {
                light += luminance(pixel) * f32::from(alpha);
                weight += f32::from(alpha);
            }
        }
        if weight == 0. {
            return None;
        }
        let base = if light < 0.2 * weight {
            KODI.fg
        } else {
            KODI.surface
        };
        for (pixel, alpha) in full.px.iter_mut().zip(&mut full.alpha) {
            *pixel = blend(base, *pixel, *alpha);
            *alpha = 255;
        }
        let small = shrink(&full);
        full.round(4);
        Some(Self { full, small })
    }
}

// Average each block after compositing to retain fine strokes on a 28 px tile.
fn shrink(src: &Image) -> Image {
    let w = (src.w / 3).max(1);
    let h = (src.h / 3).max(1);
    let mut px = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 3];
            let mut n = 0;
            for sy in y * src.h / h..(y + 1) * src.h / h {
                for sx in x * src.w / w..(x + 1) * src.w / w {
                    for (s, c) in sum
                        .iter_mut()
                        .zip(to_rgb8(src.px[(sy * src.w + sx) as usize]))
                    {
                        *s += u32::from(c);
                    }
                    n += 1;
                }
            }
            let [r, g, b] = sum.map(|v| (v / n) as u8);
            px.push(rgb(r, g, b));
        }
    }
    let mut image = Image {
        w,
        h,
        alpha: vec![255; px.len()],
        px,
    };
    image.round(3);
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    use gh0st_app::gfx::color::contrast;

    #[test]
    fn transparent_margin_does_not_decide_the_backing_colour() {
        for (png, expected) in [
            (&include_bytes!("../tests/data/logo-dark.png")[..], KODI.fg),
            (
                &include_bytes!("../tests/data/logo-light.png")[..],
                KODI.surface,
            ),
        ] {
            let image = Image::from_png(png, 84).unwrap();
            let logo = Logo::prepare(image).unwrap();
            for tile in [logo.full, logo.small] {
                let at = (tile.h / 2 * tile.w) as usize;
                assert_eq!(tile.px[at], expected);
                assert!(contrast(tile.px[at + tile.w as usize / 2], expected) > 7.);
            }
        }
    }

    #[test]
    fn blank_logo_allows_thumbnail_fallback() {
        let blank = Image {
            w: 1,
            h: 1,
            px: vec![0],
            alpha: vec![0],
        };
        assert!(Logo::prepare(blank).is_none());
    }
}
