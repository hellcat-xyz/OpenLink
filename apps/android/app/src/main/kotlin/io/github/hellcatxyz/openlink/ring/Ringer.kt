package io.github.hellcatxyz.openlink.ring

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaPlayer
import android.media.RingtoneManager
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.R
import io.github.hellcatxyz.openlink.core.protocol.ExtLimits
import io.github.hellcatxyz.openlink.core.protocol.ExtMessage
import io.github.hellcatxyz.openlink.core.protocol.RingPhase
import io.github.hellcatxyz.openlink.core.protocol.RingReason
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** What the phone shows about ringing. */
data class RingStatus(val ringing: Boolean = false, val pcName: String? = null, val endsAtElapsed: Long = 0)

/**
 * Find my phone: plays the user's ringtone for at most 30 seconds when an authorized PC asks.
 * Uses the ringtone stream and audio attributes, so Android's ringer mode, Do Not Disturb and
 * the user's ring volume apply unchanged; nothing here changes volume or sound settings. When
 * Android would keep the phone quiet the request is reported as suppressed, not as ringing.
 * One ring at a time, rate limited, always with a visible notification that has Stop.
 * All state lives on the main thread.
 */
class Ringer(private val context: Context) {
    private val main = Handler(Looper.getMainLooper())
    private val audio = context.getSystemService(AudioManager::class.java)
    private val notifications = context.getSystemService(NotificationManager::class.java)

    private var player: MediaPlayer? = null
    private var focus: AudioFocusRequest? = null
    private var report: ((ExtMessage.RingState) -> Unit)? = null
    private var request = 0L
    private var lastStartElapsed = -RATE_LIMIT_MS
    private val timeout = Runnable { stop(RingReason.TIMEOUT) }

    private val _status = MutableStateFlow(RingStatus())
    val status: StateFlow<RingStatus> = _status.asStateFlow()

    /** A ring request from an authorized PC. [send] reports the actual state back to that PC only. */
    fun ring(request: Long, seconds: Int, pcName: String, send: (ExtMessage.RingState) -> Unit) = main.post {
        val now = SystemClock.elapsedRealtime()
        if (player != null) {
            // Already ringing: no second instance; report the current state.
            send(ExtMessage.RingState(this.request, RingPhase.RINGING, remaining()))
            return@post
        }
        if (now - lastStartElapsed < RATE_LIMIT_MS) {
            send(ExtMessage.RingState(request, RingPhase.FAILED, reason = RingReason.RATE_LIMITED))
            return@post
        }
        lastStartElapsed = now
        val suppressed = suppression()
        if (suppressed != null) {
            send(ExtMessage.RingState(request, RingPhase.SUPPRESSED, reason = suppressed))
            return@post
        }
        val duration = seconds.coerceIn(1, ExtLimits.MAX_RING_SECONDS)
        val attributes = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE)
            .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
            .build()
        val focusRequest = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT).setAudioAttributes(attributes).build()
        if (audio?.requestAudioFocus(focusRequest) != AudioManager.AUDIOFOCUS_REQUEST_GRANTED) {
            send(ExtMessage.RingState(request, RingPhase.SUPPRESSED, reason = RingReason.FOCUS_DENIED))
            return@post
        }
        val uri = RingtoneManager.getActualDefaultRingtoneUri(context, RingtoneManager.TYPE_RINGTONE)
            ?: RingtoneManager.getActualDefaultRingtoneUri(context, RingtoneManager.TYPE_ALARM)
            ?: RingtoneManager.getActualDefaultRingtoneUri(context, RingtoneManager.TYPE_NOTIFICATION)
        val mp = try {
            if (uri == null) error("no ringtone")
            MediaPlayer().apply {
                setAudioAttributes(attributes)
                setDataSource(context, uri)
                isLooping = true
                prepare()
                start()
            }
        } catch (e: Exception) {
            Log.w(TAG, "ringtone unavailable: ${e.javaClass.simpleName}")
            audio?.abandonAudioFocusRequest(focusRequest)
            send(ExtMessage.RingState(request, RingPhase.FAILED, reason = RingReason.UNSUPPORTED))
            return@post
        }
        player = mp
        focus = focusRequest
        report = send
        this.request = request
        _status.value = RingStatus(true, pcName, now + duration * 1000L)
        main.postDelayed(timeout, duration * 1000L)
        showNotification(pcName)
        send(ExtMessage.RingState(request, RingPhase.RINGING, duration))
    }

    /** Why Android would keep the phone silent, or null if the ringtone stream is audible. */
    private fun suppression(): RingReason? {
        val a = audio ?: return RingReason.UNSUPPORTED
        if (a.ringerMode != AudioManager.RINGER_MODE_NORMAL) return RingReason.SILENT_MODE
        val filter = notifications?.currentInterruptionFilter ?: NotificationManager.INTERRUPTION_FILTER_ALL
        if (filter != NotificationManager.INTERRUPTION_FILTER_ALL && filter != NotificationManager.INTERRUPTION_FILTER_UNKNOWN) {
            return RingReason.DO_NOT_DISTURB
        }
        if (a.getStreamVolume(AudioManager.STREAM_RING) == 0) return RingReason.VOLUME_ZERO
        return null
    }

    private fun remaining(): Int =
        ((_status.value.endsAtElapsed - SystemClock.elapsedRealtime()) / 1000).toInt().coerceIn(0, ExtLimits.MAX_RING_SECONDS)

    /** Stops ringing, releases audio and reports why. Safe to call at any time, from any thread. */
    fun stop(reason: RingReason) {
        if (Looper.myLooper() != Looper.getMainLooper()) {
            main.post { stop(reason) }
            return
        }
        val mp = player ?: return
        player = null
        main.removeCallbacks(timeout)
        try {
            mp.stop()
        } catch (e: IllegalStateException) {
            // Already stopped.
        }
        mp.release()
        focus?.let { audio?.abandonAudioFocusRequest(it) }
        focus = null
        notifications?.cancel(NOTIFICATION_ID)
        _status.value = RingStatus()
        report?.invoke(ExtMessage.RingState(request, RingPhase.IDLE, reason = reason))
        report = null
    }

    private fun showNotification(pcName: String) {
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
        notifications?.createNotificationChannel(
            NotificationChannel(CHANNEL, "Find my phone", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "Shown while a paired PC rings this phone."
                setSound(null, null)
                setShowBadge(false)
            },
        )
        val stop = PendingIntent.getBroadcast(
            context,
            REQUEST_STOP,
            Intent(context, RingStopReceiver::class.java).setAction(RingStopReceiver.ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val n = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("Ringing")
            .setContentText("Requested by $pcName")
            .addAction(0, "Stop ringing", stop)
            .setContentIntent(stop)
            .setDeleteIntent(stop)
            .setOngoing(true)
            .setCategory(NotificationCompat.CATEGORY_ALARM)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .build()
        try {
            notifications?.notify(NOTIFICATION_ID, n)
        } catch (e: SecurityException) {
            // Notifications are off; the app screen still offers Stop.
        }
    }

    private companion object {
        const val TAG = "OpenLinkRing"
        const val CHANNEL = "ring"
        const val NOTIFICATION_ID = 4
        const val REQUEST_STOP = 40
        const val RATE_LIMIT_MS = 2_000L
    }
}

/** The notification's Stop ringing action. Not exported. */
class RingStopReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION_STOP) return
        (context.applicationContext as? OpenLinkApplication)?.ringer?.stop(RingReason.STOPPED_LOCAL)
    }

    companion object {
        const val ACTION_STOP = "io.github.hellcatxyz.openlink.action.STOP_RINGING"
    }
}
