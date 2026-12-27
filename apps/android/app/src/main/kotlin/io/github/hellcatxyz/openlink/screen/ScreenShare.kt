package io.github.hellcatxyz.openlink.screen

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.projection.MediaProjection
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.R
import io.github.hellcatxyz.openlink.core.features.PhoneEffective
import io.github.hellcatxyz.openlink.core.protocol.ScreenMessage
import io.github.hellcatxyz.openlink.core.protocol.ScreenPhase
import io.github.hellcatxyz.openlink.core.protocol.ScreenQuality
import io.github.hellcatxyz.openlink.core.protocol.ScreenReason
import io.github.hellcatxyz.openlink.core.session.ClientSession
import java.net.Socket
import javax.net.ssl.SSLSocket
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

internal typealias ScreenConnector = suspend ((Socket) -> Unit) -> SSLSocket

/** What the Screen sharing screen shows. */
sealed interface ScreenUi {
    data object Idle : ScreenUi
    data class Requested(val pcName: String) : ScreenUi
    data object Starting : ScreenUi
    data class Streaming(val width: Int, val height: Int, val fps: Int, val bitrate: Int, val encoder: String, val hardware: Boolean) : ScreenUi
    data class Ended(val reason: ScreenReason) : ScreenUi
}

/**
 * Screen sharing for the connected PC (specification §11.11). A `screen_start` from the PC never
 * starts capture by itself: it needs this PC's per-device permission and then Android's own
 * MediaProjection consent, every time. Capture runs in [ScreenCaptureService] (foreground
 * service of type mediaProjection with a Stop action) and ends on stop from either side,
 * revocation, disconnect, Android ending the projection, or any failure.
 */
class ScreenShare(private val context: Context) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val manager = context.getSystemService(NotificationManager::class.java)
    private val _state = MutableStateFlow<ScreenUi>(ScreenUi.Idle)
    val state: StateFlow<ScreenUi> = _state

    private class Pending(val stream: String, val token: String, val quality: ScreenQuality) {
        var consented = false
    }

    private var session: ClientSession? = null
    private var pcName: String = "your PC"
    private var connector: ScreenConnector? = null
    private var allowed = false
    private var pending: Pending? = null
    private var pendingTimeout: Job? = null
    private var capture: ScreenCapture? = null

    @Synchronized
    internal fun attach(active: ClientSession, name: String, connect: ScreenConnector) {
        end(ScreenReason.DISCONNECTED, tell = false)
        allowed = false
        session = active; pcName = name; connector = connect
    }

    @Synchronized
    fun detach(active: ClientSession) {
        if (session !== active) return
        end(ScreenReason.DISCONNECTED, tell = false)
        session = null; connector = null; allowed = false
    }

    /** Effective access changed for the session. */
    @Synchronized
    fun update(effective: PhoneEffective) {
        allowed = effective.screen
        if (!allowed) end(ScreenReason.REVOKED, tell = true)
    }

    private fun send(message: ScreenMessage) {
        val s = session ?: return
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            runCatching {
                if (message is ScreenMessage.Status) {
                    s.send(message) { synchronized(this@ScreenShare) { session === s && pending?.stream == message.stream } }
                } else {
                    s.send(message)
                }
            }
        }
    }

    @Synchronized
    fun onMessage(m: ScreenMessage) {
        when (m) {
            is ScreenMessage.Start -> {
                if (!allowed) {
                    send(ScreenMessage.Stop(m.stream, ScreenReason.REVOKED)); return
                }
                // One stream at a time: a new request replaces the old one.
                end(ScreenReason.STOPPED_REMOTE, tell = true)
                pending = Pending(m.stream, m.token, m.quality)
                _state.value = ScreenUi.Requested(pcName)
                send(ScreenMessage.Status(m.stream, ScreenPhase.WAITING))
                showRequest(pcName, m.stream)
                pendingTimeout = scope.launch {
                    delay(CONSENT_TIMEOUT_MS)
                    synchronized(this@ScreenShare) { if (pending?.stream == m.stream && capture == null) end(ScreenReason.TIMEOUT, tell = true) }
                }
            }
            is ScreenMessage.Control -> capture?.takeIf { it.stream == m.stream }?.control(m.keyframe, m.quality)
            is ScreenMessage.Stop -> if (pending?.stream == m.stream || capture?.stream == m.stream) end(m.reason, tell = false)
            is ScreenMessage.Status -> Unit
        }
    }

    /** The request Android's consent dialog is about to be shown for, or null if nothing is pending. */
    @Synchronized
    fun pendingStream(): String? = pending?.takeIf { !it.consented && allowed }?.stream

    /**
     * The user declined (in Android's dialog or the notification). [stream] is the request the
     * dialog was shown for; a late answer of an older dialog never affects a newer request.
     */
    @Synchronized
    fun declined(stream: String) {
        if (pending?.stream == stream && capture == null) end(ScreenReason.DENIED, tell = true)
    }

    /** Consent granted: start the foreground service that obtains the projection. */
    @Synchronized
    fun consented(stream: String, resultCode: Int, data: Intent) {
        val p = pending?.takeIf { it.stream == stream } ?: return
        if (!allowed || p.consented) return
        p.consented = true
        cancelRequest()
        _state.value = ScreenUi.Starting
        send(ScreenMessage.Status(p.stream, ScreenPhase.STARTING))
        try {
            ContextCompat.startForegroundService(
                context,
                Intent(context, ScreenCaptureService::class.java)
                    .setAction(ScreenCaptureService.ACTION_START)
                    .putExtra(ScreenCaptureService.EXTRA_STREAM, stream)
                    .putExtra(ScreenCaptureService.EXTRA_RESULT_CODE, resultCode)
                    .putExtra(ScreenCaptureService.EXTRA_DATA, data),
            )
        } catch (e: IllegalStateException) {
            declined(stream)
        } catch (e: SecurityException) {
            declined(stream)
        }
    }

    @Synchronized
    fun canBegin(stream: String): Boolean =
        pending?.let { it.stream == stream && it.consented && allowed && capture == null } == true

    /** Called by the service once it is in the foreground and holds [projection]. */
    @Synchronized
    fun begin(stream: String, projection: MediaProjection, stopService: () -> Unit): Boolean {
        val p = pending?.takeIf { it.stream == stream && it.consented }
        val connect = connector
        if (p == null || connect == null || !allowed || capture != null) {
            runCatching { projection.stop() }
            return false
        }
        pendingTimeout?.cancel()
        val c = ScreenCapture(context, projection, p.stream, p.quality, ::onStatus) { ended, reason ->
            onCaptureEnded(ended, reason)
            stopService()
        }
        capture = c
        scope.launch {
            val socket = try {
                connect(c::connecting)
            } catch (e: Exception) {
                Log.i(TAG, "screen connection failed: ${e.javaClass.simpleName}")
                c.stop(ScreenReason.NETWORK)
                return@launch
            }
            c.start(socket, p.token)
        }
        return true
    }

    private fun onStatus(s: ScreenMessage.Status) {
        synchronized(this) {
            if (capture?.stream != s.stream) return
            _state.value = ScreenUi.Streaming(s.width ?: 0, s.height ?: 0, s.fps ?: 0, s.bitrate ?: 0, s.encoder ?: "", s.hardware == true)
            send(s)
        }
    }

    /** The pipeline stopped (any reason). Tells the PC unless the PC asked for it. */
    @Synchronized
    private fun onCaptureEnded(c: ScreenCapture, reason: ScreenReason) {
        if (capture === c) end(reason, tell = true)
    }

    /** The user tapped Stop (app screen or notification). */
    fun stopLocal(stream: String? = null) = synchronized(this) {
        if (stream == null || capture?.stream == stream) end(ScreenReason.STOPPED_LOCAL, tell = true)
    }

    /** The service was destroyed (by Android or after stopping). */
    fun serviceGone(stream: String) = synchronized(this) {
        if (capture?.stream == stream) end(ScreenReason.ENDED_BY_SYSTEM, tell = true)
    }

    private fun end(reason: ScreenReason, tell: Boolean) {
        pendingTimeout?.cancel()
        cancelRequest()
        val p = pending ?: return
        val c = capture
        pending = null
        capture = null
        c?.stop(reason)
        _state.value = ScreenUi.Ended(reason)
        if (tell) send(ScreenMessage.Stop(p.stream, reason))
    }

    private fun showRequest(pcName: String, stream: String) {
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
        manager?.createNotificationChannel(
            NotificationChannel(CHANNEL, "Screen sharing requests", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "Your PC asks to view this screen. Nothing is shared until you start it."
                setShowBadge(false)
            },
        )
        val start = PendingIntent.getActivity(
            context, REQUEST_START,
            Intent(context, ScreenConsentActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                .setIdentifier(stream).putExtra(ScreenCaptureService.EXTRA_STREAM, stream),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val decline = PendingIntent.getBroadcast(
            context, REQUEST_DECLINE,
            Intent(context, ScreenActionReceiver::class.java).setAction(ScreenActionReceiver.ACTION_DECLINE)
                .setIdentifier(stream).putExtra(ScreenCaptureService.EXTRA_STREAM, stream),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val n = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("$pcName wants to view your screen")
            .setContentText("Tap Start to choose what to share.")
            .setContentIntent(start)
            .addAction(0, "Start", start)
            .addAction(0, "Decline", decline)
            .setDeleteIntent(decline)
            .setAutoCancel(true)
            .setTimeoutAfter(CONSENT_TIMEOUT_MS)
            .setCategory(NotificationCompat.CATEGORY_CALL)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .build()
        try {
            manager?.notify(REQUEST_NOTIFICATION, n)
        } catch (e: SecurityException) {
            // Notifications are off; the Screen sharing screen still offers Start.
        }
    }

    private fun cancelRequest() {
        manager?.cancel(REQUEST_NOTIFICATION)
    }

    companion object {
        private const val TAG = "OpenLinkScreen"
        private const val CHANNEL = "screen_request"
        private const val REQUEST_NOTIFICATION = 6
        private const val REQUEST_START = 60
        private const val REQUEST_DECLINE = 61
        const val CONSENT_TIMEOUT_MS = 55_000L
    }
}

/** Decline action of the request notification, and Stop of the sharing notification. Not exported. */
class ScreenActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val share = (context.applicationContext as OpenLinkApplication).screen
        val stream = intent.getStringExtra(ScreenCaptureService.EXTRA_STREAM) ?: return
        when (intent.action) {
            ACTION_DECLINE -> share.declined(stream)
            ACTION_STOP -> share.stopLocal(stream)
        }
    }

    companion object {
        const val ACTION_DECLINE = "io.github.hellcatxyz.openlink.screen.DECLINE"
        const val ACTION_STOP = "io.github.hellcatxyz.openlink.screen.STOP"
    }
}
