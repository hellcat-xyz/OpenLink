package io.github.hellcatxyz.openlink.notifications

import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import io.github.hellcatxyz.openlink.OpenLinkApplication

/**
 * Android's supported notification listener (granted by the user in Settings › Notification
 * access). It only forwards callbacks to the [NotificationHub]; the hub decides what, if anything,
 * is shared. Android binds and unbinds it on its own; nothing here starts activities or services.
 */
class OpenLinkNotificationListener : NotificationListenerService() {
    private val hub: NotificationHub? get() = (application as? OpenLinkApplication)?.notifications

    override fun onListenerConnected() {
        hub?.attach(this)
    }

    override fun onListenerDisconnected() {
        hub?.detach(this)
    }

    override fun onNotificationPosted(sbn: StatusBarNotification?, rankingMap: RankingMap?) {
        if (sbn == null) return
        val ranking = rankingMap?.let { map -> Ranking().takeIf { map.getRanking(sbn.key, it) } }
        hub?.posted(sbn, ranking)
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification?, rankingMap: RankingMap?, reason: Int) {
        if (sbn != null) hub?.removed(sbn)
    }

    override fun onDestroy() {
        hub?.detach(this)
        super.onDestroy()
    }
}
