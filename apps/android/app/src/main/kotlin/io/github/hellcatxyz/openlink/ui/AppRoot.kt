package io.github.hellcatxyz.openlink.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.ui.components.ListRow
import io.github.hellcatxyz.openlink.ui.components.RowDivider
import io.github.hellcatxyz.openlink.ui.components.Section
import io.github.hellcatxyz.openlink.ui.icons.HugeIcons
import io.github.hellcatxyz.openlink.ui.screens.HomeScreen
import io.github.hellcatxyz.openlink.ui.screens.ManualAddressScreen
import io.github.hellcatxyz.openlink.ui.screens.PairingScreen
import io.github.hellcatxyz.openlink.ui.screens.PermissionsScreen
import io.github.hellcatxyz.openlink.ui.screens.ScannerScreen
import io.github.hellcatxyz.openlink.ui.screens.SettingsScreen
import io.github.hellcatxyz.openlink.ui.screens.WelcomeScreen
import io.github.hellcatxyz.openlink.ui.theme.OpenLinkTheme

/** Destinations. Home is the root; the others are pushed on top of it. */
enum class Route { HOME, SCANNER, PAIRING, MANUAL, SETTINGS, PERMISSIONS }

class Navigator(initial: List<Route>) {
    val stack = mutableStateListOf<Route>().apply { addAll(initial) }
    val current: Route get() = stack.last()
    fun push(route: Route) {
        if (stack.last() != route) stack.add(route)
    }
    fun replace(route: Route) {
        stack.removeAt(stack.lastIndex)
        push(route)
    }
    fun pop(): Boolean = if (stack.size > 1) {
        stack.removeAt(stack.lastIndex)
        true
    } else {
        false
    }
    fun home() {
        while (stack.size > 1) stack.removeAt(stack.lastIndex)
    }
}

@Composable
fun AppRoot(app: OpenLinkApplication) {
    val theme by app.preferences.theme.collectAsStateWithLifecycle()
    val onboarded by app.preferences.onboarded.collectAsStateWithLifecycle()
    val link by app.connections.link.collectAsStateWithLifecycle()
    val pairing by app.connections.pairing.collectAsStateWithLifecycle()
    val pcs by app.trust.pcs.collectAsStateWithLifecycle()
    val navigator = rememberSaveable(
        saver = listSaver(save = { it.stack.map(Route::name) }, restore = { Navigator(it.map(Route::valueOf)) }),
    ) { Navigator(listOf(Route.HOME)) }
    var confirmForget by remember { mutableStateOf(false) }

    // The activity is in the foreground here, which allows starting the foreground service.
    LifecycleResumeEffect(Unit) {
        app.connections.ensureRunning()
        onPauseOrDispose {}
    }

    OpenLinkTheme(theme) {
        if (!onboarded) {
            WelcomeScreen(onDone = { app.preferences.setOnboarded() })
            return@OpenLinkTheme
        }
        BackHandler(enabled = navigator.stack.size > 1) {
            if (navigator.current == Route.PAIRING) app.connections.cancelPairing()
            navigator.pop()
        }
        AnimatedContent(
            targetState = navigator.current to navigator.stack.size,
            transitionSpec = {
                val forward = targetState.second >= initialState.second
                val offset = { width: Int -> if (forward) width / 6 else -width / 6 }
                (slideInHorizontally(tween(180)) { offset(it) } + fadeIn(tween(180)))
                    .togetherWith(slideOutHorizontally(tween(150)) { -offset(it) } + fadeOut(tween(120)))
            },
            label = "navigation",
        ) { (route, _) ->
            when (route) {
                Route.HOME -> HomeScreen(
                    link = link,
                    onOpenSettings = { navigator.push(Route.SETTINGS) },
                    onOpenPermissions = { navigator.push(Route.PERMISSIONS) },
                    onPair = { navigator.push(Route.SCANNER) },
                    onConnect = { app.connections.connect() },
                    onDisconnect = { app.connections.disconnect() },
                    onManual = { navigator.push(Route.MANUAL) },
                )
                Route.SCANNER -> ScannerScreen(
                    onBack = { navigator.pop() },
                    onScanned = { payload ->
                        app.connections.pair(payload)
                        navigator.replace(Route.PAIRING)
                    },
                )
                Route.PAIRING -> PairingScreen(
                    state = pairing,
                    onCancel = {
                        app.connections.cancelPairing()
                        navigator.home()
                    },
                    onDone = {
                        app.connections.dismissPairing()
                        navigator.home()
                    },
                    onRetry = {
                        app.connections.dismissPairing()
                        navigator.replace(Route.SCANNER)
                    },
                )
                Route.MANUAL -> ManualAddressScreen(onBack = { navigator.pop() }, onSubmit = app.connections::addAddress)
                Route.SETTINGS -> SettingsScreen(
                    theme = theme,
                    onThemeChange = app.preferences::setTheme,
                    onBack = { navigator.pop() },
                    onOpenPermissions = { navigator.push(Route.PERMISSIONS) },
                    extraSections = {
                        val pc = pcs.firstOrNull()
                        if (pc != null) {
                            Section(title = "Paired PC") {
                                ListRow(title = pc.name, subtitle = pc.addresses.firstOrNull()?.let { "Last address $it" } ?: "No address known yet", icon = HugeIcons.Computer)
                                RowDivider()
                                ListRow(title = "Enter address manually", icon = HugeIcons.Router, onClick = { navigator.push(Route.MANUAL) })
                                RowDivider()
                                ListRow(title = "Pair with another PC", icon = HugeIcons.QrCode, onClick = { navigator.push(Route.SCANNER) })
                                RowDivider()
                                ListRow(title = "Forget this PC", icon = HugeIcons.Delete, iconTint = androidx.compose.material3.MaterialTheme.colorScheme.error, onClick = { confirmForget = true })
                            }
                        }
                        Section(title = "This phone") {
                            ListRow(
                                title = "Identity key",
                                subtitle = app.identity?.security?.label ?: (app.identityError ?: "Unavailable"),
                                icon = HugeIcons.Lock,
                            )
                            RowDivider()
                            ListRow(title = "Device ID", subtitle = app.identity?.deviceId?.take(8)?.plus("…") ?: "Unavailable", icon = HugeIcons.Shield)
                        }
                        Section(title = "Background") {
                            ListRow(
                                title = "Staying connected",
                                subtitle = "A notification shows while OpenLink is connected. On Samsung phones, if the connection keeps stopping, set OpenLink to Unrestricted in Settings › Apps › OpenLink › Battery. Other apps are not affected.",
                                icon = HugeIcons.Battery,
                            )
                        }
                    },
                )
                Route.PERMISSIONS -> PermissionsScreen(onBack = { navigator.pop() })
            }
        }
        if (confirmForget) {
            AlertDialog(
                onDismissRequest = { confirmForget = false },
                title = { Text("Forget ${pcs.firstOrNull()?.name ?: "this PC"}?") },
                text = { Text("This phone stops connecting to it. If they are connected now, the PC removes this phone too. To use it again, pair again.") },
                confirmButton = {
                    TextButton(onClick = {
                        confirmForget = false
                        app.connections.forget()
                        navigator.home()
                    }) { Text("Forget") }
                },
                dismissButton = { TextButton(onClick = { confirmForget = false }) { Text("Cancel") } },
            )
        }
    }
}
