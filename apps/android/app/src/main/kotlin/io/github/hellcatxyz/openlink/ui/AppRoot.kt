package io.github.hellcatxyz.openlink.ui

import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.listSaver
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.hellcatxyz.openlink.OpenLinkApplication
import io.github.hellcatxyz.openlink.ui.screens.HomeScreen
import io.github.hellcatxyz.openlink.ui.screens.PermissionsScreen
import io.github.hellcatxyz.openlink.ui.screens.SettingsScreen
import io.github.hellcatxyz.openlink.ui.screens.WelcomeScreen
import io.github.hellcatxyz.openlink.ui.theme.OpenLinkTheme

/** Destinations. Home is the root; the others are pushed on top of it. */
enum class Route { HOME, SETTINGS, PERMISSIONS }

class Navigator(initial: List<Route>) {
    val stack = mutableStateListOf<Route>().apply { addAll(initial) }
    val current: Route get() = stack.last()
    fun push(route: Route) {
        if (stack.last() != route) stack.add(route)
    }
    fun pop(): Boolean = if (stack.size > 1) {
        stack.removeAt(stack.lastIndex)
        true
    } else {
        false
    }
}

@Composable
fun AppRoot(app: OpenLinkApplication) {
    val theme by app.preferences.theme.collectAsStateWithLifecycle()
    val onboarded by app.preferences.onboarded.collectAsStateWithLifecycle()
    val navigator = rememberSaveable(
        saver = listSaver(save = { it.stack.map(Route::name) }, restore = { Navigator(it.map(Route::valueOf)) }),
    ) { Navigator(listOf(Route.HOME)) }

    OpenLinkTheme(theme) {
        if (!onboarded) {
            WelcomeScreen(onDone = { app.preferences.setOnboarded() })
            return@OpenLinkTheme
        }
        BackHandler(enabled = navigator.stack.size > 1) { navigator.pop() }
        val depth = navigator.stack.size
        AnimatedContent(
            targetState = navigator.current to depth,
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
                    onOpenSettings = { navigator.push(Route.SETTINGS) },
                    onOpenPermissions = { navigator.push(Route.PERMISSIONS) },
                )
                Route.SETTINGS -> SettingsScreen(
                    theme = theme,
                    onThemeChange = app.preferences::setTheme,
                    onBack = { navigator.pop() },
                    onOpenPermissions = { navigator.push(Route.PERMISSIONS) },
                )
                Route.PERMISSIONS -> PermissionsScreen(onBack = { navigator.pop() })
            }
        }
    }
}
