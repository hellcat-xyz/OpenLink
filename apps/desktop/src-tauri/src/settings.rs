//! Local preferences, stored as JSON in the app's config directory with an atomic replace.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Theme preference. `System` follows Windows' app mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ThemePreference {
    /// Follow Windows.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

/// User preferences. Unknown fields in the file are ignored and missing ones take defaults, so
/// older and newer files both load.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(default)]
pub struct Settings {
    /// Window theme.
    pub theme: ThemePreference,
    /// Closing the window hides it to the tray instead of quitting.
    pub close_to_tray: bool,
    /// Start hidden in the tray.
    pub start_minimized: bool,
    /// In the tray, close the window and its WebView2 processes instead of hiding it.
    pub background_memory_saver: bool,
    /// Show a Windows notification for new phone notifications.
    pub notification_toasts: bool,
    /// Include the title and text in those notifications (off: only the app name).
    pub toast_previews: bool,
    /// No toasts until this time, ms since the epoch.
    #[specta(type = Option<u32>)]
    pub toasts_muted_until_ms: Option<u64>,
    /// Apps (package names) whose notifications never raise a toast.
    pub toast_muted_apps: Vec<String>,
    /// Keep received and sent clipboard text in memory (cleared when OpenLink exits).
    pub clipboard_history: bool,
    /// History size, 1 to 50.
    pub clipboard_history_limit: u32,
    /// Write text from the phone to the Windows clipboard without asking.
    pub clipboard_auto_apply: bool,
    /// Folder for received files; none means Downloads\OpenLink. Changed only through the
    /// folder picker (`choose_download_folder`), never from text sent by the web view.
    pub download_dir: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            close_to_tray: true,
            start_minimized: false,
            background_memory_saver: true,
            notification_toasts: true,
            toast_previews: false,
            toasts_muted_until_ms: None,
            toast_muted_apps: Vec::new(),
            clipboard_history: false,
            clipboard_history_limit: 20,
            clipboard_auto_apply: false,
            download_dir: None,
        }
    }
}

impl Settings {
    /// Bounds every field; values from the UI or a hand-edited file cannot grow without limit.
    pub fn normalized(mut self) -> Self {
        self.clipboard_history_limit = self.clipboard_history_limit.clamp(1, 50);
        self.toast_muted_apps.retain(|p| {
            (1..=255).contains(&p.len())
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.')
        });
        self.toast_muted_apps.sort();
        self.toast_muted_apps.dedup();
        self.toast_muted_apps.truncate(256);
        self
    }
}

/// Loads and saves [`Settings`] at one path.
#[derive(Debug, Clone)]
pub struct SettingsFile {
    path: PathBuf,
}

impl SettingsFile {
    /// A settings file inside `dir`.
    pub fn new(dir: &Path) -> Self {
        Self {
            path: dir.join("settings.json"),
        }
    }

    /// Reads the file. A missing or unreadable file yields defaults; settings are not
    /// security-relevant, so a damaged file is replaced on the next save.
    pub fn load(&self) -> Settings {
        match fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                tracing::warn!(%error, "settings file unreadable; using defaults");
                Settings::default()
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Settings::default(),
            Err(error) => {
                tracing::warn!(%error, "settings file unreadable; using defaults");
                Settings::default()
            }
        }
    }

    /// Writes the file atomically: temporary file in the same directory, flushed, then renamed.
    pub fn save(&self, settings: &Settings) -> std::io::Result<()> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let tmp = self.path.with_extension("json.tmp");
        let bytes = serde_json::to_vec_pretty(settings).map_err(std::io::Error::other)?;
        {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
        }
        fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("openlink-settings-{}", std::process::id()));
        let file = SettingsFile::new(&dir);
        assert_eq!(file.load(), Settings::default());
        let settings = Settings {
            theme: ThemePreference::Dark,
            close_to_tray: false,
            start_minimized: true,
            ..Settings::default()
        };
        assert!(file.save(&settings).is_ok());
        assert_eq!(file.load(), settings);
        assert!(fs::write(dir.join("settings.json"), b"{\"theme\":\"light\",\"x\":1}").is_ok());
        assert_eq!(file.load().theme, ThemePreference::Light);
        assert!(file.load().close_to_tray);
        // M3 files without the M4 fields: privacy-preserving defaults.
        let loaded = file.load();
        assert!(
            !loaded.toast_previews && !loaded.clipboard_history && !loaded.clipboard_auto_apply
        );
        let bounded = Settings {
            clipboard_history_limit: 500,
            toast_muted_apps: vec!["ok.app".into(), "bad app".into(), "ok.app".into()],
            ..Settings::default()
        }
        .normalized();
        assert_eq!(bounded.clipboard_history_limit, 50);
        assert_eq!(bounded.toast_muted_apps, vec!["ok.app".to_owned()]);
        let _ = fs::remove_dir_all(dir);
    }
}
