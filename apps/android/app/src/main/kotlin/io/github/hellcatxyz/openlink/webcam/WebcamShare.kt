package io.github.hellcatxyz.openlink.webcam

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import io.github.hellcatxyz.openlink.MainActivity
import io.github.hellcatxyz.openlink.R
import io.github.hellcatxyz.openlink.core.protocol.WebcamMessage
import io.github.hellcatxyz.openlink.core.session.ClientSession
import io.github.hellcatxyz.openlink.core.session.SessionState
import io.github.hellcatxyz.openlink.screen.ScreenConnector
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

sealed interface WebcamUi {
    data object Idle : WebcamUi
    data class Requested(val stream: String, val name: String, val front: Boolean, val mode: Int?) : WebcamUi
    data object Starting : WebcamUi
    data object Active : WebcamUi
    data object Ended : WebcamUi
}

/** Camera requests are bound to one control session and require fresh visible approval. */
class WebcamShare(private val context: Context) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val mutable = MutableStateFlow<WebcamUi>(WebcamUi.Idle)
    val state: StateFlow<WebcamUi> = mutable
    private val notifications = context.getSystemService(NotificationManager::class.java)
    private var session: ClientSession? = null
    private var name = ""
    private var connector: ScreenConnector? = null
    private var permission: () -> Boolean = { false }
    private var effective = false
    private var modeMask: Int? = null
    private var controlMask: Int? = null
    private var requestId: String? = null
    private var pending: WebcamMessage.Start? = null
    private var consented = false
    private var serviceReady = false
    private var capture: WebcamCapture? = null
    private var timeout: Job? = null
    private var stopService: (() -> Unit)? = null

    @Synchronized internal fun modes(enabled: Boolean): Int? {
        if (!enabled) { modeMask = null; return null }
        return modeMask ?: listOf(false, true).fold(0) { mask, front ->
            runCatching { cameraModes(context, front) }.getOrDefault(emptyList()).fold(mask) { m, mode ->
                m or (1 shl (mode.index + if (front) 9 else 0))
            }
        }.also { modeMask = it }
    }

    @Synchronized internal fun controls(enabled: Boolean): Int? {
        if (!enabled) { controlMask = null; return null }
        return controlMask ?: listOf(false, true).fold(0) { mask, front ->
            val supported = runCatching { cameraControls(context, front) }.getOrDefault(0)
            mask or (supported shl if (front) 3 else 0)
        }.also { controlMask = it }
    }

    @Synchronized internal fun attach(s: ClientSession, pcName: String, connect: ScreenConnector, authorized: () -> Boolean) {
        end(false)
        modeMask = null
        controlMask = null
        session = s; name = pcName; connector = connect; permission = authorized; effective = false
    }

    @Synchronized fun detach(s: ClientSession) {
        if (session !== s) return
        end(false); session = null; connector = null; permission = { false }; effective = false
    }

    @Synchronized fun update(allowed: Boolean) {
        effective = allowed
        if (!authorized()) end(true)
    }

    private fun authorized(): Boolean = effective && permission() &&
        session?.state?.value is SessionState.Established && session?.peerUnpaired?.value == false

    private fun cameraPermission(): Boolean =
        ContextCompat.checkSelfPermission(context, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED

    @Synchronized private fun live(stream: String): Boolean =
        requestId == stream && consented && serviceReady && authorized() && cameraPermission()

    private fun send(m: WebcamMessage) {
        val s = session ?: return
        val id = requestId
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            if (m is WebcamMessage.Approved) s.send(m) { synchronized(this@WebcamShare) {
                session === s && id != null && live(id)
            } } else s.send(m)
        }
    }

    @Synchronized fun onMessage(m: WebcamMessage) {
        when (m) {
            is WebcamMessage.Start -> {
                val selected = m.mode
                val mask = if (selected != null && authorized()) modes(true) else null
                if (!authorized() || pending != null || (selected != null && (mask == null || mask and (1 shl (selected + if (m.front) 9 else 0)) == 0))) {
                    send(WebcamMessage.Stop(m.stream)); return
                }
                val id = java.util.UUID.randomUUID().toString()
                requestId = id
                pending = m
                mutable.value = WebcamUi.Requested(id, name, m.front, m.mode)
                notifyRequest(id)
                timeout = scope.launch {
                    delay(55_000)
                    synchronized(this@WebcamShare) { if (requestId == id && capture == null) end(true) }
                }
            }
            is WebcamMessage.Approved -> {
                val request = pending?.takeIf { it.stream == m.stream } ?: return
                val connect = connector ?: return end(true)
                val id = requestId ?: return
                if (!live(id) || capture != null) return
                val c = WebcamCapture(context, request.stream, request.token, request.front, request.mode, { live(id) }) { ended ->
                    synchronized(this@WebcamShare) { if (capture === ended) end(true) }
                }
                capture = c
                timeout?.cancel()
                mutable.value = WebcamUi.Active
                scope.launch {
                    try {
                        val socket = connect(c::connecting)
                        if (live(id)) c.start(socket)
                        else { socket.close(); c.stop() }
                    } catch (_: Exception) {
                        synchronized(this@WebcamShare) { if (capture === c) end(true) }
                    }
                }
            }
            is WebcamMessage.Adjust -> {
                val request = pending
                if (request?.stream == m.stream && requestId?.let(::live) == true) {
                    val mask = controls(true) ?: 0
                    if (mask and (1 shl (m.control + if (request.front) 3 else 0)) != 0) {
                        capture?.adjust(m.control, m.value)
                    }
                }
            }
            is WebcamMessage.Keyframe -> if (pending?.stream == m.stream && requestId?.let(::live) == true) capture?.requestKeyframe()
            is WebcamMessage.Stop -> if (pending?.stream == m.stream) end(false)
        }
    }

    /** Called only from the visible app screen after the user presses Allow. */
    @Synchronized fun consent(stream: String) {
        if (requestId != stream || consented || !authorized() || !cameraPermission()) return
        consented = true
        mutable.value = WebcamUi.Starting
        notifications.cancel(REQUEST_NOTIFICATION)
        try {
            ContextCompat.startForegroundService(context, Intent(context, WebcamService::class.java)
                .putExtra("stream", stream))
        } catch (_: RuntimeException) { end(true) }
    }

    @Synchronized internal fun begin(stream: String, stop: () -> Unit): Boolean {
        if (requestId != stream || !consented || serviceReady || !authorized() || !cameraPermission()) return false
        serviceReady = true
        stopService = stop
        send(WebcamMessage.Approved(requireNotNull(pending).stream))
        return true
    }

    @Synchronized fun stop(stream: String? = null) {
        if (stream == null || requestId == stream) end(true)
    }

    private fun end(tell: Boolean) {
        val request = pending ?: return
        requestId = null
        pending = null; consented = false; serviceReady = false
        timeout?.cancel(); timeout = null
        notifications.cancel(REQUEST_NOTIFICATION)
        val c = capture; capture = null; c?.stop()
        val stop = stopService; stopService = null; stop?.invoke()
        mutable.value = WebcamUi.Ended
        if (tell) send(WebcamMessage.Stop(request.stream))
    }

    private fun notifyRequest(stream: String) {
        notifications.createNotificationChannel(NotificationChannel("webcam_request", "Webcam requests", NotificationManager.IMPORTANCE_HIGH))
        val open = PendingIntent.getActivity(context, 82, Intent(context, MainActivity::class.java)
            .setAction(MainActivity.ACTION_OPEN_WEBCAM).setIdentifier(stream), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        runCatching {
            notifications.notify(REQUEST_NOTIFICATION, NotificationCompat.Builder(context, "webcam_request")
                .setSmallIcon(R.drawable.ic_notification).setContentTitle("Camera request from $name")
                .setContentText("Open OpenLink to approve or decline. Camera is off.")
                .setContentIntent(open).setAutoCancel(true).setTimeoutAfter(55_000).build())
        }
    }

    private companion object { const val REQUEST_NOTIFICATION = 8 }
}
