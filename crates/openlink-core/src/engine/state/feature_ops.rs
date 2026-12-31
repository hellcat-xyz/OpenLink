//! Notification and clipboard handling inside the engine (specification §11.4–§11.6).
//!
//! Every operation runs under the engine's state lock and checks, in the same critical section,
//! that the connection is the registered one and that the feature is in effect ([`Effective`]):
//! local permission, peer capability and the peer's `feature_state`. Revocations take effect in
//! memory before anything else happens; they bump the device's gate epoch, which cancels feature
//! messages already queued for the session. Replies that report a refusal are never gated.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine as _;

use super::{Device, Shared, State};
use crate::engine::ExtView;
use crate::engine::{CommandError, DeviceFeatures, FeaturesSnapshot, NotificationView};
use crate::features::clipboard::{ClipboardBook, HistoryConfig, MAX_PENDING_PER_DEVICE};
use crate::features::icons::IconCache;
use crate::features::notifications::{Applied, NotificationStore};
use crate::features::{DevicePermissions, Effective, PeerSupport};
use crate::identity::Fingerprint;
use crate::protocol::{
    ClipOrigin, ClipReason, ClipStatus, ClipText, ClipboardText, FeatureState, Hello, Message,
    OpaqueId,
};
use crate::session::{Gate, SessionCommand};
use crate::trust::now_ms;

/// A dismissal without a result fails after this long.
const DISMISS_TIMEOUT_MS: u64 = 10_000;
/// Minimum interval between unsolicited repeats of our `feature_state`.
const STATE_REPEAT_MS: u64 = 5_000;

/// Feature state of one device for the current session.
#[derive(Debug)]
pub(in crate::engine) struct DeviceFeatureState {
    pub support: PeerSupport,
    pub peer: Option<FeatureState>,
    pub notifications: NotificationStore,
    pub icons: IconCache,
    /// Gate epoch; incremented on revocation and on every session change.
    pub epoch: Arc<AtomicU64>,
    /// Our `feature_state` could not be queued; retried by the tick.
    pub state_unsent: bool,
    pub last_state_ms: u64,
    pub icon_revision: u64,
    /// File transfers of this device (kept across sessions for the history).
    pub files: crate::files::book::FileTransfers,
    /// Replies, media sessions and ring state (v0.2).
    pub ext: crate::features::ext::ExtState,
    /// The screen-mirroring stream of this device, if any (v0.3).
    pub screen: Option<super::screen_ops::ScreenSession>,
    pub webcam: Option<super::webcam_ops::WebcamSession>,
    pub explorer: Option<super::gallery_ops::PendingGallery>,
    pub explorer_epoch: u32,
    pub gallery: Option<super::gallery_ops::PendingGallery>,
    pub gallery_revision: u32,
    pub gallery_epoch: u32,
}

impl Default for DeviceFeatureState {
    fn default() -> Self {
        Self {
            support: PeerSupport::default(),
            peer: None,
            notifications: NotificationStore::default(),
            icons: IconCache::default(),
            epoch: Arc::new(AtomicU64::new(0)),
            state_unsent: false,
            last_state_ms: 0,
            icon_revision: 0,
            files: crate::files::book::FileTransfers::default(),
            ext: crate::features::ext::ExtState::default(),
            screen: None,
            webcam: None,
            explorer: None,
            explorer_epoch: 0,
            gallery: None,
            gallery_revision: 0,
            gallery_epoch: 0,
        }
    }
}

pub(super) fn effective(device: &Device) -> Effective {
    Effective::of(
        device.stored.permissions,
        device.feat.support,
        device.feat.peer,
    )
}

pub(super) fn established(device: &Device) -> bool {
    device
        .conn
        .as_ref()
        .is_some_and(|c| c.established_ms.is_some())
}

/// Queues a message for the device's session. Gated messages are cancelled by a revocation
/// that happens while they wait in the queue.
pub(super) fn send(device: &Device, message: Message, gated: bool) -> bool {
    let Some(conn) = device.conn.as_ref() else {
        return false;
    };
    let command = if gated {
        SessionCommand::SendGated(message, Gate::new(&device.feat.epoch))
    } else {
        SessionCommand::Send(message)
    };
    conn.commands.try_send(command).is_ok()
}

fn send_state(device: &mut Device, now: u64) {
    if !device.feat.support.features || !established(device) {
        return;
    }
    let message = Message::FeatureState(device.stored.permissions.local_state());
    device.feat.state_unsent = !send(device, message, false);
    device.feat.last_state_ms = now;
}

/// A new connection replaced the old one, or the session ended: the peer's state is unknown
/// again, notifications become stale, queued feature messages and sends in flight are cancelled.
pub(super) fn reset_session(device: &mut Device, clipboard: &mut ClipboardBook) {
    device.feat.explorer = None;
    device.feat.explorer_epoch = device.feat.explorer_epoch.wrapping_add(1);
    device.feat.gallery = None;
    device.feat.gallery_epoch = device.feat.gallery_epoch.wrapping_add(1);
    device.feat.support = PeerSupport::default();
    device.feat.peer = None;
    device.feat.state_unsent = false;
    device.feat.notifications.reset_session();
    // Replies, media and ring cannot outlive the session (the phone stops ringing on its own).
    device.feat.ext = crate::features::ext::ExtState::default();
    // A stream needs the session that authorized it.
    super::screen_ops::end(device, crate::protocol::ScreenReason::Disconnected, false);
    super::webcam_ops::end(device, "disconnected", false);
    device.feat.epoch.fetch_add(1, Ordering::SeqCst);
    clipboard.drop_device(&device.stored.id, false, false);
    clipboard.reset_peer(&device.stored.id);
    // Control messages travel on the session: transfers cannot outlive it. No resumption.
    device
        .feat
        .files
        .stop_all(None, crate::protocol::FileCancelReason::Failed, now_ms());
}

/// The hello exchange completed: record capabilities and send our `feature_state`.
pub(super) fn session_started(device: &mut Device, peer: &Hello) {
    device.feat.support = PeerSupport::of(&peer.capabilities);
    send_state(device, now_ms());
}

/// Applies the consequences of a change of effective access.
fn transition(
    device: &mut Device,
    clipboard: &mut ClipboardBook,
    before: Effective,
    after: Effective,
) {
    let id = device.stored.id.clone();
    let revoked = (before.notifications && !after.notifications)
        || (before.dismiss && !after.dismiss)
        || (before.clipboard_to_peer && !after.clipboard_to_peer)
        || (before.clipboard_from_peer && !after.clipboard_from_peer)
        || (before.files_to_peer && !after.files_to_peer)
        || (before.files_from_peer && !after.files_from_peer)
        || (before.reply && !after.reply)
        || (before.media && !after.media)
        || (before.ring && !after.ring)
        || (before.screen && !after.screen)
        || (before.webcam && !after.webcam)
        || (before.gallery && !after.gallery);
    if revoked {
        device.feat.epoch.fetch_add(1, Ordering::SeqCst);
    }
    if before.notifications && !after.notifications {
        // Mirrored content is sensitive: drop it as soon as mirroring stops.
        device.feat.notifications.clear();
        device.feat.icons.clear();
    } else if before.dismiss && !after.dismiss {
        device.feat.notifications.cancel_dismissals();
    }
    if before.reply && !after.reply {
        device.feat.ext.clear_replies();
    }
    if before.media && !after.media {
        // Release retained media state and artwork as soon as the feature stops.
        device.feat.ext.clear_media();
    }
    if before.ring && !after.ring {
        device.feat.ext.clear_ring();
    }
    if before.gallery && !after.gallery {
        device.feat.gallery = None;
        device.feat.gallery_epoch = device.feat.gallery_epoch.wrapping_add(1);
    }
    if before.webcam && !after.webcam {
        super::webcam_ops::end(device, "revoked", true);
    }
    if before.screen && !after.screen {
        super::screen_ops::end(device, crate::protocol::ScreenReason::Revoked, true);
    }
    if !before.notifications && after.notifications {
        send(device, Message::NotificationSnapshotRequest, true);
    }
    if before.clipboard_from_peer && !after.clipboard_from_peer {
        clipboard.drop_device(&id, true, false);
    }
    if before.clipboard_to_peer && !after.clipboard_to_peer {
        clipboard.drop_device(&id, false, false);
    }
    let now = now_ms();
    let mut stops = Vec::new();
    if before.files_to_peer && !after.files_to_peer {
        stops.extend(device.feat.files.stop_all(
            Some(crate::files::book::Direction::Outgoing),
            crate::protocol::FileCancelReason::Revoked,
            now,
        ));
    }
    if before.files_from_peer && !after.files_from_peer {
        stops.extend(device.feat.files.stop_all(
            Some(crate::files::book::Direction::Incoming),
            crate::protocol::FileCancelReason::Revoked,
            now,
        ));
    }
    for message in stops {
        send(device, message, false);
    }
}

fn random_id() -> Result<OpaqueId, CommandError> {
    use aws_lc_rs::rand::SecureRandom as _;
    let mut bytes = [0u8; 16];
    aws_lc_rs::rand::SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| CommandError::Busy)?;
    OpaqueId::new(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
        .map_err(|_| CommandError::Busy)
}

fn opaque(text: &str) -> Result<OpaqueId, CommandError> {
    OpaqueId::new(text).map_err(|_| CommandError::InvalidInput("identifier"))
}

/// Handles one feature message from a registered, established connection.
fn handle(
    device: &mut Device,
    clipboard: &mut ClipboardBook,
    alert_seq: &mut u64,
    message: Message,
    now: u64,
) -> bool {
    let eff = effective(device);
    let id = device.stored.id.clone();
    match message {
        Message::ExplorerReset if device.feat.support.explorer => {
            device.feat.explorer = None;
            device.feat.explorer_epoch = device.feat.explorer_epoch.wrapping_add(1);
            true
        }
        Message::GalleryChanged { reset } if eff.gallery => {
            if reset {
                device.feat.gallery = None;
                device.feat.gallery_epoch = device.feat.gallery_epoch.wrapping_add(1);
            } else {
                device.feat.gallery_revision = device.feat.gallery_revision.wrapping_add(1);
            }
            true
        }
        Message::FeatureState(peer) => {
            let before = eff;
            device.feat.peer = Some(peer);
            let after = effective(device);
            transition(device, clipboard, before, after);
            true
        }
        Message::NotificationSnapshot(_)
        | Message::NotificationPosted { .. }
        | Message::NotificationRemoved { .. }
        | Message::NotificationIcon(_)
        | Message::NotificationDismissResult { .. }
            if !eff.notifications =>
        {
            // Not authorized here: discard, and remind the phone of our policy.
            if now.saturating_sub(device.feat.last_state_ms) >= STATE_REPEAT_MS {
                send_state(device, now);
            }
            false
        }
        Message::NotificationSnapshot(part) => {
            match device.feat.notifications.snapshot_part(*part, now) {
                Ok(Applied::Changed) => true,
                Ok(Applied::Nothing) => false,
                Err(_) => {
                    tracing::debug!(device = %short(&id), "snapshot out of order; requesting a new one");
                    send(device, Message::NotificationSnapshotRequest, true);
                    false
                }
            }
        }
        Message::NotificationPosted { item, alert } => {
            let applied = device.feat.notifications.posted(*item, alert, now, || {
                *alert_seq += 1;
                *alert_seq
            });
            applied == Applied::Changed
        }
        Message::NotificationRemoved { key, seq } => {
            device.feat.notifications.removed(key, seq) == Applied::Changed
        }
        Message::NotificationIcon(icon) => match device.feat.icons.insert(&icon) {
            Ok(true) => {
                device.feat.icon_revision += 1;
                true
            }
            Ok(false) => false,
            Err(_) => {
                tracing::debug!(device = %short(&id), "invalid icon discarded");
                false
            }
        },
        Message::NotificationDismissResult {
            request,
            key,
            result,
        } => {
            device
                .feat
                .notifications
                .dismiss_result(request, &key, result)
                == Applied::Changed
        }
        Message::ClipboardText(clip) => {
            let verdict = if !eff.clipboard_from_peer {
                Err(ClipReason::NotPermitted)
            } else {
                clipboard.incoming(&id, &clip, now)
            };
            let (status, reason) = match verdict {
                Ok(()) => (ClipStatus::Delivered, None),
                Err(reason) => (ClipStatus::Rejected, Some(reason)),
            };
            send(
                device,
                Message::ClipboardAck {
                    transfer: clip.transfer.clone(),
                    status,
                    reason,
                },
                false,
            );
            verdict.is_ok()
        }
        Message::ClipboardAck {
            transfer,
            status,
            reason,
        } => clipboard.ack(&id, &transfer, status, reason, now),
        message @ (Message::FileOffer(_)
        | Message::FileResponse { .. }
        | Message::FileCancel { .. }) => super::file_ops::handle(device, message, now),
        message @ (Message::WebcamApproved { .. } | Message::WebcamStop { .. }) => {
            super::webcam_ops::handle(device, message)
        }
        message @ (Message::ScreenStatus(_) | Message::ScreenStop { .. }) => {
            super::screen_ops::handle(device, message, now)
        }
        Message::NotificationReplyResult {
            request,
            key,
            result,
        } if eff.reply => device.feat.ext.reply_result(request, &key, result),
        Message::MediaState(state) if eff.media => device.feat.ext.media_state(*state, now),
        Message::MediaArtwork(art) if eff.media => device.feat.ext.artwork(&art),
        Message::MediaControlResult {
            request, result, ..
        } if eff.media => device.feat.ext.media_result(request, result),
        Message::RingState {
            phase,
            remaining_s,
            reason,
            ..
        } if eff.ring => device.feat.ext.ring_state(phase, remaining_s, reason, now),
        Message::NotificationReplyResult { .. }
        | Message::MediaState(_)
        | Message::MediaArtwork(_)
        | Message::MediaControlResult { .. }
        | Message::RingState { .. } => {
            // Not authorized here: discard, and remind the phone of our policy.
            if now.saturating_sub(device.feat.last_state_ms) >= STATE_REPEAT_MS {
                send_state(device, now);
            }
            false
        }
        // PC-to-phone messages arriving at the PC, and anything else: ignored.
        _ => false,
    }
}

fn short(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

fn build(state: &State) -> FeaturesSnapshot {
    let devices = state
        .devices
        .values()
        .map(|device| {
            let store = &device.feat.notifications;
            let mut notifications: Vec<NotificationView> = store
                .entries()
                .map(|entry| NotificationView {
                    entry: Arc::clone(entry),
                    current: store.is_current(entry),
                })
                .collect();
            notifications.sort_by(|a, b| {
                b.entry
                    .item
                    .posted_ms
                    .cmp(&a.entry.item.posted_ms)
                    .then_with(|| a.entry.item.key.cmp(&b.entry.item.key))
            });
            DeviceFeatures {
                id: device.stored.id.clone(),
                connected: established(device),
                support: device.feat.support,
                peer: device.feat.peer,
                effective: effective(device),
                synced: store.synced(),
                notifications,
                unseen: u32::try_from(store.unseen()).unwrap_or(u32::MAX),
                icon_revision: device.feat.icon_revision,
                explorer_epoch: device.feat.explorer_epoch,
                gallery_revision: device.feat.gallery_revision,
                gallery_epoch: device.feat.gallery_epoch,
                ext: ExtView {
                    replies: store
                        .entries()
                        .filter_map(|e| {
                            device
                                .feat
                                .ext
                                .reply_status(&e.item.key)
                                .map(|s| (e.item.key.clone(), s))
                        })
                        .collect(),
                    media: device.feat.ext.media_view().clone(),
                    ring: device.feat.ext.ring_view(),
                },
            }
        })
        .collect();
    FeaturesSnapshot {
        revision: state.features_revision,
        devices,
        clipboard: state.clipboard.entries().cloned().collect(),
    }
}

impl Shared {
    /// Builds the features snapshot under the lock and publishes it unless a newer one is out.
    pub(in crate::engine) fn publish_features(&self) {
        self.publish_screen();
        self.publish_webcam();
        let next = {
            let mut state = self.lock();
            state.features_revision += 1;
            build(&state)
        };
        self.features_tx.send_if_modified(|current| {
            if next.revision <= current.revision {
                return false;
            }
            let changed = FeaturesSnapshot {
                revision: current.revision,
                ..next.clone()
            } != *current;
            *current = next;
            changed
        });
        self.publish_files();
    }

    /// A feature message from the session registered as `conn_id`.
    pub(super) fn feature_message(
        &self,
        fingerprint: &Fingerprint,
        conn_id: u64,
        message: Message,
    ) {
        let now = now_ms();
        let changed = {
            let mut guard = self.lock();
            let State {
                devices,
                clipboard,
                alert_seq,
                ..
            } = &mut *guard;
            let Some(device) = devices.get_mut(fingerprint) else {
                return;
            };
            if device.conn.as_ref().map(|c| c.id) != Some(conn_id) || !established(device) {
                return;
            }
            handle(device, clipboard, alert_seq, message, now)
        };
        if changed {
            self.publish_features();
        }
    }

    /// The session dropped feature messages under backpressure: resynchronize notifications.
    pub(in crate::engine) fn feature_overflow(&self, fingerprint: &Fingerprint, conn_id: u64) {
        let state = self.lock();
        if let Some(device) = state.devices.get(fingerprint)
            && device.conn.as_ref().map(|c| c.id) == Some(conn_id)
            && effective(device).notifications
        {
            send(device, Message::NotificationSnapshotRequest, true);
        }
    }

    /// Timeouts of dismissals and clipboard sends, clipboard expiry, unsent state retries.
    pub(in crate::engine) fn feature_tick(&self) {
        let now = now_ms();
        let changed = {
            let mut guard = self.lock();
            let state = &mut *guard;
            let mut changed = false;
            for device in state.devices.values_mut() {
                if device.feat.notifications.has_pending_dismissals() {
                    changed |= device
                        .feat
                        .notifications
                        .expire_dismissals(now, DISMISS_TIMEOUT_MS);
                }
                if device.feat.ext.needs_tick() {
                    changed |= device.feat.ext.expire(now);
                }
                if device.feat.state_unsent {
                    send_state(device, now);
                }
                changed |= super::screen_ops::tick(device, now);
                changed |= super::webcam_ops::tick(device);
            }
            if state.clipboard.needs_tick() {
                changed |= state.clipboard.tick(now);
            }
            changed
        };
        if changed {
            self.publish_features();
        }
    }

    fn device_id(id: &str) -> Result<Fingerprint, CommandError> {
        Fingerprint::from_device_id(id).ok_or(CommandError::UnknownDevice)
    }

    /// Changes a device's permissions. Revocations take effect at once; the change is then
    /// saved. If saving fails, newly granted permissions are withdrawn again.
    pub(in crate::engine) async fn set_permissions(
        &self,
        id: &str,
        next: DevicePermissions,
    ) -> Result<(), CommandError> {
        let fp = Self::device_id(id)?;
        let next = next.normalized();
        let previous = {
            let mut guard = self.lock();
            let state = &mut *guard;
            let previous = state
                .devices
                .get(&fp)
                .map(|d| d.stored.permissions)
                .ok_or(CommandError::UnknownDevice)?;
            // Automatic sending goes to one device at most.
            if next.clipboard_auto_send {
                for (other, device) in state.devices.iter_mut() {
                    if *other != fp && device.stored.permissions.clipboard_auto_send {
                        device.stored.permissions.clipboard_auto_send = false;
                    }
                }
            }
            self.apply_permissions(state, &fp, next);
            state.trust_version += 1;
            previous
        };
        self.publish();
        self.publish_features();
        if let Err(error) = self.save_current().await {
            if next.revokes(previous) {
                // Withdraw what this change granted; keep what it revoked.
                let fallback = DevicePermissions {
                    notifications: previous.notifications && next.notifications,
                    notification_dismiss: previous.notification_dismiss
                        && next.notification_dismiss,
                    clipboard_receive: previous.clipboard_receive && next.clipboard_receive,
                    clipboard_send: previous.clipboard_send && next.clipboard_send,
                    clipboard_auto_send: previous.clipboard_auto_send && next.clipboard_auto_send,
                    files_receive: previous.files_receive && next.files_receive,
                    files_send: previous.files_send && next.files_send,
                    notification_reply: previous.notification_reply && next.notification_reply,
                    media: previous.media && next.media,
                    ring: previous.ring && next.ring,
                    screen: previous.screen && next.screen,
                    webcam: previous.webcam && next.webcam,
                };
                {
                    let mut guard = self.lock();
                    self.apply_permissions(&mut guard, &fp, fallback);
                }
                self.publish();
                self.publish_features();
            }
            return Err(CommandError::NotSaved(error));
        }
        Ok(())
    }

    fn apply_permissions(&self, state: &mut State, fp: &Fingerprint, next: DevicePermissions) {
        let State {
            devices, clipboard, ..
        } = state;
        let Some(device) = devices.get_mut(fp) else {
            return;
        };
        let before = effective(device);
        let previous = device.stored.permissions;
        device.stored.permissions = next;
        let after = effective(device);
        transition(device, clipboard, before, after);
        // Data kept from earlier sessions goes too, also while the device is offline.
        if previous.notifications && !next.notifications {
            device.feat.notifications.clear();
            device.feat.icons.clear();
        }
        if previous.clipboard_receive && !next.clipboard_receive {
            clipboard.drop_device(&device.stored.id, true, false);
        }
        if previous.clipboard_send && !next.clipboard_send {
            clipboard.drop_device(&device.stored.id, false, false);
        }
        if previous.revokes(next) {
            device.feat.epoch.fetch_add(1, Ordering::SeqCst);
        }
        send_state(device, now_ms());
    }

    /// Asks the phone to dismiss a notification. The result arrives later.
    pub(in crate::engine) fn dismiss_notification(
        &self,
        id: &str,
        key: &str,
    ) -> Result<(), CommandError> {
        let fp = Self::device_id(id)?;
        let key = opaque(key)?;
        {
            let mut state = self.lock();
            let device = state
                .devices
                .get_mut(&fp)
                .ok_or(CommandError::UnknownDevice)?;
            if !established(device) {
                return Err(CommandError::NotConnected);
            }
            if !effective(device).dismiss {
                return Err(CommandError::NotPermitted);
            }
            let request = device
                .feat
                .notifications
                .begin_dismiss(&key, now_ms())
                .map_err(|e| CommandError::Refused(e.to_string()))?;
            let message = Message::NotificationDismiss { request, key };
            if !send(device, message, true) {
                device.feat.notifications.abort_dismiss(request);
                return Err(CommandError::Busy);
            }
        }
        self.publish_features();
        Ok(())
    }

    /// Sends a reply to a notification through the phone's RemoteInput action. The reply id
    /// must be the one advertised on the notification's current revision; each id works once.
    pub(in crate::engine) fn reply_notification(
        &self,
        id: &str,
        key: &str,
        reply: &str,
        text: &str,
    ) -> Result<(), CommandError> {
        let fp = Self::device_id(id)?;
        let (key, reply) = (opaque(key)?, opaque(reply)?);
        let text = crate::protocol::ReplyText::new(text)
            .map_err(|_| CommandError::InvalidInput("reply text"))?;
        if text.as_str().trim().is_empty() || text.as_str().contains('\0') {
            return Err(CommandError::InvalidInput("reply text"));
        }
        {
            let mut state = self.lock();
            let device = state
                .devices
                .get_mut(&fp)
                .ok_or(CommandError::UnknownDevice)?;
            if !established(device) {
                return Err(CommandError::NotConnected);
            }
            if !effective(device).reply {
                return Err(CommandError::NotPermitted);
            }
            let store = &device.feat.notifications;
            let current = store
                .entries()
                .find(|e| e.item.key == key && store.is_current(e))
                .map(|e| e.item.reply.clone());
            let Some(current) = current else {
                return Err(CommandError::Refused("notification is gone".into()));
            };
            let request = device
                .feat
                .ext
                .begin_reply(&key, &reply, current.as_ref(), now_ms())
                .map_err(|e| CommandError::Refused(e.to_string()))?;
            let message = Message::NotificationReply {
                request,
                key,
                reply: reply.clone(),
                text,
            };
            if !send(device, message, true) {
                device.feat.ext.abort_reply(request, &reply);
                return Err(CommandError::Busy);
            }
        }
        self.publish_features();
        Ok(())
    }

    /// Sends a transport operation for one media session.
    pub(in crate::engine) fn media_control(
        &self,
        id: &str,
        session: &str,
        action: crate::protocol::MediaAction,
        position_ms: Option<u64>,
    ) -> Result<(), CommandError> {
        let fp = Self::device_id(id)?;
        let session = opaque(session)?;
        if (action == crate::protocol::MediaAction::Seek) != position_ms.is_some() {
            return Err(CommandError::InvalidInput("position"));
        }
        let mut state = self.lock();
        let device = state
            .devices
            .get_mut(&fp)
            .ok_or(CommandError::UnknownDevice)?;
        if !established(device) {
            return Err(CommandError::NotConnected);
        }
        if !effective(device).media {
            return Err(CommandError::NotPermitted);
        }
        let request = device
            .feat
            .ext
            .begin_media(&session, action, now_ms())
            .map_err(|e| CommandError::Refused(e.to_string()))?;
        let message = Message::MediaControl {
            request,
            session,
            action,
            position_ms,
        };
        if !send(device, message, true) {
            device.feat.ext.abort_media(request);
            return Err(CommandError::Busy);
        }
        Ok(())
    }

    /// Rings the phone (seconds 1 to 30), or stops the ring when seconds is None.
    pub(in crate::engine) fn ring_phone(
        &self,
        id: &str,
        seconds: Option<u64>,
    ) -> Result<(), CommandError> {
        let fp = Self::device_id(id)?;
        {
            let mut state = self.lock();
            let device = state
                .devices
                .get_mut(&fp)
                .ok_or(CommandError::UnknownDevice)?;
            if !established(device) {
                return Err(CommandError::NotConnected);
            }
            if !effective(device).ring {
                return Err(CommandError::NotPermitted);
            }
            let now = now_ms();
            let message = match seconds {
                Some(seconds) => {
                    let (request, seconds) = device
                        .feat
                        .ext
                        .begin_ring(seconds, now)
                        .map_err(|e| CommandError::Refused(e.to_string()))?;
                    Message::RingRequest { request, seconds }
                }
                None => Message::RingStop {
                    request: device.feat.ext.begin_stop(now),
                },
            };
            if !send(device, message, true) {
                device.feat.ext.clear_ring();
                return Err(CommandError::Busy);
            }
        }
        self.publish_features();
        Ok(())
    }

    /// Album artwork bytes of a device.
    pub(in crate::engine) fn media_artwork(
        &self,
        id: &str,
        art: &str,
    ) -> Option<std::sync::Arc<[u8]>> {
        let fp = Self::device_id(id).ok()?;
        let state = self.lock();
        state.devices.get(&fp)?.feat.ext.artwork_bytes(art)
    }

    /// Marks notifications as seen on this PC (`None`: all of the device).
    pub(in crate::engine) fn mark_seen(
        &self,
        id: &str,
        keys: Option<Vec<String>>,
    ) -> Result<(), CommandError> {
        let fp = Self::device_id(id)?;
        let keys = keys
            .map(|k| k.iter().map(|k| opaque(k)).collect::<Result<Vec<_>, _>>())
            .transpose()?;
        let changed = {
            let mut state = self.lock();
            let device = state
                .devices
                .get_mut(&fp)
                .ok_or(CommandError::UnknownDevice)?;
            device.feat.notifications.mark_seen(keys.as_deref())
        };
        if changed {
            self.publish_features();
        }
        Ok(())
    }

    /// Hides a notification on this PC only.
    pub(in crate::engine) fn hide_notification(
        &self,
        id: &str,
        key: &str,
    ) -> Result<(), CommandError> {
        let fp = Self::device_id(id)?;
        let key = opaque(key)?;
        let changed = {
            let mut state = self.lock();
            let device = state
                .devices
                .get_mut(&fp)
                .ok_or(CommandError::UnknownDevice)?;
            device.feat.notifications.hide(&key)
        };
        if changed {
            self.publish_features();
        }
        Ok(())
    }

    /// The PNG of an app icon received from the device.
    pub(in crate::engine) fn notification_icon(&self, id: &str, icon: &str) -> Option<Arc<[u8]>> {
        let fp = Fingerprint::from_device_id(id)?;
        let icon = OpaqueId::new(icon).ok()?;
        self.lock().devices.get(&fp)?.feat.icons.get(&icon)
    }

    /// Requests a fresh snapshot (the user asked to refresh).
    pub(in crate::engine) fn request_snapshot(&self, id: &str) -> Result<(), CommandError> {
        let fp = Self::device_id(id)?;
        let state = self.lock();
        let device = state.devices.get(&fp).ok_or(CommandError::UnknownDevice)?;
        if !effective(device).notifications {
            return Err(CommandError::NotPermitted);
        }
        if send(device, Message::NotificationSnapshotRequest, true) {
            Ok(())
        } else {
            Err(CommandError::Busy)
        }
    }

    /// Sends clipboard text to one device. Returns the transfer id.
    pub(in crate::engine) fn send_clipboard(
        &self,
        id: &str,
        text: &str,
        origin: ClipOrigin,
        sensitive: bool,
    ) -> Result<String, CommandError> {
        let fp = Self::device_id(id)?;
        if text.contains('\0') {
            return Err(CommandError::InvalidInput("text contains a NUL character"));
        }
        let clip_text = match ClipText::new(text) {
            Ok(t) => t,
            Err(e) if e.len == 0 => return Err(CommandError::InvalidInput("text is empty")),
            Err(_) => return Err(CommandError::TooLarge),
        };
        let transfer = random_id()?;
        let now = now_ms();
        {
            let mut guard = self.lock();
            let State {
                devices, clipboard, ..
            } = &mut *guard;
            let device = devices.get(&fp).ok_or(CommandError::UnknownDevice)?;
            if !established(device) {
                return Err(CommandError::NotConnected);
            }
            if !device.feat.support.clipboard {
                return Err(CommandError::NotSupported);
            }
            let eff = effective(device);
            if !eff.clipboard_to_peer {
                return Err(CommandError::NotPermitted);
            }
            if origin == ClipOrigin::Automatic
                && (!device.stored.permissions.clipboard_auto_send || sensitive)
            {
                return Err(CommandError::NotPermitted);
            }
            if clipboard.pending_to(id) >= MAX_PENDING_PER_DEVICE {
                return Err(CommandError::Busy);
            }
            let seq = clipboard.outgoing(id, transfer.clone(), text, sensitive, origin, now);
            let message = Message::ClipboardText(Box::new(ClipboardText {
                transfer: transfer.clone(),
                text: clip_text,
                sensitive,
                origin,
                seq,
            }));
            if !send(device, message, true) {
                clipboard.forget(&transfer);
                return Err(CommandError::Busy);
            }
        }
        self.publish_features();
        Ok(transfer.to_string())
    }

    /// The text of a retained clipboard entry.
    pub(in crate::engine) fn clipboard_text(&self, transfer: &str) -> Option<Arc<str>> {
        let transfer = OpaqueId::new(transfer).ok()?;
        self.lock().clipboard.text(&transfer)
    }

    /// The text of received entry `transfer` if it may be written to this PC's clipboard
    /// automatically now: it is still waiting, it is the newest received text (an older one
    /// never overwrites a newer one), and its device is connected with clipboard access in
    /// effect. Revocation, expiry and deletion remove the entry, so they also yield `None`.
    pub(in crate::engine) fn clipboard_text_to_apply(&self, transfer: &str) -> Option<Arc<str>> {
        use crate::features::clipboard::{ClipState, Direction};
        let transfer = OpaqueId::new(transfer).ok()?;
        let state = self.lock();
        let entry = state
            .clipboard
            .entries()
            .find(|e| e.direction == Direction::Incoming)?;
        if entry.transfer != transfer || entry.state != ClipState::Waiting {
            return None;
        }
        let device = state
            .devices
            .get(&Fingerprint::from_device_id(&entry.device)?)?;
        if !established(device) || !effective(device).clipboard_from_peer {
            return None;
        }
        entry.text.clone()
    }

    /// The user (or automatic application) wrote received text to this PC's clipboard.
    pub(in crate::engine) fn clipboard_copied(&self, transfer: &str) -> Result<(), CommandError> {
        let transfer = opaque(transfer)?;
        {
            let mut guard = self.lock();
            let State {
                devices, clipboard, ..
            } = &mut *guard;
            if let Some(device_id) = clipboard.copied(&transfer, now_ms())
                && let Some(fp) = Fingerprint::from_device_id(&device_id)
                && let Some(device) = devices.get(&fp)
                && established(device)
            {
                send(
                    device,
                    Message::ClipboardAck {
                        transfer,
                        status: ClipStatus::Applied,
                        reason: None,
                    },
                    false,
                );
            }
        }
        self.publish_features();
        Ok(())
    }

    /// Deletes one clipboard entry, or all of them.
    pub(in crate::engine) fn delete_clipboard(
        &self,
        transfer: Option<&str>,
    ) -> Result<(), CommandError> {
        {
            let mut state = self.lock();
            match transfer {
                Some(t) => {
                    let t = opaque(t)?;
                    state.clipboard.remove(&t);
                }
                None => state.clipboard.clear(),
            }
        }
        self.publish_features();
        Ok(())
    }

    /// Applies history preferences.
    pub(in crate::engine) fn configure_history(&self, config: HistoryConfig) {
        self.lock().clipboard.configure(config, now_ms());
        self.publish_features();
    }
}
