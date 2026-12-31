package io.github.hellcatxyz.openlink

import android.app.Notification
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Process
import android.service.notification.StatusBarNotification
import androidx.core.content.ContextCompat
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hellcatxyz.openlink.core.protocol.ExtMessage
import io.github.hellcatxyz.openlink.core.protocol.MediaAction
import io.github.hellcatxyz.openlink.core.protocol.MediaResult
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.NotificationAccess
import io.github.hellcatxyz.openlink.core.protocol.ReplyResult
import io.github.hellcatxyz.openlink.core.protocol.RingPhase
import io.github.hellcatxyz.openlink.core.protocol.RingReason
import io.github.hellcatxyz.openlink.notifications.NotificationHub
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * On-device checks of the v0.2 native integrations with synthetic data only: a notification with
 * a real RemoteInput reply action (delivered to a test receiver), a test MediaSession created by
 * this test APK, and the real ringer. Nothing here is part of the release build.
 */
@RunWith(AndroidJUnit4::class)
class ExtFeaturesDeviceTest {
    private val context: Context = InstrumentationRegistry.getInstrumentation().targetContext
    private val app get() = context.applicationContext as OpenLinkApplication

    private fun chat(id: Int, text: String, pi: PendingIntent, visibility: Int = Notification.VISIBILITY_PUBLIC): StatusBarNotification {
        val input = RemoteInput.Builder(RESULT_KEY).setLabel("Reply").build()
        val action = Notification.Action.Builder(null, "Reply", pi)
            .addRemoteInput(input)
            .setSemanticAction(Notification.Action.SEMANTIC_ACTION_REPLY)
            .build()
        val n = Notification.Builder(context, "test")
            .setSmallIcon(android.R.drawable.ic_dialog_email)
            .setContentTitle("Synthetic chat")
            .setContentText(text)
            .setVisibility(visibility)
            .addAction(action)
            .build()
        @Suppress("DEPRECATION")
        return StatusBarNotification(PKG, PKG, id, null, Process.myUid(), 0, 0, n, Process.myUserHandle(), System.currentTimeMillis())
    }

    @Test
    fun replyGoesThroughRemoteInputOnceAndOnlyForTheCurrentRevision(): Unit = runBlocking {
        val received = Channel<String>(Channel.UNLIMITED)
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(c: Context, intent: Intent) {
                RemoteInput.getResultsFromIntent(intent)?.getCharSequence(RESULT_KEY)?.let { received.trySend(it.toString()) }
            }
        }
        ContextCompat.registerReceiver(context, receiver, IntentFilter(ACTION_REPLY), ContextCompat.RECEIVER_NOT_EXPORTED)
        val pi = PendingIntent.getBroadcast(context, 1, Intent(ACTION_REPLY).setPackage(context.packageName), PendingIntent.FLAG_MUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        // Defaults: private notifications are redacted.
        app.preferences.setNotificationFilter(io.github.hellcatxyz.openlink.settings.NotificationFilter())
        val hub = NotificationHub(context, app.preferences)
        val out = Channel<Message>(Channel.UNLIMITED)
        try {
            hub.activate { out.send(it) }
            suspend fun posted(): io.github.hellcatxyz.openlink.core.protocol.NotificationItem = withTimeout(5_000) {
                var m = out.receive()
                while (m !is Message.NotificationPosted) m = out.receive()
                m.item
            }

            // A missing ranking must still suppress the item. Supply the two public
            // framework values a real listener receives for the following posts.
            val rank = io.github.hellcatxyz.openlink.notifications.NotificationRank(
                android.service.notification.NotificationListenerService.Ranking.VISIBILITY_NO_OVERRIDE,
                android.app.NotificationManager.IMPORTANCE_DEFAULT,
            )
            assertNull(io.github.hellcatxyz.openlink.notifications.NotificationExtractor(context, app.preferences)
                .extract(chat(1, "unknown", pi), null, app.preferences.notificationFilter.value))
            // Replies off: no reply id is advertised.
            hub.posted(chat(1, "one", pi), rank)
            assertNull(posted().reply)

            hub.setReplies(true)
            hub.posted(chat(1, "two", pi), rank)
            val first = posted()
            val id1 = requireNotNull(first.reply)
            assertEquals(ReplyResult.STALE, hub.reply(first.key, "wrong-id", "hi"))
            assertEquals(ReplyResult.SUBMITTED, hub.reply(first.key, id1, "Synthetic reply ✓"))
            assertEquals("Synthetic reply ✓", withTimeout(5_000) { received.receive() })
            // Replayed request for the same revision.
            assertEquals(ReplyResult.STALE, hub.reply(first.key, id1, "again"))

            // Replacement while composing: the old id is stale, the new one works.
            hub.posted(chat(1, "three", pi), rank)
            val second = posted()
            assertNotEquals(id1, second.reply)
            assertEquals(ReplyResult.STALE, hub.reply(second.key, id1, "late"))

            // A cancelled PendingIntent fails and is not retried.
            pi.cancel()
            assertEquals(ReplyResult.FAILED, hub.reply(second.key, second.reply!!, "x"))

            // Private notification without private previews: redacted, never replyable.
            val pi2 = PendingIntent.getBroadcast(context, 2, Intent(ACTION_REPLY).setPackage(context.packageName), PendingIntent.FLAG_MUTABLE)
            hub.posted(chat(2, "private", pi2, Notification.VISIBILITY_PRIVATE), rank)
            val private = posted()
            assertNull(private.reply)
            assertEquals(ReplyResult.UNAVAILABLE, hub.reply(private.key, "any", "x"))

            // Revocation clears ids at once.
            hub.setReplies(false)
            assertEquals(ReplyResult.NOT_PERMITTED, hub.reply(second.key, second.reply!!, "x"))
        } finally {
            hub.deactivate()
            context.unregisterReceiver(receiver)
        }
    }

    @Test
    fun mediaSessionsAreDiscoveredControlledAndReleased(): Unit = runBlocking {
        // MediaSessionManager needs the listener to be enabled (not necessarily bound).
        val enabled = androidx.core.app.NotificationManagerCompat.getEnabledListenerPackages(context).contains(context.packageName)
        assumeTrue("needs notification access (cmd notification allow_listener)", enabled)
        val paused = Channel<Unit>(Channel.UNLIMITED)
        val session = withContext(Dispatchers.Main) {
            MediaSession(context, "openlink-test").apply {
                setCallback(object : MediaSession.Callback() {
                    override fun onPause() {
                        paused.trySend(Unit)
                    }
                })
                setMetadata(
                    MediaMetadata.Builder()
                        .putString(MediaMetadata.METADATA_KEY_TITLE, "Synthetic track")
                        .putString(MediaMetadata.METADATA_KEY_ARTIST, "Test artist")
                        .putLong(MediaMetadata.METADATA_KEY_DURATION, 180_000)
                        .build(),
                )
                setPlaybackState(
                    PlaybackState.Builder()
                        .setState(PlaybackState.STATE_PLAYING, 5_000, 1f)
                        .setActions(PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE)
                        .build(),
                )
                isActive = true
            }
        }
        val out = Channel<Message>(Channel.UNLIMITED)
        val media = app.media
        try {
            media.activate { out.send(it) }
            val state = withTimeout(5_000) {
                var s: ExtMessage.MediaState? = null
                while (s == null || s.sessions.none { it.title == "Synthetic track" }) s = out.receive() as? ExtMessage.MediaState
                s
            }
            val info = state.sessions.first { it.title == "Synthetic track" }
            assertEquals(setOf(MediaAction.PLAY, MediaAction.PAUSE), info.actions)
            assertEquals(MediaResult.UNSUPPORTED, media.control(info.id, MediaAction.NEXT, null))
            assertEquals(MediaResult.NOT_FOUND, media.control("unknown", MediaAction.PLAY, null))
            assertEquals(MediaResult.OK, media.control(info.id, MediaAction.PAUSE, null))
            withTimeout(5_000) { paused.receive() }
            // Destruction: the session disappears from the next state.
            withContext(Dispatchers.Main) { session.release() }
            withTimeout(5_000) {
                while (true) {
                    val s = out.receive() as? ExtMessage.MediaState ?: continue
                    if (s.sessions.none { it.id == info.id }) break
                }
            }
        } finally {
            media.deactivate()
            withContext(Dispatchers.Main) { session.release() }
        }
    }

    @Test
    fun ringTimesOutStopsAndIsRateLimited(): Unit = runBlocking {
        val states = Channel<ExtMessage.RingState>(Channel.UNLIMITED)
        val ringer = app.ringer
        ringer.ring(1, 2, "Test PC") { states.trySend(it) }
        val first = withTimeout(5_000) { states.receive() }
        if (first.phase == RingPhase.SUPPRESSED) {
            // The emulator is silent or in Do Not Disturb: reported honestly, nothing played.
            assertNotNull(first.reason)
            return@runBlocking
        }
        assertEquals(RingPhase.RINGING, first.phase)
        // A second request while ringing does not start another instance.
        ringer.ring(2, 30, "Test PC") { states.trySend(it) }
        assertEquals(RingPhase.RINGING, withTimeout(5_000) { states.receive() }.phase)
        // Times out after 2 s.
        val end = withTimeout(6_000) { states.receive() }
        assertEquals(RingPhase.IDLE, end.phase)
        assertEquals(RingReason.TIMEOUT, end.reason)
        // Ring again and stop remotely.
        ringer.ring(4, 30, "Test PC") { states.trySend(it) }
        assertEquals(RingPhase.RINGING, withTimeout(5_000) { states.receive() }.phase)
        ringer.stop(RingReason.STOPPED_REMOTE)
        val stopped = withTimeout(5_000) { states.receive() }
        assertEquals(RingReason.STOPPED_REMOTE, stopped.reason)
        assertEquals(false, ringer.status.value.ringing)
        // Immediately again (less than 2 s after the last start): rate limited.
        ringer.ring(5, 5, "Test PC") { states.trySend(it) }
        assertEquals(RingReason.RATE_LIMITED, withTimeout(5_000) { states.receive() }.reason)
    }

    private companion object {
        const val PKG = "org.example.syntheticchat"
        const val RESULT_KEY = "synthetic_reply"
        const val ACTION_REPLY = "io.github.hellcatxyz.openlink.test.SYNTHETIC_REPLY"
    }
}
