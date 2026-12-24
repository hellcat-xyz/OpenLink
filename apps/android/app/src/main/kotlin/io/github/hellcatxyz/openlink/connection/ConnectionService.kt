package io.github.hellcatxyz.openlink.connection

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Intent
import android.content.pm.ServiceInfo
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.lifecycle.LifecycleService
import androidx.lifecycle.lifecycleScope
import io.github.hellcatxyz.openlink.MainActivity
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.R
import kotlinx.coroutines.launch

/**
 * `connectedDevice` foreground service that keeps the PC connection alive in the background,
 * with a notification that states the real connection state. It holds no wake lock; the
 * session's own timers and sockets do the work (spike S3).
 */
class ConnectionService : LifecycleService() {
    override fun onCreate() {
        super.onCreate()
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, "Connection status", NotificationManager.IMPORTANCE_LOW).apply {
                description = "Shows whether OpenLink is connected to your PC."
                setShowBadge(false)
            },
        )
        val app = application as OpenLinkApplication
        ServiceCompat.startForeground(this, ID, build(app.connections.link.value), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        lifecycleScope.launch {
            app.connections.link.collect { manager.notify(ID, build(it)) }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        super.onStartCommand(intent, flags, startId)
        return START_STICKY
    }

    private fun build(state: LinkState): Notification {
        val text = when (state) {
            is LinkState.Connected -> "Connected to ${state.pc.name}"
            is LinkState.Connecting, is LinkState.Discovering -> "Connecting to your PC"
            is LinkState.Reconnecting -> "Waiting for ${state.pc.name}: ${state.problem.message.lowercase()}"
            is LinkState.PermissionRequired -> "Local network access is needed to connect"
            is LinkState.Paused -> "Disconnected from ${state.pc.name}"
            is LinkState.Refused -> "${state.pc.name} no longer accepts this phone"
            LinkState.NotPaired -> "Not paired with a PC"
            is LinkState.IdentityUnavailable -> "OpenLink cannot connect"
        }
        val open = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("OpenLink")
            .setContentText(text)
            .setContentIntent(open)
            .setOngoing(true)
            .setSilent(true)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
    }

    private companion object {
        const val CHANNEL = "connection"
        const val ID = 1
    }
}
