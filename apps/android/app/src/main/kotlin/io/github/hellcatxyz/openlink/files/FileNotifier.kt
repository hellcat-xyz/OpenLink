package io.github.hellcatxyz.openlink.files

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
 * Notifications for file transfers: an incoming offer with Accept and Decline, one progress
 * notification while transfers run (at most once a second), and a completion notice. File names
 * are shown only in the private version.
 */
class FileNotifier(private val context: Context) {
    private val manager = context.getSystemService(NotificationManager::class.java)
    private var lastProgress = 0L
    private var progressShown = false

    private fun allowed() = ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    private fun channels() {
        manager?.createNotificationChannel(
            NotificationChannel(OFFERS, "Files from your PC", NotificationManager.IMPORTANCE_HIGH).apply {
                description = "Your PC wants to send files. Nothing is saved until you accept."
                lockscreenVisibility = android.app.Notification.VISIBILITY_PRIVATE
            },
        )
        manager?.createNotificationChannel(
            NotificationChannel(PROGRESS, "File transfer progress", NotificationManager.IMPORTANCE_LOW).apply {
                description = "Progress of files being sent or received."
                setShowBadge(false)
            },
        )
    }

    private fun openFiles(request: Int) = PendingIntent.getActivity(
        context,
        request,
        Intent(context, MainActivity::class.java).setAction(MainActivity.ACTION_OPEN_FILES).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    private fun action(id: String, action: String, request: Int) = PendingIntent.getBroadcast(
        context,
        request,
        Intent(context, FileActionReceiver::class.java).setAction(action).putExtra(FileActionReceiver.EXTRA_ID, id),
        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

    private fun notify(id: Int, n: android.app.Notification) {
        try {
            manager?.notify(id, n)
        } catch (e: SecurityException) {
            // Notifications are off; the Files screen still shows everything.
        }
    }

    fun offer(t: TransferUi, pcName: String) {
        if (!allowed()) return
        channels()
        val summary = "${t.files.size} ${if (t.files.size == 1) "file" else "files"}, ${formatBytes(t.total)}"
        val public = NotificationCompat.Builder(context, OFFERS).setSmallIcon(R.drawable.ic_notification).setContentTitle("Files from your PC").build()
        val n = NotificationCompat.Builder(context, OFFERS)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("$pcName wants to send $summary")
            .setContentText(t.files.joinToString(", ") { it.name }.take(200))
            .setContentIntent(openFiles(30))
            .addAction(0, "Accept", action(t.id, FileActionReceiver.ACTION_ACCEPT, offerId(t.id) + 1))
            .addAction(0, "Decline", action(t.id, FileActionReceiver.ACTION_DECLINE, offerId(t.id) + 2))
            .setAutoCancel(true)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .setPublicVersion(public)
            .setTimeoutAfter(FileTransfers.DECISION_TIMEOUT_MS)
            .build()
        notify(offerId(t.id), n)
    }

    fun cancelOffer(id: String) {
        manager?.cancel(offerId(id))
    }

    /** One progress notification for everything running; throttled to once a second. */
    fun update(list: List<TransferUi>, pcName: String) {
        val running = list.filter { it.phase == Phase.RUNNING || it.phase == Phase.CONNECTING }
        if (running.isEmpty()) {
            if (progressShown) manager?.cancel(PROGRESS_ID)
            progressShown = false
            return
        }
        val now = System.currentTimeMillis()
        if (progressShown && now - lastProgress < 1_000) return
        if (!allowed()) return
        channels()
        lastProgress = now
        val total = running.sumOf { it.total }.coerceAtLeast(1)
        val done = running.sumOf { it.bytes }
        val speed = running.sumOf { it.speedBps }
        val sending = running.any { it.direction == Direction.TO_PC }
        val receiving = running.any { it.direction == Direction.FROM_PC }
        val title = when {
            sending && receiving -> "Transferring files with $pcName"
            sending -> "Sending files to $pcName"
            else -> "Receiving files from $pcName"
        }
        val percent = (done * 100 / total).toInt()
        val n = NotificationCompat.Builder(context, PROGRESS)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(title)
            .setContentText("${formatBytes(done)} of ${formatBytes(total)}" + if (speed > 0) " · ${formatBytes(speed)}/s" else "")
            .setProgress(100, percent, done == 0L)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setSilent(true)
            .setContentIntent(openFiles(31))
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .build()
        notify(PROGRESS_ID, n)
        progressShown = true
    }

    fun completed(t: TransferUi, pcName: String) {
        if (!allowed() || t.direction != Direction.FROM_PC) return
        channels()
        val n = NotificationCompat.Builder(context, PROGRESS)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("Received ${t.files.size} ${if (t.files.size == 1) "file" else "files"} from $pcName")
            .setContentText("Saved to Download/OpenLink, verified")
            .setContentIntent(openFiles(32))
            .setAutoCancel(true)
            .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
            .build()
        notify(offerId(t.id) + 3, n)
    }

    private fun offerId(id: String) = 1000 + (id.hashCode() and 0x3fff) * 4

    private companion object {
        const val OFFERS = "file_offers"
        const val PROGRESS = "file_progress"
        const val PROGRESS_ID = 3
    }
}

/** Accept and Decline on the offer notification: explicit user actions. Not exported. */
class FileActionReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val app = context.applicationContext as? OpenLinkApplication ?: return
        val id = intent.getStringExtra(EXTRA_ID) ?: return
        when (intent.action) {
            ACTION_ACCEPT -> app.files.accept(id)
            ACTION_DECLINE -> app.files.decline(id)
        }
    }

    companion object {
        const val ACTION_ACCEPT = "io.github.hellcatxyz.openlink.action.ACCEPT_FILES"
        const val ACTION_DECLINE = "io.github.hellcatxyz.openlink.action.DECLINE_FILES"
        const val EXTRA_ID = "transfer"
    }
}

fun formatBytes(bytes: Long): String {
    val units = arrayOf("B", "KB", "MB", "GB", "TB")
    var value = bytes.toDouble()
    var unit = 0
    while (value >= 1024 && unit < units.lastIndex) {
        value /= 1024
        unit++
    }
    return if (unit == 0) "$bytes B" else String.format(java.util.Locale.getDefault(), if (value >= 100) "%.0f %s" else "%.1f %s", value, units[unit])
}

fun formatDuration(seconds: Long): String = when {
    seconds < 60 -> "${seconds}s"
    seconds < 3600 -> "${seconds / 60}m ${seconds % 60}s"
    else -> "${seconds / 3600}h ${(seconds % 3600) / 60}m"
}
