package io.github.hellcatxyz.openlink.notifications

import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.os.Build
import android.service.notification.NotificationListenerService
import android.service.notification.StatusBarNotification
import androidx.core.graphics.drawable.toBitmap
import io.github.hellcatxyz.openlink.core.features.sanitizeText
import io.github.hellcatxyz.openlink.core.protocol.FeatureLimits
import io.github.hellcatxyz.openlink.core.protocol.NotificationItem
import io.github.hellcatxyz.openlink.core.protocol.isPackageName
import io.github.hellcatxyz.openlink.core.protocol.pngDimensions
import io.github.hellcatxyz.openlink.settings.NotificationFilter
import io.github.hellcatxyz.openlink.settings.Preferences
import java.io.ByteArrayOutputStream
import java.security.MessageDigest
import java.util.Base64

/** Copy only the ranking fields used by the privacy and alert policies. */
internal data class NotificationRank(val lockscreenVisibilityOverride: Int, val importance: Int) {
    companion object {
        fun from(ranking: NotificationListenerService.Ranking?): NotificationRank? =
            if (ranking == null || Build.VERSION.SDK_INT < 31) null
            else NotificationRank(ranking.lockscreenVisibilityOverride, ranking.importance)
    }
}

/** A notification ready to mirror, without its sequence number, plus its app icon. */
class Extracted(
    val item: NotificationItem,
    val iconPng: ByteArray?,
    /** The phone alerts for it when first posted. */
    val alertsWhenNew: Boolean,
    /** An update alerts again (not only-alert-once). */
    val alertsOnUpdate: Boolean,
    /** The notification's plain-text reply action, if it has a usable one. Stays on the phone. */
    val reply: ReplyAction? = null,
)

/** A notification's own RemoteInput reply action. Never leaves this process. */
class ReplyAction(val action: Notification.Action, val input: android.app.RemoteInput)

/**
 * Turns a [StatusBarNotification] into the fields of specification §11.5, applying the privacy
 * rules: never this app's own notifications, never secret ones (including the user's lock-screen
 * override), private ones redacted unless the user chose otherwise, group summaries and empty
 * notifications skipped, the user's app filter applied. Only text fields and the app icon are read;
 * PendingIntents, RemoteViews, pictures and other extras are never touched.
 */
class NotificationExtractor(private val context: Context, private val preferences: Preferences) {
    private val pm: PackageManager = context.packageManager
    private val icons = object : LinkedHashMap<String, Pair<String, ByteArray>?>(32, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, Pair<String, ByteArray>?>?) = size > 64
    }

    internal fun extract(sbn: StatusBarNotification, ranking: NotificationRank?, filter: NotificationFilter): Extracted? {
        val pkg = sbn.packageName
        if (pkg == context.packageName || !isPackageName(pkg)) return null
        val n = sbn.notification ?: return null
        if (n.flags and Notification.FLAG_GROUP_SUMMARY != 0) return null
        // The public ranking override API is only available on Android 12+. If the
        // override cannot be checked, do not mirror: the user's setting may be SECRET.
        if (Build.VERSION.SDK_INT < 31) return null
        // The more private of the app's choice and the user's lock-screen setting for it
        // (SECRET < PRIVATE < PUBLIC): a user setting never makes content more public here.
        val override = ranking?.lockscreenVisibilityOverride ?: return null
        val visibility = if (override != NotificationListenerService.Ranking.VISIBILITY_NO_OVERRIDE) minOf(override, n.visibility) else n.visibility
        if (visibility <= Notification.VISIBILITY_SECRET) return null

        val info = appInfo(pkg, n)
        val label = sanitizeText(info?.let { pm.getApplicationLabel(it) } ?: pkg, FeatureLimits.MAX_APP_NAME_LEN).ifEmpty { pkg.take(FeatureLimits.MAX_APP_NAME_LEN) }
        preferences.noteApp(pkg, label, System.currentTimeMillis())
        if (!filter.allows(pkg)) return null

        val extras = n.extras
        var title = extras?.getCharSequence(Notification.EXTRA_TITLE) ?: extras?.getCharSequence(Notification.EXTRA_TITLE_BIG)
        var text = extras?.getCharSequence(Notification.EXTRA_TEXT)
        var big = extras?.getCharSequence(Notification.EXTRA_BIG_TEXT)
            ?: extras?.getCharSequenceArray(Notification.EXTRA_TEXT_LINES)?.joinToString("\n")
        val redacted = visibility <= Notification.VISIBILITY_PRIVATE && !filter.privatePreviews
        if (redacted) {
            // The app's own public version if it has one; otherwise nothing of the content.
            val public = n.publicVersion?.extras
            title = public?.getCharSequence(Notification.EXTRA_TITLE)
            text = public?.getCharSequence(Notification.EXTRA_TEXT) ?: "Contents hidden on the phone"
            big = null
        }
        val cleanTitle = sanitizeText(title, FeatureLimits.MAX_TITLE_LEN)
        val cleanText = sanitizeText(text, FeatureLimits.MAX_TEXT_LEN)
        if (cleanTitle.isEmpty() && cleanText.isEmpty()) return null
        val cleanBig = sanitizeText(big, FeatureLimits.MAX_BIG_TEXT_LEN).takeIf { it.isNotEmpty() && it != cleanText }

        val icon = info?.let { iconFor(pkg, it) }
        val importance = ranking.importance
        val alerts = importance >= NotificationManager.IMPORTANCE_DEFAULT
        val item = NotificationItem(
            key = hash(sbn.key),
            seq = 1,
            packageName = pkg,
            appName = label,
            title = cleanTitle,
            text = cleanText,
            bigText = cleanBig,
            postedMs = sbn.postTime.coerceIn(0, FeatureLimits.MAX_SAFE_INTEGER),
            category = n.category?.takeIf { it.encodeToByteArray().size in 1..32 },
            group = sbn.groupKey?.let(::hash),
            dismissible = sbn.isClearable && !sbn.isOngoing,
            redacted = redacted,
            icon = icon?.first,
        )
        return Extracted(
            item, icon?.second, alerts, alerts && n.flags and Notification.FLAG_ONLY_ALERT_ONCE == 0,
            reply = if (redacted) null else replyAction(n),
        )
    }

    /**
     * The notification's plain-text reply action: an action whose PendingIntent exists, with
     * exactly one free-form RemoteInput, preferably marked as a reply. Actions that need the
     * device unlocked, contextual (system-generated) actions and data-only inputs are not used,
     * so replying from the PC never bypasses a lock or privacy setting.
     */
    private fun replyAction(n: Notification): ReplyAction? {
        val candidates = n.actions.orEmpty().mapNotNull { action ->
            if (action.actionIntent == null || action.isContextual) return@mapNotNull null
            if (Build.VERSION.SDK_INT >= 31 && action.isAuthenticationRequired) return@mapNotNull null
            val inputs = action.remoteInputs ?: return@mapNotNull null
            if (inputs.size != 1 || !inputs[0].allowFreeFormInput || inputs[0].resultKey.isNullOrEmpty()) return@mapNotNull null
            if (!action.dataOnlyRemoteInputsEmpty()) return@mapNotNull null
            ReplyAction(action, inputs[0])
        }
        return candidates.firstOrNull { it.action.semanticAction == Notification.Action.SEMANTIC_ACTION_REPLY }
            ?: candidates.singleOrNull()
    }

    private fun Notification.Action.dataOnlyRemoteInputsEmpty(): Boolean = try {
        // getDataOnlyRemoteInputs is hidden; an input with allowed data types is data-capable.
        remoteInputs.orEmpty().none { !it.allowFreeFormInput && it.allowedDataTypes?.isNotEmpty() == true }
    } catch (e: RuntimeException) {
        false
    }

    /**
     * The posting app's info. Looked up by name first; Android's package visibility may hide it,
     * so the ApplicationInfo that Notification.Builder records in the extras is the fallback.
     */
    private fun appInfo(pkg: String, n: Notification): ApplicationInfo? = try {
        pm.getApplicationInfo(pkg, 0)
    } catch (e: PackageManager.NameNotFoundException) {
        val extra = if (Build.VERSION.SDK_INT >= 33) {
            n.extras?.getParcelable(EXTRA_APP_INFO, ApplicationInfo::class.java)
        } else {
            @Suppress("DEPRECATION")
            n.extras?.getParcelable(EXTRA_APP_INFO) as? ApplicationInfo
        }
        extra?.takeIf { it.packageName == pkg }
    }

    /** The app icon as a small PNG (at most 16 KiB, 96 px or smaller) and its id; cached per app. */
    private fun iconFor(pkg: String, info: ApplicationInfo): Pair<String, ByteArray>? {
        val cacheKey = "$pkg:${info.sourceDir}"
        if (icons.containsKey(cacheKey)) return icons[cacheKey]
        val rendered = try {
            val drawable = pm.getApplicationIcon(info)
            listOf(96, 64, 48).firstNotNullOfOrNull { size ->
                val bitmap = drawable.toBitmap(size, size, Bitmap.Config.ARGB_8888)
                val out = ByteArrayOutputStream()
                bitmap.compress(Bitmap.CompressFormat.PNG, 100, out)
                bitmap.recycle()
                out.toByteArray().takeIf { it.size <= FeatureLimits.MAX_ICON_BYTES && pngDimensions(it) != null }
            }
        } catch (e: RuntimeException) {
            null
        }
        val result = rendered?.let { hash(it) to it }
        icons[cacheKey] = result
        return result
    }

    companion object {
        /** `Notification.EXTRA_BUILDER_APPLICATION_INFO`, set by Notification.Builder. */
        private const val EXTRA_APP_INFO = "android.appInfo"

        /** An opaque id: the first 22 characters of base64url(SHA-256). Reveals nothing of the input. */
        fun hash(value: String): String = hash(value.encodeToByteArray())

        fun hash(bytes: ByteArray): String =
            Base64.getUrlEncoder().withoutPadding().encodeToString(MessageDigest.getInstance("SHA-256").digest(bytes)).take(22)
    }
}
