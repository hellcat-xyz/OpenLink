package io.github.hellcatxyz.openlink

import android.app.Application
import io.github.hellcatxyz.openlink.settings.Preferences

/** Process-wide objects. Created once per process, used by the activity and the service. */
class OpenLinkApplication : Application() {
    lateinit var preferences: Preferences
        private set

    override fun onCreate() {
        super.onCreate()
        BuildConfigInfo.init(this)
        preferences = Preferences(this)
    }
}
