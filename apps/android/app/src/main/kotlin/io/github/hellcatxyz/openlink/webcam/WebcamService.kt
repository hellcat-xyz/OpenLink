package io.github.hellcatxyz.openlink.webcam

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import io.github.hellcatxyz.openlink.MainActivity
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.R

/** Camera foreground service. Never restarted without fresh visible approval. */
class WebcamService : Service() {
    private val share get() = (application as OpenLinkApplication).webcam
    private var stream: String? = null
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val id = intent?.getStringExtra("stream")
        if (intent?.action == "stop") {
            if (id != null) share.stop(id)
            return START_NOT_STICKY
        }
        if (id == null || stream != null) {
            if (stream == null) stopSelfResult(startId)
            return START_NOT_STICKY
        }
        try {
            getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel("webcam_active", "Camera sharing", NotificationManager.IMPORTANCE_LOW))
            val stop = PendingIntent.getService(this, 90, Intent(this, WebcamService::class.java)
                .setAction("stop").setIdentifier(id).putExtra("stream", id), PendingIntent.FLAG_IMMUTABLE)
            val open = PendingIntent.getActivity(this, 91, Intent(this, MainActivity::class.java)
                .setAction(MainActivity.ACTION_OPEN_WEBCAM), PendingIntent.FLAG_IMMUTABLE)
            val notification = NotificationCompat.Builder(this, "webcam_active")
                .setSmallIcon(R.drawable.ic_notification).setContentTitle("OpenLink camera session")
                .setContentText("Your approved PC can receive camera video.")
                .setContentIntent(open).addAction(0, "Stop", stop).setOngoing(true).build()
            ServiceCompat.startForeground(this, 9, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_CAMERA)
            if (!share.begin(id) { stopSelf() }) stopSelfResult(startId) else stream = id
        } catch (_: RuntimeException) {
            share.stop(id)
            stopSelfResult(startId)
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        stream?.let(share::stop)
        super.onDestroy()
    }
}
