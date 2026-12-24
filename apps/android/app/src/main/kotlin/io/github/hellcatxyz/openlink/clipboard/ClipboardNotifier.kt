package io.github.hellcatxyz.openlink.clipboard

import android.Manifest
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import io.github.hellcatxyz.openlink.MainActivity
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.R

/**
 * The notification shown when text arrives from the PC. It never contains the text: it says how
 * many characters arrived and offers Copy. Not shown on the lock screen in full.
 */
class ClipboardNotifier(private val context: Context) {
    private val manager = context.getSystemService(NotificationManager::class.java)

    private fun ensureChannel() {
        manager?.createNotificationChannel(
            NotificationChannel(CHANNEL, "Text from your PC", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "Text your PC sent, waiting for you to copy it. The text itself is not shown."
                setShowBadge(false)
                lockscreenVisibility = android.app.Notification.VISIBILITY_PRIVATE
            },
        )
    }

    fun showReceived(pcName: String, clip: ReceivedClip) {
        if (ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
        ensureChannel()
        val open = PendingIntent.getActivity(
            context,
            REQUEST_OPEN,
            Intent(context, MainActivity::class.java).setAction(MainActivity.ACTION_OPEN_CLIPBOARD).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val copy = PendingIntent.getBroadcast(
            context,
            REQUEST_COPY,
            Intent(context, CopyReceiver::class.java).setAction(CopyReceiver.ACTION_COPY),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val chars = clip.text.codePointCount(0, clip.text.length)
        val body = "$chars characters" + if (clip.sensitive) ", marked sensitive" else ""
        val public = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("Text from your PC")
            .build()
        val notification = NotificationCompat.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("Text from $pcName")
            .setContentText(body)
            .setContentIntent(open)
            .addAction(0, "Copy", copy)
            .setAutoCancel(true)
            .setOnlyAlertOnce(true)
            .setCategory(NotificationCompat.CATEGORY_STATUS)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(public)
            .setTimeoutAfter(if (clip.sensitive) ClipboardShare.SENSITIVE_TTL_MS else ClipboardShare.TTL_MS)
            .build()
        try {
            manager?.notify(ID, notification)
        } catch (e: SecurityException) {
            // Notifications were turned off; the Clipboard screen still shows the text.
        }
    }

    fun cancel() {
        manager?.cancel(ID)
    }

    private companion object {
        const val CHANNEL = "clipboard"
        const val ID = 2
        const val REQUEST_OPEN = 10
        const val REQUEST_COPY = 11
    }
}

/** Handles the notification's Copy action: an explicit user action, so writing is appropriate. */
class CopyReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION_COPY) return
        val app = context.applicationContext as? OpenLinkApplication ?: return
        val pending = goAsync()
        app.clipboard.copyInBackground { pending.finish() }
    }

    companion object {
        const val ACTION_COPY = "io.github.hellcatxyz.openlink.action.COPY_RECEIVED"
    }
}
