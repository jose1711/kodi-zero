use crate::art::{MAX_BYTES, SIZE};
use crate::screen::LIMIT;
use gh0st_app::gfx::{color::rgb, Image};
use std::io::{self, Read, Write};
use zune_jpeg::{
    zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
    JpegDecoder, JpegScale,
};

fn allowed(w: usize, h: usize) -> bool {
    (1..=4096).contains(&w) && (1..=4096).contains(&h) && w * h <= 4_194_304
}

/// The longer side has at most `side` pixels, or as many as Kodi sent.
fn decode(data: &[u8], side: Option<usize>) -> Option<Image> {
    let side_limit = |w: usize, h: usize| side.unwrap_or(w.max(h));
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        let w = u32::from_be_bytes(data.get(16..20)?.try_into().ok()?) as usize;
        let h = u32::from_be_bytes(data.get(20..24)?.try_into().ok()?) as usize;
        if !allowed(w, h) {
            return None;
        }
        return Image::from_png(data, side_limit(w, h) as u32).ok();
    }
    if !data.starts_with(&[255, 216]) || !data.ends_with(&[255, 217]) {
        return None;
    }
    let options = DecoderOptions::default()
        .set_max_width(4096)
        .set_max_height(4096)
        .set_strict_mode(true)
        .jpeg_set_max_scans(20)
        .jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    decoder.decode_headers().ok()?;
    let (mut w, mut h) = decoder.dimensions()?;
    if !allowed(w, h) {
        return None;
    }
    let size = side_limit(w, h);
    let scale = match w.max(h) / size {
        8.. => Some(JpegScale::Eighth),
        4.. => Some(JpegScale::Quarter),
        2.. => Some(JpegScale::Half),
        _ => None,
    };
    let bytes = if let Some(scale) = scale {
        (w, h) = decoder.scaled_dimensions(scale)?;
        let mut output = vec![0; decoder.scaled_output_buffer_size(scale)?];
        decoder.decode_scaled_into(scale, &mut output).ok()?;
        output
    } else {
        decoder.decode().ok()?
    };
    if !allowed(w, h) || bytes.len() != 3 * w * h {
        return None;
    }
    let side = w.max(h).max(size);
    let (dw, dh) = ((w * size / side).max(1), (h * size / side).max(1));
    let mut px = Vec::with_capacity(dw * dh);
    for y in 0..dh {
        for x in 0..dw {
            let at = 3 * ((y * h / dh) * w + x * w / dw);
            px.push(rgb(bytes[at], bytes[at + 1], bytes[at + 2]));
        }
    }
    Some(Image {
        w: dw as i32,
        h: dh as i32,
        px,
        alpha: vec![255; dw * dh],
    })
}

/// Runs in a process of its own, named by its first argument.
pub fn decode_art(mode: &str) -> Option<()> {
    let mut data = Vec::new();
    io::stdin()
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .ok()?;
    if data.len() > MAX_BYTES {
        return None;
    }
    if mode == "--decode-fanart" {
        // Kodi already constrained the width. Keep the height for cropping.
        let image = decode(&data, None)?;
        return io::stdout().write_all(&crate::fanart::render(&image)).ok();
    }
    if mode == "--decode-screen" {
        let image = decode(&data, None).filter(|i| i.w.max(i.h) as usize <= LIMIT)?;
        let mut out = Vec::with_capacity(4 + image.px.len() * 2);
        for n in [image.w as u16, image.h as u16].iter().chain(&image.px) {
            out.extend(n.to_le_bytes());
        }
        return io::stdout().write_all(&out).ok();
    }
    let image = decode(&data, Some(SIZE))?;
    let mut out = vec![image.w as u8, image.h as u8];
    for (pixel, a) in image.px.into_iter().zip(image.alpha) {
        out.extend(pixel.to_le_bytes());
        out.push(a);
    }
    io::stdout().write_all(&out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jpeg_and_png_keep_aspect_and_bad_dimensions_are_rejected() {
        let jpeg = include_bytes!("../tests/data/ridge.jpg");
        let img = decode(jpeg, Some(SIZE)).unwrap();
        assert_eq!((img.w, img.h), (84, 47));
        let mut jpg = jpeg.to_vec();
        let sof = jpg.windows(2).position(|w| w == [255, 192]).unwrap();
        jpg[sof + 5..sof + 9].fill(255);
        assert!(decode(&jpg, Some(SIZE)).is_none());
        assert!(decode(&[255, 216, 1, 2, 3, 255, 217], Some(SIZE)).is_none());
        assert!(decode(&jpeg[..150], Some(SIZE)).is_none());
        let mut png = include_bytes!("../icon.png").to_vec();
        let img = decode(&png, Some(SIZE)).unwrap();
        assert_eq!((img.w, img.h), (84, 84));
        png[16..24].fill(255);
        assert!(decode(&png, Some(SIZE)).is_none());
    }
}
