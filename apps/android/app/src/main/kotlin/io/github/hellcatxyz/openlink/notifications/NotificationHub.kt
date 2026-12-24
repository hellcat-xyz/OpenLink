package io.github.hellcatxyz.openlink.notifications

import android.content.ComponentName
import android.content.Context
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import android.util.Log
import androidx.core.app.NotificationManagerCompat
import io.github.hellcatxyz.openlink.core.features.snapshotParts
import io.github.hellcatxyz.openlink.core.protocol.DismissResult
import io.github.hellcatxyz.openlink.core.protocol.FeatureLimits
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.NotificationAccess
import io.github.hellcatxyz.openlink.settings.Preferences
import java.util.concurrent.atomic.AtomicBoolean
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.launch

/** Where mirrored messages go while sharing is in effect. Returns when the session queued it. */
typealias NotificationSink = suspend (Message) -> Unit

/**
 * Process-wide owner of notification mirroring on the phone. The listener service reports
 * Android's callbacks here; one actor coroutine turns them into protocol messages in order, so
 * the PC sees a single increasing sequence. Nothing is processed, kept or sent while sharing is
 * not in effect (no session, not authorized on either side): the hub then holds no notification
 * content at all. Callbacks never block: the inbox is bounded, and an overflow is repaired with a
 * full snapshot instead of an unbounded queue.
 */
class NotificationHub(private val context: Context, private val preferences: Preferences) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val inbox = Channel<Input>(INBOX_CAPACITY)
    private val overflow = AtomicBoolean(false)
    private val extractor = NotificationExtractor(context, preferences)

    @Volatile
    private var listener: OpenLinkNotificationListener? = null

    private val _access = MutableStateFlow(computeAccess())
    /** Listener access as Android reports it, refreshed on resume and on listener changes. */
    val access: StateFlow<NotificationAccess> = _access.asStateFlow()

    private val _mirrored = MutableStateFlow(0)
    /** Notifications currently mirrored (0 while not sharing). */
    val mirrored: StateFlow<Int> = _mirrored.asStateFlow()

    // ----- Actor state -----
    private class Entry(val sbnKey: String, val dismissible: Boolean, val postedMs: Long)

    private var sink: NotificationSink? = null
    private val entries = LinkedHashMap<String, Entry>()
    private var seq = 0L
    private var snapshotId = 0L
    private val iconsSent = HashSet<String>()

    init {
        scope.launch { actor() }
        // A changed filter or privacy choice changes what is shared: send a fresh snapshot.
        scope.launch { preferences.notificationFilter.drop(1).collect { inbox.trySend(Input.Resync) } }
    }

    fun component(): ComponentName = ComponentName(context, OpenLinkNotificationListener::class.java)

    private fun computeAccess(): NotificationAccess {
        val granted = NotificationManagerCompat.getEnabledListenerPackages(context).contains(context.packageName)
        return when {
            !granted -> NotificationAccess.NOT_GRANTED
            listener == null -> NotificationAccess.DISCONNECTED
            else -> NotificationAccess.GRANTED
        }
    }

    /** Re-reads the access state (the user may have changed it in Settings). */
    fun refreshAccess() {
        _access.value = computeAccess()
    }

    /** Asks Android to bind the listener again, after it was unbound. */
    fun requestRebind() {
        try {
            NotificationListenerService.requestRebind(component())
        } catch (e: RuntimeException) {
            Log.w(TAG, "rebind refused")
        }
    }

    // ----- Listener callbacks (main thread, never block) -----

    internal fun attach(service: OpenLinkNotificationListener) {
        listener = service
        refreshAccess()
        offer(Input.Resync)
    }

    internal fun detach(service: OpenLinkNotificationListener) {
        if (listener === service) listener = null
        refreshAccess()
    }

    internal fun posted(sbn: StatusBarNotification, ranking: NotificationListenerService.Ranking?) = offer(Input.Posted(sbn, ranking))

    internal fun removed(sbn: StatusBarNotification) = offer(Input.Removed(sbn.key))

    private fun offer(input: Input) {
        if (!inbox.trySend(input).isSuccess) overflow.set(true)
    }

    // ----- Session side -----

    /** Sharing is in effect: start mirroring into [sink]. The PC asks for the snapshot. */
    suspend fun activate(sink: NotificationSink) = inbox.send(Input.Activate(sink))

    /** Sharing stopped: forget everything mirrored. */
    suspend fun deactivate() = inbox.send(Input.Deactivate)

    /** The PC asked for a full snapshot. */
    suspend fun requestSnapshot() = inbox.send(Input.Snapshot)

    /** Pushes a snapshot without a request (after lost messages). */
    fun pushSnapshot() = offer(Input.Resync)

    /** Dismisses a mirrored notification on this phone. The caller checked authorization. */
    suspend fun dismiss(key: String): DismissResult {
        val result = CompletableDeferred<DismissResult>()
        inbox.send(Input.Dismiss(key, result))
        return result.await()
    }

    private sealed interface Input {
        class Posted(val sbn: StatusBarNotification, val ranking: NotificationListenerService.Ranking?) : Input
        class Removed(val sbnKey: String) : Input
        class Activate(val sink: NotificationSink) : Input
        data object Deactivate : Input
        data object Snapshot : Input
        data object Resync : Input
        class Dismiss(val key: String, val result: CompletableDeferred<DismissResult>) : Input
    }

    private suspend fun actor() {
        for (input in inbox) {
            try {
                handle(input)
                if (overflow.getAndSet(false) && sink != null) snapshot()
            } catch (e: RuntimeException) {
                // A single bad notification must not stop mirroring. No content is logged.
                Log.w(TAG, "notification event failed: ${e.javaClass.simpleName}")
                if (input is Input.Dismiss) input.result.complete(DismissResult.FAILED)
            }
        }
    }

    private suspend fun handle(input: Input) {
        when (input) {
            is Input.Activate -> {
                sink = input.sink
                iconsSent.clear()
                entries.clear()
            }
            Input.Deactivate -> {
                sink = null
                entries.clear()
                iconsSent.clear()
                _mirrored.value = 0
            }
            Input.Snapshot -> if (sink != null) snapshot()
            Input.Resync -> if (sink != null) snapshot()
            is Input.Posted -> if (sink != null) onPosted(input.sbn, input.ranking)
            is Input.Removed -> if (sink != null) onRemoved(input.sbnKey)
            is Input.Dismiss -> input.result.complete(dismissNow(input.key))
        }
    }

    private suspend fun emit(message: Message) {
        sink?.invoke(message)
    }

    private suspend fun sendIcon(item: Extracted) {
        val id = item.item.icon ?: return
        val png = item.iconPng ?: return
        if (iconsSent.add(id)) emit(Message.NotificationIcon(id, png))
    }

    private suspend fun onPosted(sbn: StatusBarNotification, ranking: NotificationListenerService.Ranking?) {
        val extracted = extractor.extract(sbn, ranking, preferences.notificationFilter.value)
        val key = NotificationExtractor.hash(sbn.key)
        if (extracted == null) {
            // No longer eligible (for example now secret, or its app was filtered).
            if (entries.remove(key) != null) emit(Message.NotificationRemoved(key, ++seq))
            _mirrored.value = entries.size
            return
        }
        val update = key in entries
        val item = extracted.item.copy(seq = ++seq)
        sendIcon(extracted)
        entries.remove(key)
        entries[key] = Entry(sbn.key, item.dismissible, item.postedMs)
        emit(Message.NotificationPosted(item, if (update) extracted.alertsOnUpdate else extracted.alertsWhenNew))
        // Bounded like the PC: the oldest goes first.
        while (entries.size > FeatureLimits.MAX_NOTIFICATIONS) {
            val oldest = entries.entries.minByOrNull { it.value.postedMs }?.key ?: break
            entries.remove(oldest)
            emit(Message.NotificationRemoved(oldest, ++seq))
        }
        _mirrored.value = entries.size
    }

    private suspend fun onRemoved(sbnKey: String) {
        val key = NotificationExtractor.hash(sbnKey)
        if (entries.remove(key) != null) emit(Message.NotificationRemoved(key, ++seq))
        _mirrored.value = entries.size
    }

    /** Rebuilds the mirrored set from Android's active notifications and sends it. */
    private suspend fun snapshot() {
        val service = listener
        val filter = preferences.notificationFilter.value
        val active = try {
            service?.activeNotifications?.toList().orEmpty()
        } catch (e: RuntimeException) {
            // The listener was unbound meanwhile.
            emptyList()
        }
        val ranking = try {
            service?.currentRanking
        } catch (e: RuntimeException) {
            null
        }
        val extracted = active
            .sortedByDescending { it.postTime }
            .mapNotNull { sbn ->
                val r = ranking?.let { map -> NotificationListenerService.Ranking().takeIf { map.getRanking(sbn.key, it) } }
                extractor.extract(sbn, r, filter)?.let { sbn.key to it }
            }
            .take(FeatureLimits.MAX_NOTIFICATIONS)
        entries.clear()
        val items = extracted.map { (sbnKey, e) ->
            val item = e.item.copy(seq = ++seq)
            entries[item.key] = Entry(sbnKey, item.dismissible, item.postedMs)
            sendIcon(e)
            item
        }
        val asOf = seq
        snapshotId = if (snapshotId >= 0xFFFF_FFFFL) 1 else snapshotId + 1
        for (part in snapshotParts(snapshotId, asOf, items)) emit(part)
        _mirrored.value = entries.size
    }

    private fun dismissNow(key: String): DismissResult {
        val entry = entries[key] ?: return DismissResult.NOT_FOUND
        if (!entry.dismissible) return DismissResult.NOT_DISMISSIBLE
        val service = listener ?: return DismissResult.FAILED
        return try {
            service.cancelNotification(entry.sbnKey)
            DismissResult.DISMISSED
        } catch (e: RuntimeException) {
            DismissResult.FAILED
        }
    }

    private companion object {
        const val TAG = "OpenLinkNotifications"
        const val INBOX_CAPACITY = 256
    }
}
