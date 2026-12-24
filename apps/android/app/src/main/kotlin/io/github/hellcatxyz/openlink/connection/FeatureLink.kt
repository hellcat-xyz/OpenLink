package io.github.hellcatxyz.openlink.connection

import io.github.hellcatxyz.openlink.clipboard.ClipboardShare
import io.github.hellcatxyz.openlink.core.features.PhoneEffective
import io.github.hellcatxyz.openlink.core.features.localFeatureState
import io.github.hellcatxyz.openlink.core.features.phoneEffective
import io.github.hellcatxyz.openlink.core.protocol.DismissResult
import io.github.hellcatxyz.openlink.core.protocol.Message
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
class FeatureLink(
    private val session: ClientSession,
    private val pcId: String,
    private val peerCapabilities: List<String>,
    private val trust: TrustRepository,
    private val hub: NotificationHub,
    private val clipboard: ClipboardShare,
    private val files: io.github.hellcatxyz.openlink.files.FileTransfers,
    private val onEffective: (PhoneEffective) -> Unit,
) {
    private val mutex = Mutex()
    private var effective = PhoneEffective()
    private val notificationEpoch = AtomicLong()

    private fun permissions() = trust.pcs.value.firstOrNull { it.id == pcId }?.permissions

    private fun localState() = localFeatureState(permissions()?.toPolicy() ?: io.github.hellcatxyz.openlink.core.features.PhonePermissions(), hub.access.value)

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
        clipboard.update(next)
        files.update(next)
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
            // Feature messages dropped under backpressure: the snapshot repairs the PC's view.
            launch {
                session.droppedFeatureEvents.drop(1).collect { if (effective.notifications) hub.pushSnapshot() }
            }
            for (event in session.events) {
                if (event !is SessionEvent.Received) continue
                when (val m = event.message) {
                    is Message.Features -> recompute()
                    Message.NotificationSnapshotRequest -> if (effective.notifications) hub.requestSnapshot()
                    is Message.NotificationDismiss -> {
                        val result = if (!effective.dismiss) DismissResult.NOT_PERMITTED else hub.dismiss(m.key)
                        session.send(Message.NotificationDismissResult(m.request, m.key, result))
                    }
                    is Message.ClipboardText -> clipboard.onIncoming(session, m)
                    is Message.ClipboardAck -> clipboard.onAck(m)
                    is Message.FileOffer, is Message.FileResponse, is Message.FileCancel -> files.onMessage(m)
                    else -> Unit
                }
            }
        } finally {
            notificationEpoch.incrementAndGet()
            withContext(NonCancellable) { if (effective.notifications) hub.deactivate() }
        }
    }
}
