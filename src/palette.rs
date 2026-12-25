use gh0st_app::gfx::color::hex;
use gh0st_app::gfx::theme::{Palette, PALETTES};

// Palette is non-exhaustive. Keep the SDK's terminal ANSI table.
pub const KODI: Palette = {
    let mut p = PALETTES[0];
    p.name = "Kodi";
    p.bg = hex("#0a1218");
    p.surface = hex("#13212b");
    p.border = hex("#25404f");
    p.fg = hex("#eef6fa");
    p.muted = hex("#8fa9b8");
    p.accent = hex("#17b2e7");
    p.accent_fg = hex("#04141c");
    p.info = hex("#17b2e7");
    p.ok = hex("#17b2e7");
    p.warning = hex("#f0b84a");
    p.critical = hex("#ff6b6b");
    p.tints = [
        p.accent,
        hex("#73d4f7"),
        hex("#559ee9"),
        hex("#42c5cf"),
        hex("#8fb8ea"),
        hex("#a7e7fa"),
    ];
    p
};

#[cfg(test)]
mod tests {
    use super::*;
    use gh0st_app::gfx::color::contrast;

    #[test]
    fn sdk_contrast_after_rgb565_conversion() {
        let p = KODI;
        for (role, ink, base, min) in [
            ("text", p.fg, p.bg, 7.0),
            ("surface", p.fg, p.surface, 4.5),
            ("muted", p.muted, p.bg, 3.0),
            ("disabled", p.disabled(), p.bg, 3.0),
            ("accent", p.accent_fg, p.accent, 4.5),
        ] {
            let ratio = contrast(ink, base);
            assert!(ratio >= min, "{role} contrast {ratio:.2} < {min}");
        }
        for color in p
            .tints
            .into_iter()
            .chain([p.info, p.ok, p.warning, p.critical])
        {
            assert!(contrast(color, p.surface) >= 3.0);
        }
    }
}
