package io.github.hellcatxyz.openlink.ui.screens

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.connection.LinkState
import io.github.hellcatxyz.openlink.core.protocol.NotificationAccess
import io.github.hellcatxyz.openlink.permissions.openAppSettings
import io.github.hellcatxyz.openlink.settings.FilterMode
import io.github.hellcatxyz.openlink.ui.components.Banner
import io.github.hellcatxyz.openlink.ui.components.ListRow
import io.github.hellcatxyz.openlink.ui.components.PrimaryButton
import io.github.hellcatxyz.openlink.ui.components.QuietButton
import io.github.hellcatxyz.openlink.ui.components.RowDivider
import io.github.hellcatxyz.openlink.ui.components.ScreenScaffold
import io.github.hellcatxyz.openlink.ui.components.Section
import io.github.hellcatxyz.openlink.ui.components.SectionText
import io.github.hellcatxyz.openlink.ui.components.StatusRow
import io.github.hellcatxyz.openlink.ui.components.SwitchRow
import io.github.hellcatxyz.openlink.ui.components.Tone
import io.github.hellcatxyz.openlink.ui.icons.HugeIcons
import io.github.hellcatxyz.openlink.ui.theme.OpenLinkTheme

/** Opens Android's notification-access page, for OpenLink's listener where supported. */
fun openNotificationAccess(context: Context, app: OpenLinkApplication) {
    val detail = if (Build.VERSION.SDK_INT >= 30) {
        Intent(Settings.ACTION_NOTIFICATION_LISTENER_DETAIL_SETTINGS)
            .putExtra(Settings.EXTRA_NOTIFICATION_LISTENER_COMPONENT_NAME, app.notifications.component().flattenToString())
    } else {
        null
    }
    val list = Intent(Settings.ACTION_NOTIFICATION_LISTENER_SETTINGS)
    for (intent in listOfNotNull(detail, list)) {
        try {
            context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            return
        } catch (e: ActivityNotFoundException) {
            // Some builds lack the detail page; try the list.
        }
    }
    openAppSettings(context)
}

@Composable
fun NotificationsScreen(app: OpenLinkApplication, onBack: () -> Unit) {
    val context = LocalContext.current
    LifecycleResumeEffect(Unit) {
        // The user may have granted or revoked access in Settings.
        app.notifications.refreshAccess()
        onPauseOrDispose {}
    }
    val access by app.notifications.access.collectAsStateWithLifecycle()
    val mirrored by app.notifications.mirrored.collectAsStateWithLifecycle()
    val pcs by app.trust.pcs.collectAsStateWithLifecycle()
    val link by app.connections.link.collectAsStateWithLifecycle()
    val effective by app.connections.effective.collectAsStateWithLifecycle()
    val peer by app.connections.peerFeatures.collectAsStateWithLifecycle()
    val peerSupports by app.connections.peerSupportsFeatures.collectAsStateWithLifecycle()
    val filter by app.preferences.notificationFilter.collectAsStateWithLifecycle()
    val seen by app.preferences.seenApps.collectAsStateWithLifecycle()
    val pc = pcs.firstOrNull()
    val permissions = pc?.permissions

    ScreenScaffold(title = "Notifications", onBack = onBack) {
        Text(
            "Show this phone's notifications on your PC. They go directly to the paired PC, encrypted, and are never uploaded.",
            style = MaterialTheme.typography.bodyMedium,
            color = OpenLinkTheme.colors.textSecondary,
            modifier = Modifier.padding(horizontal = 4.dp),
        )

        if (Build.VERSION.SDK_INT < 31) {
            Banner(
                "Notification mirroring requires Android 12",
                "This Android version cannot expose the lock-screen privacy override through the public ranking API. " +
                    "OpenLink will not mirror notifications, to avoid exposing hidden content. Media controls remain available.",
                Tone.WARNING,
                HugeIcons.Notification,
            )
        }

        Section(title = "Notification access") {
            val (status, tone) = when (access) {
                NotificationAccess.GRANTED -> "Allowed" to Tone.SUCCESS
                NotificationAccess.DISCONNECTED -> "Allowed, but Android has not started the listener" to Tone.WARNING
                else -> "Not allowed" to Tone.NEUTRAL
            }
            StatusRow(title = "Notification access", status = status, tone = tone, icon = HugeIcons.Notification)
            RowDivider()
            SectionText(
                "Notification access lets OpenLink read the title, text and app of notifications on this phone. " +
                    "You grant it in Android Settings; OpenLink cannot grant it itself.",
            )
            when (access) {
                NotificationAccess.GRANTED -> QuietButton("Manage in Android settings", onClick = { openNotificationAccess(context, app) })
                NotificationAccess.DISCONNECTED -> {
                    QuietButton("Reconnect listener", onClick = { app.notifications.requestRebind() })
                    QuietButton("Open notification access settings", onClick = { openNotificationAccess(context, app) })
                }
                else -> {
                    PrimaryButton(
                        "Open notification access settings",
                        onClick = { openNotificationAccess(context, app) },
                        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
                    )
                    SectionText(
                        "If Android says “Restricted setting”: OpenLink was installed from outside an app store. Open App info, tap ⋮ (top right), " +
                            "choose “Allow restricted settings” and confirm, then come back and turn on notification access. On some Samsung phones the menu appears only after you tried once.",
                    )
                    QuietButton("Open App info", onClick = { openAppSettings(context) })
                }
            }
        }

        if (pc == null || permissions == null) {
            Banner("Not paired with a PC", "Pair with your PC first; then choose what to share with it.", Tone.NEUTRAL, HugeIcons.Computer)
            return@ScreenScaffold
        }

        Section(title = "Share with ${pc.name}") {
            SwitchRow(
                title = "Share notifications",
                subtitle = "Off by default. Turning it off stops sharing at once and the PC deletes what it received.",
                checked = permissions.shareNotifications,
                enabled = Build.VERSION.SDK_INT >= 31 || permissions.shareNotifications,
                onCheckedChange = { on ->
                    app.connections.setPermissions { it.copy(shareNotifications = on, allowDismiss = it.allowDismiss && on, allowReply = it.allowReply && on) }
                },
                icon = HugeIcons.Share,
            )
            RowDivider()
            SwitchRow(
                title = "Allow dismissing from the PC",
                subtitle = "When you dismiss a notification on the PC, it is removed here too. Ongoing notifications cannot be dismissed.",
                checked = permissions.allowDismiss,
                enabled = Build.VERSION.SDK_INT >= 31 && permissions.shareNotifications,
                onCheckedChange = { on -> app.connections.setPermissions { it.copy(allowDismiss = on) } },
                icon = HugeIcons.Close,
            )
            RowDivider()
            SwitchRow(
                title = "Reply to notifications",
                subtitle = "Off by default. The PC can send text through a notification's own reply action. Private, secret and lock-protected notifications cannot be answered.",
                checked = permissions.allowReply,
                enabled = Build.VERSION.SDK_INT >= 31 && permissions.shareNotifications,
                onCheckedChange = { on -> app.connections.setPermissions { it.copy(allowReply = on) } },
                icon = HugeIcons.Send,
            )
            RowDivider()
            val state = when {
                Build.VERSION.SDK_INT < 31 -> "Requires Android 12 or newer" to Tone.WARNING
                !permissions.shareNotifications -> "Not shared" to Tone.NEUTRAL
                access != NotificationAccess.GRANTED -> "Waiting for notification access" to Tone.WARNING
                link !is LinkState.Connected -> "Shared when connected" to Tone.NEUTRAL
                !peerSupports -> "The PC's OpenLink is too old for notifications" to Tone.WARNING
                peer?.notificationsReceive != true -> "Turned off on the PC (Settings › Notifications there)" to Tone.WARNING
                effective.notifications -> "Sharing $mirrored notification${if (mirrored == 1) "" else "s"}" to Tone.SUCCESS
                else -> "Starting" to Tone.ACCENT
            }
            StatusRow(title = "Status", status = state.first, tone = state.second, icon = HugeIcons.Info)
        }

        val mediaSessions by app.media.sessions.collectAsStateWithLifecycle()
        val ring by app.ringer.status.collectAsStateWithLifecycle()
        Section(title = "Media and Find my phone") {
            SwitchRow(
                title = "Media controls",
                subtitle = "Off by default. The PC shows what is playing here and can play, pause, skip and seek. Needs notification access.",
                checked = permissions.shareMedia,
                onCheckedChange = { on -> app.connections.setPermissions { it.copy(shareMedia = on) } },
                icon = HugeIcons.Apps,
            )
            RowDivider()
            val mediaStatus = when {
                !permissions.shareMedia -> "Off" to Tone.NEUTRAL
                access != NotificationAccess.GRANTED -> "Waiting for notification access" to Tone.WARNING
                link !is LinkState.Connected -> "Shared when connected" to Tone.NEUTRAL
                !effective.media -> "Not enabled on the PC" to Tone.WARNING
                else -> "On, $mediaSessions active player${if (mediaSessions == 1) "" else "s"}" to Tone.SUCCESS
            }
            StatusRow(title = "Media", status = mediaStatus.first, tone = mediaStatus.second, icon = HugeIcons.Info)
            RowDivider()
            SwitchRow(
                title = "Allow the PC to ring this phone",
                subtitle = "Off by default. Plays your ringtone for up to 30 seconds. Silent mode, Do Not Disturb and your ring volume still apply.",
                checked = permissions.allowRing,
                onCheckedChange = { on -> app.connections.setPermissions { it.copy(allowRing = on) } },
                icon = HugeIcons.Phone,
            )
            if (ring.ringing) {
                RowDivider()
                StatusRow(title = "Ringing", status = "Requested by ${ring.pcName ?: "your PC"}", tone = Tone.ACCENT, icon = HugeIcons.Alert)
                QuietButton("Stop ringing", onClick = { app.ringer.stop(io.github.hellcatxyz.openlink.core.protocol.RingReason.STOPPED_LOCAL) })
            }
        }

        Section(title = "Privacy") {
            SwitchRow(
                title = "Show contents of private notifications",
                subtitle = "Apps mark some notifications private (hidden on the lock screen). Off: the PC shows only the app and “Contents hidden”.",
                checked = filter.privatePreviews,
                onCheckedChange = { app.preferences.setNotificationFilter(filter.copy(privatePreviews = it)) },
                icon = HugeIcons.View,
            )
            RowDivider()
            SectionText(
                "Never shared: notifications marked secret, OpenLink's own, and group summaries. Since Android 15, Android itself hides one-time codes and similar " +
                    "sensitive content from apps like OpenLink; OpenLink passes on what Android provides and does not try to recover hidden text. " +
                    "No filter can recognize every secret, so exclude banking, authenticator and other sensitive apps below.",
            )
        }

        Section(title = "Apps") {
            val options = listOf(FilterMode.ALL_EXCEPT to "All except selected", FilterMode.ONLY to "Only selected")
            SingleChoiceSegmentedButtonRow(Modifier.fillMaxWidth().padding(16.dp)) {
                options.forEachIndexed { index, (mode, label) ->
                    SegmentedButton(
                        selected = filter.mode == mode,
                        onClick = { app.preferences.setNotificationFilter(filter.copy(mode = mode)) },
                        shape = SegmentedButtonDefaults.itemShape(index, options.size),
                        icon = {},
                    ) { Text(label) }
                }
            }
            if (seen.isEmpty()) {
                SectionText("Apps appear here after they post a notification while sharing or notification access is on.")
            }
            seen.forEachIndexed { index, appEntry ->
                if (index > 0) RowDivider()
                val selected = appEntry.packageName in filter.packages
                SwitchRow(
                    title = appEntry.label,
                    subtitle = when (filter.mode) {
                        FilterMode.ALL_EXCEPT -> if (selected) "Not shared" else "Shared"
                        FilterMode.ONLY -> if (selected) "Shared" else "Not shared"
                    },
                    checked = if (filter.mode == FilterMode.ALL_EXCEPT) !selected else selected,
                    onCheckedChange = { on ->
                        val include = if (filter.mode == FilterMode.ALL_EXCEPT) !on else on
                        val next = if (include) filter.packages + appEntry.packageName else filter.packages - appEntry.packageName
                        app.preferences.setNotificationFilter(filter.copy(packages = next))
                    },
                )
            }
        }

        Section(title = "Turning it off") {
            SectionText(
                "To stop sharing, switch off Share notifications above. To remove access completely, turn OpenLink off in notification access settings.",
            )
        }
    }
}
