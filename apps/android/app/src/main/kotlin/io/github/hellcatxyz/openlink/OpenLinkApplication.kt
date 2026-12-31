package io.github.hellcatxyz.openlink

import android.app.Application
import io.github.hellcatxyz.openlink.clipboard.ClipboardShare
import io.github.hellcatxyz.openlink.connection.ConnectionManager
import io.github.hellcatxyz.openlink.identity.Identity
import io.github.hellcatxyz.openlink.identity.IdentityResult
import io.github.hellcatxyz.openlink.identity.KeystoreIdentity
import io.github.hellcatxyz.openlink.notifications.NotificationHub
import io.github.hellcatxyz.openlink.settings.Preferences
import io.github.hellcatxyz.openlink.trust.TrustRepository

/** Process-wide objects. Created once per process, shared by the activity and the services. */
class OpenLinkApplication : Application() {
    lateinit var preferences: Preferences
        private set
    lateinit var trust: TrustRepository
        private set
    lateinit var connections: ConnectionManager
        private set
    lateinit var notifications: NotificationHub
        private set
    lateinit var clipboard: ClipboardShare
        private set
    lateinit var files: io.github.hellcatxyz.openlink.files.FileTransfers
        private set
    lateinit var media: io.github.hellcatxyz.openlink.media.MediaHub
        private set
    lateinit var ringer: io.github.hellcatxyz.openlink.ring.Ringer
        private set
    lateinit var webcam: io.github.hellcatxyz.openlink.webcam.WebcamShare
        private set
    lateinit var screen: io.github.hellcatxyz.openlink.screen.ScreenShare
        private set

    /** This phone's identity, or null if Keystore failed (see [identityError]). */
    var identity: Identity? = null
        private set
    var identityError: String? = null
        private set

    override fun onCreate() {
        super.onCreate()
        if (android.os.Process.isIsolated()) return
        BuildConfigInfo.init(this)
        preferences = Preferences(this)
        trust = TrustRepository(this)
        notifications = NotificationHub(this, preferences)
        clipboard = ClipboardShare(this, trust)
        files = io.github.hellcatxyz.openlink.files.FileTransfers(this)
        media = io.github.hellcatxyz.openlink.media.MediaHub(this, notifications)
        ringer = io.github.hellcatxyz.openlink.ring.Ringer(this)
        screen = io.github.hellcatxyz.openlink.screen.ScreenShare(this)
        webcam = io.github.hellcatxyz.openlink.webcam.WebcamShare(this)
        when (val result = KeystoreIdentity.loadOrCreate()) {
            is IdentityResult.Ready -> identity = result.identity
            is IdentityResult.Unavailable -> identityError = result.reason
        }
        connections = ConnectionManager(this, trust, { identity }, identityError, notifications, clipboard, files, media, ringer, screen, webcam)
    }
}
