package io.github.hellcatxyz.openlink.screen

import android.app.Activity
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.media.projection.MediaProjectionManager
import android.os.Bundle
import android.os.IBinder
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.IntentCompat
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.R

/**
 * Foreground service of type mediaProjection, running only while a stream exists. It enters the
 * foreground before obtaining the projection (required since Android 14) and shows a
 * notification with Stop for as long as the screen is shared.
 */
class ScreenCaptureService : Service() {
    private val share get() = (application as OpenLinkApplication).screen
    private var activeStream: String? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val code = intent?.getIntExtra(EXTRA_RESULT_CODE, Activity.RESULT_CANCELED) ?: Activity.RESULT_CANCELED
        val data = intent?.let { IntentCompat.getParcelableExtra(it, EXTRA_DATA, Intent::class.java) }
        val stream = intent?.getStringExtra(EXTRA_STREAM)
        if (intent?.action != ACTION_START || code != Activity.RESULT_OK || data == null ||
            stream == null || !share.canBegin(stream)
        ) {
            if (activeStream == null) stopSelfResult(startId)
            return START_NOT_STICKY
        }
        try {
            ServiceCompat.startForeground(this, NOTIFICATION_ID, notification(stream), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
        } catch (e: RuntimeException) {
            // Not allowed to start (e.g. consent no longer valid).
            share.declined(stream)
            stopSelfResult(startId)
            return START_NOT_STICKY
        }
        val projection = try {
            getSystemService(MediaProjectionManager::class.java).getMediaProjection(code, data)
        } catch (e: RuntimeException) {
            null
        }
        if (projection == null || !share.begin(stream, projection) { stopSelfResult(startId) }) {
            share.declined(stream)
            stopSelfResult(startId)
        } else {
            activeStream = stream
        }
        // Never restarted by Android: a new stream always needs new consent.
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        activeStream?.let(share::serviceGone)
        super.onDestroy()
    }

    private fun notification(stream: String): android.app.Notification {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, "Screen sharing", NotificationManager.IMPORTANCE_LOW).apply {
                description = "Shown while your PC views this screen."
                setShowBadge(false)
            },
        )
        val stop = PendingIntent.getBroadcast(
            this, REQUEST_STOP,
            Intent(this, ScreenActionReceiver::class.java).setAction(ScreenActionReceiver.ACTION_STOP)
                .setIdentifier(stream).putExtra(EXTRA_STREAM, stream),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("Sharing your screen")
            .setContentText("Your PC can see everything on this screen.")
            .addAction(0, "Stop", stop)
            .setOngoing(true)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .build()
    }

    companion object {
        const val ACTION_START = "io.github.hellcatxyz.openlink.screen.START"
        const val EXTRA_RESULT_CODE = "result_code"
        const val EXTRA_DATA = "data"
        const val EXTRA_STREAM = "stream"
        private const val CHANNEL = "screen_active"
        private const val NOTIFICATION_ID = 7
        private const val REQUEST_STOP = 70
    }
}

/**
 * Shows Android's screen-capture consent dialog for the pending PC request and finishes at once,
 * so OpenLink does not stay in the foreground while the screen is shared.
 */
class ScreenConsentActivity : ComponentActivity() {
    private val share get() = (application as OpenLinkApplication).screen

    /** The request this dialog answers; a result never applies to a newer request. */
    private var stream: String? = null

    private val consent = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val data = result.data
        val s = stream
        if (s != null && result.resultCode == RESULT_OK && data != null) share.consented(s, result.resultCode, data) else if (s != null) share.declined(s)
        finish()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(KEY_STREAM, stream)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // After recreation the launcher result is still delivered; do not ask twice.
        if (savedInstanceState != null) {
            stream = savedInstanceState.getString(KEY_STREAM)
            return
        }
        val requested = intent.getStringExtra(ScreenCaptureService.EXTRA_STREAM)
        stream = share.pendingStream()?.takeIf { requested == null || requested == it }
        if (stream == null) {
            finish()
            return
        }
        val manager = getSystemService(MediaProjectionManager::class.java)
        consent.launch(manager.createScreenCaptureIntent())
    }


    private companion object {
        const val KEY_STREAM = "stream"
    }
}
