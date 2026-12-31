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
import androidx.compose.runtime.LaunchedEffect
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
import io.github.hellcatxyz.openlink.ui.screens.ClipboardScreen
import io.github.hellcatxyz.openlink.ui.screens.HomeFeatures
import io.github.hellcatxyz.openlink.ui.screens.HomeScreen
import io.github.hellcatxyz.openlink.ui.screens.NotificationsScreen
import io.github.hellcatxyz.openlink.ui.screens.ManualAddressScreen
import io.github.hellcatxyz.openlink.ui.screens.PairingScreen
import io.github.hellcatxyz.openlink.ui.screens.PermissionsScreen
import io.github.hellcatxyz.openlink.ui.screens.ScannerScreen
import io.github.hellcatxyz.openlink.ui.screens.SettingsScreen
import io.github.hellcatxyz.openlink.ui.screens.WelcomeScreen
import io.github.hellcatxyz.openlink.ui.theme.OpenLinkTheme
import kotlinx.coroutines.flow.MutableStateFlow

/** Destinations. Home is the root; the others are pushed on top of it. */
enum class Route { HOME, SCANNER, PAIRING, MANUAL, SETTINGS, PERMISSIONS, NOTIFICATIONS, CLIPBOARD, FILES, SCREEN, GALLERY, WEBCAM }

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
fun AppRoot(app: OpenLinkApplication, requestedRoute: MutableStateFlow<Route?> = MutableStateFlow(null)) {
    val theme by app.preferences.theme.collectAsStateWithLifecycle()
    val onboarded by app.preferences.onboarded.collectAsStateWithLifecycle()
    val link by app.connections.link.collectAsStateWithLifecycle()
    val pairing by app.connections.pairing.collectAsStateWithLifecycle()
    val pcs by app.trust.pcs.collectAsStateWithLifecycle()
    val sharing by app.trust.sharing.collectAsStateWithLifecycle()
    val navigator = rememberSaveable(
        saver = listSaver(save = { it.stack.map(Route::name) }, restore = { Navigator(it.map(Route::valueOf)) }),
    ) { Navigator(listOf(Route.HOME)) }
    var confirmForget by remember { mutableStateOf(false) }
    val requested by requestedRoute.collectAsStateWithLifecycle()
    val effective by app.connections.effective.collectAsStateWithLifecycle()
    val received by app.clipboard.received.collectAsStateWithLifecycle()
    val mirrored by app.notifications.mirrored.collectAsStateWithLifecycle()
    val transfers by app.files.transfers.collectAsStateWithLifecycle()
    val screenState by app.screen.state.collectAsStateWithLifecycle()
    LaunchedEffect(requested, onboarded) {
        val route = requested ?: return@LaunchedEffect
        if (onboarded && (pcs.isNotEmpty() || route == Route.FILES)) navigator.push(route)
        requestedRoute.value = null
    }

    // The activity is in the foreground here, which allows starting the foreground service.
    LifecycleResumeEffect(Unit) {
        app.connections.ensureRunning()
        app.connections.galleryAccess.refresh()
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
                    features = if (pcs.isEmpty()) null else HomeFeatures(
                        notifications = when {
                            !(pcs.firstOrNull()?.permissions?.shareNotifications ?: false) -> "Off"
                            effective.notifications -> "Sharing with the PC"
                            else -> "On, not active right now"
                        },
                        clipboard = when {
                            received?.copied == false -> "Text from the PC is waiting"
                            effective.clipboardToPc || effective.clipboardFromPc -> "Ready"
                            pcs.firstOrNull()?.permissions?.let { it.clipboardSend || it.clipboardReceive } == true -> "On, not active right now"
                            else -> "Off"
                        },
                        files = when {
                            transfers.any { it.phase == io.github.hellcatxyz.openlink.files.Phase.AWAITING_DECISION } -> "Files from the PC are waiting"
                            transfers.any { it.phase == io.github.hellcatxyz.openlink.files.Phase.RUNNING } -> "Transferring"
                            sharing.enabled && sharing.folders.any { it.access.isNotEmpty() } -> "Folders shared"
                            effective.filesToPc || effective.filesFromPc -> "Ready"
                            pcs.firstOrNull()?.permissions?.let { it.filesSend || it.filesReceive } == true -> "On, not active right now"
                            else -> "Off"
                        },
                        onNotifications = { navigator.push(Route.NOTIFICATIONS) },
                        onClipboard = { navigator.push(Route.CLIPBOARD) },
                        onFiles = { navigator.push(Route.FILES) },
                        screen = when {
                            screenState is io.github.hellcatxyz.openlink.screen.ScreenUi.Requested -> "The PC wants to view your screen"
                            screenState is io.github.hellcatxyz.openlink.screen.ScreenUi.Streaming -> "Sharing"
                            effective.screen -> "Ready"
                            pcs.firstOrNull()?.permissions?.shareScreen == true -> "On, not active right now"
                            else -> "Off"
                        },
                        onScreen = { navigator.push(Route.SCREEN) },
                        gallery = when {
                            effective.gallery -> "Available on the PC"
                            pcs.firstOrNull()?.permissions?.shareGallery == true -> "Access limited or disconnected"
                            else -> "Off"
                        },
                        onGallery = { navigator.push(Route.GALLERY) },
                        webcam = if (effective.webcam) "Ready" else "Off",
                        onWebcam = { navigator.push(Route.WEBCAM) },
                    ),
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
                            ListRow(title = "Shared folders", subtitle = "Manage access to local folders",
                                icon = HugeIcons.Folder, onClick = { navigator.push(Route.FILES) })
                            RowDivider()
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
                Route.NOTIFICATIONS -> NotificationsScreen(app, onBack = { navigator.pop() })
                Route.CLIPBOARD -> ClipboardScreen(app, onBack = { navigator.pop() })
                Route.FILES -> io.github.hellcatxyz.openlink.ui.screens.FilesScreen(app, onBack = { navigator.pop() })
                Route.SCREEN -> io.github.hellcatxyz.openlink.ui.screens.ScreenShareScreen(app, onBack = { navigator.pop() })
                Route.WEBCAM -> io.github.hellcatxyz.openlink.ui.screens.WebcamScreen(app, onBack = { navigator.pop() })
                Route.GALLERY -> io.github.hellcatxyz.openlink.ui.screens.GalleryAccessScreen(app, onBack = { navigator.pop() })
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
