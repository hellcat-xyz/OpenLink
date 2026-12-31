package io.github.hellcatxyz.openlink.files

import android.content.Context
import android.database.Cursor
import android.graphics.Bitmap
import android.net.Uri
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract as DC
import android.provider.DocumentsContract.Document as Doc
import android.util.Size
import io.github.hellcatxyz.openlink.core.files.StreamSink
import io.github.hellcatxyz.openlink.core.files.StreamSource
import io.github.hellcatxyz.openlink.core.protocol.ExplorerWire.Request
import io.github.hellcatxyz.openlink.core.protocol.ExplorerWire
import io.github.hellcatxyz.openlink.core.protocol.FeatureLimits
import io.github.hellcatxyz.openlink.core.protocol.key16
import io.github.hellcatxyz.openlink.trust.FolderShare
import io.github.hellcatxyz.openlink.trust.Sharing
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest
import java.security.SecureRandom
import kotlinx.serialization.json.*

internal class FolderError(val status: Int) : IOException()

/** One namespace per authenticated lease. Neither provider IDs nor URIs cross the wire. */
internal class DocumentTree(
    private val context: Context,
    private val pc: String,
    private val policy: Sharing,
    private val current: () -> Boolean,
    private val signal: CancellationSignal,
) {
    private val resolver = context.contentResolver
    private val trees = LocalTrees(context)
    private val random = SecureRandom()
    private val columns = arrayOf(Doc.COLUMN_DOCUMENT_ID, Doc.COLUMN_DISPLAY_NAME, Doc.COLUMN_MIME_TYPE,
        Doc.COLUMN_SIZE, Doc.COLUMN_LAST_MODIFIED, Doc.COLUMN_FLAGS)
    private data class Item(val doc: String, val name: String, val mime: String, val size: Long?,
                            val modified: Long?, val flags: Int) {
        val folder get() = mime == Doc.MIME_TYPE_DIR
        fun has(flag: Int) = flags and flag != 0
    }
    private data class Node(val share: FolderShare, val parent: String?, val item: Item) {
        val tree: Uri get() = Uri.parse(share.tree)
        val uri: Uri get() = document(item.doc)
        fun document(doc: String): Uri = DC.buildDocumentUriUsingTree(tree, doc)
    }

    private val handles = LinkedHashMap<String, Node>()
    private val reverse = HashMap<Node, String>()
    private data class Listing(val id: String, val rows: List<Node>, val next: Int)
    private var listing: Listing? = null
    private fun token() = key16(ByteArray(16).also(random::nextBytes))
    private fun remember(node: Node): String = reverse.getOrPut(node) {
        if (handles.size >= 16384) throw FolderError(7)
        token().also { handles[it] = node }
    }

    /** IDs can be path-based and later reused. Retire the old subtree on every local mutation. */
    private fun retire(n: Node) {
        val removed = mutableSetOf(n.item.doc)
        if (n.item.folder) {
            val children = handles.values.filter { it.share == n.share }.groupBy { it.parent }
            val pending = ArrayDeque<String>()
            pending.add(n.item.doc)
            while (pending.isNotEmpty()) {
                for (child in children[pending.removeFirst()].orEmpty()) {
                    if (removed.add(child.item.doc)) pending.add(child.item.doc)
                }
            }
        }
        handles.entries.removeAll { (_, node) ->
            (node.share == n.share && node.item.doc in removed).also { if (it) reverse.remove(node) }
        }
    }

    private fun authorize(share: FolderShare, write: Boolean = false) {
        signal.throwIfCanceled()
        val mode = share.access[pc]
        if (!current() || !policy.enabled || mode == null || (write && !mode) ||
            !trees.granted(Uri.parse(share.tree), write)) throw SecurityException()
    }

    private fun Cursor.item(): Item {
        fun number(i: Int) = if (isNull(i)) null else getLong(i).takeIf { it in 0..FeatureLimits.MAX_SAFE_INTEGER }
        val doc = getString(0)
        val name = getString(1)
        val mime = getString(2) ?: "application/octet-stream"
        if (doc.length > 4096 || name.toByteArray().size !in 1..255 || mime.length > 128 ||
            getInt(5) and Doc.FLAG_VIRTUAL_DOCUMENT != 0) throw FolderError(4)
        return Item(doc, name, mime, number(3), number(4)?.takeIf { it > 0 }, getInt(5))
    }

    private fun stat(share: FolderShare, uri: Uri): Item {
        authorize(share)
        val root = trees.root(Uri.parse(share.tree))
        if (uri != root && !DC.isChildDocument(resolver, root, uri)) throw SecurityException()
        return resolver.query(uri, columns, null, null, null, signal)?.use {
            if (!it.moveToFirst()) throw FolderError(2)
            it.item().also { row -> if (row.doc != DC.getDocumentId(uri)) throw SecurityException() }
        } ?: throw FolderError(2)
    }

    private fun resolve(id: String, writing: Boolean = false): Node {
        val n = handles[id] ?: throw FolderError(2)
        authorize(n.share, writing)
        val fresh = stat(n.share, n.uri)
        // Folder timestamps change on our own writes. File revisions are pinned.
        if (fresh.name != n.item.name || fresh.mime != n.item.mime ||
            (!fresh.folder && (fresh.size != n.item.size || fresh.modified != n.item.modified))) throw FolderError(2)
        return n.copy(item = fresh)
    }

    private fun children(n: Node, stop: (Item) -> Boolean) {
        require(n.item.folder)
        authorize(n.share)
        val uri = DC.buildChildDocumentsUriUsingTree(n.tree, n.item.doc)
        val cursor = resolver.query(uri, columns, null, null, null, signal) ?: throw FolderError(2)
        cursor.use {
            var count = 0
            while (it.moveToNext()) {
                signal.throwIfCanceled()
                if (++count > 16384) throw FolderError(7)
                if (stop(it.item())) break
            }
        }
    }

    private fun actions(n: Node, write: Boolean): List<String> = buildList {
        val i = n.item
        if (!i.folder && i.size != null) add("download")
        if (i.has(Doc.FLAG_SUPPORTS_THUMBNAIL)) add("thumbnail")
        if (write) {
            if (i.folder && i.has(Doc.FLAG_DIR_SUPPORTS_CREATE)) add("create")
            if (n.parent != null) {
                if (!i.folder && i.size != null) add("copy")
                if (i.has(Doc.FLAG_SUPPORTS_RENAME)) add("rename")
                if (i.has(Doc.FLAG_SUPPORTS_MOVE)) add("move")
                if (i.has(Doc.FLAG_SUPPORTS_DELETE)) add("delete")
            }
        }
    }

    private fun page(nodes: List<Node>, next: Int? = null): ByteArray {
        val rights = nodes.map { it.share }.distinct().associateWith {
            authorize(it)
            it.access[pc] == true && trees.granted(Uri.parse(it.tree), true)
        }
        return buildJsonObject {
            putJsonArray("items") {
                for (n in nodes) addJsonObject {
                    put("id", remember(n))
                    put("name", if (n.parent == null) n.share.label else n.item.name)
                    put("folder", n.item.folder)
                    put("mime", n.item.mime)
                    if (!n.item.folder) n.item.size?.let { put("size", it) }
                    n.item.modified?.let { put("modified", it) }
                    putJsonArray("actions") { actions(n, rights[n.share] == true).forEach { add(it) } }
                }
            }
            next?.let { put("next", it) }
        }.toString().toByteArray()
    }

    private fun list(id: String, offset: Int): ByteArray {
        val n = resolve(id)
        if (offset == 0) {
            listing = null
            val rows = ArrayList<Node>()
            children(n) { rows.add(Node(n.share, n.item.doc, it)); false }
            listing = Listing(id, rows, 0)
        }
        val rows = listing?.takeIf { it.id == id && it.next == offset }?.rows ?: throw FolderError(2)
        require(offset <= rows.size)
        val end = minOf(offset + 96, rows.size)
        listing = if (end == rows.size) null else Listing(id, rows, end)
        return page(rows.subList(offset, end), end.takeIf { it < rows.size })
    }

    private fun checkName(parent: Node, name: String, keep: Boolean) {
        if (!keep) children(parent) {
            if (it.name.equals(name, ignoreCase = true)) throw FolderError(6)
            false
        }
    }

    private fun destination(id: String): Node = resolve(id, true).also {
        if ("create" !in actions(it, true)) throw FolderError(4)
    }

    private fun updated(parent: Node, result: Uri?): ByteArray {
        val uri = result ?: throw FolderError(2)
        return page(listOf(Node(parent.share, parent.item.doc, stat(parent.share, uri))))
    }

    fun perform(r: Request): ByteArray {
        if (r.op == "roots") return page(if (!policy.enabled) emptyList() else policy.folders.mapNotNull { share ->
            if (pc !in share.access) null else runCatching {
                val root = stat(share, trees.root(Uri.parse(share.tree)))
                if (root.folder) Node(share, null, root) else null
            }.getOrNull()
        })
        val id = requireNotNull(r.id)
        if (r.op == "list") return list(id, r.offset)
        if (r.op == "stat") return page(listOf(resolve(id)))
        if (r.op in listOf("preview", "pdf", "thumbnail")) return preview(resolve(id), r.op)
        listing = null
        if (r.op == "mkdir") {
            val parent = destination(id)
            val name = requireNotNull(r.name)
            checkName(parent, name, r.keep)
            authorize(parent.share, true)
            return updated(parent, DC.createDocument(resolver, parent.uri, Doc.MIME_TYPE_DIR, name))
        }
        val n = resolve(id, true)
        if (r.op !in actions(n, n.share.access[pc] == true)) throw FolderError(4)
        val parentDoc = requireNotNull(n.parent)
        val parent = Node(n.share, null, stat(n.share, n.document(parentDoc)))
        return when (r.op) {
            "delete" -> {
                authorize(n.share, true)
                if (!DC.deleteDocument(resolver, n.uri)) throw FolderError(2)
                retire(n)
                page(emptyList())
            }
            "rename" -> {
                val name = requireNotNull(r.name)
                checkName(parent, name, r.keep)
                resolve(id, true)
                val result = DC.renameDocument(resolver, n.uri, name) ?: throw FolderError(2)
                retire(n)
                updated(parent, result)
            }
            "move", "copy" -> {
                val target = destination(requireNotNull(r.to))
                if (n.item.folder && (n.uri == target.uri || DC.isChildDocument(resolver, n.uri, target.uri))) throw FolderError(4)
                if (r.op == "copy") {
                    val size = requireNotNull(n.item.size)
                    val sink = stage(target, n.item.name, size, r.keep)
                    try {
                        val digest = MessageDigest.getInstance("SHA-256")
                        source(n, size).open().use { input ->
                            sink.open(0).use { output -> pump(input, output, digest, size) }
                        }
                        sink.verify(digest.digest())
                        resolve(id)
                        sink.commit(0)
                        page(emptyList())
                    } finally { sink.discard(0) }
                } else {
                    if (n.share != target.share || target.item.doc == parentDoc) throw FolderError(4)
                    checkName(target, n.item.name, false)
                    resolve(id, true)
                    authorize(target.share, true)
                    val result = DC.moveDocument(resolver, n.uri, parent.uri, target.uri) ?: throw FolderError(2)
                    retire(n)
                    updated(target, result)
                }
            }
            else -> throw FolderError(4)
        }
    }

    private fun pump(input: InputStream, output: OutputStream?, digest: MessageDigest, size: Long) {
        val buffer = ByteArray(128 * 1024)
        var left = size
        while (left > 0) {
            signal.throwIfCanceled()
            if (!current()) throw SecurityException()
            val count = input.read(buffer, 0, minOf(left, buffer.size.toLong()).toInt())
            if (count <= 0) throw FolderError(2)
            digest.update(buffer, 0, count)
            output?.write(buffer, 0, count)
            left -= count
        }
        if (input.read() != -1) throw FolderError(2)
    }

    private fun input(uri: Uri) = ParcelFileDescriptor.AutoCloseInputStream(
        resolver.openFileDescriptor(uri, "r", signal) ?: throw FolderError(2))

    /** Called by the file pipeline between chunks, including just before finalization. */
    fun live(r: Request): Boolean {
        val share = handles[r.id]?.share ?: return false
        return runCatching { authorize(share, r.op == "upload" || r.op == "push") }.isSuccess
    }

    private data class Prepared(
        val request: Request, val offset: Long, val digest: String, val file: java.io.File? = null,
    )
    private var prepared: Prepared? = null

    /** Any intervening frame consumes the offer, even if the next operation fails. */
    fun resetOffer() { prepared = null }

    fun prepare(r: Request): ByteArray {
        val size = requireNotNull(r.size)
        require(size in ExplorerWire.MIN_RESUME..ExplorerWire.MAX_RESUME)
        val write = r.op == "prepare_write"
        val id = requireNotNull(r.id)
        val n = if (write) destination(id) else resolve(id)
        val grant = resolver.persistedUriPermissions.singleOrNull { it.uri == n.tree && it.isReadPermission }
            ?: throw SecurityException()
        val scope = Checkpoints.key(pc, policy.epoch.toString(), n.share.tree,
            grant.persistedTime.toString(), n.item.doc, size.toString())
        if (write) {
            val name = requireNotNull(r.name)
            checkName(n, name, r.keep)
            val key = Checkpoints.key(scope, name, requireNotNull(r.version), requireNotNull(r.digest))
            val file = Checkpoints.obtain(context, policy.epoch, key, size)
            // Probe only our own fresh document, never an existing destination.
            val probe = Pending(n, name, size, r.keep)
            try {
                probe.open(0).use { if (!probe.seekable) throw FolderError(4) }
            } finally { probe.discard(0) }
            val offset = file.length()
            val hash = if (offset == 0L) EMPTY_DIGEST else file.inputStream().use {
                Checkpoints.digest(it, offset, guard(n.share, true))
            }
            prepared = Prepared(r, offset, hash, file)
            return buildJsonObject { put("offset", offset); put("digest", hash) }.toString().toByteArray()
        }
        if (n.item.modified == null || n.item.folder || n.item.size != size) throw FolderError(4)
        val hash = input(n.uri).use {
            if (!Checkpoints.canSeek(it.fd)) throw FolderError(4)
            Checkpoints.digest(it, size, guard(n.share, false))
        }
        if (resolve(id).item != n.item) throw FolderError(2)
        val key = Checkpoints.key(scope, n.item.modified.toString(), hash)
        prepared = Prepared(r, size, hash)
        return buildJsonObject { put("key", key); put("digest", hash) }.toString().toByteArray()
    }

    private fun guard(share: FolderShare, write: Boolean): () -> Unit {
        var last = -500L
        return {
            if (!current()) throw SecurityException()
            val now = android.os.SystemClock.elapsedRealtime()
            if (now - last >= 500) { authorize(share, write); last = now }
        }
    }

    private fun consume(r: Request, write: Boolean): Prepared {
        val offer = prepared
        prepared = null
        require(offer != null && offer.request.id == r.id && (offer.file != null) == write)
        require(r.start <= offer.offset && (r.start != 0L || r.digest == EMPTY_DIGEST))
        return offer
    }

    fun resumeUpload(r: Request): Pair<Long, StreamSink> {
        val offer = consume(r, true)
        val request = offer.request
        val size = requireNotNull(request.size)
        val n = destination(requireNotNull(r.id))
        if (r.start != 0L && (offer.offset != r.start || offer.digest != r.digest)) throw FolderError(9)
        return size - r.start to Checkpoints.Upload(requireNotNull(offer.file), r.start, size,
            requireNotNull(request.digest), stage(n, requireNotNull(request.name), size, request.keep),
            guard(n.share, true))
    }

    fun resumeDownload(r: Request): StreamSource {
        val offer = consume(r, false)
        val n = resolve(requireNotNull(r.id))
        if (r.start > 0L && input(n.uri).use {
                Checkpoints.digest(it, r.start, guard(n.share, false))
            } != r.digest) throw FolderError(9)
        return source(n, requireNotNull(offer.request.size), r.start)
    }

    private companion object {
        const val EMPTY_DIGEST = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    }

    fun download(r: Request): StreamSource = source(resolve(requireNotNull(r.id)), requireNotNull(r.size))

    private fun source(n: Node, length: Long, start: Long = 0): StreamSource {
        require(!n.item.folder && n.item.size == length)
        return object : StreamSource {
            override val size = length - start
            override fun open(): InputStream {
                authorize(n.share)
                val stream = input(n.uri)
                if (start > 0L) try {
                    if (android.system.Os.lseek(stream.fd, start, android.system.OsConstants.SEEK_SET) != start) throw IOException()
                } catch (failure: Exception) {
                    stream.close()
                    throw IOException(failure)
                }
                return object : java.io.FilterInputStream(stream) {
                    override fun close() {
                        super.close()
                        if (stat(n.share, n.uri) != n.item) throw IOException()
                    }
                }
            }
        }
    }

    fun upload(r: Request): StreamSink = stage(destination(requireNotNull(r.id)), requireNotNull(r.name),
        requireNotNull(r.size), r.keep)

    private fun stage(target: Node, name: String, size: Long, keep: Boolean): Pending {
        checkName(target, name, keep)
        authorize(target.share, true)
        return Pending(target, name, size, keep)
    }

    private inner class Pending(val parent: Node, val name: String, val size: Long, val keep: Boolean) : StreamSink {
        private var temp: Uri? = null
        var seekable = false
            private set
        override fun open(index: Int): OutputStream {
            authorize(parent.share, true)
            val uri = DC.createDocument(resolver, parent.uri, "application/octet-stream", "OpenLink-${token()}.part")
                ?: throw FolderError(2)
            temp = uri
            val i = stat(parent.share, uri)
            if (i.size != 0L || !i.has(Doc.FLAG_SUPPORTS_WRITE) || !i.has(Doc.FLAG_SUPPORTS_RENAME) ||
                !i.has(Doc.FLAG_SUPPORTS_DELETE)) throw FolderError(4)
            val fd = resolver.openFileDescriptor(uri, "w", signal) ?: throw FolderError(2)
            try {
                seekable = Checkpoints.canSeek(fd.fileDescriptor)
                val volume = android.system.Os.fstatvfs(fd.fileDescriptor)
                val block = volume.f_frsize.coerceAtLeast(1L)
                if (size > 0 && 1 + (size - 1) / block > volume.f_bavail) throw FolderError(8)
            } catch (e: Exception) {
                fd.close()
                throw e
            }
            return object : ParcelFileDescriptor.AutoCloseOutputStream(fd) {
                override fun close() {
                    try { if (fd.fileDescriptor.valid()) fd.fileDescriptor.sync() } finally { super.close() }
                }
            }
        }

        fun verify(expected: ByteArray) {
            val digest = MessageDigest.getInstance("SHA-256")
            input(requireNotNull(temp)).use { pump(it, null, digest, size) }
            if (!MessageDigest.isEqual(expected, digest.digest())) throw IOException()
        }

        override fun commit(index: Int) {
            val uri = requireNotNull(temp)
            checkName(parent, name, keep)
            val i = stat(parent.share, uri)
            if (i.size != size || !i.has(Doc.FLAG_SUPPORTS_RENAME)) throw FolderError(2)
            authorize(parent.share, true)
            DC.renameDocument(resolver, uri, name) ?: throw FolderError(2)
            temp = null
        }

        override fun discard(index: Int) {
            try { temp?.let { DC.deleteDocument(resolver, it) } } catch (_: Exception) { /* Permission lost. */ }
            temp = null
        }
    }

    private fun preview(n: Node, op: String): ByteArray {
        if (n.item.folder) throw FolderError(4)
        if (op == "thumbnail") {
            if (!n.item.has(Doc.FLAG_SUPPORTS_THUMBNAIL)) throw FolderError(4)
            val bitmap = resolver.loadThumbnail(n.uri, Size(512, 512), signal)
            return try {
                val out = ByteArrayOutputStream()
                if (!bitmap.compress(Bitmap.CompressFormat.JPEG, 80, out) || out.size() > 262144) throw FolderError(4)
                out.toByteArray()
            } finally { bitmap.recycle() }
        }
        if (op == "pdf") {
            if (n.item.mime != "application/pdf") throw FolderError(4)
            return resolver.openFileDescriptor(n.uri, "r", signal)?.use {
                PdfPreview.firstPage(context, it, signal)
            } ?: throw FolderError(2)
        }
        val size = n.item.size?.takeIf { it <= 2097152 } ?: throw FolderError(4)
        return input(n.uri).use { stream ->
            ByteArray(size.toInt()).also { java.io.DataInputStream(stream).readFully(it) }
        }
    }
}
