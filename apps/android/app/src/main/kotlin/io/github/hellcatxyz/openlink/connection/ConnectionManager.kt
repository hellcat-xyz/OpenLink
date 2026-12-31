package io.github.hellcatxyz.openlink.connection

import io.github.hellcatxyz.openlink.screen.ScreenConnector

import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
import androidx.core.content.ContextCompat
import io.github.hellcatxyz.openlink.BuildConfigInfo
import io.github.hellcatxyz.openlink.core.connection.ReconnectPolicy
import io.github.hellcatxyz.openlink.core.pairing.PairResult
import io.github.hellcatxyz.openlink.core.pairing.PairingClient
import io.github.hellcatxyz.openlink.core.pairing.PcAddress
import io.github.hellcatxyz.openlink.core.pairing.QrPayload
import io.github.hellcatxyz.openlink.core.protocol.Capabilities
import io.github.hellcatxyz.openlink.clipboard.ClipboardShare
import io.github.hellcatxyz.openlink.core.features.PhoneEffective
import io.github.hellcatxyz.openlink.core.protocol.DeviceKind
import io.github.hellcatxyz.openlink.core.protocol.FeatureState
import io.github.hellcatxyz.openlink.notifications.NotificationHub
import io.github.hellcatxyz.openlink.trust.PcPermissions
import io.github.hellcatxyz.openlink.core.protocol.GoodbyeReason
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.PairRejectReason
import io.github.hellcatxyz.openlink.core.session.ClientSession
import io.github.hellcatxyz.openlink.core.session.CloseReason
import io.github.hellcatxyz.openlink.core.session.SessionConfig
import io.github.hellcatxyz.openlink.core.session.SessionState
import io.github.hellcatxyz.openlink.core.transport.Alpn
import io.github.hellcatxyz.openlink.core.transport.Fingerprints
import io.github.hellcatxyz.openlink.core.transport.PinMismatchException
import io.github.hellcatxyz.openlink.core.transport.TlsTransport
import io.github.hellcatxyz.openlink.identity.Identity
import io.github.hellcatxyz.openlink.permissions.AppPermission
import io.github.hellcatxyz.openlink.trust.TrustRepository
import io.github.hellcatxyz.openlink.trust.TrustedPc
import java.io.IOException
import java.net.SocketTimeoutException
import javax.net.ssl.SSLException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** What the connection to the trusted PC is doing. Every state reflects a real condition. */
sealed interface LinkState {
    data object NotPaired : LinkState
    data class IdentityUnavailable(val reason: String) : LinkState
    data class PermissionRequired(val pc: TrustedPc) : LinkState
    data class Discovering(val pc: TrustedPc) : LinkState
    data class Connecting(val pc: TrustedPc, val address: String) : LinkState
    data class Connected(val pc: TrustedPc, val address: String, val sinceMs: Long) : LinkState
    data class Reconnecting(val pc: TrustedPc, val retryAtMs: Long, val problem: Problem) : LinkState

    /** The user disconnected (here or on the PC); no automatic reconnection until Connect. */
    data class Paused(val pc: TrustedPc, val byPc: Boolean) : LinkState

    /** The PC refused this phone repeatedly (`access_denied`): it no longer trusts it. */
    data class Refused(val pc: TrustedPc) : LinkState
}

/** Why the last attempt failed, phrased for the user. */
enum class Problem(val message: String) {
    NOT_FOUND("PC not found on this network"),
    UNREACHABLE("PC did not answer"),
    WRONG_PC("A different device answered at the PC's address"),
    REFUSED("The PC refused the connection"),
    TIMEOUT("Connection timed out"),
    DROPPED("Connection lost"),
}

sealed interface PairingState {
    data object Idle : PairingState
    data class Connecting(val pcName: String) : PairingState
    data class Verify(val pcName: String, val sas: String) : PairingState
    data class Done(val pcName: String) : PairingState
    data class Failed(val title: String, val detail: String) : PairingState
}

/**
 * Owns the phone's single connection. Created once per process by the Application; screens and
 * the foreground service only observe [link] and [pairing], so activity recreation cannot
 * create a second connection.
 */
class ConnectionManager(
    private val context: Context,
    private val trust: TrustRepository,
    private val identity: () -> Identity?,
    identityError: String?,
    private val notifications: NotificationHub,
    private val clipboard: ClipboardShare,
    private val files: io.github.hellcatxyz.openlink.files.FileTransfers,
    private val media: io.github.hellcatxyz.openlink.media.MediaHub,
    private val ringer: io.github.hellcatxyz.openlink.ring.Ringer,
    private val screen: io.github.hellcatxyz.openlink.screen.ScreenShare,
    private val webcam: io.github.hellcatxyz.openlink.webcam.WebcamShare,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val discovery = Discovery(context)
    internal val galleryAccess = io.github.hellcatxyz.openlink.gallery.GalleryAccess(context)
    private val policy = ReconnectPolicy()
    private val wake = Channel<Unit>(Channel.CONFLATED)

    private val _link = MutableStateFlow<LinkState>(
        identityError?.let { LinkState.IdentityUnavailable(it) } ?: LinkState.NotPaired,
    )
    val link: StateFlow<LinkState> = _link.asStateFlow()

    private val _pairing = MutableStateFlow<PairingState>(PairingState.Idle)
    val pairing: StateFlow<PairingState> = _pairing.asStateFlow()

    private val _effective = MutableStateFlow(PhoneEffective())
    /** Feature access in effect for the current session (all off while disconnected). */
    val effective: StateFlow<PhoneEffective> = _effective.asStateFlow()

    private val _peerFeatures = MutableStateFlow<FeatureState?>(null)
    /** The PC's latest `feature_state` in the current session, or null. */
    val peerFeatures: StateFlow<FeatureState?> = _peerFeatures.asStateFlow()

    private val _peerSupportsFeatures = MutableStateFlow(true)
    /** False when the connected PC's app predates notifications and clipboard. */
    val peerSupportsFeatures: StateFlow<Boolean> = _peerSupportsFeatures.asStateFlow()

    /** Changes the feature permissions for the paired PC. Returns false if they could not be saved. */
    fun setPermissions(change: (PcPermissions) -> PcPermissions): Boolean {
        val pc = currentPc() ?: return false
        return trust.setPermissions(pc.id, change(pc.permissions))
    }

    private var loop: Job? = null
    private var pairJob: Job? = null
    private var pairDecision: CompletableDeferred<Boolean>? = null
    @Volatile private var session: ClientSession? = null

    init {
        context.getSystemService(ConnectivityManager::class.java)?.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                policy.reset()
                wake.trySend(Unit)
            }
        })
    }

    private fun currentPc(): TrustedPc? = trust.pcs.value.firstOrNull()

    /** Starts (or nudges) automatic connection to the trusted PC. Idempotent. */
    fun ensureRunning() {
        if (_link.value is LinkState.IdentityUnavailable) return
        val pc = currentPc()
        if (pc == null) {
            _link.value = LinkState.NotPaired
            stopService()
            return
        }
        if (!pc.autoConnect) {
            if (_link.value !is LinkState.Connected) _link.value = LinkState.Paused(pc, byPc = false)
            return
        }
        if (loop?.isActive == true) {
            wake.trySend(Unit)
            return
        }
        startService()
        loop = scope.launch { connectLoop() }
    }

    private fun startService() {
        try {
            ContextCompat.startForegroundService(context, Intent(context, ConnectionService::class.java))
        } catch (e: IllegalStateException) {
            // Android refuses to start foreground services from the background; the next time the
            // app is opened, ensureRunning() starts it. The connection itself continues.
        }
    }

    private fun stopService() {
        context.stopService(Intent(context, ConnectionService::class.java))
    }

    private fun hello(capabilities: List<String>) = Message.Hello(
        appVersion = BuildConfigInfo.versionName().take(32).ifEmpty { "0" },
        deviceName = DeviceReporter.deviceName(context),
        deviceKind = DeviceKind.PHONE,
        platform = "android",
        capabilities = capabilities,
    )

    private suspend fun connectLoop() {
        var refusals = 0
        while (true) {
            val pc = currentPc() ?: run {
                _link.value = LinkState.NotPaired
                return
            }
            if (!pc.autoConnect) {
                _link.value = LinkState.Paused(pc, byPc = false)
                return
            }
            if (!AppPermission.LOCAL_NETWORK.isGranted(context)) {
                _link.value = LinkState.PermissionRequired(pc)
                wake.receive()
                continue
            }
            val me = identity() ?: return
            val expected = Fingerprints.fromDeviceId(pc.id) ?: return
            _link.value = LinkState.Discovering(pc)
            val discovered = discovery.find(pc.id)
            val candidates = (discovered.map { it.toString() } + pc.addresses).distinct()
            var problem = if (candidates.isEmpty()) Problem.NOT_FOUND else Problem.UNREACHABLE
            for (text in candidates) {
                val address = PcAddress.parse(text) ?: continue
                _link.value = LinkState.Connecting(pc, text)
                val socket = try {
                    TlsTransport.connect(address.address, address.port, expected, me.keyManager(), Alpn.TRUSTED)
                } catch (e: PinMismatchException) {
                    problem = Problem.WRONG_PC
                    continue
                } catch (e: SocketTimeoutException) {
                    problem = Problem.TIMEOUT
                    continue
                } catch (e: SSLException) {
                    problem = Problem.REFUSED
                    continue
                } catch (e: IOException) {
                    continue
                }
                val connectTo: suspend (String) -> javax.net.ssl.SSLSocket = { alpn -> TlsTransport.connect(address.address, address.port, expected, me.keyManager(), alpn) }
                val connectScreen: ScreenConnector = { connecting ->
                    TlsTransport.connect(address.address, address.port, expected, me.keyManager(), Alpn.SCREEN, onConnecting = connecting)
                }
                val connectGallery: ScreenConnector = { connecting ->
                    TlsTransport.connect(address.address, address.port, expected, me.keyManager(), Alpn.GALLERY, onConnecting = connecting)
                }
                val connectWebcam: ScreenConnector = { connecting ->
                    TlsTransport.connect(address.address, address.port, expected, me.keyManager(), io.github.hellcatxyz.openlink.core.webcam.WebcamPreface.ALPN, onConnecting = connecting)
                }
                when (val end = runSession(pc, text, socket, connectTo, connectScreen, connectGallery, connectWebcam)) {
                    SessionEnd.Unpaired -> {
                        trust.remove(pc.id)
                        _link.value = LinkState.NotPaired
                        stopService()
                        return
                    }
                    SessionEnd.PausedByPc -> {
                        trust.update(pc.id) { it.copy(autoConnect = false) }
                        _link.value = LinkState.Paused(pc, byPc = true)
                        stopService()
                        return
                    }
                    SessionEnd.Local -> return
                    SessionEnd.Refused -> problem = Problem.REFUSED
                    SessionEnd.Dropped -> {
                        problem = Problem.DROPPED
                        refusals = 0
                    }
                }
                break
            }
            // A PC that no longer trusts this phone answers every handshake with access_denied,
            // seen on the first read (specification §9). After three in a row, stop retrying.
            if (problem == Problem.REFUSED) {
                refusals++
                if (refusals >= 3) {
                    _link.value = LinkState.Refused(pc)
                    stopService()
                    return
                }
            } else if (problem != Problem.DROPPED) {
                refusals = 0
            }
            val wait = policy.nextDelay()
            _link.value = LinkState.Reconnecting(pc, System.currentTimeMillis() + wait.inWholeMilliseconds, problem)
            withTimeoutOrNull(wait) { wake.receive() }
        }
    }

    private enum class SessionEnd { Unpaired, PausedByPc, Local, Refused, Dropped }

    private suspend fun runSession(
        pc: TrustedPc,
        address: String,
        socket: javax.net.ssl.SSLSocket,
        connectTo: suspend (String) -> javax.net.ssl.SSLSocket,
        connectScreen: ScreenConnector,
        connectGallery: ScreenConnector,
        connectWebcam: ScreenConnector,
    ): SessionEnd {
        val fileConnection: suspend () -> javax.net.ssl.SSLSocket = { connectTo(Alpn.FILE) }
        val config = SessionConfig(
            localHello = hello(
                listOf(Capabilities.DEVICE_INFO, Capabilities.BATTERY, Capabilities.FEATURES, Capabilities.NOTIFICATIONS, Capabilities.CLIPBOARD, Capabilities.FILES, Capabilities.REPLIES, Capabilities.MEDIA, Capabilities.RING, Capabilities.SCREEN, Capabilities.GALLERY, Capabilities.EXPLORER, Capabilities.EXPLORER_RESUME, Capabilities.WEBCAM),
            ),
        )
        val active = ClientSession.start(socket, config)
        session = active
        val established = active.state.first { it !is SessionState.AwaitingHello }
        if (established is SessionState.Established) {
            policy.reset()
            val now = System.currentTimeMillis()
            trust.update(pc.id) { it.copy(addresses = (listOf(address) + it.addresses).distinct().take(8), lastConnectedMs = now, name = established.peer.deviceName) }
            _link.value = LinkState.Connected(currentPc() ?: pc, address, now)
            val reporter = scope.launch { report(active) }
            val unpairWatch = scope.launch {
                active.peerUnpaired.first { it }
                trust.remove(pc.id)
            }
            val peerCaps = established.peer.capabilities
            _peerSupportsFeatures.value = Capabilities.FEATURES in peerCaps
            clipboard.attach(active, established.peer.deviceName)
            files.attach(active, established.peer.deviceName, fileConnection)
            screen.attach(active, established.peer.deviceName, connectScreen)
            webcam.attach(active, established.peer.deviceName, connectWebcam) {
                trust.pcs.value.any { it.id == pc.id && it.permissions.shareWebcam } &&
                    active.peerFeatures.value?.webcamReceive == true && Capabilities.WEBCAM in peerCaps
            }
            val peerState = scope.launch { active.peerFeatures.collect { _peerFeatures.value = if (Capabilities.FEATURES in peerCaps) it else null } }
            val gallery = io.github.hellcatxyz.openlink.gallery.GallerySession(
                context.contentResolver, active, galleryAccess,
                { Capabilities.GALLERY in peerCaps && Capabilities.FEATURES in peerCaps &&
                    trust.pcs.value.any { it.id == pc.id && it.permissions.shareGallery } &&
                    !active.peerUnpaired.value && active.state.value is SessionState.Established },
                connectGallery, files,
            )
            val explorer = io.github.hellcatxyz.openlink.files.ExplorerSession(
                context, pc.id, trust, {
                    Capabilities.EXPLORER in peerCaps && Capabilities.FEATURES in peerCaps &&
                        !active.peerUnpaired.value && active.state.value is SessionState.Established
                }, connectGallery, Capabilities.EXPLORER_RESUME in peerCaps,
            )
            val features = scope.launch {
                FeatureLink(active, pc.id, peerCaps, trust, notifications, clipboard, files, media, ringer, screen, webcam, gallery, galleryAccess, explorer) { _effective.value = it }.run()
            }
            val reason = active.awaitClosed()
            reporter.cancel()
            unpairWatch.cancel()
            features.cancel()
            peerState.cancel()
            features.join()
            clipboard.detach(active)
            files.detach(active)
            screen.detach(active)
            webcam.detach(active)
            _effective.value = PhoneEffective()
            _peerFeatures.value = null
            _peerSupportsFeatures.value = true
            session = null
            return when {
                active.peerUnpaired.value -> SessionEnd.Unpaired
                reason is CloseReason.PeerGoodbye && reason.reason == GoodbyeReason.UNPAIRED -> SessionEnd.Unpaired
                reason is CloseReason.PeerGoodbye && reason.reason == GoodbyeReason.DISCONNECTED -> SessionEnd.PausedByPc
                reason == CloseReason.LocalShutdown -> SessionEnd.Local
                else -> SessionEnd.Dropped
            }
        }
        session = null
        // Closed before hello: the PC rejected this identity after the handshake (access_denied).
        val reason = (established as SessionState.Closed).reason
        return if (reason is CloseReason.Io || reason == CloseReason.PeerClosed) SessionEnd.Refused else SessionEnd.Dropped
    }

    /**
     * Sends device info once and battery on change: charging changes at once, level-only changes
     * at most every 30 s (specification §11.3). Event-driven from ACTION_BATTERY_CHANGED.
     */
    private suspend fun report(active: ClientSession) {
        active.send(DeviceReporter.deviceInfo())
        var last: Message.Battery? = null
        var lastSentAt = 0L
        DeviceReporter.batteryUpdates(context).collect { battery ->
            val now = System.currentTimeMillis()
            val previous = last
            val urgent = previous == null || previous.charging != battery.charging || previous.plugged != battery.plugged
            if (urgent || (battery.level != previous.level && now - lastSentAt >= 30_000)) {
                active.send(battery)
                last = battery
                lastSentAt = now
            }
        }
    }

    /** The user tapped Connect: re-enable automatic connection. */
    fun connect() {
        val pc = currentPc() ?: return
        trust.update(pc.id) { it.copy(autoConnect = true) }
        policy.reset()
        ensureRunning()
    }

    /** The user tapped Disconnect: end the session and stay disconnected until Connect. */
    fun disconnect() {
        val pc = currentPc() ?: return
        trust.update(pc.id) { it.copy(autoConnect = false) }
        scope.launch {
            session?.closeWith(GoodbyeReason.DISCONNECTED)
            loop?.cancel()
            _link.value = LinkState.Paused(currentPc() ?: pc, byPc = false)
            stopService()
        }
    }

    /** Adds a manually entered address (`192.168.1.20:4716`) for the trusted PC and retries. */
    fun addAddress(text: String): Boolean {
        val pc = currentPc() ?: return false
        val address = PcAddress.parse(text.trim()) ?: return false
        trust.update(pc.id) { it.copy(addresses = (listOf(address.toString()) + it.addresses).distinct().take(8), autoConnect = true) }
        policy.reset()
        ensureRunning()
        wake.trySend(Unit)
        return true
    }

    /** Removes the PC: tells it to unpair when connected, then forgets it locally (§9). */
    fun forget() {
        val pc = currentPc() ?: return
        scope.launch {
            val active = session
            if (active != null) {
                active.send(Message.Unpair)
                withTimeoutOrNull(2_000) { active.awaitClosed() } ?: active.closeWith(GoodbyeReason.UNPAIRED)
            }
            loop?.cancel()
            trust.remove(pc.id)
            // Feature data of this PC goes with it.
            clipboard.discardReceived()
            _link.value = LinkState.NotPaired
            stopService()
        }
    }

    // ----- Pairing -----

    /** Pairs with the PC in [payload] (scanned QR). Replaces any trusted PC once accepted. */
    fun pair(payload: QrPayload) {
        val me = identity() ?: return
        pairJob?.cancel()
        val decision = CompletableDeferred<Boolean>()
        pairDecision = decision
        _pairing.value = PairingState.Connecting(payload.name)
        pairJob = scope.launch {
            val result = pairOnce(payload, me, decision)
            payload.wipe()
            _pairing.value = when (result) {
                is PairResult.Accepted -> {
                    val name = result.pcHello.deviceName
                    try {
                        // Written before this phone reconnects as trusted (§8.3).
                        trust.upsert(TrustedPc(Fingerprints.deviceId(payload.pc), name, System.currentTimeMillis(), payload.addresses.map { it.toString() }))
                        loop?.cancel()
                        loop = null
                        ensureRunning()
                        PairingState.Done(name)
                    } catch (e: IOException) {
                        PairingState.Failed("Pairing could not be saved", "The PC paired, but this phone could not save it. Pair again.")
                    }
                }
                is PairResult.Rejected -> when (result.reason) {
                    PairRejectReason.USER_REJECTED -> PairingState.Failed("Pairing rejected on the PC", "If the codes matched, show a new code on the PC and scan it again.")
                    PairRejectReason.TIMEOUT -> PairingState.Failed("No decision on the PC", "The request timed out. Show a new code on the PC and scan it again.")
                    PairRejectReason.WINDOW_CLOSED -> PairingState.Failed("The PC closed pairing", "Select Pair a device on the PC again.")
                    PairRejectReason.INTERNAL -> PairingState.Failed("The PC could not save this phone", "Try again; check the PC's disk space.")
                }
                PairResult.Failed -> PairingState.Failed("Pairing code expired", "Show a new code on the PC and scan it again.")
                PairResult.Busy -> PairingState.Failed("Another device is pairing", "If your PC shows a code that does not match, reject it, then try again.")
                PairResult.Cancelled -> PairingState.Idle
                PairResult.Timeout -> PairingState.Failed("No answer from the PC", "Check that both devices are on the same network.")
                is PairResult.Broken -> PairingState.Failed("Connection lost", "Check that both devices are on the same network, then scan the code again.")
            }
        }
    }

    private suspend fun pairOnce(payload: QrPayload, me: Identity, decision: CompletableDeferred<Boolean>): PairResult {
        if (payload.addresses.isEmpty()) return PairResult.Broken("no address")
        var last: PairResult = PairResult.Broken("unreachable")
        repeat(3) { round ->
            for (address in payload.addresses) {
                val socket = try {
                    TlsTransport.connect(address.address, address.port, payload.pc, me.keyManager(), Alpn.PAIRING)
                } catch (e: PinMismatchException) {
                    return PairResult.Broken("wrong PC")
                } catch (e: SSLException) {
                    // The PC refuses unknown certificates once its window closed (§8.3).
                    last = PairResult.Failed
                    continue
                } catch (e: IOException) {
                    continue
                }
                val result = PairingClient().run(socket, payload, me.fingerprint, hello(emptyList()), { sas ->
                    _pairing.value = PairingState.Verify(payload.name, sas)
                }, decision)
                if (result != PairResult.Busy) return result
                last = result
                delay(2_000)
            }
            if (round < 2 && last !is PairResult.Busy) delay(1_000)
        }
        return last
    }

    /** The user cancelled on the phone. */
    fun cancelPairing() {
        pairDecision?.complete(false)
        _pairing.value = PairingState.Idle
    }

    fun dismissPairing() {
        _pairing.value = PairingState.Idle
    }
}
