//! Shared locations for dashboard settings and user data.
use std::path::PathBuf;

pub const ID: &str = "io.github.steelcrab.podbag";

/// The app's config folder, where Podbag Desktop keeps `settings.json`.
pub fn config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    let base =
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"));
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(not(any(target_os = "macos", windows)))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    base.map(|b| b.join(ID))
}

/// The app's data folder, where the local models are kept (in `models`). The same as
/// the earlier, WebView-based app's, so its models stay.
pub fn data_dir() -> Option<PathBuf> {
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .map(|d| d.join(ID))
    }
    #[cfg(any(target_os = "macos", windows))]
    config_dir()
}
