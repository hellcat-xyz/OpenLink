package io.github.hellcatxyz.openlink.spike

import android.Manifest
import android.content.pm.PackageManager
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.net.InetSocketAddress
import java.net.Socket
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

private const val TAG = "OpenLinkS3"
private fun log(message: String) {
    Log.i(TAG, message)
}

private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
private val context get() = instrumentation.targetContext
private val args get() = InstrumentationRegistry.getArguments()

private fun localNetworkGranted(): Boolean =
    context.checkSelfPermission(Manifest.permission.ACCESS_LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED

private fun grantLocalNetwork() {
    instrumentation.uiAutomation.grantRuntimePermission(context.packageName, Manifest.permission.ACCESS_LOCAL_NETWORK)
}

/** Plain TCP connect, 5 s limit; returns a one-line description and the elapsed time. */
private fun tcp(host: String, port: Int): Pair<Boolean, String> {
    val started = System.nanoTime()
    return try {
        Socket().use { it.connect(InetSocketAddress(host, port), 5_000) }
        true to "connected in ${(System.nanoTime() - started) / 1_000_000} ms"
    } catch (e: Exception) {
        false to "${e::class.java.simpleName}: ${e.message} after ${(System.nanoTime() - started) / 1_000_000} ms"
    }
}

/**
 * Spike S3: what `ACCESS_LOCAL_NETWORK` gates for an app targeting API 37. Run with the
 * permission revoked (`scripts/spike-s3.ps1` does this); the test grants it itself halfway.
 */
@RunWith(AndroidJUnit4::class)
class S3LocalNetworkTest {
    @Test
    fun localNetworkPermissionGatesLanButNotLoopback() {
        // Runs only from scripts/spike-s3.ps1, which passes the server port.
        assumeTrue("s3Port not set; run scripts/spike-s3.ps1", args.getString("s3Port") != null)
        val lanHost = args.getString("s3Host") ?: "10.0.2.2"
        val port = args.getString("s3Port")?.toIntOrNull() ?: error("s3Port is not a number")
        log("device ${Build.MANUFACTURER} ${Build.MODEL} sdk ${Build.VERSION.SDK_INT} targetSdk ${context.applicationInfo.targetSdkVersion}")
        val initiallyGranted = localNetworkGranted()
        log("ACCESS_LOCAL_NETWORK granted at start: $initiallyGranted")
        var deniedLan: Pair<Boolean, String>? = null
        if (!initiallyGranted) {
            deniedLan = tcp(lanHost, port)
            log("without permission: LAN $lanHost:$port -> ${deniedLan.second}")
            log("without permission: loopback 127.0.0.1:$port (adb reverse) -> ${tcp("127.0.0.1", port).second}")
            log("without permission: NSD -> ${discover(5)}")
            grantLocalNetwork()
            log("granted ACCESS_LOCAL_NETWORK through UiAutomation; now ${localNetworkGranted()}")
        }
        val grantedLan = tcp(lanHost, port)
        log("with permission: LAN $lanHost:$port -> ${grantedLan.second}")
        assertTrue("LAN connection failed with the permission granted: ${grantedLan.second}", grantedLan.first)
        if (deniedLan != null) assertTrue("LAN connection succeeded without the permission", !deniedLan.first)
    }
}

/** Browses `_openlink._tcp` for `s3NsdSeconds` (default 20) and logs what it finds. */
private fun discover(seconds: Long): String {
    val nsd = context.getSystemService(NsdManager::class.java)
    val executor = Executors.newSingleThreadExecutor()
    val results = mutableListOf<String>()
    val started = CountDownLatch(1)
    val listener = object : NsdManager.DiscoveryListener {
        override fun onDiscoveryStarted(serviceType: String) {
            synchronized(results) { results += "started" }
            started.countDown()
        }

        override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
            synchronized(results) { results += "start failed code=$errorCode" }
            started.countDown()
        }

        override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {
            synchronized(results) { results += "stop failed code=$errorCode" }
        }

        override fun onDiscoveryStopped(serviceType: String) {
            synchronized(results) { results += "stopped" }
        }

        override fun onServiceFound(info: NsdServiceInfo) {
            val t = System.nanoTime()
            synchronized(results) { results += "found ${info.serviceName}" }
            nsd.registerServiceInfoCallback(info, executor, object : NsdManager.ServiceInfoCallback {
                override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) {
                    synchronized(results) { results += "resolve failed code=$errorCode" }
                }

                override fun onServiceUpdated(info: NsdServiceInfo) {
                    val txt = info.attributes.mapValues { (k, v) -> v?.decodeToString()?.let { if (k == "id") it.take(8) else it } }
                    synchronized(results) {
                        results += "resolved ${info.serviceName} host=${info.hostname} addrs=${info.hostAddresses} port=${info.port} txt=$txt in ${(System.nanoTime() - t) / 1_000_000} ms"
                    }
                }

                override fun onServiceLost() {
                    synchronized(results) { results += "lost ${info.serviceName}" }
                }

                override fun onServiceInfoCallbackUnregistered() = Unit
            })
        }

        override fun onServiceLost(info: NsdServiceInfo) {
            synchronized(results) { results += "lost ${info.serviceName}" }
        }
    }
    return try {
        nsd.discoverServices("_openlink._tcp", NsdManager.PROTOCOL_DNS_SD, listener)
        started.await(5, TimeUnit.SECONDS)
        Thread.sleep(seconds * 1000)
        try {
            nsd.stopServiceDiscovery(listener)
        } catch (e: IllegalArgumentException) {
            // Discovery never started.
        }
        Thread.sleep(300)
        synchronized(results) { results.joinToString("; ").ifEmpty { "no callbacks" } }
    } catch (e: Exception) {
        "${e::class.java.simpleName}: ${e.message}"
    } finally {
        executor.shutdown()
    }
}

/** Spike S2 on the phone: NSD discovery of the PC's advertisement (manual, physical device). */
@RunWith(AndroidJUnit4::class)
class S3NsdDiscoveryTest {
    @Test
    fun discoverOpenLinkServices() {
        assumeTrue("s3NsdSeconds not set; run scripts/spike-s3.ps1 -Nsd", args.getString("s3NsdSeconds") != null)
        if (!localNetworkGranted()) grantLocalNetwork()
        val seconds = args.getString("s3NsdSeconds")?.toLongOrNull() ?: 20
        val result = discover(seconds)
        log("NSD _openlink._tcp for $seconds s -> $result")
        assertTrue("discovery did not start: $result", result.startsWith("started"))
    }
}
