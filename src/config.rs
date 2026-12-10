pub fn cache_dir() -> std::path::PathBuf {
    std::env::var_os("MOVIEBOX_CACHE_DIR").map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("moviebox-render-api"))
}
