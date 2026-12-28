package io.github.hellcatxyz.openlink.core.features

import io.github.hellcatxyz.openlink.core.protocol.Capabilities
import io.github.hellcatxyz.openlink.core.protocol.FeatureState
import io.github.hellcatxyz.openlink.core.protocol.NotificationAccess

/** What this phone's user allowed for the paired PC. Every permission starts disabled. */
public data class PhonePermissions(
    val shareNotifications: Boolean = false,
    val allowDismiss: Boolean = false,
    val clipboardSend: Boolean = false,
    val clipboardReceive: Boolean = false,
    val filesSend: Boolean = false,
    val filesReceive: Boolean = false,
    /** Let the PC reply to notifications (needs [shareNotifications]). */
    val allowReply: Boolean = false,
    /** Share media sessions and accept playback control. */
    val shareMedia: Boolean = false,
    /** Let the PC ring this phone. */
    val allowRing: Boolean = false,
    /** Let the PC request screen sharing (every session still needs Android's consent). */
    val shareScreen: Boolean = false,
    val shareWebcam: Boolean = false,
    val shareGallery: Boolean = false,
)

/** Access in effect for one session (specification §11.4). */
public data class PhoneEffective(
    val notifications: Boolean = false,
    val dismiss: Boolean = false,
    val clipboardToPc: Boolean = false,
    val clipboardFromPc: Boolean = false,
    val filesToPc: Boolean = false,
    val filesFromPc: Boolean = false,
    val reply: Boolean = false,
    val media: Boolean = false,
    val ring: Boolean = false,
    val screen: Boolean = false,
    val webcam: Boolean = false,
    val gallery: Boolean = false,
)

/** The phone's `feature_state` for its PC. Notifications are sent only with granted listener access. */
public fun localFeatureState(
    permissions: PhonePermissions,
    access: NotificationAccess,
    mediaAccess: Boolean = false,
): FeatureState {
    val share = permissions.shareNotifications && access == NotificationAccess.GRANTED
    return FeatureState(
        notificationsSend = share,
        notificationsReceive = false,
        dismissSend = false,
        dismissReceive = share && permissions.allowDismiss,
        clipboardSend = permissions.clipboardSend,
        clipboardReceive = permissions.clipboardReceive,
        filesSend = permissions.filesSend,
        filesReceive = permissions.filesReceive,
        replyReceive = share && permissions.allowReply,
        // Media sessions are read through the notification listener, so they need its access too.
        mediaSend = permissions.shareMedia && access == NotificationAccess.GRANTED,
        ringReceive = permissions.allowRing,
        screenSend = permissions.shareScreen,
        webcamSend = permissions.shareWebcam,
        gallerySend = permissions.shareGallery && mediaAccess,
        notificationAccess = access,
    )
}

/**
 * Combines this phone's state, the PC's capabilities and the PC's latest `feature_state`
 * (`null` before it arrived, which allows nothing).
 */
public fun phoneEffective(local: FeatureState, peerCapabilities: List<String>, peer: FeatureState?): PhoneEffective {
    if (peer == null || Capabilities.FEATURES !in peerCapabilities) return PhoneEffective()
    val notificationsSupported = Capabilities.NOTIFICATIONS in peerCapabilities
    val clipboardSupported = Capabilities.CLIPBOARD in peerCapabilities
    val filesSupported = Capabilities.FILES in peerCapabilities
    val notifications = notificationsSupported && local.notificationsSend && peer.notificationsReceive
    return PhoneEffective(
        notifications = notifications,
        dismiss = notifications && local.dismissReceive && peer.dismissSend,
        clipboardToPc = clipboardSupported && local.clipboardSend && peer.clipboardReceive,
        clipboardFromPc = clipboardSupported && local.clipboardReceive && peer.clipboardSend,
        filesToPc = filesSupported && local.filesSend && peer.filesReceive,
        filesFromPc = filesSupported && local.filesReceive && peer.filesSend,
        reply = notifications && Capabilities.REPLIES in peerCapabilities && local.replyReceive && peer.replySend,
        media = Capabilities.MEDIA in peerCapabilities && local.mediaSend && peer.mediaReceive,
        ring = Capabilities.RING in peerCapabilities && local.ringReceive && peer.ringSend,
        screen = Capabilities.SCREEN in peerCapabilities && local.screenSend && peer.screenReceive,
        webcam = Capabilities.WEBCAM in peerCapabilities && local.webcamSend && peer.webcamReceive,
        gallery = Capabilities.GALLERY in peerCapabilities && local.gallerySend,
    )
}
