package io.github.hellcatxyz.openlink

import android.content.ClipboardManager
import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.lifecycle.lifecycleScope
import io.github.hellcatxyz.openlink.ui.AppRoot
import io.github.hellcatxyz.openlink.ui.Route
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private val app get() = application as OpenLinkApplication

    /** A screen another component asked to open (the clipboard notification). */
    val requestedRoute = MutableStateFlow<Route?>(null)

    // Registered only while this activity is resumed; reads happen only with window focus,
    // which is when Android allows them (no background clipboard access).
    private val clipListener = ClipboardManager.OnPrimaryClipChangedListener {
        if (hasWindowFocus()) lifecycleScope.launch { app.clipboard.onFocusedClipboardChange() }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        handle(intent)
        setContent { AppRoot(app, requestedRoute) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        handle(intent)
    }

    private fun handle(intent: Intent?) {
        when (intent?.action) {
            ACTION_OPEN_CLIPBOARD -> requestedRoute.value = Route.CLIPBOARD
            ACTION_OPEN_FILES -> requestedRoute.value = Route.FILES
            ACTION_OPEN_WEBCAM -> requestedRoute.value = Route.WEBCAM
        }
    }

    override fun onResume() {
        super.onResume()
        app.notifications.refreshAccess()
        getSystemService(ClipboardManager::class.java)?.addPrimaryClipChangedListener(clipListener)
    }

    override fun onPause() {
        getSystemService(ClipboardManager::class.java)?.removePrimaryClipChangedListener(clipListener)
        super.onPause()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        // Text copied in another app while OpenLink was in the background, sent only if the user
        // enabled "Send copies while OpenLink is open".
        if (hasFocus) lifecycleScope.launch { app.clipboard.onFocusedClipboardChange() }
    }

    companion object {
        const val ACTION_OPEN_CLIPBOARD = "io.github.hellcatxyz.openlink.action.OPEN_CLIPBOARD"
        const val ACTION_OPEN_FILES = "io.github.hellcatxyz.openlink.action.OPEN_FILES"
        const val ACTION_OPEN_WEBCAM = "io.github.hellcatxyz.openlink.action.OPEN_WEBCAM"
    }
}
