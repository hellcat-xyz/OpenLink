package io.github.hellcatxyz.openlink.trust

import android.content.Context
import android.util.AtomicFile
import java.io.File
import java.io.IOException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json

/** A PC this phone trusts (specification §7.1). No secrets: the pin is the PC's public fingerprint. */
@Serializable
data class TrustedPc(
    val id: String,
    val name: String,
    val pairedAtMs: Long,
    /** Last addresses that worked or came from the QR code, newest first. */
    val addresses: List<String> = emptyList(),
    /** False after the PC (or this phone's user) disconnected on purpose. */
    val autoConnect: Boolean = true,
    val lastConnectedMs: Long? = null,
    /**
     * Feature permissions for this PC. Absent in stores written before M4, which therefore load
     * with everything off; a new pairing also starts with everything off.
     */
    val permissions: PcPermissions = PcPermissions(),
)

/** What the user allowed for one PC on this phone. */
@Serializable
data class PcPermissions(
    val shareNotifications: Boolean = false,
    val allowDismiss: Boolean = false,
    val clipboardSend: Boolean = false,
    val clipboardReceive: Boolean = false,
    /** Send copies automatically while OpenLink is open and focused. */
    val clipboardAutoSend: Boolean = false,
    /** Write text from the PC to this phone's clipboard without asking. */
    val clipboardAutoCopy: Boolean = false,
    /** Offer files to this PC (each transfer is still accepted on the PC). */
    val filesSend: Boolean = false,
    /** Accept file offers from this PC (each transfer is still accepted here). */
    val filesReceive: Boolean = false,
    /** Let this PC reply to notifications through their reply action (needs [shareNotifications]). */
    val allowReply: Boolean = false,
    /** Share media sessions with this PC and let it control playback. */
    val shareMedia: Boolean = false,
    /** Let this PC ring the phone. */
    val allowRing: Boolean = false,
    /** Let this PC request screen sharing (each session still needs Android's consent). */
    val shareScreen: Boolean = false,
    val shareWebcam: Boolean = false,
    /** Lets this PC browse media Android authorized for OpenLink. */
    val shareGallery: Boolean = false,
) {
    fun toPolicy() = io.github.hellcatxyz.openlink.core.features.PhonePermissions(
        shareNotifications = shareNotifications,
        allowDismiss = shareNotifications && allowDismiss,
        clipboardSend = clipboardSend,
        clipboardReceive = clipboardReceive,
        filesSend = filesSend,
        filesReceive = filesReceive,
        allowReply = shareNotifications && allowReply,
        shareMedia = shareMedia,
        allowRing = allowRing,
        shareScreen = shareScreen,
        shareWebcam = shareWebcam,
        shareGallery = shareGallery,
    )
}

@Serializable
private data class StoreFile(val format: Int = 1, val pcs: List<TrustedPc> = emptyList())

/**
 * The phone's trust store: one owner, whole-file atomic replacement with [AtomicFile]
 * (specification §9.1). A file that cannot be parsed is moved aside, never overwritten silently.
 */
class TrustRepository(context: Context) {
    private val file = AtomicFile(File(context.noBackupFilesDir, "trusted-pcs.json"))
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }
    private val lock = Any()

    private val _pcs = MutableStateFlow<List<TrustedPc>>(emptyList())
    val pcs: StateFlow<List<TrustedPc>> = _pcs.asStateFlow()

    /** Set when a damaged store was moved aside at startup. */
    var recovered: Boolean = false
        private set

    init {
        synchronized(lock) { _pcs.value = load() }
    }

    private fun load(): List<TrustedPc> {
        if (!file.baseFile.exists()) return emptyList()
        return try {
            val contents = json.decodeFromString(StoreFile.serializer(), file.readFully().decodeToString())
            if (contents.format != 1) throw IOException("format ${contents.format}")
            contents.pcs
        } catch (e: Exception) {
            file.baseFile.renameTo(File(file.baseFile.parentFile, "trusted-pcs.damaged-${System.currentTimeMillis()}.json"))
            recovered = true
            emptyList()
        }
    }

    private fun write(pcs: List<TrustedPc>) {
        val stream = file.startWrite()
        try {
            stream.write(json.encodeToString(StoreFile.serializer(), StoreFile(pcs = pcs)).encodeToByteArray())
            file.finishWrite(stream)
        } catch (e: IOException) {
            file.failWrite(stream)
            throw e
        }
    }

    /** Persists first, then publishes (adding trust takes effect only once stored). */
    fun upsert(pc: TrustedPc) = synchronized(lock) {
        val next = listOf(pc) + _pcs.value.filter { it.id != pc.id }
        write(next)
        _pcs.value = next
    }

    /** Applies [change] to one PC; persistence failures of metadata are ignored (retried next time). */
    fun update(id: String, change: (TrustedPc) -> TrustedPc) = synchronized(lock) {
        val next = _pcs.value.map { if (it.id == id) change(it) else it }
        _pcs.value = next
        try {
            write(next)
        } catch (e: IOException) {
            // Metadata only; the next change writes again.
        }
    }

    /**
     * Changes a PC's feature permissions. Grants take effect only once stored; if the write
     * fails, revocations still take effect in memory (and are retried with the next write).
     */
    fun setPermissions(id: String, next: PcPermissions): Boolean = synchronized(lock) {
        val current = _pcs.value.firstOrNull { it.id == id }?.permissions ?: return false
        val updated = _pcs.value.map { if (it.id == id) it.copy(permissions = next) else it }
        try {
            write(updated)
            _pcs.value = updated
            true
        } catch (e: IOException) {
            val revokedOnly = PcPermissions(
                shareNotifications = current.shareNotifications && next.shareNotifications,
                allowDismiss = current.allowDismiss && next.allowDismiss,
                clipboardSend = current.clipboardSend && next.clipboardSend,
                clipboardReceive = current.clipboardReceive && next.clipboardReceive,
                clipboardAutoSend = current.clipboardAutoSend && next.clipboardAutoSend,
                clipboardAutoCopy = current.clipboardAutoCopy && next.clipboardAutoCopy,
                shareGallery = current.shareGallery && next.shareGallery,
                shareWebcam = current.shareWebcam && next.shareWebcam,
            )
            _pcs.value = _pcs.value.map { if (it.id == id) it.copy(permissions = revokedOnly) else it }
            false
        }
    }

    /** Removal takes effect in memory first, then is written (specification §9). */
    fun remove(id: String): Boolean = synchronized(lock) {
        val next = _pcs.value.filter { it.id != id }
        _pcs.value = next
        try {
            write(next)
            true
        } catch (e: IOException) {
            false
        }
    }
}
