package io.github.hellcatxyz.openlink.media

import android.content.ComponentName
import android.content.Context
import android.graphics.Bitmap
import android.media.MediaMetadata
import android.media.session.MediaController
import android.media.session.MediaSessionManager
import android.media.session.PlaybackState
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import io.github.hellcatxyz.openlink.core.features.sanitizeText
import io.github.hellcatxyz.openlink.core.protocol.ExtLimits
import io.github.hellcatxyz.openlink.core.protocol.ExtMessage
import io.github.hellcatxyz.openlink.core.protocol.FeatureLimits
import io.github.hellcatxyz.openlink.core.protocol.MediaAction
import io.github.hellcatxyz.openlink.core.protocol.MediaResult
import io.github.hellcatxyz.openlink.core.protocol.MediaSessionInfo
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.pngDimensions
import io.github.hellcatxyz.openlink.notifications.NotificationExtractor
import java.io.ByteArrayOutputStream
import java.security.SecureRandom
import java.util.Base64
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

/**
 * Media sessions of this phone, read through MediaSessionManager with the notification
 * listener's authorization. Listeners exist only between [activate] and [deactivate]; nothing is
 * observed, kept or sent otherwise. Updates are event driven (MediaController callbacks) and
 * coalesced; the PC extrapolates progress itself, so nothing is sent just because time passes.
 * The PC only ever sees opaque session ids; package names, tokens, URIs and actions stay here.
 */
class MediaHub(private val context: Context, private val listener: () -> ComponentName) {
    private val main = Handler(Looper.getMainLooper())
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val manager = context.getSystemService(MediaSessionManager::class.java)
    private val random = SecureRandom()

    private class Tracked(val id: String, val controller: MediaController, val callback: MediaController.Callback, val appName: String)

    private var sink: (suspend (Message) -> Unit)? = null
    private val tracked = LinkedHashMap<MediaSession.TokenKey, Tracked>()
    private var rev = 0L
    private var pending: Job? = null
    private val artSent = HashSet<String>()
    private val artCache = object : LinkedHashMap<Int, Pair<String, ByteArray>?>(8, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Int, Pair<String, ByteArray>?>?) = size > 8
    }

    private val _sessions = MutableStateFlow(0)
    /** Active sessions being shared (0 while not sharing). */
    val sessions: StateFlow<Int> = _sessions.asStateFlow()

    private object MediaSession {
        data class TokenKey(val token: android.media.session.MediaSession.Token)
    }

    private val sessionsListener = MediaSessionManager.OnActiveSessionsChangedListener { list -> sync(list.orEmpty()) }

    /** Media sharing is in effect: start observing and send the first state. Main thread. */
    fun activate(sink: suspend (Message) -> Unit) = main.post {
        if (this.sink != null) return@post
        val m = manager ?: return@post
        try {
            m.addOnActiveSessionsChangedListener(sessionsListener, listener(), main)
            this.sink = sink
            sync(m.getActiveSessions(listener()))
        } catch (e: SecurityException) {
            // Notification access is not granted (or was revoked meanwhile).
            Log.w(TAG, "media sessions unavailable")
            this.sink = sink
            schedule()
        }
    }

    /** Sharing stopped: unregister everything and release cached artwork. */
    fun deactivate() = main.post {
        sink = null
        pending?.cancel()
        try {
            manager?.removeOnActiveSessionsChangedListener(sessionsListener)
        } catch (e: RuntimeException) {
            Log.w(TAG, "listener removal failed")
        }
        tracked.values.forEach { it.controller.unregisterCallback(it.callback) }
        tracked.clear()
        artSent.clear()
        artCache.clear()
        _sessions.value = 0
    }

    private fun sync(list: List<MediaController>) {
        if (sink == null) return
        val keep = list.take(ExtLimits.MAX_MEDIA_SESSIONS).associateBy { MediaSession.TokenKey(it.sessionToken) }
        val gone = tracked.keys - keep.keys
        for (key in gone) tracked.remove(key)?.let { it.controller.unregisterCallback(it.callback) }
        for ((key, controller) in keep) {
            if (key in tracked) continue
            val callback = object : MediaController.Callback() {
                override fun onPlaybackStateChanged(state: PlaybackState?) = schedule()
                override fun onMetadataChanged(metadata: MediaMetadata?) = schedule()
                override fun onSessionDestroyed() {
                    tracked.remove(key)?.let { it.controller.unregisterCallback(it.callback) }
                    schedule()
                }
            }
            controller.registerCallback(callback, main)
            tracked[key] = Tracked(newId(), controller, callback, appName(controller.packageName))
        }
        schedule()
    }

    private fun newId(): String = Base64.getUrlEncoder().withoutPadding().encodeToString(ByteArray(12).also(random::nextBytes))

    private fun appName(pkg: String): String = try {
        val info = context.packageManager.getApplicationInfo(pkg, 0)
        sanitizeText(context.packageManager.getApplicationLabel(info), 64)
    } catch (e: Exception) {
        ""
    }

    /** Coalesces bursts of callbacks (metadata and state often change together). */
    private fun schedule() {
        if (sink == null) return
        pending?.cancel()
        pending = scope.launch {
            delay(COALESCE_MS)
            publish()
        }
    }

    private suspend fun publish() {
        val out = sink ?: return
        val sessions = ArrayList<MediaSessionInfo>()
        val art = ArrayList<ExtMessage.MediaArtwork>()
        for (t in tracked.values) {
            val info = try {
                describe(t, art)
            } catch (e: RuntimeException) {
                null
            } ?: continue
            sessions += info
        }
        _sessions.value = sessions.size
        for (a in art) out(a)
        rev = if (rev >= FeatureLimits.MAX_SAFE_INTEGER) 1 else rev + 1
        out(ExtMessage.MediaState(rev, sessions))
    }

    private fun describe(t: Tracked, art: MutableList<ExtMessage.MediaArtwork>): MediaSessionInfo {
        val meta = t.controller.metadata
        val state = t.controller.playbackState
        val actions = state?.actions ?: 0L
        val supported = buildSet {
            if (actions and (PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PLAY_PAUSE) != 0L) add(MediaAction.PLAY)
            if (actions and (PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE) != 0L) add(MediaAction.PAUSE)
            if (actions and PlaybackState.ACTION_SKIP_TO_PREVIOUS != 0L) add(MediaAction.PREVIOUS)
            if (actions and PlaybackState.ACTION_SKIP_TO_NEXT != 0L) add(MediaAction.NEXT)
            if (actions and PlaybackState.ACTION_SEEK_TO != 0L) add(MediaAction.SEEK)
        }
        val playback = when (state?.state) {
            PlaybackState.STATE_PLAYING -> io.github.hellcatxyz.openlink.core.protocol.PlaybackState.PLAYING
            PlaybackState.STATE_PAUSED -> io.github.hellcatxyz.openlink.core.protocol.PlaybackState.PAUSED
            PlaybackState.STATE_BUFFERING, PlaybackState.STATE_CONNECTING -> io.github.hellcatxyz.openlink.core.protocol.PlaybackState.BUFFERING
            PlaybackState.STATE_STOPPED, PlaybackState.STATE_NONE -> io.github.hellcatxyz.openlink.core.protocol.PlaybackState.STOPPED
            else -> io.github.hellcatxyz.openlink.core.protocol.PlaybackState.UNKNOWN
        }
        // Position as of now on the wall clock, so the PC can extrapolate from `updated_ms`.
        val now = System.currentTimeMillis()
        val position = state?.position?.takeIf { it >= 0 }?.let { p ->
            if (playback == io.github.hellcatxyz.openlink.core.protocol.PlaybackState.PLAYING && state.lastPositionUpdateTime > 0) {
                p + ((SystemClock.elapsedRealtime() - state.lastPositionUpdateTime) * state.playbackSpeed).toLong()
            } else {
                p
            }
        }
        val duration = meta?.getLong(MediaMetadata.METADATA_KEY_DURATION)?.takeIf { it > 0 }
        val artwork = artworkFor(meta)
        if (artwork != null && artSent.add(artwork.first)) art += ExtMessage.MediaArtwork(artwork.first, artwork.second)
        val text = { key: String -> sanitizeText(meta?.getString(key), ExtLimits.MAX_MEDIA_TEXT_LEN) }
        return MediaSessionInfo(
            id = t.id,
            appName = t.appName,
            title = text(MediaMetadata.METADATA_KEY_TITLE).ifEmpty { text(MediaMetadata.METADATA_KEY_DISPLAY_TITLE) },
            artist = text(MediaMetadata.METADATA_KEY_ARTIST).ifEmpty { text(MediaMetadata.METADATA_KEY_ALBUM_ARTIST) },
            album = text(MediaMetadata.METADATA_KEY_ALBUM),
            state = playback,
            positionMs = position?.coerceIn(0, duration ?: FeatureLimits.MAX_SAFE_INTEGER),
            durationMs = duration,
            updatedMs = now,
            speedPermille = ((state?.playbackSpeed ?: 1f) * 1000).toInt().coerceIn(0, 8000),
            actions = supported,
            artwork = artwork?.first,
        )
    }

    /** Album art scaled to at most 256 px and 96 KiB as PNG, cached by bitmap identity; id is content-derived. */
    private fun artworkFor(meta: MediaMetadata?): Pair<String, ByteArray>? {
        val bitmap = meta?.getBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART)
            ?: meta?.getBitmap(MediaMetadata.METADATA_KEY_ART)
            ?: meta?.getBitmap(MediaMetadata.METADATA_KEY_DISPLAY_ICON)
            ?: return null
        val cacheKey = System.identityHashCode(bitmap) * 31 + bitmap.generationId
        if (artCache.containsKey(cacheKey)) return artCache[cacheKey]
        val png = listOf(256, 192, 128, 96).firstNotNullOfOrNull { size ->
            val scale = size.toFloat() / maxOf(bitmap.width, bitmap.height)
            val w = (bitmap.width * minOf(1f, scale)).toInt().coerceAtLeast(1)
            val h = (bitmap.height * minOf(1f, scale)).toInt().coerceAtLeast(1)
            val scaled = Bitmap.createScaledBitmap(bitmap, w, h, true)
            val out = ByteArrayOutputStream()
            scaled.compress(Bitmap.CompressFormat.PNG, 100, out)
            if (scaled !== bitmap) scaled.recycle()
            out.toByteArray().takeIf { b ->
                val d = pngDimensions(b)
                b.size <= ExtLimits.MAX_ARTWORK_BYTES && d != null && d.first <= 256 && d.second <= 256
            }
        }
        val result = png?.let { NotificationExtractor.hash(it) to it }
        artCache[cacheKey] = result
        return result
    }

    /** Runs a transport operation the session advertises. */
    suspend fun control(sessionId: String, action: MediaAction, positionMs: Long?): MediaResult =
        kotlinx.coroutines.withContext(Dispatchers.Main.immediate) { controlNow(sessionId, action, positionMs) }

    private fun controlNow(sessionId: String, action: MediaAction, positionMs: Long?): MediaResult {
        val t = tracked.values.firstOrNull { it.id == sessionId } ?: return MediaResult.NOT_FOUND
        val actions = t.controller.playbackState?.actions ?: 0L
        val needed = when (action) {
            MediaAction.PLAY -> PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PLAY_PAUSE
            MediaAction.PAUSE -> PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE
            MediaAction.PREVIOUS -> PlaybackState.ACTION_SKIP_TO_PREVIOUS
            MediaAction.NEXT -> PlaybackState.ACTION_SKIP_TO_NEXT
            MediaAction.SEEK -> PlaybackState.ACTION_SEEK_TO
        }
        if (actions and needed == 0L) return MediaResult.UNSUPPORTED
        return try {
            val c = t.controller.transportControls
            when (action) {
                MediaAction.PLAY -> c.play()
                MediaAction.PAUSE -> c.pause()
                MediaAction.PREVIOUS -> c.skipToPrevious()
                MediaAction.NEXT -> c.skipToNext()
                MediaAction.SEEK -> c.seekTo(positionMs ?: return MediaResult.FAILED)
            }
            MediaResult.OK
        } catch (e: RuntimeException) {
            MediaResult.FAILED
        }
    }

    private companion object {
        const val TAG = "OpenLinkMedia"
        const val COALESCE_MS = 250L
    }
}
