//! IPC view of notifications and clipboard transfers, published as the `features` event.
//! Clipboard entries carry only a short preview; the full text is fetched on demand
//! (`get_clipboard_text`), and sensitive entries have no preview at all.

use openlink_core::engine::FeaturesSnapshot;
use openlink_core::features::DevicePermissions;
use openlink_core::features::clipboard::{ClipState, Direction};
use openlink_core::features::ext::ReplyStatus;
use openlink_core::features::notifications::DismissState;
use openlink_core::protocol::NotificationAccess;
use serde::{Deserialize, Serialize};

#[allow(clippy::cast_precision_loss)]
fn ms(value: u64) -> f64 {
    value as f64
}

/// Characters of clipboard text included in the view.
const PREVIEW_CHARS: usize = 280;

/// Feature permissions of one device on this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
pub struct PermissionsView {
    /// Mirror the phone's notifications.
    pub notifications: bool,
    /// Allow dismissing them on the phone.
    pub notification_dismiss: bool,
    /// Accept clipboard text from the phone.
    pub clipboard_receive: bool,
    /// Allow sending clipboard text to the phone.
    pub clipboard_send: bool,
    /// Send copies automatically (one device at most).
    pub clipboard_auto_send: bool,
    /// Accept file offers from the phone (each one still needs approval).
    pub files_receive: bool,
    /// Allow sending files to the phone.
    pub files_send: bool,
    /// Allow replying to its notifications.
    pub notification_reply: bool,
    /// Show and control its media sessions.
    pub media: bool,
    /// Allow ringing the phone.
    pub ring: bool,
    /// Allow viewing the phone's screen (each session needs consent on the phone).
    pub screen: bool,
    /// Webcam access.
    #[serde(default)]
    pub webcam: bool,
}

impl From<DevicePermissions> for PermissionsView {
    fn from(p: DevicePermissions) -> Self {
        Self {
            notifications: p.notifications,
            notification_dismiss: p.notification_dismiss,
            clipboard_receive: p.clipboard_receive,
            clipboard_send: p.clipboard_send,
            clipboard_auto_send: p.clipboard_auto_send,
            files_receive: p.files_receive,
            files_send: p.files_send,
            notification_reply: p.notification_reply,
            media: p.media,
            ring: p.ring,
            screen: p.screen,
            webcam: p.webcam,
        }
    }
}

impl From<PermissionsView> for DevicePermissions {
    fn from(p: PermissionsView) -> Self {
        Self {
            notifications: p.notifications,
            notification_dismiss: p.notification_dismiss,
            clipboard_receive: p.clipboard_receive,
            clipboard_send: p.clipboard_send,
            clipboard_auto_send: p.clipboard_auto_send,
            files_receive: p.files_receive,
            files_send: p.files_send,
            notification_reply: p.notification_reply,
            media: p.media,
            ring: p.ring,
            screen: p.screen,
            webcam: p.webcam,
        }
    }
}

/// What the phone allows (its `feature_state`).
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct PeerFeaturesView {
    /// Shares its notifications.
    pub notifications_send: bool,
    /// Accepts dismissal requests.
    pub dismiss_receive: bool,
    /// Sends clipboard text.
    pub clipboard_send: bool,
    /// Accepts clipboard text.
    pub clipboard_receive: bool,
    /// Offers files.
    pub files_send: bool,
    /// Accepts file offers.
    pub files_receive: bool,
    /// Accepts notification replies.
    pub reply_receive: bool,
    /// Shares media sessions.
    pub media_send: bool,
    /// Accepts ring requests.
    pub ring_receive: bool,
    /// Shares its screen.
    pub screen_send: bool,
    /// Allows webcam requests.
    pub webcam_send: bool,
    /// Camera mode mask advertised by this phone.
    pub webcam_modes: Option<u32>,
    /// Supported camera adjustments for each facing.
    pub webcam_controls: Option<u8>,
    /// `granted`, `not_granted`, `disconnected`, `unknown`, or none.
    pub notification_access: Option<String>,
}

/// Access in effect now.
#[derive(Debug, Clone, Copy, Serialize, specta::Type)]
pub struct EffectiveView {
    /// Notifications are mirrored.
    pub notifications: bool,
    /// Dismissal works.
    pub dismiss: bool,
    /// Text can be sent to the phone.
    pub clipboard_to_peer: bool,
    /// Text from the phone is accepted.
    pub clipboard_from_peer: bool,
    /// Files can be offered to the phone.
    pub files_to_peer: bool,
    /// File offers from the phone are accepted.
    pub files_from_peer: bool,
    /// Replies can be sent.
    pub reply: bool,
    /// Media sessions are shown and controllable.
    pub media: bool,
    /// The phone can be rung.
    pub ring: bool,
    /// The phone's screen can be viewed.
    pub screen: bool,
    /// Webcam access.
    #[serde(default)]
    pub webcam: bool,
    /// The phone has enabled Gallery access.
    pub gallery: bool,
}

/// Reply state of one notification.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ReplyView {
    /// No reply sent for this notification.
    None,
    /// Sent, waiting for the phone.
    Pending,
    /// The phone's answer: submitted (handed to the app, not proof of delivery), stale,
    /// not_found, not_permitted, unavailable, failed or uncertain.
    Done {
        /// Result.
        result: String,
    },
}

/// One media session.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct MediaSessionView {
    /// Opaque session id.
    pub id: String,
    /// Application.
    pub app_name: String,
    /// Title.
    pub title: String,
    /// Artist.
    pub artist: String,
    /// Album.
    pub album: String,
    /// playing, paused, buffering, stopped, unknown.
    pub state: String,
    /// Position when the state arrived.
    #[specta(type = u32)]
    pub position_ms: Option<f64>,
    /// Duration.
    #[specta(type = u32)]
    pub duration_ms: Option<f64>,
    /// Playback speed, permille.
    pub speed: u32,
    /// PC clock when the state arrived.
    #[specta(type = u32)]
    pub received_ms: f64,
    /// Supported operations.
    pub can_play: bool,
    /// Pause supported.
    pub can_pause: bool,
    /// Previous supported.
    pub can_previous: bool,
    /// Next supported.
    pub can_next: bool,
    /// Seek supported.
    pub can_seek: bool,
    /// Artwork id.
    pub artwork: Option<String>,
    /// App icon id.
    pub icon: Option<String>,
}

/// Media state of one device.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct MediaView {
    /// Active sessions.
    pub sessions: Vec<MediaSessionView>,
    /// Changes when artwork arrives.
    #[specta(type = u32)]
    pub artwork_revision: f64,
    /// Result of the latest control request (ok, unsupported, failed, ...).
    pub last_result: Option<String>,
}

/// Ring state of one device.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct RingStateView {
    /// idle, ringing, suppressed or failed.
    pub phase: String,
    /// Reason for the end or suppression.
    pub reason: Option<String>,
    /// PC clock when the ring ends.
    #[specta(type = u32)]
    pub ends_ms: Option<f64>,
    /// Waiting for the phone's answer.
    pub pending: bool,
}

/// Remote dismissal state.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DismissView {
    /// Not requested.
    None,
    /// Waiting for the phone.
    Pending,
    /// The phone dismissed it.
    Dismissed,
    /// The phone could not.
    Failed {
        /// `not_found`, `not_dismissible`, `not_permitted`, `failed`.
        reason: String,
    },
}

/// One mirrored notification.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct NotificationView {
    /// Opaque key.
    pub key: String,
    /// Android package.
    pub package: String,
    /// App name.
    pub app_name: String,
    /// Title.
    pub title: String,
    /// Text.
    pub text: String,
    /// Expanded text.
    pub big_text: Option<String>,
    /// Posted at (phone clock).
    #[specta(type = u32)]
    pub posted_ms: f64,
    /// Received at (PC clock).
    #[specta(type = u32)]
    pub received_ms: f64,
    /// Android category.
    pub category: Option<String>,
    /// Group key.
    pub group: Option<String>,
    /// Can be dismissed.
    pub dismissible: bool,
    /// Content withheld by the phone.
    pub redacted: bool,
    /// Icon id.
    pub icon: Option<String>,
    /// From the current session (false: stale copy while disconnected).
    pub current: bool,
    /// Seen on this PC.
    pub seen: bool,
    /// Hidden on this PC.
    pub hidden: bool,
    /// Remote dismissal.
    pub dismiss: DismissView,
    /// Reply id of this revision, present only while replying is possible.
    pub reply: Option<String>,
    /// Latest reply state.
    pub reply_state: ReplyView,
}

/// Feature state of one device.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct DeviceFeaturesView {
    /// Device ID.
    pub id: String,
    /// Session established.
    pub connected: bool,
    /// The phone's app supports notifications.
    pub supports_notifications: bool,
    /// The phone's app supports clipboard sharing.
    pub supports_clipboard: bool,
    /// The phone's app supports file transfer.
    pub supports_files: bool,
    /// The phone's app supports notification replies.
    pub supports_replies: bool,
    /// The phone's app supports media controls.
    pub supports_media: bool,
    /// The phone's app supports ringing.
    pub supports_ring: bool,
    /// The phone's app supports screen sharing.
    pub supports_screen: bool,
    /// Supports webcam requests.
    pub supports_webcam: bool,
    /// The phone supports browsing its gallery.
    pub supports_gallery: bool,
    pub supports_explorer: bool,
    pub explorer_epoch: u32,
    /// Changes when the authorized gallery catalog changes.
    pub gallery_revision: u32,
    /// Changes when all previously visible gallery media must be discarded.
    pub gallery_epoch: u32,
    /// Media sessions.
    pub media: MediaView,
    /// Ring state.
    pub ring: RingStateView,
    /// The phone's policy, once received.
    pub peer: Option<PeerFeaturesView>,
    /// In effect now.
    pub effective: EffectiveView,
    /// A full notification snapshot of this session arrived.
    pub synced: bool,
    /// Current, unseen, not hidden notifications.
    pub unseen: u32,
    /// Changes when an icon arrives.
    #[specta(type = u32)]
    pub icon_revision: f64,
    /// Notifications, newest first.
    pub notifications: Vec<NotificationView>,
}

/// One clipboard transfer.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct ClipItemView {
    /// Transfer id.
    pub transfer: String,
    /// The phone's device ID.
    pub device: String,
    /// `incoming` or `outgoing`.
    pub direction: String,
    /// First characters, as text; none for sensitive entries or when the text was dropped.
    pub preview: Option<String>,
    /// The full text is still in memory.
    pub has_text: bool,
    /// Characters.
    pub chars: u32,
    /// UTF-8 bytes.
    pub bytes: u32,
    /// Marked sensitive.
    pub sensitive: bool,
    /// `manual`, `automatic`, `share`.
    pub origin: String,
    /// `sending`, `delivered`, `applied`, `rejected`, `no_answer`, `cancelled`, `waiting`, `copied`.
    pub state: String,
    /// Rejection reason.
    pub reason: Option<String>,
    /// When, ms since the epoch.
    #[specta(type = u32)]
    pub at_ms: f64,
}

/// Everything the Notifications and Clipboard pages show.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct FeaturesView {
    /// Revision.
    #[specta(type = u32)]
    pub revision: f64,
    /// Per device.
    pub devices: Vec<DeviceFeaturesView>,
    /// Clipboard transfers, newest first.
    pub clipboard: Vec<ClipItemView>,
}

fn media_view(m: &openlink_core::features::ext::MediaView) -> MediaView {
    MediaView {
        sessions: m
            .state
            .as_ref()
            .map(|s| {
                s.sessions
                    .iter()
                    .map(|x| MediaSessionView {
                        id: x.id.to_string(),
                        app_name: x.app_name.to_string(),
                        title: x.title.to_string(),
                        artist: x.artist.to_string(),
                        album: x.album.to_string(),
                        state: x.state.as_str().to_owned(),
                        position_ms: x.position_ms.map(ms),
                        duration_ms: x.duration_ms.map(ms),
                        speed: u32::from(x.speed_permille),
                        received_ms: ms(m.received_ms),
                        can_play: x.actions.play,
                        can_pause: x.actions.pause,
                        can_previous: x.actions.previous,
                        can_next: x.actions.next,
                        can_seek: x.actions.seek,
                        artwork: x.artwork.as_ref().map(ToString::to_string),
                        icon: x.icon.as_ref().map(ToString::to_string),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        artwork_revision: ms(m.artwork_revision),
        last_result: m.last_result.map(|r| r.as_str().to_owned()),
    }
}

fn access(a: NotificationAccess) -> String {
    a.as_str().to_owned()
}

/// Converts the engine's feature snapshot.
pub fn from_snapshot(s: &FeaturesSnapshot) -> FeaturesView {
    FeaturesView {
        revision: ms(s.revision),
        devices: s
            .devices
            .iter()
            .map(|d| DeviceFeaturesView {
                id: d.id.clone(),
                connected: d.connected,
                supports_notifications: d.support.notifications,
                supports_clipboard: d.support.clipboard,
                supports_files: d.support.files,
                supports_replies: d.support.replies,
                supports_media: d.support.media,
                supports_ring: d.support.ring,
                supports_screen: d.support.screen,
                supports_webcam: d.support.webcam,
                supports_explorer: d.support.explorer,
                explorer_epoch: d.explorer_epoch,
                supports_gallery: d.support.gallery,
                gallery_revision: d.gallery_revision,
                gallery_epoch: d.gallery_epoch,
                media: media_view(&d.ext.media),
                ring: RingStateView {
                    phase: d.ext.ring.phase.as_str().to_owned(),
                    reason: d.ext.ring.reason.map(|r| r.as_str().to_owned()),
                    ends_ms: d.ext.ring.ends_ms.map(ms),
                    pending: d.ext.ring.pending,
                },
                peer: d.peer.map(|p| PeerFeaturesView {
                    notifications_send: p.notifications_send,
                    dismiss_receive: p.dismiss_receive,
                    clipboard_send: p.clipboard_send,
                    clipboard_receive: p.clipboard_receive,
                    files_send: p.files_send,
                    files_receive: p.files_receive,
                    reply_receive: p.reply_receive,
                    media_send: p.media_send,
                    ring_receive: p.ring_receive,
                    screen_send: p.screen_send,
                    webcam_send: p.webcam_send,
                    webcam_modes: p.webcam_modes,
                    webcam_controls: p.webcam_controls,
                    notification_access: p.notification_access.map(access),
                }),
                effective: EffectiveView {
                    notifications: d.effective.notifications,
                    dismiss: d.effective.dismiss,
                    clipboard_to_peer: d.effective.clipboard_to_peer,
                    clipboard_from_peer: d.effective.clipboard_from_peer,
                    files_to_peer: d.effective.files_to_peer,
                    files_from_peer: d.effective.files_from_peer,
                    reply: d.effective.reply,
                    media: d.effective.media,
                    ring: d.effective.ring,
                    screen: d.effective.screen,
                    webcam: d.effective.webcam,
                    gallery: d.effective.gallery,
                },
                synced: d.synced,
                unseen: d.unseen,
                icon_revision: ms(d.icon_revision),
                notifications: d
                    .notifications
                    .iter()
                    .map(|n| {
                        let e = &n.entry;
                        let i = &e.item;
                        NotificationView {
                            key: i.key.to_string(),
                            package: i.package.to_string(),
                            app_name: i.app_name.to_string(),
                            title: i.title.to_string(),
                            text: i.text.to_string(),
                            big_text: i.big_text.as_ref().map(ToString::to_string),
                            posted_ms: ms(i.posted_ms),
                            received_ms: ms(e.received_ms),
                            category: i.category.as_ref().map(ToString::to_string),
                            group: i.group.as_ref().map(ToString::to_string),
                            dismissible: i.dismissible,
                            redacted: i.redacted,
                            icon: i.icon.as_ref().map(ToString::to_string),
                            current: n.current,
                            seen: e.seen,
                            hidden: e.hidden,
                            reply: i.reply.as_ref().map(ToString::to_string),
                            reply_state: d.ext.replies.iter().find(|(k, _)| *k == i.key).map_or(
                                ReplyView::None,
                                |(_, s)| match s {
                                    ReplyStatus::Pending => ReplyView::Pending,
                                    ReplyStatus::Done(r) => ReplyView::Done {
                                        result: r.as_str().to_owned(),
                                    },
                                },
                            ),
                            dismiss: match e.dismiss {
                                DismissState::None => DismissView::None,
                                DismissState::Pending => DismissView::Pending,
                                DismissState::Dismissed => DismissView::Dismissed,
                                DismissState::Failed(r) => DismissView::Failed {
                                    reason: r.as_str().to_owned(),
                                },
                            },
                        }
                    })
                    .collect(),
            })
            .collect(),
        clipboard: s
            .clipboard
            .iter()
            .map(|c| {
                let (state, reason) = match c.state {
                    ClipState::Sending => ("sending", None),
                    ClipState::Delivered => ("delivered", None),
                    ClipState::Applied => ("applied", None),
                    ClipState::Rejected(r) => ("rejected", Some(r.as_str().to_owned())),
                    ClipState::NoAnswer => ("no_answer", None),
                    ClipState::Cancelled => ("cancelled", None),
                    ClipState::Waiting => ("waiting", None),
                    ClipState::Copied => ("copied", None),
                };
                ClipItemView {
                    transfer: c.transfer.to_string(),
                    device: c.device.clone(),
                    direction: match c.direction {
                        Direction::Incoming => "incoming",
                        Direction::Outgoing => "outgoing",
                    }
                    .to_owned(),
                    preview: if c.sensitive {
                        None
                    } else {
                        c.text
                            .as_ref()
                            .map(|t| t.chars().take(PREVIEW_CHARS).collect())
                    },
                    has_text: c.text.is_some(),
                    chars: c.chars,
                    bytes: c.bytes,
                    sensitive: c.sensitive,
                    origin: c.origin.as_str().to_owned(),
                    state: state.to_owned(),
                    reason,
                    at_ms: ms(c.at_ms),
                }
            })
            .collect(),
    }
}
