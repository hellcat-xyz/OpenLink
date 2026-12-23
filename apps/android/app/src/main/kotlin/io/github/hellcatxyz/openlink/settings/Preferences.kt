package io.github.hellcatxyz.openlink.settings

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

enum class ThemePreference { SYSTEM, LIGHT, DARK }

/** Local, non-secret preferences. Excluded from backup (data_extraction_rules.xml). */
class Preferences(context: Context) {
    private val prefs = context.getSharedPreferences("preferences", Context.MODE_PRIVATE)

    private val _theme = MutableStateFlow(
        runCatching { ThemePreference.valueOf(prefs.getString(KEY_THEME, null) ?: "") }
            .getOrDefault(ThemePreference.SYSTEM),
    )
    val theme: StateFlow<ThemePreference> = _theme.asStateFlow()

    private val _onboarded = MutableStateFlow(prefs.getBoolean(KEY_ONBOARDED, false))
    /** The user finished the welcome screens once. */
    val onboarded: StateFlow<Boolean> = _onboarded.asStateFlow()

    fun setTheme(value: ThemePreference) {
        prefs.edit().putString(KEY_THEME, value.name).apply()
        _theme.value = value
    }

    fun setOnboarded() {
        prefs.edit().putBoolean(KEY_ONBOARDED, true).apply()
        _onboarded.value = true
    }

    private companion object {
        const val KEY_THEME = "theme"
        const val KEY_ONBOARDED = "onboarded"
    }
}
