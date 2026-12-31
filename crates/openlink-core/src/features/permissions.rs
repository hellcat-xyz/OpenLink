//! Per-device feature authorization on the PC (specification §11.4).
//!
//! Capabilities say what a peer implements; [`DevicePermissions`] say what the user allowed on
//! this PC; the peer's [`FeatureState`] says what the user allowed on the phone. A feature works
//! only when all three agree ([`Effective`]).

use serde::{Deserialize, Serialize};

use crate::protocol::{
    CAP_CLIPBOARD, CAP_FEATURES, CAP_FILES, CAP_MEDIA, CAP_NOTIFICATIONS, CAP_REPLIES, CAP_RING,
    Capabilities, FeatureState,
};

/// What the user allowed for one paired device on this PC. Stored in the trust store; every
/// field defaults to `false`, so devices paired before M4 (whose entries lack the field) and
/// newly paired devices have no feature access until the user enables it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DevicePermissions {
    /// Mirror this phone's notifications.
    pub notifications: bool,
    /// Allow asking the phone to dismiss notifications.
    pub notification_dismiss: bool,
    /// Accept clipboard text from the phone.
    pub clipboard_receive: bool,
    /// Allow sending clipboard text to the phone.
    pub clipboard_send: bool,
    /// Send local copies to the phone automatically (at most one device).
    pub clipboard_auto_send: bool,
    /// Accept file offers from the device (each offer still needs the user's approval).
    pub files_receive: bool,
    /// Allow sending files to the device.
    pub files_send: bool,
    /// Allow replying to this phone's notifications (needs the notification permission).
    pub notification_reply: bool,
    /// Show and control this phone's media sessions.
    pub media: bool,
    /// Allow ringing this phone.
    pub ring: bool,
    /// Allow viewing this phone's screen (each session still needs consent on the phone).
    pub screen: bool,
    /// Separately authorized webcam capability.
    pub webcam: bool,
}

impl DevicePermissions {
    /// Removes dependent grants whose base is off: dismissal needs mirroring, automatic sending
    /// needs sending.
    pub fn normalized(self) -> Self {
        Self {
            notification_dismiss: self.notification_dismiss && self.notifications,
            notification_reply: self.notification_reply && self.notifications,
            clipboard_auto_send: self.clipboard_auto_send && self.clipboard_send,
            ..self
        }
    }

    /// Whether `next` takes away anything `self` allowed.
    pub fn revokes(self, next: Self) -> bool {
        (self.notifications && !next.notifications)
            || (self.notification_dismiss && !next.notification_dismiss)
            || (self.clipboard_receive && !next.clipboard_receive)
            || (self.clipboard_send && !next.clipboard_send)
            || (self.clipboard_auto_send && !next.clipboard_auto_send)
            || (self.files_receive && !next.files_receive)
            || (self.files_send && !next.files_send)
            || (self.notification_reply && !next.notification_reply)
            || (self.media && !next.media)
            || (self.ring && !next.ring)
            || (self.screen && !next.screen)
            || (self.webcam && !next.webcam)
    }

    /// This PC's `feature_state` for the device.
    pub fn local_state(self) -> FeatureState {
        let p = self.normalized();
        FeatureState {
            notifications_send: false,
            notifications_receive: p.notifications,
            dismiss_send: p.notification_dismiss,
            dismiss_receive: false,
            clipboard_send: p.clipboard_send,
            clipboard_receive: p.clipboard_receive,
            files_send: p.files_send,
            files_receive: p.files_receive,
            reply_send: p.notification_reply,
            reply_receive: false,
            media_send: false,
            media_receive: p.media,
            ring_send: p.ring,
            ring_receive: false,
            screen_send: false,
            screen_receive: p.screen,
            webcam_send: false,
            webcam_receive: p.webcam,
            webcam_modes: None,
            webcam_controls: None,
            gallery_send: false,
            notification_access: None,
        }
    }
}

/// Which M4 capabilities a peer listed in its `hello`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct PeerSupport {
    /// `features`.
    pub features: bool,
    /// `notifications`.
    pub notifications: bool,
    /// `clipboard`.
    pub clipboard: bool,
    /// `files`.
    pub files: bool,
    /// `replies`.
    pub replies: bool,
    /// `media`.
    pub media: bool,
    /// `ring`.
    pub ring: bool,
    /// `screen`.
    pub screen: bool,
    /// Separately authorized webcam capability.
    pub webcam: bool,
    /// Separately scoped document trees.
    pub explorer: bool,
    /// Optional resumable document transfers.
    pub explorer_resume: bool,
    /// `gallery`.
    pub gallery: bool,
}

impl PeerSupport {
    /// Reads the capability list.
    pub fn of(capabilities: &Capabilities) -> Self {
        let features = capabilities.contains(CAP_FEATURES);
        Self {
            features,
            // Without `features` there is no authorization exchange, so a peer cannot opt in.
            notifications: features && capabilities.contains(CAP_NOTIFICATIONS),
            clipboard: features && capabilities.contains(CAP_CLIPBOARD),
            files: features && capabilities.contains(CAP_FILES),
            replies: features && capabilities.contains(CAP_REPLIES),
            media: features && capabilities.contains(CAP_MEDIA),
            ring: features && capabilities.contains(CAP_RING),
            screen: features && capabilities.contains(crate::protocol::CAP_SCREEN),
            webcam: features && capabilities.contains(crate::protocol::CAP_WEBCAM),
            explorer: features && capabilities.contains(crate::protocol::CAP_EXPLORER),
            explorer_resume: features
                && capabilities.contains(crate::protocol::CAP_EXPLORER)
                && capabilities.contains(crate::protocol::CAP_EXPLORER_RESUME),
            gallery: features && capabilities.contains(crate::protocol::CAP_GALLERY),
        }
    }
}

/// Access that is in effect right now for one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Effective {
    /// The phone sends notifications and this PC accepts them.
    pub notifications: bool,
    /// This PC may send dismissal requests and the phone accepts them.
    pub dismiss: bool,
    /// This PC may send clipboard text and the phone accepts it.
    pub clipboard_to_peer: bool,
    /// The phone may send clipboard text and this PC accepts it.
    pub clipboard_from_peer: bool,
    /// This PC may offer files and the phone accepts offers.
    pub files_to_peer: bool,
    /// The phone may offer files and this PC accepts offers.
    pub files_from_peer: bool,
    /// This PC may send notification replies and the phone accepts them.
    pub reply: bool,
    /// The phone shares media sessions, this PC accepts them and may control them.
    pub media: bool,
    /// This PC may ring the phone and the phone accepts it.
    pub ring: bool,
    /// The phone may share its screen with this PC and this PC accepts it.
    pub screen: bool,
    /// Separately authorized webcam capability.
    pub webcam: bool,
    /// This phone permits browsing its authorized photos and videos.
    pub gallery: bool,
}

impl Effective {
    /// Combines local permissions, peer support and the peer's latest `feature_state`
    /// (`None` before it arrived, which allows nothing).
    pub fn of(local: DevicePermissions, support: PeerSupport, peer: Option<FeatureState>) -> Self {
        let Some(peer) = peer else {
            return Self::default();
        };
        let local = local.normalized();
        let notifications = support.notifications && local.notifications && peer.notifications_send;
        Self {
            notifications,
            dismiss: notifications && local.notification_dismiss && peer.dismiss_receive,
            clipboard_to_peer: support.clipboard && local.clipboard_send && peer.clipboard_receive,
            clipboard_from_peer: support.clipboard
                && local.clipboard_receive
                && peer.clipboard_send,
            files_to_peer: support.files && local.files_send && peer.files_receive,
            files_from_peer: support.files && local.files_receive && peer.files_send,
            reply: notifications
                && support.replies
                && local.notification_reply
                && peer.reply_receive,
            media: support.media && local.media && peer.media_send,
            ring: support.ring && local.ring && peer.ring_receive,
            screen: support.screen && local.screen && peer.screen_send,
            webcam: support.webcam && local.webcam && peer.webcam_send,
            gallery: support.gallery && peer.gallery_send,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::protocol::Capability;

    fn caps(names: &[&str]) -> Capabilities {
        Capabilities::new(
            names
                .iter()
                .filter_map(|n| Capability::new(*n).ok())
                .collect(),
        )
        .unwrap_or_default()
    }

    fn everything() -> FeatureState {
        FeatureState {
            notifications_send: true,
            notifications_receive: true,
            dismiss_send: true,
            dismiss_receive: true,
            clipboard_send: true,
            clipboard_receive: true,
            files_send: true,
            files_receive: true,
            reply_send: true,
            reply_receive: true,
            media_send: true,
            media_receive: true,
            ring_send: true,
            ring_receive: true,
            screen_send: true,
            screen_receive: true,
            webcam_send: true,
            webcam_receive: true,
            webcam_modes: Some(262143),
            webcam_controls: Some(63),
            gallery_send: true,
            notification_access: None,
        }
    }

    #[test]
    fn defaults_allow_nothing() {
        let local = DevicePermissions::default();
        let support = PeerSupport::of(&caps(&["features", "notifications", "clipboard", "files"]));
        assert_eq!(
            Effective::of(local, support, Some(everything())),
            Effective::default()
        );
        assert_eq!(local.local_state(), FeatureState::default());
    }

    #[test]
    fn all_three_must_agree() {
        let all = DevicePermissions {
            notifications: true,
            notification_dismiss: true,
            clipboard_receive: true,
            clipboard_send: true,
            clipboard_auto_send: true,
            files_receive: true,
            files_send: true,
            notification_reply: true,
            media: true,
            ring: true,
            screen: true,
            webcam: true,
        };
        let support = PeerSupport::of(&caps(&["features", "notifications", "clipboard", "files"]));
        let full = Effective::of(all, support, Some(everything()));
        assert!(full.notifications && full.dismiss && full.clipboard_to_peer);
        assert!(!full.screen, "screen needs the peer's capability");
        let with_screen = PeerSupport::of(&caps(&["features", "screen"]));
        assert!(Effective::of(all, with_screen, Some(everything())).screen);
        let no_send = FeatureState {
            screen_send: false,
            ..everything()
        };
        assert!(!Effective::of(all, with_screen, Some(no_send)).screen);
        assert!(full.clipboard_from_peer && full.files_to_peer && full.files_from_peer);
        // Peer state not received yet.
        assert_eq!(Effective::of(all, support, None), Effective::default());
        // Peer did not opt in to dismissal.
        let peer = FeatureState {
            dismiss_receive: false,
            ..everything()
        };
        assert!(!Effective::of(all, support, Some(peer)).dismiss);
        // Older peer without the capabilities: battery only.
        let old = PeerSupport::of(&caps(&["device_info", "battery"]));
        assert_eq!(
            Effective::of(all, old, Some(everything())),
            Effective::default()
        );
        // `notifications` without `features` cannot be authorized.
        let no_features = PeerSupport::of(&caps(&["notifications", "clipboard"]));
        assert_eq!(no_features, PeerSupport::default());
    }

    #[test]
    fn dependent_grants_follow_their_base() {
        let p = DevicePermissions {
            notification_dismiss: true,
            clipboard_auto_send: true,
            ..DevicePermissions::default()
        }
        .normalized();
        assert!(!p.notification_dismiss && !p.clipboard_auto_send);
        let on = DevicePermissions {
            clipboard_send: true,
            ..DevicePermissions::default()
        };
        assert!(on.revokes(DevicePermissions::default()));
        assert!(!DevicePermissions::default().revokes(on));
    }

    #[test]
    fn stored_entries_without_permissions_load_as_disabled() {
        let parsed: DevicePermissions = serde_json::from_str("{}").unwrap_or(DevicePermissions {
            notifications: true,
            ..DevicePermissions::default()
        });
        assert_eq!(parsed, DevicePermissions::default());
        let partial: DevicePermissions =
            serde_json::from_str(r#"{"clipboard_send":true,"future_flag":true}"#)
                .unwrap_or_default();
        assert!(partial.clipboard_send && !partial.clipboard_receive);
    }
}
