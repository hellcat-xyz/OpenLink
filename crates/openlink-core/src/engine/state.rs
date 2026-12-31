//! Shared engine state: trust set, registry of active connections, pairing window and snapshot.
//!
//! Ordering rules (specification §9.1, §9.2):
//! - Every trust mutation increments `trust_version` inside the state lock. Writes persist a
//!   `(list, version)` pair taken under the lock, are serialized by `write_lock`, and only clear
//!   flags that belong to a version they actually wrote.
//! - Removal is synchronous in memory (the verifier and registration see it at once); its write
//!   follows. Addition is written first and applied only if no removal of the same device
//!   happened while the write was in flight.
//! - Snapshots carry a revision taken under the lock; an older snapshot never replaces a newer one.

use std::collections::{BTreeMap, HashMap};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use super::{
    BatterySnapshot, CommandError, ConnectionStatus, DeviceInfoSnapshot, DeviceSnapshot,
    DiscoveryStatus, EngineConfig, EngineError, EngineTiming, ListenerStatus, LocalInfo,
    PairingSnapshot, Snapshot, TrustNotice,
};
use crate::identity::{Fingerprint, Identity};
use crate::protocol::{
    AppVersion, CAP_BATTERY, CAP_DEVICE_INFO, Capabilities, DeviceKind, DeviceName, GoodbyeReason,
    Hello, Message,
};
use crate::session::SessionCommand;
use crate::transport::tls::{ServerTls, TrustPolicy};
use crate::trust::{Loaded, TrustPersistence, TrustedDevice, now_ms};

/// The user's answer to a pairing request, or the window closing under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Accept: store the phone and send `pair_accepted`.
    Accept,
    /// Reject: send `pair_rejected` (`user_rejected`) and rotate the secret.
    Reject,
    /// The window closed or expired: `pair_rejected` (`window_closed`).
    WindowClosed,
}

/// A registered session.
pub(super) struct Conn {
    pub id: u64,
    pub commands: mpsc::Sender<SessionCommand>,
    pub cancel: CancellationToken,
    pub address: SocketAddr,
    pub established_ms: Option<u64>,
}

impl Conn {
    /// Asks the session to close with `reason`; falls back to cancellation (goodbye `shutdown`)
    /// if its command queue is full, so a close is never lost.
    pub fn close(&self, reason: GoodbyeReason) {
        if self
            .commands
            .try_send(SessionCommand::CloseWith(reason))
            .is_err()
        {
            self.cancel.cancel();
        }
    }
}

pub(super) struct Device {
    pub stored: TrustedDevice,
    /// The trust version at which this entry was (re)created. A stale `unpair` from an earlier
    /// trust relationship cannot remove a newer pairing.
    pub generation: u64,
    pub conn: Option<Conn>,
    pub info: Option<crate::protocol::DeviceInfo>,
    pub battery: Option<BatterySnapshot>,
    pub by_user: bool,
    /// Notification and clipboard state of the current session.
    pub feat: feature_ops::DeviceFeatureState,
}

pub(super) struct State {
    pub devices: BTreeMap<Fingerprint, Device>,
    pub pairing: super::pairing::Pairing,
    pub listener: Option<ListenerStatus>,
    pub discovery: DiscoveryStatus,
    pub addresses: Vec<Ipv4Addr>,
    pub trust_notice: Option<TrustNotice>,
    /// Incremented by every in-memory trust mutation.
    pub trust_version: u64,
    /// Highest version known to be on disk.
    pub written_version: u64,
    /// Version of the latest removal that is not yet on disk.
    pub removal_pending: Option<u64>,
    /// Removals that happened while an addition was being written: fingerprint to version.
    pub removed_during_add: HashMap<Fingerprint, u64>,
    pub adding: bool,
    /// A background save is queued and has not taken its snapshot yet.
    pub save_queued: bool,
    pub revision: u64,
    pub next_id: u64,
    /// Clipboard transfers of all devices.
    pub clipboard: crate::features::clipboard::ClipboardBook,
    /// Last alert number handed to a notification.
    pub alert_seq: u64,
    /// Revision of the features snapshot.
    pub features_revision: u64,
    /// Revision of the files snapshot.
    pub files_revision: u64,
    /// Folder for received files; `None` until the app configures one.
    pub download_dir: Option<std::path::PathBuf>,
}

impl State {
    fn dirty(&self) -> bool {
        self.trust_version > self.written_version
    }

    /// Removes a device from the in-memory trust set. Returns its session, if any.
    fn remove(&mut self, fingerprint: &Fingerprint) -> Option<Option<Conn>> {
        let mut device = self.devices.remove(fingerprint)?;
        // Transfers of a revoked device stop at once; partial files are deleted by their tasks.
        device
            .feat
            .files
            .stop_all(None, crate::protocol::FileCancelReason::Revoked, now_ms());
        // Forgetting a device deletes its notifications (with the entry) and its clipboard data.
        self.clipboard.drop_device(&device.stored.id, true, true);
        self.trust_version += 1;
        self.removal_pending = Some(self.trust_version);
        if self.adding {
            self.removed_during_add
                .insert(*fingerprint, self.trust_version);
        }
        Some(device.conn)
    }
}

/// The verifier's view of the trust set and pairing window.
#[derive(Debug)]
pub(super) struct PolicyView(Arc<Mutex<State>>);

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("devices", &self.devices.len())
            .field("trust_version", &self.trust_version)
            .finish_non_exhaustive()
    }
}

impl TrustPolicy for PolicyView {
    fn is_trusted(&self, fingerprint: &Fingerprint) -> bool {
        lock(&self.0).devices.contains_key(fingerprint)
    }

    fn pairing_open(&self) -> bool {
        lock(&self.0).pairing.accepts_connections()
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    // Every critical section mutates through single map operations, so a panic while holding
    // the lock cannot leave the trust set half-updated.
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) struct Shared {
    pub fingerprint: Fingerprint,
    pub device_name: String,
    pub checkpoint_dir: std::path::PathBuf,
    pub session_hello: Hello,
    pub pairing_hello: Hello,
    pub timing: EngineTiming,
    pub cancel: CancellationToken,
    pub tls: ServerTls,
    state: Arc<Mutex<State>>,
    snapshot: watch::Sender<Snapshot>,
    persistence: Arc<dyn TrustPersistence>,
    write_lock: tokio::sync::Mutex<()>,
    pub(super) features_tx: watch::Sender<super::FeaturesSnapshot>,
    pub(super) files_tx: watch::Sender<super::FilesSnapshot>,
    pub(super) screen_tx: watch::Sender<super::screen::ScreenSnapshot>,
    pub(super) webcam_tx: watch::Sender<super::screen::ScreenSnapshot>,
}

fn hello(config: &EngineConfig, capabilities: &[&str]) -> Result<Hello, EngineError> {
    let capabilities = capabilities
        .iter()
        .map(|c| crate::protocol::Capability::new(*c))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| EngineError::LocalHello)?;
    Ok(Hello {
        app_version: AppVersion::new(config.app_version.clone())
            .map_err(|_| EngineError::LocalHello)?,
        device_name: DeviceName::new(config.device_name.clone())
            .map_err(|_| EngineError::LocalHello)?,
        device_kind: DeviceKind::Desktop,
        platform: crate::protocol::Platform::new("windows").map_err(|_| EngineError::LocalHello)?,
        capabilities: Capabilities::new(capabilities).map_err(|_| EngineError::LocalHello)?,
    })
}

/// Publishes `next` unless the channel already holds a newer revision.
pub(super) fn publish_ordered(tx: &watch::Sender<Snapshot>, next: Snapshot) -> bool {
    tx.send_if_modified(|current| {
        if next.revision <= current.revision {
            return false;
        }
        let changed = Snapshot {
            revision: current.revision,
            ..next.clone()
        } != *current;
        *current = next;
        changed
    })
}

impl Shared {
    pub fn new(
        config: &EngineConfig,
        identity: Identity,
        persistence: Arc<dyn TrustPersistence>,
        loaded: Loaded,
    ) -> Result<(Arc<Self>, watch::Receiver<Snapshot>), EngineError> {
        let mut devices = BTreeMap::new();
        for stored in loaded.devices {
            if let Some(fp) = Fingerprint::from_device_id(&stored.id) {
                devices.insert(
                    fp,
                    Device {
                        stored,
                        generation: 0,
                        conn: None,
                        info: None,
                        battery: None,
                        by_user: false,
                        feat: feature_ops::DeviceFeatureState::default(),
                    },
                );
            }
        }
        let state = Arc::new(Mutex::new(State {
            devices,
            pairing: super::pairing::Pairing::Closed,
            listener: None,
            discovery: DiscoveryStatus::Disabled,
            addresses: crate::discovery::lan_addresses(),
            trust_notice: loaded
                .recovered_from
                .map(|backup| TrustNotice::Recovered { backup }),
            trust_version: 0,
            written_version: 0,
            removal_pending: None,
            removed_during_add: HashMap::new(),
            adding: false,
            save_queued: false,
            revision: 0,
            next_id: 1,
            clipboard: crate::features::clipboard::ClipboardBook::default(),
            alert_seq: 0,
            features_revision: 0,
            files_revision: 0,
            download_dir: None,
        }));
        let tls = ServerTls::new(&identity, Arc::new(PolicyView(Arc::clone(&state))))?
            .with_handshake_timeout(config.timing.handshake);
        let fingerprint = identity.fingerprint();
        let (snapshot, rx) = watch::channel(Snapshot {
            revision: 0,
            local: LocalInfo {
                device_id: fingerprint.device_id(),
                name: config.device_name.clone(),
                addresses: Vec::new(),
            },
            listener: ListenerStatus::Starting,
            discovery: DiscoveryStatus::Disabled,
            devices: Vec::new(),
            pairing: PairingSnapshot::Closed,
            trust_notice: None,
        });
        let shared = Arc::new(Self {
            fingerprint,
            device_name: config.device_name.clone(),
            checkpoint_dir: config.data_dir.join("explorer-parts"),
            session_hello: hello(
                config,
                &[
                    CAP_DEVICE_INFO,
                    CAP_BATTERY,
                    crate::protocol::CAP_FEATURES,
                    crate::protocol::CAP_NOTIFICATIONS,
                    crate::protocol::CAP_CLIPBOARD,
                    crate::protocol::CAP_FILES,
                    crate::protocol::CAP_REPLIES,
                    crate::protocol::CAP_MEDIA,
                    crate::protocol::CAP_RING,
                    crate::protocol::CAP_SCREEN,
                    crate::protocol::CAP_WEBCAM,
                    crate::protocol::CAP_GALLERY,
                    crate::protocol::CAP_EXPLORER,
                    crate::protocol::CAP_EXPLORER_RESUME,
                ],
            )?,
            pairing_hello: hello(config, &[])?,
            timing: config.timing,
            cancel: CancellationToken::new(),
            tls,
            state,
            snapshot,
            persistence,
            write_lock: tokio::sync::Mutex::new(()),
            features_tx: watch::channel(super::FeaturesSnapshot::default()).0,
            files_tx: watch::channel(super::FilesSnapshot::default()).0,
            screen_tx: watch::channel(super::screen::ScreenSnapshot::default()).0,
            webcam_tx: watch::channel(super::screen::ScreenSnapshot::default()).0,
        });
        shared.publish();
        Ok((shared, rx))
    }

    pub fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    pub fn next_id(&self) -> u64 {
        let mut state = self.lock();
        state.next_id += 1;
        state.next_id
    }

    /// Builds the snapshot under the lock with a new revision and publishes it. Never waits for
    /// observers; a concurrent publisher with an older revision cannot overwrite it.
    pub fn publish(&self) {
        let snapshot = {
            let mut state = self.lock();
            state.revision += 1;
            build_snapshot(self, &state)
        };
        publish_ordered(&self.snapshot, snapshot);
    }

    pub fn set_listener(&self, status: ListenerStatus) {
        self.lock().listener = Some(status);
        self.publish();
    }

    pub fn set_discovery(&self, status: DiscoveryStatus) {
        self.lock().discovery = status;
        self.publish();
    }

    pub fn refresh_addresses(&self) {
        let addresses = crate::discovery::lan_addresses();
        let changed = {
            let mut state = self.lock();
            let changed = state.addresses != addresses;
            state.addresses = addresses;
            changed
        };
        if changed {
            self.publish();
        }
    }

    // ----- Registry (specification §9.2) -----

    /// Registers a trusted connection, re-checking trust in the same critical section as
    /// revocation. Returns the trust generation and the session it replaces, or gives the
    /// connection back if the device was revoked after the verifier admitted it.
    pub fn register(
        &self,
        fingerprint: Fingerprint,
        conn: Conn,
    ) -> Result<(u64, Option<Conn>), Conn> {
        let result = {
            let mut guard = self.lock();
            let state = &mut *guard;
            let Some(device) = state.devices.get_mut(&fingerprint) else {
                return Err(conn);
            };
            device.by_user = false;
            device.battery = None;
            device.info = None;
            feature_ops::reset_session(device, &mut state.clipboard);
            (device.generation, device.conn.replace(conn))
        };
        self.publish();
        self.publish_features();
        Ok(result)
    }

    fn with_registered<R>(
        &self,
        fingerprint: &Fingerprint,
        conn_id: u64,
        f: impl FnOnce(&mut Device) -> R,
    ) -> Option<R> {
        let mut state = self.lock();
        let device = state.devices.get_mut(fingerprint)?;
        if device.conn.as_ref().map(|c| c.id) != Some(conn_id) {
            return None;
        }
        Some(f(device))
    }

    /// Records a metadata change that should reach the disk eventually.
    fn touch(state: &mut State) {
        state.trust_version += 1;
    }

    pub fn established(self: &Arc<Self>, fingerprint: &Fingerprint, conn_id: u64, peer: &Hello) {
        let now = now_ms();
        let updated = {
            let mut state = self.lock();
            let updated = match state.devices.get_mut(fingerprint) {
                Some(device) if device.conn.as_ref().map(|c| c.id) == Some(conn_id) => {
                    if let Some(conn) = device.conn.as_mut() {
                        conn.established_ms = Some(now);
                    }
                    let stored = &mut device.stored;
                    stored.name = peer.device_name.to_string();
                    stored.kind = peer.device_kind.as_str().to_owned();
                    stored.platform = peer.platform.to_string();
                    stored.connected_once = true;
                    stored.last_seen_ms = Some(now);
                    feature_ops::session_started(device, peer);
                    true
                }
                _ => false,
            };
            if updated {
                Self::touch(&mut state);
            }
            updated
        };
        if updated {
            self.publish();
            self.publish_features();
            self.schedule_save();
        }
    }

    /// Handles a feature message, only while the connection is registered.
    pub fn received(self: &Arc<Self>, fingerprint: &Fingerprint, conn_id: u64, message: Message) {
        match message {
            Message::DeviceInfo(_) | Message::Battery(_) => {}
            other => {
                self.feature_message(fingerprint, conn_id, other);
                return;
            }
        }
        match message {
            Message::DeviceInfo(info) => {
                let changed = {
                    let mut state = self.lock();
                    let changed = match state.devices.get_mut(fingerprint) {
                        Some(device) if device.conn.as_ref().map(|c| c.id) == Some(conn_id) => {
                            let model = info.model.to_string();
                            let changed = device.stored.model.as_deref() != Some(model.as_str());
                            device.stored.model = Some(model);
                            device.info = Some(info);
                            Some(changed)
                        }
                        _ => None,
                    };
                    if changed == Some(true) {
                        Self::touch(&mut state);
                    }
                    changed
                };
                if let Some(changed) = changed {
                    self.publish();
                    if changed {
                        self.schedule_save();
                    }
                }
            }
            Message::Battery(battery) => {
                let snapshot = BatterySnapshot {
                    level: battery.level,
                    charging: battery.charging,
                    plugged: battery.plugged.as_str(),
                    updated_ms: now_ms(),
                };
                if self
                    .with_registered(fingerprint, conn_id, |device| {
                        device.battery = Some(snapshot);
                    })
                    .is_some()
                {
                    self.publish();
                }
            }
            // `unpair` arrives through the session's control flag, never through events.
            _ => {}
        }
    }

    /// The device asked to be removed (`unpair`) on a session authenticated as `fingerprint`
    /// under trust `generation` (`None`: not registered yet, so the current entry). Removal is
    /// immediate in memory; persistence follows. Idempotent.
    pub fn peer_unpaired(self: &Arc<Self>, fingerprint: &Fingerprint, generation: Option<u64>) {
        let removed = {
            let mut state = self.lock();
            match state.devices.get(fingerprint) {
                Some(device) if generation.is_none_or(|g| g == device.generation) => {
                    state.remove(fingerprint)
                }
                _ => None,
            }
        };
        let Some(conn) = removed else {
            return;
        };
        tracing::info!(device = %fingerprint, "device unpaired itself");
        if let Some(conn) = conn {
            conn.close(GoodbyeReason::Unpaired);
        }
        self.publish();
        self.publish_features();
        self.schedule_save();
    }

    pub fn unregister(self: &Arc<Self>, fingerprint: &Fingerprint, conn_id: u64) {
        let now = now_ms();
        let was_established = {
            let mut guard = self.lock();
            let state = &mut *guard;
            let established = match state.devices.get_mut(fingerprint) {
                Some(device) if device.conn.as_ref().map(|c| c.id) == Some(conn_id) => {
                    let established = device.conn.take().and_then(|c| c.established_ms).is_some();
                    device.battery = None;
                    device.info = None;
                    feature_ops::reset_session(device, &mut state.clipboard);
                    if established {
                        device.stored.last_seen_ms = Some(now);
                    }
                    Some(established)
                }
                _ => None,
            };
            if established == Some(true) {
                Self::touch(state);
            }
            established
        };
        if let Some(established) = was_established {
            self.publish();
            self.publish_features();
            if established {
                self.schedule_save();
            }
        }
    }

    // ----- User commands -----

    fn find(&self, id: &str) -> Result<Fingerprint, CommandError> {
        let fp = Fingerprint::from_device_id(id).ok_or(CommandError::UnknownDevice)?;
        if self.lock().devices.contains_key(&fp) {
            Ok(fp)
        } else {
            Err(CommandError::UnknownDevice)
        }
    }

    pub fn disconnect(&self, id: &str) -> Result<(), CommandError> {
        let fp = self.find(id)?;
        {
            let mut state = self.lock();
            let device = state
                .devices
                .get_mut(&fp)
                .ok_or(CommandError::UnknownDevice)?;
            let conn = device.conn.as_ref().ok_or(CommandError::NotConnected)?;
            conn.close(GoodbyeReason::Disconnected);
            device.by_user = true;
        }
        self.publish();
        Ok(())
    }

    pub async fn rename(&self, id: &str, name: Option<String>) -> Result<(), CommandError> {
        let fp = self.find(id)?;
        let name = match name.map(|n| n.trim().to_owned()) {
            Some(n) if n.is_empty() => None,
            Some(n) if n.len() > 63 => return Err(CommandError::InvalidName),
            other => other,
        };
        {
            let mut state = self.lock();
            let device = state
                .devices
                .get_mut(&fp)
                .ok_or(CommandError::UnknownDevice)?;
            device.stored.local_name = name;
            Self::touch(&mut state);
        }
        self.publish();
        self.save_current().await.map_err(CommandError::NotSaved)
    }

    pub async fn forget(&self, id: &str) -> Result<(), CommandError> {
        let fp = Fingerprint::from_device_id(id).ok_or(CommandError::UnknownDevice)?;
        self.revoke(fp, true).await
    }

    /// Revocation in specification §9 order: remove from the in-memory trust set and collect
    /// the session in one critical section, close it (`unpair` first when `tell_peer`), then
    /// persist. A failed write keeps the device revoked in memory and raises a notice.
    pub async fn revoke(
        &self,
        fingerprint: Fingerprint,
        tell_peer: bool,
    ) -> Result<(), CommandError> {
        let removed = self.lock().remove(&fingerprint);
        let Some(conn) = removed else {
            return Err(CommandError::UnknownDevice);
        };
        if let Some(conn) = conn {
            if tell_peer {
                let _ = conn
                    .commands
                    .try_send(SessionCommand::Send(Message::Unpair));
            }
            conn.close(GoodbyeReason::Unpaired);
        }
        self.publish();
        self.publish_features();
        self.save_current().await.map_err(CommandError::NotSaved)
    }

    // ----- Persistence (specification §9.1) -----

    async fn write(&self, devices: Vec<TrustedDevice>) -> Result<(), String> {
        let persistence = Arc::clone(&self.persistence);
        tokio::task::spawn_blocking(move || persistence.save(&devices))
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())
    }

    /// Writes the current trust set if it is newer than what is on disk. Serialized with every
    /// other trust write; flags are cleared only for the version actually written.
    pub async fn save_current(&self) -> Result<(), String> {
        let _guard = self.write_lock.lock().await;
        let (list, version) = {
            let mut state = self.lock();
            state.save_queued = false;
            if !state.dirty() && state.removal_pending.is_none() {
                return Ok(());
            }
            let list: Vec<TrustedDevice> =
                state.devices.values().map(|d| d.stored.clone()).collect();
            (list, state.trust_version)
        };
        let result = self.write(list).await;
        {
            let mut state = self.lock();
            match &result {
                Ok(()) => {
                    state.written_version = state.written_version.max(version);
                    if state.removal_pending.is_some_and(|v| v <= version) {
                        state.removal_pending = None;
                        if state.trust_notice == Some(TrustNotice::RemovalNotSaved) {
                            state.trust_notice = None;
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "trust store write failed");
                    if state.removal_pending.is_some() {
                        state.trust_notice = Some(TrustNotice::RemovalNotSaved);
                    }
                }
            }
        }
        self.publish();
        result
    }

    /// Queues a background write. At most one save waits at a time; it writes the newest state.
    pub fn schedule_save(self: &Arc<Self>) {
        {
            let mut state = self.lock();
            if state.save_queued {
                return;
            }
            state.save_queued = true;
        }
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let _ = this.save_current().await;
        });
    }

    /// Adds or updates a device and persists it before it takes effect (specification §9.1).
    /// If the same device is removed while the write is in flight, the addition is dropped and
    /// the store is rewritten without it.
    pub async fn add_trusted(&self, fingerprint: Fingerprint, peer: &Hello) -> Result<(), String> {
        let guard = self.write_lock.lock().await;
        let now = now_ms();
        let (list, entry, start_version) = {
            let mut state = self.lock();
            state.adding = true;
            state.removed_during_add.clear();
            let existing = state.devices.get(&fingerprint).map(|d| d.stored.clone());
            let entry = TrustedDevice {
                id: fingerprint.device_id(),
                name: peer.device_name.to_string(),
                local_name: existing.as_ref().and_then(|e| e.local_name.clone()),
                kind: peer.device_kind.as_str().to_owned(),
                platform: peer.platform.to_string(),
                paired_at_ms: now,
                last_seen_ms: existing.as_ref().and_then(|e| e.last_seen_ms),
                connected_once: false,
                model: existing.as_ref().and_then(|e| e.model.clone()),
                // Pairing never grants feature access, also when an entry is re-paired.
                permissions: crate::features::DevicePermissions::default(),
            };
            let mut list: Vec<TrustedDevice> = state
                .devices
                .values()
                .filter(|d| d.stored.id != entry.id)
                .map(|d| d.stored.clone())
                .collect();
            list.push(entry.clone());
            (list, entry, state.trust_version)
        };
        let written = self.write(list).await;
        let outcome = {
            let mut state = self.lock();
            state.adding = false;
            let revoked = state.removed_during_add.remove(&fingerprint).is_some();
            state.removed_during_add.clear();
            match written {
                Err(error) => Err(error),
                Ok(()) if revoked => {
                    // The file now holds an entry the user removed: rewrite it.
                    state.removal_pending = Some(state.trust_version);
                    Err("the device was removed while pairing completed".to_owned())
                }
                Ok(()) => {
                    // The file holds the state as of `start_version` plus this entry. Changes
                    // made in memory during the write stay dirty.
                    let clean = state.trust_version == start_version;
                    state.trust_version += 1;
                    let generation = state.trust_version;
                    state.devices.insert(
                        fingerprint,
                        Device {
                            stored: entry,
                            generation,
                            conn: None,
                            info: None,
                            battery: None,
                            by_user: false,
                            feat: feature_ops::DeviceFeatureState::default(),
                        },
                    );
                    if clean {
                        state.written_version = generation;
                    }
                    Ok(())
                }
            }
        };
        drop(guard);
        self.publish();
        if outcome.is_err() {
            let _ = self.save_current().await;
        }
        outcome
    }

    /// Called once after every task stopped: writes pending changes and retries unsaved removals.
    pub async fn finish(&self) {
        let _ = self.save_current().await;
    }
}

fn build_snapshot(shared: &Shared, state: &State) -> Snapshot {
    let mut devices: Vec<DeviceSnapshot> = state
        .devices
        .values()
        .map(|device| {
            let stored = &device.stored;
            let connection = match &device.conn {
                Some(Conn {
                    established_ms: Some(since),
                    ..
                }) => ConnectionStatus::Connected { since_ms: *since },
                Some(_) => ConnectionStatus::Connecting,
                None if device.by_user => ConnectionStatus::DisconnectedByUser,
                None => ConnectionStatus::Disconnected,
            };
            let info = match (&device.info, &stored.model) {
                (Some(info), _) => Some(DeviceInfoSnapshot {
                    model: info.model.to_string(),
                    manufacturer: Some(info.manufacturer.to_string()),
                    os_version: Some(info.os_version.to_string()),
                    api_level: info.api_level,
                    live: true,
                }),
                (None, Some(model)) => Some(DeviceInfoSnapshot {
                    model: model.clone(),
                    manufacturer: None,
                    os_version: None,
                    api_level: None,
                    live: false,
                }),
                (None, None) => None,
            };
            DeviceSnapshot {
                id: stored.id.clone(),
                display_name: stored
                    .local_name
                    .clone()
                    .unwrap_or_else(|| stored.name.clone()),
                reported_name: stored.name.clone(),
                local_name: stored.local_name.clone(),
                kind: stored.kind.clone(),
                platform: stored.platform.clone(),
                paired_at_ms: stored.paired_at_ms,
                last_seen_ms: stored.last_seen_ms,
                connection,
                connected_once: stored.connected_once,
                info,
                battery: device.battery,
                address: device.conn.as_ref().map(|c| c.address),
                permissions: stored.permissions,
            }
        })
        .collect();
    devices.sort_by(|a, b| {
        a.display_name
            .to_lowercase()
            .cmp(&b.display_name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    Snapshot {
        revision: state.revision,
        local: LocalInfo {
            device_id: shared.fingerprint.device_id(),
            name: shared.device_name.clone(),
            addresses: state.addresses.clone(),
        },
        listener: state.listener.clone().unwrap_or(ListenerStatus::Starting),
        discovery: state.discovery.clone(),
        devices,
        pairing: state.pairing.snapshot(),
        trust_notice: state.trust_notice.clone(),
    }
}

mod feature_ops;
pub(super) mod file_ops;
pub(super) mod gallery_ops;
pub(super) mod screen_ops;
pub(super) mod webcam_ops;

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(revision: u64, name: &str) -> Snapshot {
        Snapshot {
            revision,
            local: LocalInfo {
                device_id: String::new(),
                name: name.into(),
                addresses: Vec::new(),
            },
            listener: ListenerStatus::Starting,
            discovery: DiscoveryStatus::Disabled,
            devices: Vec::new(),
            pairing: PairingSnapshot::Closed,
            trust_notice: None,
        }
    }

    #[test]
    fn older_snapshot_never_replaces_newer() {
        let (tx, rx) = watch::channel(snapshot(0, "initial"));
        // Two publishers built revisions 1 and 2; revision 2 is sent first.
        assert!(publish_ordered(&tx, snapshot(2, "newer")));
        assert!(!publish_ordered(&tx, snapshot(1, "older")));
        assert_eq!(rx.borrow().local.name, "newer");
        assert_eq!(rx.borrow().revision, 2);
        // A newer revision with identical content updates the revision without notifying.
        assert!(!publish_ordered(&tx, snapshot(3, "newer")));
        assert_eq!(rx.borrow().revision, 3);
    }
}
