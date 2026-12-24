package io.github.hellcatxyz.openlink.settings

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

enum class ThemePreference { SYSTEM, LIGHT, DARK }

/** How the app filter applies: share all apps except the listed ones, or only the listed ones. */
enum class FilterMode { ALL_EXCEPT, ONLY }

/** Which notifications are shared. Local to this phone; nothing here is sent anywhere. */
@Serializable
data class NotificationFilter(
    val mode: FilterMode = FilterMode.ALL_EXCEPT,
    /** Packages in the list (excluded for ALL_EXCEPT, included for ONLY). */
    val packages: Set<String> = emptySet(),
    /** Show the content of notifications marked private instead of a redacted preview. */
    val privatePreviews: Boolean = false,
) {
    fun allows(packageName: String): Boolean = when (mode) {
        FilterMode.ALL_EXCEPT -> packageName !in packages
        FilterMode.ONLY -> packageName in packages
    }
}

/** An app seen in a notification, offered in the app filter. Only the name is kept. */
@Serializable
data class SeenApp(val packageName: String, val label: String, val lastSeenMs: Long)

/** Local, non-secret preferences. Excluded from backup (data_extraction_rules.xml). */
class Preferences(context: Context) {
    private val prefs = context.getSharedPreferences("preferences", Context.MODE_PRIVATE)
    private val json = Json { ignoreUnknownKeys = true }

    private val _theme = MutableStateFlow(
        runCatching { ThemePreference.valueOf(prefs.getString(KEY_THEME, null) ?: "") }
            .getOrDefault(ThemePreference.SYSTEM),
    )
    val theme: StateFlow<ThemePreference> = _theme.asStateFlow()

    private val _onboarded = MutableStateFlow(prefs.getBoolean(KEY_ONBOARDED, false))
    /** The user finished the welcome screens once. */
    val onboarded: StateFlow<Boolean> = _onboarded.asStateFlow()

    private val _filter = MutableStateFlow(
        prefs.getString(KEY_FILTER, null)?.let { runCatching { json.decodeFromString(NotificationFilter.serializer(), it) }.getOrNull() }
            ?: NotificationFilter(),
    )
    val notificationFilter: StateFlow<NotificationFilter> = _filter.asStateFlow()

    private val _seen = MutableStateFlow(
        prefs.getString(KEY_SEEN_APPS, null)?.let {
            runCatching { json.decodeFromString(kotlinx.serialization.builtins.ListSerializer(SeenApp.serializer()), it) }.getOrNull()
        } ?: emptyList(),
    )
    /** Apps that posted notifications recently, newest first, at most [MAX_SEEN_APPS]. */
    val seenApps: StateFlow<List<SeenApp>> = _seen.asStateFlow()

    fun setTheme(value: ThemePreference) {
        prefs.edit().putString(KEY_THEME, value.name).apply()
        _theme.value = value
    }

    fun setOnboarded() {
        prefs.edit().putBoolean(KEY_ONBOARDED, true).apply()
        _onboarded.value = true
    }

    fun setNotificationFilter(value: NotificationFilter) {
        val bounded = value.copy(packages = value.packages.take(MAX_SEEN_APPS).toSet())
        prefs.edit().putString(KEY_FILTER, json.encodeToString(NotificationFilter.serializer(), bounded)).apply()
        _filter.value = bounded
    }

    /** Records an app seen in a notification. Cheap when nothing changed. */
    fun noteApp(packageName: String, label: String, now: Long): Unit = synchronized(this) {
        val current = _seen.value
        val existing = current.firstOrNull { it.packageName == packageName }
        if (existing != null && existing.label == label && now - existing.lastSeenMs < 3_600_000) return
        val next = (listOf(SeenApp(packageName, label, now)) + current.filter { it.packageName != packageName }).take(MAX_SEEN_APPS)
        _seen.value = next
        prefs.edit().putString(KEY_SEEN_APPS, json.encodeToString(kotlinx.serialization.builtins.ListSerializer(SeenApp.serializer()), next)).apply()
    }

    private companion object {
        const val KEY_THEME = "theme"
        const val KEY_ONBOARDED = "onboarded"
        const val KEY_FILTER = "notification_filter"
        const val KEY_SEEN_APPS = "seen_apps"
        const val MAX_SEEN_APPS = 100
    }
}
