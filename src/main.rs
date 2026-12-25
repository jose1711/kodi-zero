fn main() {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|s| s == "--decode-art")
    {
        let _ = kodi_zero::decode_art();
        return;
    }
    gh0st_app::run(kodi_zero::Remote::default());
}
