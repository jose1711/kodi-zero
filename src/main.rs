fn main() {
    match std::env::args_os().nth(1).as_ref().and_then(|s| s.to_str()) {
        Some(mode @ ("--decode-art" | "--decode-fanart")) => {
            let _ = kodi_zero::decode_art(mode == "--decode-fanart");
        }
        _ => gh0st_app::run(kodi_zero::Remote::default()),
    }
}
