//! The PC engine: TLS listener, trusted sessions, pairing, trust store, revocation and mDNS
//! advertisement, behind one handle. The desktop app embeds it (D-10).
//!
//! Concurrency: one accept task, one task per connection. The trust set, the registry of active
//! connections and the pairing window live in one `std::sync::Mutex` ([`state::Shared`]) that
//! is held only for short, non-blocking sections; the certificate verifier reads the same state,
//! so registration, revocation and verification are serialized as specification §9.2 requires.
//! Trust-store writes are serialized by a separate async lock and run on the blocking pool.
//!
//! Observers read a [`Snapshot`] from a `watch` channel. Publishing never waits, so a slow UI
//! cannot stall networking.

mod conn;
pub mod explorer;
mod features_view;
pub mod gallery;
mod pairing;
pub mod screen;
mod state;
pub mod webcam;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::identity::{Fingerprint, Identity};
use crate::session::Timing;
use crate::trust::{TrustFile, TrustPersistence};

pub use features_view::{DeviceFeatures, ExtView, FeaturesSnapshot, NotificationView};
pub use state::Decision;

pub use crate::files::book::{
    Direction as TransferDirection, FileView, TransferStatus, TransferView,
};

/// File transfers of every device and the download folder, published on change and at most
/// four times a second while bytes flow.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FilesSnapshot {
    /// Increases with every published change.
    pub revision: u64,
    /// Transfers of all devices, newest first.
    pub transfers: Vec<TransferView>,
    /// Folder for received files.
    pub download_dir: Option<PathBuf>,
}

use crate::features::DevicePermissions;
use crate::features::clipboard::HistoryConfig;
use crate::protocol::ClipOrigin;

/// The default TCP port (unassigned in the IANA registry, checked 2026-12-23).
pub const DEFAULT_PORT: u16 = 4716;

/// Timeouts. Defaults are the specification values; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub struct EngineTiming {
    /// Session timing (§6.3).
    pub session: Timing,
    /// TLS handshake limit.
    pub handshake: Duration,
    /// Pairing window lifetime (§8.4).
    pub pairing_window: Duration,
    /// Arrival of the phone's `hello` and `pair_request` (§8.4).
    pub pairing_request: Duration,
    /// The user's decision (§8.4).
    pub pairing_decision: Duration,
}

impl Default for EngineTiming {
    fn default() -> Self {
        Self {
            session: Timing::default(),
            handshake: crate::transport::tls::HANDSHAKE_TIMEOUT,
            pairing_window: Duration::from_secs(300),
            pairing_request: Duration::from_secs(10),
            pairing_decision: Duration::from_secs(120),
        }
    }
}

/// Engine configuration.
pub struct EngineConfig {
    /// This PC's name, 1–63 bytes.
    pub device_name: String,
    /// Application version, 1–32 bytes.
    pub app_version: String,
    /// Address to listen on. Port 0 picks a free port.
    pub listen: SocketAddr,
    /// Fall back to an OS-assigned port when `listen` is busy.
    pub port_fallback: bool,
    /// Advertise over mDNS.
    pub advertise: bool,
    /// Directory of the trust store (used when `persistence` is `None`).
    pub data_dir: PathBuf,
    /// Override of the trust-store persistence (tests).
    pub persistence: Option<Arc<dyn TrustPersistence>>,
    /// Timeouts.
    pub timing: EngineTiming,
}

impl EngineConfig {
    /// Production defaults: all IPv4 interfaces on [`DEFAULT_PORT`], mDNS on.
    pub fn new(device_name: String, app_version: String, data_dir: PathBuf) -> Self {
        Self {
            device_name,
            app_version,
            listen: SocketAddr::from((Ipv4Addr::UNSPECIFIED, DEFAULT_PORT)),
            port_fallback: true,
            advertise: true,
            data_dir,
            persistence: None,
            timing: EngineTiming::default(),
        }
    }
}

/// The engine could not start.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// The trust store exists but cannot be read; starting empty would overwrite it later.
    #[error("trusted devices could not be read: {0}")]
    TrustStore(std::io::Error),
    /// TLS configuration failed.
    #[error("TLS setup failed: {0}")]
    Tls(#[from] rustls::Error),
    /// The configured device name or version violates protocol limits.
    #[error("invalid local device description")]
    LocalHello,
}

/// A user request the engine could not carry out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CommandError {
    /// No trusted device has this ID.
    #[error("unknown device")]
    UnknownDevice,
    /// The device is not connected.
    #[error("the device is not connected")]
    NotConnected,
    /// No pairing request is waiting for a decision.
    #[error("no pairing request is waiting")]
    NoPairingRequest,
    /// A pairing window could not be opened.
    #[error("pairing could not start: {0}")]
    Pairing(String),
    /// The name is empty or longer than 63 bytes.
    #[error("names must be 1 to 63 bytes")]
    InvalidName,
    /// The change took effect but could not be saved.
    #[error("the change could not be saved: {0}")]
    NotSaved(String),
    /// The feature is not allowed for this device (here or on the device).
    #[error("this is not allowed for this device")]
    NotPermitted,
    /// The device's app does not support the feature.
    #[error("the device's OpenLink app does not support this; update it")]
    NotSupported,
    /// Too many requests are waiting; try again.
    #[error("the device is busy; try again")]
    Busy,
    /// The text is larger than the 64 KiB limit.
    #[error("the text is larger than 64 KiB")]
    TooLarge,
    /// A malformed argument.
    #[error("invalid input: {0}")]
    InvalidInput(&'static str),
    /// The request cannot be carried out now.
    #[error("{0}")]
    Refused(String),
}

/// Everything the UI shows, published on every change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// Increases with every published change; observers can detect ordering.
    pub revision: u64,
    /// This PC.
    pub local: LocalInfo,
    /// The TCP listener.
    pub listener: ListenerStatus,
    /// mDNS advertisement.
    pub discovery: DiscoveryStatus,
    /// Trusted devices, ordered by display name.
    pub devices: Vec<DeviceSnapshot>,
    /// The pairing window.
    pub pairing: PairingSnapshot,
    /// Trust-store warnings the user must see.
    pub trust_notice: Option<TrustNotice>,
}

/// This PC's identity and reachability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalInfo {
    /// Device ID.
    pub device_id: String,
    /// Device name.
    pub name: String,
    /// LAN IPv4 addresses phones can use.
    pub addresses: Vec<Ipv4Addr>,
}

/// Listener state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListenerStatus {
    /// Binding is in progress.
    Starting,
    /// Bound and accepting.
    Listening {
        /// Actual port.
        port: u16,
        /// True if the preferred port was busy and the OS chose this one.
        fallback: bool,
    },
    /// Binding failed; phones cannot connect.
    Failed {
        /// OS error text.
        message: String,
    },
}

/// mDNS state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryStatus {
    /// Disabled in the configuration.
    Disabled,
    /// Records are announced.
    Advertising,
    /// mDNS could not start; phones use last-known or manual addresses.
    Failed {
        /// Error text.
        message: String,
    },
}

/// A trusted device as the UI sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceSnapshot {
    /// Device ID.
    pub id: String,
    /// Local name if set, otherwise the reported name.
    pub display_name: String,
    /// The name the device reports.
    pub reported_name: String,
    /// The local name, if the user set one.
    pub local_name: Option<String>,
    /// `hello.device_kind`.
    pub kind: String,
    /// `hello.platform`.
    pub platform: String,
    /// Pairing time, ms since the epoch.
    pub paired_at_ms: u64,
    /// Last time the device was connected.
    pub last_seen_ms: Option<u64>,
    /// Connection state.
    pub connection: ConnectionStatus,
    /// Whether it ever completed a trusted session.
    pub connected_once: bool,
    /// Latest `device_info` from this session, or the stored model while offline.
    pub info: Option<DeviceInfoSnapshot>,
    /// Latest `battery` from the current session. `None` while disconnected: stale battery
    /// values are never shown as current.
    pub battery: Option<BatterySnapshot>,
    /// Remote address of the current session.
    pub address: Option<SocketAddr>,
    /// Feature permissions granted on this PC.
    pub permissions: DevicePermissions,
}

/// Connection state of a trusted device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionStatus {
    /// A session is established.
    Connected {
        /// Since when.
        since_ms: u64,
    },
    /// TLS completed, hello exchange in progress.
    Connecting,
    /// No session.
    Disconnected,
    /// The user disconnected it from this PC; it reconnects when its user asks.
    DisconnectedByUser,
}

/// Device description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfoSnapshot {
    /// Model.
    pub model: String,
    /// Manufacturer, if reported in this session.
    pub manufacturer: Option<String>,
    /// OS version, if reported in this session.
    pub os_version: Option<String>,
    /// API level, if reported.
    pub api_level: Option<u32>,
    /// Whether this came from the current session (false: stored from an earlier one).
    pub live: bool,
}

/// Battery state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatterySnapshot {
    /// 0–100.
    pub level: u8,
    /// Charging.
    pub charging: bool,
    /// Power source wire value.
    pub plugged: &'static str,
    /// When it was received.
    pub updated_ms: u64,
}

/// Pairing window state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairingSnapshot {
    /// No window.
    Closed,
    /// Waiting for a phone to scan the code.
    Open {
        /// The QR payload. Contains the pairing secret; render it, never log it.
        qr_payload: String,
        /// Addresses in the payload.
        addresses: Vec<SocketAddr>,
        /// When the window closes, ms since the epoch.
        expires_at_ms: u64,
        /// Something happened that the user should know.
        notice: Option<PairingNotice>,
    },
    /// A phone proved the secret; the user must compare codes.
    AwaitingDecision {
        /// Pass this to [`Engine::decide_pairing`]; a decision for another request is refused.
        request_id: u64,
        /// The phone's name from its hello.
        phone_name: String,
        /// The phone's platform.
        platform: String,
        /// The verification code, `123 456`.
        sas: String,
        /// When the request times out, ms since the epoch.
        decision_deadline_ms: u64,
    },
    /// Pairing completed and both sides store trust.
    Succeeded {
        /// The new device's ID.
        device_id: String,
        /// Its name.
        name: String,
    },
    /// The window expired without pairing.
    Expired,
    /// Pairing failed for a reason the user must see.
    Failed {
        /// Why.
        reason: PairingFailure,
    },
}

/// Pairing notices shown in the open window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingNotice {
    /// A device connected with a wrong or old code.
    InvalidAttempt,
    /// The user rejected a request; a new code is shown.
    Rejected,
    /// The phone disconnected before the user decided.
    PhoneLeft,
    /// The decision timed out; a new code is shown.
    TimedOut,
}

/// Terminal pairing failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingFailure {
    /// The PC could not save the new device.
    TrustNotSaved,
}

/// Trust-store warnings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustNotice {
    /// The store was damaged, moved aside and started empty.
    Recovered {
        /// Where the damaged file was moved.
        backup: PathBuf,
    },
    /// A removal took effect but is not saved; after a restart the device would be trusted again.
    RemovalNotSaved,
}

/// The running engine.
pub struct Engine {
    inner: Arc<state::Shared>,
    snapshot: watch::Receiver<Snapshot>,
    task: Option<JoinHandle<()>>,
}

impl Engine {
    /// Starts listening and, if configured, advertising.
    pub async fn start(config: EngineConfig, identity: Identity) -> Result<Self, EngineError> {
        let persistence: Arc<dyn TrustPersistence> = match &config.persistence {
            Some(p) => Arc::clone(p),
            None => Arc::new(TrustFile::new(&config.data_dir)),
        };
        let loaded = TrustFile::new(&config.data_dir)
            .load()
            .map_err(EngineError::TrustStore)?;
        let (inner, snapshot) = state::Shared::new(&config, identity, persistence, loaded)?;
        let parts = inner.checkpoint_dir.clone();
        tokio::task::spawn_blocking(move || crate::files::stream::checkpoint::prune(&parts, None));
        let listener = bind(&config).await;
        let task = conn::start(Arc::clone(&inner), listener, config.advertise);
        Ok(Self {
            inner,
            snapshot,
            task: Some(task),
        })
    }

    /// The latest snapshot and change notifications.
    pub fn subscribe(&self) -> watch::Receiver<Snapshot> {
        self.snapshot.clone()
    }

    /// This PC's fingerprint.
    pub fn fingerprint(&self) -> Fingerprint {
        self.inner.fingerprint()
    }

    /// Opens a pairing window (or replaces the current one with a fresh code).
    pub fn open_pairing(&self) -> Result<(), CommandError> {
        self.inner.open_pairing()
    }

    /// Closes the pairing window; a request awaiting a decision is rejected.
    pub fn close_pairing(&self) {
        self.inner.close_pairing();
    }

    /// Accepts or rejects the pairing request `request_id` shown to the user.
    pub fn decide_pairing(&self, request_id: u64, accept: bool) -> Result<(), CommandError> {
        let decision = if accept {
            Decision::Accept
        } else {
            Decision::Reject
        };
        self.inner.decide(request_id, decision)
    }

    /// Sets or clears a device's local name.
    pub async fn rename(&self, id: &str, name: Option<String>) -> Result<(), CommandError> {
        self.inner.rename(id, name).await
    }

    /// Ends the device's session; it does not reconnect until its user asks.
    pub fn disconnect(&self, id: &str) -> Result<(), CommandError> {
        self.inner.disconnect(id)
    }

    /// Revokes a device: it is removed from the trust set, its sessions end (it is told with
    /// `unpair` when connected), then the removal is saved.
    pub async fn forget(&self, id: &str) -> Result<(), CommandError> {
        self.inner.forget(id).await
    }

    // ----- Features (specification §11.4–§11.6) -----

    /// Notification and clipboard state, published on every change.
    pub fn subscribe_features(&self) -> watch::Receiver<FeaturesSnapshot> {
        self.inner.features_tx.subscribe()
    }

    /// Sets a device's feature permissions. Revocations take effect immediately.
    pub async fn set_permissions(
        &self,
        id: &str,
        permissions: DevicePermissions,
    ) -> Result<(), CommandError> {
        self.inner.set_permissions(id, permissions).await
    }

    /// Asks the phone to dismiss one of its notifications; the result is published later.
    pub fn dismiss_notification(&self, id: &str, key: &str) -> Result<(), CommandError> {
        self.inner.dismiss_notification(id, key)
    }

    /// Replies to a notification; the result is published later. Success means the phone
    /// handed the text to the app, not that the recipient received it.
    pub fn reply_notification(
        &self,
        id: &str,
        key: &str,
        reply: &str,
        text: &str,
    ) -> Result<(), CommandError> {
        self.inner.reply_notification(id, key, reply, text)
    }

    /// Sends a media transport operation (position_ms only for seeking).
    pub fn media_control(
        &self,
        id: &str,
        session: &str,
        action: crate::protocol::MediaAction,
        position_ms: Option<u64>,
    ) -> Result<(), CommandError> {
        self.inner.media_control(id, session, action, position_ms)
    }

    /// Rings the phone for seconds (1 to 30) or, with None, stops ringing.
    pub fn ring_phone(&self, id: &str, seconds: Option<u64>) -> Result<(), CommandError> {
        self.inner.ring_phone(id, seconds)
    }

    /// Album artwork of a media session, by artwork id.
    pub fn media_artwork(&self, id: &str, art: &str) -> Option<std::sync::Arc<[u8]>> {
        self.inner.media_artwork(id, art)
    }

    /// Marks notifications as seen on this PC; None marks all of the device.
    pub fn mark_notifications_seen(
        &self,
        id: &str,
        keys: Option<Vec<String>>,
    ) -> Result<(), CommandError> {
        self.inner.mark_seen(id, keys)
    }

    /// Hides a notification on this PC; it stays on the phone.
    pub fn hide_notification(&self, id: &str, key: &str) -> Result<(), CommandError> {
        self.inner.hide_notification(id, key)
    }

    /// The validated PNG of an app icon, if received.
    pub fn notification_icon(&self, id: &str, icon: &str) -> Option<std::sync::Arc<[u8]>> {
        self.inner.notification_icon(id, icon)
    }

    /// Requests a full notification snapshot from the phone.
    pub fn refresh_notifications(&self, id: &str) -> Result<(), CommandError> {
        self.inner.request_snapshot(id)
    }

    /// Sends text to one device. Returns the transfer id.
    pub fn send_clipboard(
        &self,
        id: &str,
        text: &str,
        origin: ClipOrigin,
        sensitive: bool,
    ) -> Result<String, CommandError> {
        self.inner.send_clipboard(id, text, origin, sensitive)
    }

    /// The text of a retained clipboard transfer.
    pub fn clipboard_text(&self, transfer: &str) -> Option<std::sync::Arc<str>> {
        self.inner.clipboard_text(transfer)
    }

    /// The text of received transfer `transfer` if automatic application may write it now:
    /// still waiting, the newest received text, and its device connected with clipboard access.
    pub fn clipboard_text_to_apply(&self, transfer: &str) -> Option<std::sync::Arc<str>> {
        self.inner.clipboard_text_to_apply(transfer)
    }

    /// Records that received text was written to this PC's clipboard (acknowledged as applied).
    pub fn clipboard_copied(&self, transfer: &str) -> Result<(), CommandError> {
        self.inner.clipboard_copied(transfer)
    }

    /// Deletes one clipboard entry, or all with None.
    pub fn delete_clipboard(&self, transfer: Option<&str>) -> Result<(), CommandError> {
        self.inner.delete_clipboard(transfer)
    }

    /// Applies clipboard history preferences; disabling history clears it.
    pub fn configure_clipboard_history(&self, config: HistoryConfig) {
        self.inner.configure_history(config);
    }

    // ----- Files (specification §11.7) -----

    /// File transfers, published on change.
    pub fn subscribe_files(&self) -> watch::Receiver<FilesSnapshot> {
        self.inner.files_tx.subscribe()
    }

    /// Webcam state, using the common AVC viewer snapshot.
    pub fn subscribe_webcam(&self) -> watch::Receiver<screen::ScreenSnapshot> {
        self.inner.webcam_tx.subscribe()
    }
    /// Request a camera preview from the selected phone.
    pub fn start_webcam(
        &self,
        id: &str,
        front: bool,
    ) -> Result<screen::ViewerStream, CommandError> {
        self.start_webcam_mode(id, front, None)
    }
    /// Starts an advertised mode, or lets the phone select its default.
    pub fn start_webcam_mode(
        &self,
        id: &str,
        front: bool,
        mode: Option<u8>,
    ) -> Result<screen::ViewerStream, CommandError> {
        self.inner.start_webcam(id, front, mode)
    }
    /// End camera preview.
    pub fn stop_webcam(&self) {
        self.inner.stop_webcam();
    }
    /// Request a supported adjustment on the currently approved camera session.
    pub fn adjust_webcam(&self, control: u8, value: u16) -> Result<(), CommandError> {
        self.inner.adjust_webcam(control, value)
    }
    /// Request an IDR to recover the camera decoder.
    pub fn webcam_keyframe(&self) {
        self.inner.webcam_keyframe(None);
    }

    /// Screen mirroring, published on change and once per second while streaming.
    pub fn subscribe_screen(&self) -> watch::Receiver<screen::ScreenSnapshot> {
        self.inner.screen_tx.subscribe()
    }

    /// Opens a gallery lease for the current authenticated control session.
    pub fn open_gallery(&self, id: &str) -> Result<gallery::Gallery, CommandError> {
        self.inner.open_gallery(id, false)
    }

    /// Open a distinct document lease bound to this authenticated connection.
    pub fn open_explorer(&self, id: &str) -> Result<explorer::Explorer, CommandError> {
        self.inner.open_gallery(id, true).map(explorer::Explorer)
    }

    /// Asks the phone to share its screen within quality. Ends any other stream first. The
    /// returned queue carries viewer packets ([screen]); dropping it ends the stream.
    pub fn start_screen(
        &self,
        id: &str,
        quality: crate::protocol::ScreenQuality,
    ) -> Result<screen::ViewerStream, CommandError> {
        self.inner.start_screen(id, quality)
    }

    /// Ends the active screen stream, if any.
    pub fn stop_screen(&self) {
        self.inner.stop_screen();
    }

    /// Requests an IDR (rate limited) and/or sets new quality bounds for the active stream.
    pub fn control_screen(
        &self,
        keyframe: bool,
        quality: Option<crate::protocol::ScreenQuality>,
    ) -> Result<(), CommandError> {
        self.inner.control_screen(keyframe, quality)
    }

    /// Offers local files to a device. Returns the transfer id.
    pub fn send_files(&self, id: &str, paths: &[PathBuf]) -> Result<String, CommandError> {
        self.inner.send_files(id, paths)
    }

    /// Accepts (into the download folder) or declines an incoming offer.
    pub fn respond_file_offer(&self, transfer: &str, accept: bool) -> Result<(), CommandError> {
        self.inner.respond_file_offer(transfer, accept)
    }

    /// Cancels a transfer.
    pub fn cancel_file_transfer(&self, transfer: &str) -> Result<(), CommandError> {
        self.inner.cancel_file_transfer(transfer)
    }

    /// Removes finished transfers from the list.
    pub fn clear_file_transfers(&self) {
        self.inner.clear_file_transfers();
    }

    /// Sets the folder for received files.
    pub fn set_download_dir(&self, dir: PathBuf) {
        self.inner.set_download_dir(dir);
    }

    /// The local path of file `index` of a transfer: a verified received file or a sent source.
    pub fn transfer_path(&self, transfer: &str, index: usize) -> Option<PathBuf> {
        self.inner.transfer_path(transfer, index)
    }

    /// Closes every session gracefully, withdraws the mDNS record and retries unsaved trust
    /// changes.
    pub async fn shutdown(mut self) {
        self.inner.cancel.cancel();
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
        self.inner.finish().await;
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.inner.cancel.cancel();
    }
}

async fn bind(config: &EngineConfig) -> Result<(TcpListener, bool), std::io::Error> {
    match TcpListener::bind(config.listen).await {
        Ok(listener) => Ok((listener, false)),
        Err(error) if config.port_fallback && config.listen.port() != 0 => {
            tracing::warn!(%error, port = config.listen.port(), "preferred port unavailable");
            let any = SocketAddr::new(config.listen.ip(), 0);
            TcpListener::bind(any).await.map(|l| (l, true))
        }
        Err(error) => Err(error),
    }
}
