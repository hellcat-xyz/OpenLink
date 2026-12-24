package io.github.hellcatxyz.openlink.spike

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.os.IBinder
import android.os.PowerManager
import android.security.keystore.KeyProperties
import io.github.hellcatxyz.openlink.core.protocol.DeviceKind
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.session.ClientSession
import io.github.hellcatxyz.openlink.core.session.CloseReason
import io.github.hellcatxyz.openlink.core.session.SessionConfig
import io.github.hellcatxyz.openlink.core.session.SessionEvent
import io.github.hellcatxyz.openlink.core.session.SessionState
import java.security.KeyStore
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * M2.1 spike S3 (debug builds only): a `connectedDevice` foreground service that keeps one TLS
 * session to the spike server open and reconnects with backoff. It logs every pong (with power,
 * idle and screen state), every lifecycle change and every network callback, so the log shows
 * whether the phone's 30 s ping timer keeps firing in background, screen-off and Doze.
 * No wake lock is held: the experiment measures what the platform does to an ordinary service.
 */
class SpikeConnectionService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val wake = Channel<String>(Channel.CONFLATED)
    private lateinit var log: SpikeLog
    private var loop: Job? = null
    private var networkCallback: ConnectivityManager.NetworkCallback? = null
    private val power by lazy { getSystemService(PowerManager::class.java) }

    private val stateReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            log.write("broadcast ${intent.action?.substringAfterLast('.')} ${powerState()}")
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        log = SpikeLog(this)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            log.write("stop requested")
            stopSelf()
            return START_NOT_STICKY
        }
        val host = intent?.getStringExtra(EXTRA_HOST)
        val port = intent?.getIntExtra(EXTRA_PORT, 0) ?: 0
        val fp = intent?.getStringExtra(EXTRA_FP)
        startForeground(NOTIFICATION_ID, notification("Starting"), ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        if (host == null || port == 0 || fp == null) {
            log.write("service started without host/port/fp (intent=${intent != null}); stopping")
            stopSelf()
            return START_NOT_STICKY
        }
        if (loop == null) {
            log.write("service started host=$host port=$port ${powerState()}")
            registerObservers()
            loop = scope.launch { connectLoop(host, port, SpikeTls.unhex(fp)) }
        }
        return START_NOT_STICKY
    }

    override fun onDestroy() {
        log.write("service destroyed")
        networkCallback?.let { getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(it) }
        try {
            unregisterReceiver(stateReceiver)
        } catch (e: IllegalArgumentException) {
            // Not registered.
        }
        scope.cancel()
        super.onDestroy()
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        // Called if the platform imposes a time limit on this foreground service type.
        log.write("onTimeout fgsType=$fgsType")
        stopSelf()
    }

    private fun powerState(): String =
        "interactive=${power.isInteractive} idle=${power.isDeviceIdleMode} lightIdle=${power.isDeviceLightIdleMode} " +
            "powerSave=${power.isPowerSaveMode} ignoringOptimizations=${power.isIgnoringBatteryOptimizations(packageName)}"

    private fun registerObservers() {
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_SCREEN_OFF)
            addAction(PowerManager.ACTION_DEVICE_IDLE_MODE_CHANGED)
            addAction(PowerManager.ACTION_DEVICE_LIGHT_IDLE_MODE_CHANGED)
            addAction(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED)
        }
        registerReceiver(stateReceiver, filter, RECEIVER_NOT_EXPORTED)
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                log.write("network available $network")
                wake.trySend("network available")
            }

            override fun onLost(network: Network) {
                log.write("network lost $network")
            }

            override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                val transport = when {
                    caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
                    caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "cellular"
                    caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> "ethernet"
                    else -> "other"
                }
                log.write("network caps $network $transport validated=${caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)}")
            }
        }
        getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(callback)
        networkCallback = callback
    }

    private fun identity(): SpikeTls.FixedKeyManager {
        val keyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        if (!keyStore.containsAlias(ALIAS)) {
            SpikeTls.generate(ALIAS, listOf(KeyProperties.DIGEST_SHA256, KeyProperties.DIGEST_NONE))
            log.write("generated identity ${SpikeTls.hex(SpikeTls.fingerprint(SpikeTls.certificate(ALIAS)))} ${SpikeTls.describeKey(ALIAS)}")
        }
        return SpikeTls.FixedKeyManager(arrayOf(SpikeTls.certificate(ALIAS)), SpikeTls.privateKey(ALIAS))
    }

    private suspend fun connectLoop(host: String, port: Int, serverFp: ByteArray) {
        val hello = Message.Hello("0.1.0-s3", "openlink-s3-phone", DeviceKind.PHONE, "android")
        var backoff = 1
        var attempt = 0
        while (true) {
            attempt++
            val started = System.nanoTime()
            val reason: CloseReason? = try {
                val socket = SpikeTls.connect(host, port, identity(), SpikeTls.PinnedTrustManager(serverFp))
                log.write("attempt $attempt: tls connected in ${(System.nanoTime() - started) / 1_000_000} ms")
                runSession(ClientSession.start(socket, SessionConfig(hello)))
            } catch (e: Exception) {
                log.write("attempt $attempt failed: ${e::class.java.simpleName}: ${e.message?.lineSequence()?.firstOrNull()} ${powerState()}")
                null
            }
            if (reason != null) backoff = 1
            update(if (reason == null) "Waiting to reconnect" else "Disconnected: $reason")
            // Back off, but retry at once when the default network changes.
            val woke = withTimeoutOrNull(backoff.seconds) { wake.receive() }
            log.write("reconnect after ${if (woke != null) "network change" else "${backoff}s backoff"}")
            backoff = (backoff * 2).coerceAtMost(30)
        }
    }

    private suspend fun runSession(session: ClientSession): CloseReason {
        val state = session.state.first { it !is SessionState.AwaitingHello }
        if (state is SessionState.Established) {
            log.write("session established ${powerState()}")
            update("Connected")
            for (event in session.events) {
                when (event) {
                    is SessionEvent.PongReceived -> log.write("pong rtt=${event.rtt.inWholeMilliseconds}ms ${powerState()}")
                    is SessionEvent.PeerError -> log.write("peer error ${event.code}")
                    is SessionEvent.Received -> log.write("received ${event.message.typeName}")
                }
            }
        }
        val reason = session.awaitClosed()
        log.write("session closed reason=$reason ${powerState()}")
        return reason
    }

    private fun update(text: String) {
        getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification(text))
    }

    private fun notification(text: String): Notification {
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(NotificationChannel(CHANNEL, "S3 connectivity spike", NotificationManager.IMPORTANCE_LOW))
        return Notification.Builder(this, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_notify_sync)
            .setContentTitle("OpenLink S3 spike")
            .setContentText(text)
            .setOngoing(true)
            .build()
    }

    companion object {
        const val ACTION_STOP = "io.github.hellcatxyz.openlink.spike.STOP"
        const val EXTRA_HOST = "host"
        const val EXTRA_PORT = "port"
        const val EXTRA_FP = "fp"
        private const val ALIAS = "openlink-s3"
        private const val CHANNEL = "s3"
        private const val NOTIFICATION_ID = 3
    }
}
