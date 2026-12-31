package io.github.hellcatxyz.openlink.notifications

import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import io.github.hellcatxyz.openlink.OpenLinkApplication

/**
 * Android's supported notification listener (granted by the user in Settings › Notification
 * access). It forwards callbacks to notification mirroring and media artwork, which apply their
 * own sharing permissions. Android binds and unbinds it on its own.
 */
class OpenLinkNotificationListener : NotificationListenerService() {
    private val app get() = application as? OpenLinkApplication
    private val hub get() = app?.notifications

    override fun onListenerConnected() {
        hub?.attach(this)
    }

    override fun onListenerDisconnected() {
        hub?.detach(this)
    }

    override fun onNotificationPosted(sbn: StatusBarNotification?, rankingMap: RankingMap?) {
        if (sbn == null) return
        val ranking = rankingMap?.let { map -> Ranking().takeIf { map.getRanking(sbn.key, it) } }
        hub?.posted(sbn, NotificationRank.from(ranking))
        app?.media?.notificationChanged(sbn)
    }

    override fun onNotificationRemoved(sbn: StatusBarNotification?, rankingMap: RankingMap?, reason: Int) {
        if (sbn == null) return
        hub?.removed(sbn)
        app?.media?.notificationChanged(sbn)
    }

    override fun onDestroy() {
        hub?.detach(this)
        super.onDestroy()
    }
}
