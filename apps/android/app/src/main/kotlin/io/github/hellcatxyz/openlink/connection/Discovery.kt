package io.github.hellcatxyz.openlink.connection

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import io.github.hellcatxyz.openlink.core.pairing.PcAddress
import java.net.InetAddress
import kotlin.coroutines.resume
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull

/**
 * Finds addresses of a trusted PC through mDNS (`_openlink._tcp`, TXT `id`). Results are
 * untrusted hints: the TLS pin decides whether the PC is real (specification §10).
 */
class Discovery(context: Context) {
    private val nsd = context.getSystemService(NsdManager::class.java)

    /** Addresses announced for [pcId] within [timeoutMs], or empty. Never throws. */
    suspend fun find(pcId: String, timeoutMs: Long = 4_000): List<PcAddress> {
        val manager = nsd ?: return emptyList()
        val found = CompletableDeferred<List<PcAddress>>()
        val candidates = ArrayList<NsdServiceInfo>()
        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(serviceType: String) {}
            override fun onDiscoveryStopped(serviceType: String) {}
            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                found.complete(emptyList())
            }
            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {}
            override fun onServiceLost(service: NsdServiceInfo) {}
            override fun onServiceFound(service: NsdServiceInfo) {
                // Instance names carry the first 8 characters of the device ID (lower case).
                if (service.serviceName.equals("openlink-" + pcId.take(8), ignoreCase = true)) {
                    synchronized(candidates) { candidates.add(service) }
                }
            }
        }
        return try {
            manager.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, listener)
            withTimeoutOrNull(timeoutMs) {
                while (true) {
                    val next = synchronized(candidates) { candidates.removeFirstOrNull() }
                    if (next != null) {
                        val resolved = resolve(manager, next)
                        if (resolved != null && resolved.first == pcId) return@withTimeoutOrNull resolved.second
                    } else {
                        kotlinx.coroutines.delay(150)
                    }
                    if (found.isCompleted) return@withTimeoutOrNull found.await()
                }
                @Suppress("UNREACHABLE_CODE")
                emptyList()
            } ?: emptyList()
        } catch (e: Exception) {
            emptyList()
        } finally {
            try {
                manager.stopServiceDiscovery(listener)
            } catch (e: IllegalArgumentException) {
                // Not started.
            }
        }
    }

    @Suppress("DEPRECATION")
    private suspend fun resolve(manager: NsdManager, service: NsdServiceInfo): Pair<String, List<PcAddress>>? =
        withTimeoutOrNull(2_000) {
            suspendCancellableCoroutine { cont ->
                manager.resolveService(service, object : NsdManager.ResolveListener {
                    override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                        if (cont.isActive) cont.resume(null)
                    }

                    override fun onServiceResolved(info: NsdServiceInfo) {
                        val id = info.attributes["id"]?.decodeToString()
                        val hosts: List<InetAddress> = if (Build.VERSION.SDK_INT >= 34) info.hostAddresses else listOfNotNull(info.host)
                        val addresses = hosts.filterIsInstance<java.net.Inet4Address>().map { PcAddress(it, info.port) }
                        if (cont.isActive) cont.resume(id?.let { it to addresses })
                    }
                })
            }
        }

    private companion object {
        const val SERVICE_TYPE = "_openlink._tcp."
    }
}
