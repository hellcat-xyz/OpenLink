package io.github.hellcatxyz.openlink.connection

import io.github.hellcatxyz.openlink.clipboard.ClipboardShare
import io.github.hellcatxyz.openlink.core.features.PhoneEffective
import io.github.hellcatxyz.openlink.core.features.localFeatureState
import io.github.hellcatxyz.openlink.core.features.phoneEffective
import io.github.hellcatxyz.openlink.core.protocol.Capabilities
import io.github.hellcatxyz.openlink.core.protocol.DismissResult
import io.github.hellcatxyz.openlink.core.protocol.ExtMessage
import io.github.hellcatxyz.openlink.core.protocol.MediaResult
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.ReplyResult
import io.github.hellcatxyz.openlink.core.protocol.RingPhase
import io.github.hellcatxyz.openlink.core.protocol.RingReason
import io.github.hellcatxyz.openlink.core.session.ClientSession
import io.github.hellcatxyz.openlink.core.session.SessionEvent
import io.github.hellcatxyz.openlink.notifications.NotificationHub
import io.github.hellcatxyz.openlink.trust.TrustRepository
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.withContext
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * Feature authorization and message routing for one trusted session (specification §11.4):
 * sends this phone's `feature_state` at the start and on every change, recomputes effective
 * access from both sides, starts and stops notification mirroring, and answers the PC's feature
 * messages. Runs as long as the session; cancelled when it ends.
 */
internal class FeatureLink(
    private val session: ClientSession,
    private val pcId: String,
    private val peerCapabilities: List<String>,
    private val trust: TrustRepository,
    private val hub: NotificationHub,
    private val clipboard: ClipboardShare,
    private val files: io.github.hellcatxyz.openlink.files.FileTransfers,
    private val media: io.github.hellcatxyz.openlink.media.MediaHub,
    private val ringer: io.github.hellcatxyz.openlink.ring.Ringer,
    private val screen: io.github.hellcatxyz.openlink.screen.ScreenShare,
    private val webcam: io.github.hellcatxyz.openlink.webcam.WebcamShare,
    private val gallery: io.github.hellcatxyz.openlink.gallery.GallerySession,
    private val galleryAccess: io.github.hellcatxyz.openlink.gallery.GalleryAccess,
    private val explorer: io.github.hellcatxyz.openlink.files.ExplorerSession,
    private val onEffective: (PhoneEffective) -> Unit,
) {
    private val mutex = Mutex()
    private var effective = PhoneEffective()
    private val notificationEpoch = AtomicLong()
    private val mediaEpoch = AtomicLong()
    /** Ring states reported by the [ringer] callbacks, sent in order by this session only. */
    private val ringOut = kotlinx.coroutines.channels.Channel<Message>(8)

    private fun permissions() = trust.pcs.value.firstOrNull { it.id == pcId }?.permissions

    private fun localState() = localFeatureState(permissions()?.toPolicy() ?: io.github.hellcatxyz.openlink.core.features.PhonePermissions(), hub.access.value, galleryAccess.current().available).let { state ->
        val enabled = state.webcamSend && Capabilities.WEBCAM in peerCapabilities
        state.copy(webcamModes = webcam.modes(enabled), webcamControls = webcam.controls(enabled))
    }

    /** Recomputes effective access and applies the transitions. Serialized. */
    private suspend fun recompute() = mutex.withLock {
        val next = phoneEffective(localState(), peerCapabilities, session.peerFeatures.value)
        val before = effective
        effective = next
        onEffective(next)
        if (next.notifications && !before.notifications) {
            val epoch = notificationEpoch.get()
            hub.activate { message -> session.send(message) { notificationEpoch.get() == epoch && effective.notifications } }
        } else if (!next.notifications && before.notifications) {
            // Revocation first: queued notification messages are cancelled by the epoch.
            notificationEpoch.incrementAndGet()
            hub.deactivate()
        }
        if (next.reply != before.reply) hub.setReplies(next.reply)
        if (next.media && !before.media) {
            val epoch = mediaEpoch.get()
            media.activate { message -> session.send(message) { mediaEpoch.get() == epoch && effective.media } }
        } else if (!next.media && before.media) {
            mediaEpoch.incrementAndGet()
            media.deactivate()
        }
        if (!next.ring && before.ring) ringer.stop(io.github.hellcatxyz.openlink.core.protocol.RingReason.REVOKED)
        clipboard.update(next)
        files.update(next)
        screen.update(next)
        webcam.update(next.webcam)
        if (!next.gallery && before.gallery) {
            gallery.close()
            files.cancelGallery()
        }
    }

    suspend fun run() = coroutineScope {
        try {
            session.send(Message.Features(localState()))
            recompute()
            // Local changes: permissions for this PC or notification access.
            launch {
                combine(trust.pcs.map { pcs -> pcs.firstOrNull { it.id == pcId }?.permissions }, hub.access) { p, a -> p to a }
                    .distinctUntilChanged()
                    .drop(1)
                    .collect {
                        // Stop locally before announcing, so nothing more is sent after a revocation.
                        recompute()
                        session.send(Message.Features(localState()))
                    }
            }
            launch {
                galleryAccess.changes.drop(1).collect {
                    gallery.close()
                    files.cancelGallery()
                    recompute()
                    session.send(Message.Features(localState()))
                    if (effective.gallery) session.send(io.github.hellcatxyz.openlink.core.protocol.GalleryMessage.Changed(reset = true))
                }
            }
            if (Capabilities.EXPLORER in peerCapabilities) launch(start = kotlinx.coroutines.CoroutineStart.UNDISPATCHED) {
                trust.sharing.drop(1).collect {
                    explorer.close()
                    session.send(io.github.hellcatxyz.openlink.core.protocol.ExplorerMessage.Reset)
                }
            }
            // Feature messages dropped under backpressure: the snapshot repairs the PC's view.
            launch {
                session.droppedFeatureEvents.drop(1).collect { if (effective.notifications) hub.pushSnapshot() }
            }
            launch { for (m in ringOut) session.send(m) }
            for (event in session.events) {
                if (event !is SessionEvent.Received) continue
                when (val m = event.message) {
                    is Message.Features -> recompute()
                    Message.NotificationSnapshotRequest -> if (effective.notifications) hub.requestSnapshot()
                    is Message.NotificationDismiss -> {
                        val result = if (!effective.dismiss) DismissResult.NOT_PERMITTED else hub.dismiss(m.key)
                        session.send(Message.NotificationDismissResult(m.request, m.key, result))
                    }
                    is ExtMessage.NotificationReply -> {
                        // Authorization is checked here and again inside the hub.
                        val result = if (!effective.reply) ReplyResult.NOT_PERMITTED else hub.reply(m.key, m.reply, m.text)
                        session.send(ExtMessage.NotificationReplyResult(m.request, m.key, result))
                    }
                    is ExtMessage.MediaControl -> {
                        val result = if (!effective.media) MediaResult.NOT_PERMITTED else media.control(m.session, m.action, m.positionMs)
                        session.send(ExtMessage.MediaControlResult(m.request, m.session, result))
                    }
                    is ExtMessage.RingRequest -> if (effective.ring) {
                        val name = trust.pcs.value.firstOrNull { it.id == pcId }?.name ?: "your PC"
                        ringer.ring(m.request, m.seconds, name) { state -> ringOut.trySend(state) }
                    } else {
                        session.send(ExtMessage.RingState(m.request, RingPhase.FAILED, reason = RingReason.REVOKED))
                    }
                    is ExtMessage.RingStop -> if (effective.ring) ringer.stop(RingReason.STOPPED_REMOTE)
                    is Message.ClipboardText -> clipboard.onIncoming(session, m)
                    is Message.ClipboardAck -> clipboard.onAck(m)
                    is Message.FileOffer, is Message.FileResponse, is Message.FileCancel -> files.onMessage(m)
                    is io.github.hellcatxyz.openlink.core.protocol.ScreenMessage -> screen.onMessage(m)
                    is io.github.hellcatxyz.openlink.core.protocol.WebcamMessage -> webcam.onMessage(m)
                    is io.github.hellcatxyz.openlink.core.protocol.ExplorerMessage.Open ->
                        if (Capabilities.EXPLORER in peerCapabilities) explorer.start(this, m)
                    is io.github.hellcatxyz.openlink.core.protocol.GalleryMessage.Open -> if (effective.gallery) gallery.start(this, m)
                    else -> Unit
                }
            }
        } finally {
            notificationEpoch.incrementAndGet()
            mediaEpoch.incrementAndGet()
            // A ring never outlives the session that started it.
            ringer.stop(RingReason.DISCONNECTED)
            explorer.close()
            webcam.detach(session)
            gallery.close()
            files.cancelGallery()
            ringOut.close()
            withContext(NonCancellable) {
                if (effective.notifications) hub.deactivate()
                if (effective.media) media.deactivate()
            }
        }
    }
}
