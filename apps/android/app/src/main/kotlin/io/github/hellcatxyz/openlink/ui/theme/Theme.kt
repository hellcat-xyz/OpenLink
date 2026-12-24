package io.github.hellcatxyz.openlink.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.ColorScheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import io.github.hellcatxyz.openlink.settings.ThemePreference

/** Colors Material 3 has no role for. Same values as the desktop design tokens. */
@Immutable
data class OpenLinkColors(
    val textSecondary: Color,
    val textMuted: Color,
    val border: Color,
    val separator: Color,
    val success: Color,
    val warning: Color,
    val accentSoft: Color,
)

private val Dark = darkColorScheme(
    primary = Color(0xFF6D9AFF),
    onPrimary = Color(0xFF0B1428),
    primaryContainer = Color(0xFF1E2A47),
    onPrimaryContainer = Color(0xFFDCE6FF),
    secondary = Color(0xFFA1A1AA),
    onSecondary = Color(0xFF111113),
    // Selected segmented buttons and chips: the neutral active surface, not Material's tint.
    secondaryContainer = Color(0xFF2C2C30),
    onSecondaryContainer = Color(0xFFF4F4F5),
    background = Color(0xFF111113),
    onBackground = Color(0xFFF4F4F5),
    surface = Color(0xFF111113),
    onSurface = Color(0xFFF4F4F5),
    surfaceVariant = Color(0xFF1C1C1F),
    onSurfaceVariant = Color(0xFFA1A1AA),
    surfaceContainerLowest = Color(0xFF0C0C0E),
    surfaceContainerLow = Color(0xFF151517),
    surfaceContainer = Color(0xFF1C1C1F),
    surfaceContainerHigh = Color(0xFF252528),
    surfaceContainerHighest = Color(0xFF2C2C30),
    outline = Color(0xFF3A3A40),
    outlineVariant = Color(0xFF29292D),
    error = Color(0xFFF87171),
    onError = Color(0xFF2A0B0B),
    errorContainer = Color(0xFF3A1A1A),
    onErrorContainer = Color(0xFFFFDADA),
)

private val Light = lightColorScheme(
    primary = Color(0xFF2563EB),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFE3EBFD),
    onPrimaryContainer = Color(0xFF0B2A6B),
    secondary = Color(0xFF52525B),
    onSecondary = Color.White,
    secondaryContainer = Color(0xFFE2E2E7),
    onSecondaryContainer = Color(0xFF18181B),
    background = Color(0xFFF8F8FA),
    onBackground = Color(0xFF18181B),
    surface = Color(0xFFF8F8FA),
    onSurface = Color(0xFF18181B),
    surfaceVariant = Color(0xFFFFFFFF),
    onSurfaceVariant = Color(0xFF52525B),
    surfaceContainerLowest = Color(0xFFFFFFFF),
    surfaceContainerLow = Color(0xFFF0F0F2),
    surfaceContainer = Color(0xFFFFFFFF),
    surfaceContainerHigh = Color(0xFFEBEBEF),
    surfaceContainerHighest = Color(0xFFE2E2E7),
    outline = Color(0xFFC8C8CF),
    outlineVariant = Color(0xFFDCDCE1),
    error = Color(0xFFDC2626),
    onError = Color.White,
    errorContainer = Color(0xFFFDE8E8),
    onErrorContainer = Color(0xFF5C0E0E),
)

private val DarkExtra = OpenLinkColors(
    textSecondary = Color(0xFFA1A1AA),
    textMuted = Color(0xFF80808A),
    border = Color(0xFF29292D),
    separator = Color(0xFF222225),
    success = Color(0xFF4ADE80),
    warning = Color(0xFFFBBF24),
    accentSoft = Color(0x246D9AFF),
)

private val LightExtra = OpenLinkColors(
    textSecondary = Color(0xFF52525B),
    textMuted = Color(0xFF6B6B75),
    border = Color(0xFFDCDCE1),
    separator = Color(0xFFE6E6EA),
    success = Color(0xFF15803D),
    warning = Color(0xFFB45309),
    accentSoft = Color(0x1A2563EB),
)

val LocalOpenLinkColors = staticCompositionLocalOf { DarkExtra }

private val Type = Typography(
    headlineSmall = TextStyle(fontSize = 24.sp, lineHeight = 30.sp, fontWeight = FontWeight.SemiBold, letterSpacing = (-0.3).sp),
    titleLarge = TextStyle(fontSize = 20.sp, lineHeight = 26.sp, fontWeight = FontWeight.SemiBold, letterSpacing = (-0.2).sp),
    titleMedium = TextStyle(fontSize = 16.sp, lineHeight = 22.sp, fontWeight = FontWeight.Medium),
    titleSmall = TextStyle(fontSize = 14.sp, lineHeight = 20.sp, fontWeight = FontWeight.Medium),
    bodyLarge = TextStyle(fontSize = 16.sp, lineHeight = 23.sp),
    bodyMedium = TextStyle(fontSize = 14.sp, lineHeight = 20.sp),
    bodySmall = TextStyle(fontSize = 12.sp, lineHeight = 16.sp),
    labelLarge = TextStyle(fontSize = 14.sp, lineHeight = 20.sp, fontWeight = FontWeight.Medium),
    labelMedium = TextStyle(fontSize = 12.sp, lineHeight = 16.sp, fontWeight = FontWeight.Medium),
    labelSmall = TextStyle(fontSize = 11.sp, lineHeight = 14.sp, fontWeight = FontWeight.Medium),
)

private val ShapeSet = Shapes(
    extraSmall = RoundedCornerShape(6.dp),
    small = RoundedCornerShape(8.dp),
    medium = RoundedCornerShape(12.dp),
    large = RoundedCornerShape(16.dp),
    extraLarge = RoundedCornerShape(24.dp),
)

@Composable
fun isDark(preference: ThemePreference): Boolean = when (preference) {
    ThemePreference.SYSTEM -> isSystemInDarkTheme()
    ThemePreference.LIGHT -> false
    ThemePreference.DARK -> true
}

@Composable
fun OpenLinkTheme(preference: ThemePreference, content: @Composable () -> Unit) {
    val dark = isDark(preference)
    val scheme: ColorScheme = if (dark) Dark else Light
    // System bar icons follow the app theme, which can differ from the system theme.
    val view = androidx.compose.ui.platform.LocalView.current
    if (!view.isInEditMode) {
        androidx.compose.runtime.SideEffect {
            val window = (view.context as? android.app.Activity)?.window ?: return@SideEffect
            androidx.core.view.WindowCompat.getInsetsController(window, view).apply {
                isAppearanceLightStatusBars = !dark
                isAppearanceLightNavigationBars = !dark
            }
        }
    }
    CompositionLocalProvider(LocalOpenLinkColors provides if (dark) DarkExtra else LightExtra) {
        MaterialTheme(colorScheme = scheme, typography = Type, shapes = ShapeSet, content = content)
    }
}

object OpenLinkTheme {
    val colors: OpenLinkColors
        @Composable get() = LocalOpenLinkColors.current
}
