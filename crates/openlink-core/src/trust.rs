//! Durable trust store (specification §7.1, §9.1). The in-memory trust set in `engine` is
//! authoritative for the certificate verifier; this module is its durable copy.

use std::fs;
use std::io::{self, Write};

use atomicwrites::{AtomicFile, OverwriteBehavior};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Current file format version.
pub const FORMAT_VERSION: u32 = 1;

/// One trusted device as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedDevice {
    /// Device ID (base64url fingerprint).
    pub id: String,
    /// The name the device reported in its last `hello`.
    pub name: String,
    /// A name the user chose on this PC, shown instead of `name`.
    #[serde(default)]
    pub local_name: Option<String>,
    /// `hello.device_kind`.
    pub kind: String,
    /// `hello.platform`.
    pub platform: String,
    /// When pairing completed, ms since the Unix epoch.
    pub paired_at_ms: u64,
    /// When the device was last connected.
    #[serde(default)]
    pub last_seen_ms: Option<u64>,
    /// Whether the device ever completed a trusted session (§8.3 "Not yet connected").
    #[serde(default)]
    pub connected_once: bool,
    /// Last reported model, shown while the device is offline.
    #[serde(default)]
    pub model: Option<String>,
    /// Feature permissions the user granted on this PC. Absent in stores written before M4,
    /// which therefore load with everything disabled.
    #[serde(default)]
    pub permissions: crate::features::DevicePermissions,
}

#[derive(Debug, Serialize, Deserialize)]
struct FileContents {
    format: u32,
    devices: Vec<TrustedDevice>,
}

/// The result of loading the store.
#[derive(Debug)]
pub struct Loaded {
    /// Devices to trust.
    pub devices: Vec<TrustedDevice>,
    /// Set when a damaged store was moved aside; paired devices must pair again.
    pub recovered_from: Option<PathBuf>,
}

/// Persistence of the trust set. The engine calls `save` with the complete new set on every
/// change. Tests substitute failing implementations.
pub trait TrustPersistence: Send + Sync {
    /// Replaces the stored set atomically.
    fn save(&self, devices: &[TrustedDevice]) -> io::Result<()>;
}

/// The trust store file, `trusted-devices.json` in the app's private data directory.
#[derive(Debug, Clone)]
pub struct TrustFile {
    path: PathBuf,
}

/// Milliseconds since the Unix epoch.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

impl TrustFile {
    /// The store inside `dir`.
    pub fn new(dir: &Path) -> Self {
        Self {
            path: dir.join("trusted-devices.json"),
        }
    }

    /// The file path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads the store. A missing file is an empty store. A file that exists but cannot be
    /// parsed is moved aside (never overwritten silently) and an empty store is returned with
    /// `recovered_from` set. A file that cannot be read at all is an error, so the caller does not
    /// start with an empty set and later overwrite a store that is merely locked.
    pub fn load(&self) -> io::Result<Loaded> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(Loaded {
                    devices: Vec::new(),
                    recovered_from: None,
                });
            }
            Err(error) => return Err(error),
        };
        match serde_json::from_slice::<FileContents>(&bytes) {
            Ok(contents) if contents.format == FORMAT_VERSION => Ok(Loaded {
                devices: contents.devices,
                recovered_from: None,
            }),
            _ => {
                let aside = self
                    .path
                    .with_file_name(format!("trusted-devices.damaged-{}.json", now_ms()));
                fs::rename(&self.path, &aside)?;
                tracing::warn!("trust store damaged; moved aside");
                Ok(Loaded {
                    devices: Vec::new(),
                    recovered_from: Some(aside),
                })
            }
        }
    }
}

impl TrustPersistence for TrustFile {
    /// Writes a temporary file in the same directory, flushes it to disk (`sync_all`), then
    /// replaces the old file with `MoveFileExW(MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)`
    /// on Windows (rename plus directory sync elsewhere), so a crash or power loss leaves either
    /// the old or the new store, never a partial one.
    fn save(&self, devices: &[TrustedDevice]) -> io::Result<()> {
        let dir = self.path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let contents = FileContents {
            format: FORMAT_VERSION,
            devices: devices.to_vec(),
        };
        let bytes = serde_json::to_vec_pretty(&contents).map_err(io::Error::other)?;
        AtomicFile::new(&self.path, OverwriteBehavior::AllowOverwrite)
            .write(|file| file.write_all(&bytes))
            .map_err(|error| match error {
                atomicwrites::Error::Internal(e) | atomicwrites::Error::User(e) => e,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("openlink-trust-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    fn device(id: &str) -> TrustedDevice {
        TrustedDevice {
            id: id.into(),
            name: "Phone".into(),
            local_name: None,
            kind: "phone".into(),
            platform: "android".into(),
            paired_at_ms: 1,
            last_seen_ms: None,
            connected_once: false,
            model: None,
            permissions: crate::features::DevicePermissions::default(),
        }
    }

    #[test]
    fn m3_store_without_permissions_loads_with_everything_disabled() -> io::Result<()> {
        let dir = temp_dir("migrate");
        fs::create_dir_all(&dir)?;
        let file = TrustFile::new(&dir);
        // A store written by the M3 build: no `permissions` field.
        fs::write(
            file.path(),
            br#"{"format":1,"devices":[{"id":"a","name":"Phone","kind":"phone","platform":"android","paired_at_ms":1,"connected_once":true,"model":"SM-A266B"}]}"#,
        )?;
        let loaded = file.load()?;
        assert_eq!(loaded.devices.len(), 1);
        assert!(loaded.recovered_from.is_none());
        assert_eq!(
            loaded.devices[0].permissions,
            crate::features::DevicePermissions::default()
        );
        // Saving and loading keeps granted permissions.
        let mut granted = loaded.devices[0].clone();
        granted.permissions.clipboard_send = true;
        file.save(&[granted])?;
        assert!(file.load()?.devices[0].permissions.clipboard_send);
        fs::remove_dir_all(dir)
    }

    #[test]
    fn missing_store_is_empty_and_saves_round_trip() -> io::Result<()> {
        let dir = temp_dir("round");
        let file = TrustFile::new(&dir);
        assert!(file.load()?.devices.is_empty());
        file.save(&[device("a"), device("b")])?;
        let loaded = file.load()?;
        assert_eq!(loaded.devices.len(), 2);
        assert!(loaded.recovered_from.is_none());
        fs::remove_dir_all(dir)
    }

    #[test]
    fn damaged_store_is_moved_aside_not_overwritten() -> io::Result<()> {
        let dir = temp_dir("damaged");
        fs::create_dir_all(&dir)?;
        let file = TrustFile::new(&dir);
        fs::write(file.path(), b"{\"format\":1,\"devices\":[{\"id\":")?;
        let loaded = file.load()?;
        assert!(loaded.devices.is_empty());
        let aside = loaded
            .recovered_from
            .ok_or_else(|| io::Error::other("not recovered"))?;
        assert_eq!(fs::read(&aside)?, b"{\"format\":1,\"devices\":[{\"id\":");
        assert!(!file.path().exists());
        fs::remove_dir_all(dir)
    }

    #[test]
    fn unknown_format_is_moved_aside() -> io::Result<()> {
        let dir = temp_dir("format");
        fs::create_dir_all(&dir)?;
        let file = TrustFile::new(&dir);
        fs::write(file.path(), b"{\"format\":99,\"devices\":[]}")?;
        assert!(file.load()?.recovered_from.is_some());
        fs::remove_dir_all(dir)
    }
}
