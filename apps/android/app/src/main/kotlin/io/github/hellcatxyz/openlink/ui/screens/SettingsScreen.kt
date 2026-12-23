package io.github.hellcatxyz.openlink.ui.screens

import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import io.github.hellcatxyz.openlink.BuildConfigInfo
import io.github.hellcatxyz.openlink.settings.ThemePreference
import io.github.hellcatxyz.openlink.ui.components.ListRow
import io.github.hellcatxyz.openlink.ui.components.RowDivider
import io.github.hellcatxyz.openlink.ui.components.ScreenScaffold
import io.github.hellcatxyz.openlink.ui.components.Section
import io.github.hellcatxyz.openlink.ui.icons.HugeIcons
import io.github.hellcatxyz.openlink.ui.theme.OpenLinkTheme

@Composable
fun SettingsScreen(
    theme: ThemePreference,
    onThemeChange: (ThemePreference) -> Unit,
    onBack: () -> Unit,
    onOpenPermissions: () -> Unit,
    extraSections: @Composable () -> Unit = {},
) {
    ScreenScaffold(title = "Settings", onBack = onBack) {
        Section(title = "Appearance") {
            Text(
                "Theme",
                style = MaterialTheme.typography.bodyLarge,
                modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 14.dp),
            )
            val options = listOf(ThemePreference.SYSTEM to "System", ThemePreference.LIGHT to "Light", ThemePreference.DARK to "Dark")
            SingleChoiceSegmentedButtonRow(
                Modifier
                    .fillMaxWidth()
                    .padding(16.dp),
            ) {
                options.forEachIndexed { index, (value, label) ->
                    SegmentedButton(
                        selected = theme == value,
                        onClick = { onThemeChange(value) },
                        shape = SegmentedButtonDefaults.itemShape(index, options.size),
                        icon = {},
                    ) { Text(label) }
                }
            }
        }
        extraSections()
        Section(title = "Privacy") {
            ListRow(
                title = "Permissions",
                subtitle = "Local network, notifications and camera",
                icon = HugeIcons.Shield,
                onClick = onOpenPermissions,
                trailing = { Icon(HugeIcons.ArrowRight, null, tint = OpenLinkTheme.colors.textMuted) },
            )
        }
        Section(title = "About") {
            ListRow(title = "Version", subtitle = BuildConfigInfo.versionName(), icon = HugeIcons.Info)
            RowDivider()
            ListRow(title = "License", subtitle = "MIT. Icons: Hugeicons free set (MIT).", icon = HugeIcons.Lock)
        }
    }
}
