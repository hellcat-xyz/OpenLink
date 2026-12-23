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
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemePreference::System,
            close_to_tray: true,
            start_minimized: false,
        }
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
        };
        assert!(file.save(&settings).is_ok());
        assert_eq!(file.load(), settings);
        assert!(fs::write(dir.join("settings.json"), b"{\"theme\":\"light\",\"x\":1}").is_ok());
        assert_eq!(file.load().theme, ThemePreference::Light);
        assert!(file.load().close_to_tray);
        let _ = fs::remove_dir_all(dir);
    }
}
