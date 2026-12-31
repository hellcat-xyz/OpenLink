package io.github.hellcatxyz.openlink.files

import android.content.Context
import android.system.Os
import android.system.OsConstants
import io.github.hellcatxyz.openlink.core.files.StreamSink
import java.io.File
import java.io.FileOutputStream
import java.io.InputStream
import java.io.OutputStream
import java.security.MessageDigest

/** Only native app-private files are resumed. A SAF document is never reopened for append. */
internal object Checkpoints {
    private const val AGE_MS = 24 * 60 * 60 * 1000L
    private val format = Regex("[0-9]+-[a-f0-9]{64}\\.part")
    private fun dir(context: Context) = File(context.noBackupFilesDir, "explorer-parts")

    fun key(vararg fields: String): String {
        val sha = MessageDigest.getInstance("SHA-256")
        for (field in fields) {
            val data = field.toByteArray()
            sha.update(java.nio.ByteBuffer.allocate(4).putInt(data.size).array())
            sha.update(data)
        }
        return sha.digest().toHexString()
    }

    @Synchronized
    fun prune(context: Context, epoch: Long, keep: File? = null) {
        val now = System.currentTimeMillis()
        val entries = dir(context).listFiles()?.filter { format.matches(it.name) && it.isFile }
            ?.sortedByDescending { it.lastModified() } ?: return
        var count = 0
        for (file in entries) {
            if (!file.name.startsWith("$epoch-") || now - file.lastModified() !in 0..AGE_MS ||
                (file != keep && ++count > 1)) file.delete()
        }
    }

    @Synchronized
    fun obtain(context: Context, epoch: Long, key: String, size: Long): File {
        val folder = dir(context)
        if (!folder.isDirectory && !folder.mkdir()) throw FolderError(4)
        val file = File(folder, "$epoch-$key.part")
        require(format.matches(file.name))
        prune(context, epoch, file)
        if (file.length() > size && !file.delete()) throw FolderError(4)
        if (folder.usableSpace < 2 * size - file.length() + (16L shl 20)) throw FolderError(4)
        return file
    }

    fun canSeek(fd: java.io.FileDescriptor) = try {
        Os.lseek(fd, 0L, OsConstants.SEEK_SET) == 0L
    } catch (_: android.system.ErrnoException) { false }

    fun digest(input: InputStream, length: Long, live: () -> Unit, output: OutputStream? = null): String {
        val sha = MessageDigest.getInstance("SHA-256")
        val buffer = ByteArray(128 * 1024)
        var left = length
        while (left > 0) {
            live()
            val n = input.read(buffer, 0, minOf(left, buffer.size.toLong()).toInt())
            if (n <= 0) throw FolderError(2)
            sha.update(buffer, 0, n)
            output?.write(buffer, 0, n)
            left -= n
        }
        return sha.digest().toHexString()
    }

    /** The existing wire verifies the suffix. Re-read and hash the entire staged file
     * while copying to a new provider document, before its no-replace publication. */
    class Upload(
        private val file: File,
        private val offset: Long,
        private val size: Long,
        private val expected: String,
        private val target: StreamSink,
        private val live: () -> Unit,
    ) : StreamSink {
        override fun open(index: Int): OutputStream {
            live()
            if (offset != 0L && file.length() != offset) throw FolderError(2)
            return object : FileOutputStream(file, offset != 0L) {
                override fun close() {
                    try { if (fd.valid()) fd.sync() } finally { super.close() }
                }
            }
        }

        override fun commit(index: Int) {
            live()
            if (file.length() != size) throw FolderError(2)
            try {
                val hash = file.inputStream().use { src ->
                    target.open(index).use { dst -> digest(src, size, live, dst) }
                }
                if (hash != expected) {
                    file.delete()
                    throw FolderError(9)
                }
                live()
                target.commit(index)
                file.delete()
            } finally {
                target.discard(index)
            }
        }

        override fun discard(index: Int) {
            // Disconnects keep a private prefix. Revocation invalidates its epoch.
            if (file.length() == 0L) file.delete()
        }
    }
}
