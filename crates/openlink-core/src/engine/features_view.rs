//! Feature state the UI shows, published separately from [`super::Snapshot`] so that frequent
//! notification changes do not rebuild device state and battery updates do not resend
//! notifications. Entries are shared (`Arc`), so publishing copies pointers, not text.

use std::sync::Arc;

use crate::features::clipboard::ClipEntry;
use crate::features::notifications::NotificationEntry;
use crate::features::{Effective, PeerSupport};
use crate::protocol::FeatureState;

/// Notifications and clipboard transfers of every paired device.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FeaturesSnapshot {
    /// Increases with every published change.
    pub revision: u64,
    /// Per device, in the order of [`super::Snapshot::devices`] by ID.
    pub devices: Vec<DeviceFeatures>,
    /// Clipboard transfers of all devices, newest first.
    pub clipboard: Vec<Arc<ClipEntry>>,
}

/// Feature state of one device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceFeatures {
    /// Device ID.
    pub id: String,
    /// A session is established.
    pub connected: bool,
    /// M4 capabilities the device listed in the current session.
    pub support: PeerSupport,
    /// The device's latest `feature_state` in the current session.
    pub peer: Option<FeatureState>,
    /// What is in effect now.
    pub effective: Effective,
    /// A complete snapshot of the current session was applied.
    pub synced: bool,
    /// Mirrored notifications, newest first.
    pub notifications: Vec<NotificationView>,
    /// Current notifications not seen or hidden on this PC.
    pub unseen: u32,
    /// Increases when an app icon arrives, so the UI retries icons it could not load.
    pub icon_revision: u64,
    /// Changes when the phone invalidates shared folders.
    pub explorer_epoch: u32,
    /// Changes when the gallery catalog or its authorization changes.
    pub gallery_revision: u32,
    /// Changes when the connected phone invalidates a gallery grant.
    pub gallery_epoch: u32,
    /// Reply status per notification key, media sessions and ring state.
    pub ext: ExtView,
}

/// v0.2 feature state of one device.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExtView {
    /// Latest reply status per notification key.
    pub replies: Vec<(crate::protocol::OpaqueId, crate::features::ext::ReplyStatus)>,
    /// Media sessions.
    pub media: crate::features::ext::MediaView,
    /// Ring state.
    pub ring: crate::features::ext::RingView,
}

/// One mirrored notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationView {
    /// The entry.
    pub entry: Arc<NotificationEntry>,
    /// From the current session; `false` means a stale copy kept while disconnected.
    pub current: bool,
}
