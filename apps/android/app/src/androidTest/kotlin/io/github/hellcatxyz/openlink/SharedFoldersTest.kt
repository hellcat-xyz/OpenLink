package io.github.hellcatxyz.openlink

import android.net.Uri
import android.os.CancellationSignal
import androidx.test.platform.app.InstrumentationRegistry
import io.github.hellcatxyz.openlink.core.protocol.ExplorerWire.Request
import io.github.hellcatxyz.openlink.files.*
import io.github.hellcatxyz.openlink.trust.*
import io.github.hellcatxyz.openlink.connection.LinkState
import io.github.hellcatxyz.openlink.connection.PairingState
import io.github.hellcatxyz.openlink.core.pairing.QrPayload
import java.util.UUID
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test

class SharedFoldersTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val app = context.applicationContext as OpenLinkApplication

    @Test fun rejectsCloudAndUntrustedProvidersBeforeQuerying() {
        for (authority in listOf("com.example.documents", "cloud", "com.android.externalstorage.documents.fake")) {
            assertTrue(runCatching { LocalTrees(context).root(Uri.parse("content://$authority/tree/abc")) }.isFailure)
        }
        assertTrue(Sharing().folders.isEmpty())
        assertFalse(Sharing().enabled)
        val share = FolderShare("synthetic", "Test", mapOf("pc" to true, "other" to false))
        assertEquals(mapOf("other" to false), Sharing(true, listOf(share)).without("pc").folders.single().access)
    }

    @Test fun checkpointCorruptionFailsBeforePublication() {
        val bytes = ByteArray(1048577) { it.toByte() }
        val partial = java.io.File.createTempFile("checkpoint", ".part", context.cacheDir)
        var published = false
        val target = object : io.github.hellcatxyz.openlink.core.files.StreamSink {
            override fun open(index: Int) = java.io.ByteArrayOutputStream()
            override fun commit(index: Int) { published = true }
            override fun discard(index: Int) = Unit
        }
        try {
            val digest = Checkpoints.digest(bytes.inputStream(), bytes.size.toLong(), {})
            val sink = Checkpoints.Upload(partial, 1, bytes.size.toLong(), digest, target) {}
            partial.writeBytes(byteArrayOf(1))
            sink.open(0).use { it.write(bytes, 1, bytes.size - 1) }
            assertEquals(9, (runCatching { sink.commit(0) }.exceptionOrNull() as? FolderError)?.status)
            assertFalse(published)
            assertFalse(partial.exists())
            partial.writeBytes(byteArrayOf(0))
            sink.open(0).use { it.write(bytes, 1, bytes.size - 1) }
            sink.commit(0)
            assertTrue(published)
            assertFalse(partial.exists())
            android.os.ParcelFileDescriptor.createPipe().let { (read, write) ->
                read.use { write.use { assertFalse(Checkpoints.canSeek(read.fileDescriptor)) } }
            }
        } finally { partial.delete() }
    }

    @Test fun interop(): Unit = runBlocking {
        val encoded = InstrumentationRegistry.getArguments().getString("explorerQr")
        assumeTrue(encoded != null)
        require(context.packageName.endsWith(".webcamtest") && app.trust.pcs.value.isEmpty())
        val share = app.trust.sharing.value.folders.single()
        require(LocalTrees(context).inspect(Uri.parse(share.tree)) == "OpenLinkSynthetic")
        val payload = (QrPayload.parse(String(android.util.Base64.decode(encoded, 0))) as QrPayload.Result.Ok).payload
        val manager = app.connections
        val readOnly = InstrumentationRegistry.getArguments().getString("explorerReadOnly") == "true"
        androidx.test.core.app.ActivityScenario.launch(MainActivity::class.java).use {
            manager.pair(payload)
            val code = withTimeout(30000) { manager.pairing.first { it is PairingState.Verify || it is PairingState.Failed } }
            require(code is PairingState.Verify)
            InstrumentationRegistry.getInstrumentation().sendStatus(0, android.os.Bundle().apply {
                putString("comparison", code.sas)
            })
            withTimeout(45000) { manager.pairing.first { it is PairingState.Done } }
            val pc = app.trust.pcs.value.single()
            try {
                app.trust.changeSharing { Sharing(true, listOf(share.copy(access = mapOf(pc.id to !readOnly)))) }
                withTimeout(60000) { manager.link.first { it is LinkState.Connected } }
                val marker = InstrumentationRegistry.getArguments().getString("explorerRevoke")
                if (marker != null && marker != "off") {
                    require(marker.matches(Regex("[A-Za-z0-9_-]{22}")))
                    // A test-only signal in this disposable debug app's private cache.
                    // No receiver, polling task or adb code is present in the shipping application.
                    suspend fun waitForMarker(suffix: String) {
                        val f = java.io.File(context.cacheDir, "explorer-$marker-$suffix")
                        withTimeout(150000) {
                            while (!f.isFile) delay(100)
                        }
                        check(f.delete())
                    }
                    waitForMarker("deny")
                    app.trust.changeSharing { it.without(pc.id) }
                    waitForMarker("restore")
                    app.trust.changeSharing { Sharing(true, listOf(share.copy(access = mapOf(pc.id to !readOnly)))) }
                }
                withTimeout(900000) { app.trust.pcs.first { it.isEmpty() } }
            } finally {
                app.trust.changeSharing { Sharing(false, listOf(share.copy(access = emptyMap()))) }
                if (app.trust.pcs.value.singleOrNull()?.id == pc.id) manager.forget()
            }
        }
    }

    // Explicit opt-in. Pick the disposable synthetic directory in Files before running.
    @Test fun realTree() {
        assumeTrue(InstrumentationRegistry.getArguments().getString("e2e") == "explorer")
        require(context.packageName.endsWith(".webcamtest"))
        val grant = app.trust.sharing.value.folders.single { it.label == "OpenLinkSynthetic" }
        val trees = LocalTrees(context)
        val tree = Uri.parse(grant.tree)
        require(trees.inspect(tree) == "OpenLinkSynthetic" && trees.granted(tree, true))
        var live = true
        fun lease(pc: String, write: Boolean) = DocumentTree(context, pc,
            Sharing(true, listOf(grant.copy(access = mapOf("pc" to write)))), { live }, CancellationSignal())
        fun req(op: String, id: String? = null, name: String? = null, to: String? = null, size: Long? = null) =
            Request(1, op, id, to, name, 0, size, false)
        fun DocumentTree.rows(r: Request) = Json.parseToJsonElement(perform(r).decodeToString()).jsonObject["items"]!!.jsonArray
        fun DocumentTree.one(r: Request) = rows(r).single().jsonObject["id"]!!.jsonPrimitive.content
        assertTrue(lease("other", true).rows(req("roots")).isEmpty())
        val read = lease("pc", false)
        val ro = read.one(req("roots"))
        assertTrue(runCatching { read.perform(req("mkdir", ro, "denied")) }.exceptionOrNull() is SecurityException)
        val docs = lease("pc", true)
        val root = docs.one(req("roots"))
        assertTrue(runCatching { docs.perform(req("list", ro)) }.isFailure)
        val folder = docs.one(req("mkdir", root, "fixture-${UUID.randomUUID()}"))
        try {
            val tooLarge = docs.upload(req("upload", folder, "large.bin", size = 9007199254740991L))
            try {
                val error = runCatching { tooLarge.open(0).use { } }.exceptionOrNull()
                assertEquals(8, (error as? FolderError)?.status)
            } finally { tooLarge.discard(0) }
            assertTrue(docs.rows(req("list", folder)).isEmpty())
            val bytes = ByteArray(65537) { it.toByte() }
            val size = bytes.size.toLong()
            val sink = docs.upload(req("upload", folder, "sample.txt", size = size))
            sink.open(0).use { it.write(bytes) }
            sink.commit(0)
            val original = docs.one(req("list", folder))
            assertArrayEquals(bytes, docs.download(req("download", original, size = size)).open().use { it.readBytes() })
            val renamed = docs.one(req("rename", original, "renamed.txt"))
            assertTrue(runCatching { docs.perform(req("stat", original)) }.isFailure)
            val nested = docs.one(req("mkdir", folder, "nested"))
            assertTrue(runCatching { docs.perform(req("move", folder, to = nested)) }.isFailure)
            docs.perform(req("copy", renamed, to = nested))
            val copy = docs.one(req("list", nested))
            assertArrayEquals(bytes, docs.download(req("download", copy, size = size)).open().use { it.readBytes() })
            docs.perform(req("delete", copy))
            docs.perform(req("move", renamed, to = nested))
            assertEquals(1, docs.rows(req("list", nested)).size)
            assertTrue(runCatching { docs.perform(req("stat", renamed)) }.isFailure)
            val first = docs.one(req("mkdir", folder, "reused"))
            docs.perform(req("delete", first))
            val second = docs.one(req("mkdir", folder, "reused"))
            assertNotEquals(first, second)
            assertTrue(runCatching { docs.perform(req("delete", first)) }.isFailure)
            docs.perform(req("delete", second))
            val cancelled = docs.upload(req("upload", folder, "cancelled.txt", size = size))
            cancelled.open(0).use { it.write(bytes) }
            live = false
            assertTrue(runCatching { cancelled.commit(0) }.isFailure)
            assertTrue(runCatching { docs.perform(req("list", folder)) }.isFailure)
            cancelled.discard(0)
            live = true
            assertEquals(1, docs.rows(req("list", folder)).size)
        } finally {
            live = true
            docs.perform(req("delete", folder))
        }
    }
}
