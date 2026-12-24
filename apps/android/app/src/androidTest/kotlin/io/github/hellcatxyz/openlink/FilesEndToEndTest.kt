package io.github.hellcatxyz.openlink

import android.content.ContentResolver
import android.content.ContentValues
import android.net.Uri
import android.os.Debug
import android.provider.MediaStore
import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hellcatxyz.openlink.connection.LinkState
import io.github.hellcatxyz.openlink.files.Direction
import io.github.hellcatxyz.openlink.files.Phase
import io.github.hellcatxyz.openlink.files.TransferUi
import java.io.File
import java.security.MessageDigest
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Phone side of the file-transfer end-to-end run against the running desktop app
 * (`apps/desktop/scripts/ui-scenarios/files.mjs`): real app objects, real session and data
 * connections, MediaStore sources and destinations. For each size the phone sends a synthetic
 * file to the PC, then receives the PC's copy back, and logs SHA-256, duration and its own CPU
 * time under the tag `OpenLinkE2E`. Synthetic data only; every file is deleted afterwards.
 */
@RunWith(AndroidJUnit4::class)
class FilesEndToEndTest {
    @Test
    fun transfers(): Unit = runBlocking {
        val args = InstrumentationRegistry.getArguments()
        assumeTrue("run by files.mjs", args.getString("e2e") == "files")
        androidx.test.core.app.ActivityScenario.launch(MainActivity::class.java)
        val app = InstrumentationRegistry.getInstrumentation().targetContext.applicationContext as OpenLinkApplication
        val resolver = app.contentResolver
        val states = kotlinx.coroutines.CoroutineScope(kotlinx.coroutines.Dispatchers.Default).launch {
            app.connections.link.collect { log("LINK ${it::class.simpleName}") }
        }
        withTimeout(180_000) { app.connections.link.first { it is LinkState.Connected } }
        states.cancel()
        log("CONNECTED")
        assertTrue(app.connections.setPermissions { it.copy(filesSend = true, filesReceive = true, clipboardReceive = true) })
        withTimeout(120_000) { app.connections.effective.first { it.filesToPc && it.filesFromPc } }
        log("READY")
        val run = args.getString("run") ?: "run"
        val sizes = (args.getString("sizes") ?: "1048576").split(',').map { it.trim().toLong() }
        for (size in sizes) {
            val (source, sha) = createSource(resolver, "openlink-e2e-$run-$size.bin", size)
            log("SOURCE $size $sha")
            val id = app.files.send(app.files.describe(listOf(source)).getOrThrow()).getOrThrow()
            log("OFFERED $id $size $sha")
            val (sent, sendMs, sendCpu) = measure(app, id)
            log("SENT $id ${sent.phase} $size $sendMs $sendCpu ${memory()}")
            assertEquals(Phase.COMPLETED, sent.phase)
            resolver.delete(source, null, null)

            log("AWAIT_PC $size")
            val offer = withTimeout(300_000) {
                app.files.transfers.first { list -> list.any { it.direction == Direction.FROM_PC && it.phase == Phase.AWAITING_DECISION } }
            }.first { it.direction == Direction.FROM_PC && it.phase == Phase.AWAITING_DECISION }
            app.files.accept(offer.id)
            val (received, receiveMs, receiveCpu) = measure(app, offer.id)
            val uri = received.files.firstOrNull()?.uri
            val got = uri?.let { sha256(resolver, it) } ?: "missing"
            log("RECEIVED ${offer.id} ${received.phase} $size $got $receiveMs $receiveCpu ${memory()}")
            assertEquals(Phase.COMPLETED, received.phase)
            assertEquals(sha, got)
            uri?.let { resolver.delete(it, null, null) }
        }
        app.files.clearFinished()
        log("DONE")
    }

    /** Waits until [id] runs, then until it finishes; returns it, the running time and CPU ticks. */
    private suspend fun measure(app: OpenLinkApplication, id: String): Triple<TransferUi, Long, Long> {
        withTimeout(300_000) { app.files.transfers.first { l -> l.any { it.id == id && (it.phase == Phase.RUNNING || it.phase.finished) } } }
        val start = System.nanoTime()
        val cpu = cpuTicks()
        val done = withTimeout(3_600_000) { app.files.transfers.first { l -> l.any { it.id == id && it.phase.finished } } }.first { it.id == id }
        return Triple(done, (System.nanoTime() - start) / 1_000_000, cpuTicks() - cpu)
    }

    /** utime + stime of this process in clock ticks (100 per second on Android). */
    private fun cpuTicks(): Long {
        val fields = File("/proc/self/stat").readText().substringAfterLast(')').trim().split(' ')
        return fields[11].toLong() + fields[12].toLong()
    }

    private fun memory(): String {
        val rt = Runtime.getRuntime()
        return "pss=${Debug.getPss()}KB heap=${(rt.totalMemory() - rt.freeMemory()) / 1024}KB native=${Debug.getNativeHeapAllocatedSize() / 1024}KB"
    }

    private fun createSource(resolver: ContentResolver, name: String, size: Long): Pair<Uri, String> {
        val values = ContentValues().apply {
            put(MediaStore.MediaColumns.DISPLAY_NAME, name)
            put(MediaStore.MediaColumns.MIME_TYPE, "application/octet-stream")
            put(MediaStore.MediaColumns.RELATIVE_PATH, "Download/OpenLinkE2E")
        }
        val uri = requireNotNull(resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values))
        val digest = MessageDigest.getInstance("SHA-256")
        val block = ByteArray(1 shl 20).also { java.util.Random(size).nextBytes(it) }
        requireNotNull(resolver.openOutputStream(uri, "w")).use { out ->
            var left = size
            var n = 0L
            while (left > 0) {
                // Every block differs, so a misplaced block changes the digest.
                for (i in 0 until 8) block[i] = (n shr (i * 8)).toByte()
                val len = minOf(left, block.size.toLong()).toInt()
                out.write(block, 0, len)
                digest.update(block, 0, len)
                left -= len
                n++
            }
        }
        return uri to digest.digest().joinToString("") { "%02x".format(it) }
    }

    private fun sha256(resolver: ContentResolver, uri: Uri): String {
        val digest = MessageDigest.getInstance("SHA-256")
        val buf = ByteArray(1 shl 20)
        requireNotNull(resolver.openInputStream(uri)).use { input ->
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                digest.update(buf, 0, n)
            }
        }
        return digest.digest().joinToString("") { "%02x".format(it) }
    }

    private fun log(message: String) = Log.i(TAG, message)

    companion object {
        const val TAG = "OpenLinkE2E"
    }
}
