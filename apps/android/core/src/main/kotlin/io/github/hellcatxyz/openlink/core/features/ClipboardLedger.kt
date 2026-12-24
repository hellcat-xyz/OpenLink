package io.github.hellcatxyz.openlink.core.features

import io.github.hellcatxyz.openlink.core.protocol.ClipOrigin
import io.github.hellcatxyz.openlink.core.protocol.ClipReason
import io.github.hellcatxyz.openlink.core.protocol.ClipStatus
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.clipboardTextProblem
import java.security.SecureRandom
import java.util.Base64

/** State of a transfer this phone sent. */
public enum class OutgoingState { SENDING, DELIVERED, APPLIED, REJECTED, NO_ANSWER, CANCELLED }

/** A transfer this phone sent; the text itself is not kept. */
public data class OutgoingClip(
    val transfer: String,
    val chars: Int,
    val origin: ClipOrigin,
    val state: OutgoingState,
    val reason: ClipReason?,
    val atMs: Long,
)

/**
 * Clipboard bookkeeping for one session with the PC (specification §11.6): replay detection of
 * received transfers, outgoing sequence numbers and answers, and the loop guard that recognizes
 * this app's own clipboard writes. Not thread-safe; one owner calls it.
 */
public class ClipboardLedger(private val clock: () -> Long = System::currentTimeMillis) {
    private val seen = ArrayDeque<String>()
    private var lastIncomingSeq = 0L
    private var outgoingSeq = 0L
    private val outgoing = ArrayDeque<OutgoingClip>()
    private val ownWrites = ArrayDeque<String>()
    private val random = SecureRandom()

    /** Transfers sent in this session, newest first. */
    public val sent: List<OutgoingClip> get() = outgoing.toList()

    /**
     * A new session: sequence numbers and pending sends start over. Transfer ids stay
     * remembered (they are 128-bit random), so a transfer re-sent after a reconnect is still a
     * duplicate and is never applied twice.
     */
    public fun newSession() {
        lastIncomingSeq = 0
        outgoingSeq = 0
        outgoing.replaceAll { if (it.state == OutgoingState.SENDING) it.copy(state = OutgoingState.CANCELLED) else it }
    }

    /** `null` if [message] is new, or the rejection reason (duplicate or replayed sequence). */
    public fun acceptIncoming(message: Message.ClipboardText): ClipReason? {
        if (message.transfer in seen || message.seq <= lastIncomingSeq) return ClipReason.DUPLICATE
        if (seen.size == MAX_SEEN) seen.removeFirst()
        seen.addLast(message.transfer)
        lastIncomingSeq = message.seq
        return null
    }

    /** Builds a transfer for [text], or returns why it cannot be sent. Never truncates. */
    public fun prepare(text: String, sensitive: Boolean, origin: ClipOrigin): Result<Message.ClipboardText> {
        clipboardTextProblem(text)?.let { return Result.failure(ClipTextException(it)) }
        if (origin == ClipOrigin.AUTOMATIC && sensitive) return Result.failure(ClipTextException(ClipReason.SENSITIVE))
        if (outgoing.count { it.state == OutgoingState.SENDING } >= MAX_PENDING) return Result.failure(ClipTextException(ClipReason.BUSY))
        val bytes = ByteArray(16).also(random::nextBytes)
        val transfer = Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)
        outgoingSeq++
        val message = Message.ClipboardText(transfer, text, sensitive, origin, outgoingSeq)
        outgoing.addFirst(OutgoingClip(transfer, text.codePointCount(0, text.length), origin, OutgoingState.SENDING, null, clock()))
        while (outgoing.size > MAX_OUTGOING) outgoing.removeLast()
        return Result.success(message)
    }

    /** Applies an answer from the PC. Returns whether it changed anything. */
    public fun onAck(ack: Message.ClipboardAck): Boolean {
        val index = outgoing.indexOfFirst { it.transfer == ack.transfer }
        if (index < 0) return false
        val current = outgoing[index]
        val next = when {
            current.state == OutgoingState.SENDING && ack.status == ClipStatus.DELIVERED -> OutgoingState.DELIVERED
            (current.state == OutgoingState.SENDING || current.state == OutgoingState.DELIVERED) && ack.status == ClipStatus.APPLIED -> OutgoingState.APPLIED
            (current.state == OutgoingState.SENDING || current.state == OutgoingState.DELIVERED) && ack.status == ClipStatus.REJECTED -> OutgoingState.REJECTED
            else -> return false
        }
        outgoing[index] = current.copy(state = next, reason = if (next == OutgoingState.REJECTED) ack.reason ?: ClipReason.OTHER else null)
        return true
    }

    /** Fails sends without an answer after [ACK_TIMEOUT_MS]. Returns whether anything changed. */
    public fun expire(): Boolean {
        val now = clock()
        var changed = false
        outgoing.replaceAll {
            if (it.state == OutgoingState.SENDING && now - it.atMs >= ACK_TIMEOUT_MS) {
                changed = true
                it.copy(state = OutgoingState.NO_ANSWER)
            } else {
                it
            }
        }
        return changed
    }

    /** Remembers that this app wrote the clip marked [marker], so the resulting change is ignored. */
    public fun recordOwnWrite(marker: String) {
        if (ownWrites.size == MAX_OWN_WRITES) ownWrites.removeFirst()
        ownWrites.addLast(marker)
    }

    /** Whether a clipboard change carrying [marker] came from this app. */
    public fun isOwnWrite(marker: String?): Boolean = marker != null && marker in ownWrites

    /** A fresh random marker for a clip this app writes. */
    public fun newMarker(): String = ByteArray(12).also(random::nextBytes).let { Base64.getUrlEncoder().withoutPadding().encodeToString(it) }

    public companion object {
        public const val ACK_TIMEOUT_MS: Long = 15_000
        public const val MAX_PENDING: Int = 8
        private const val MAX_SEEN = 64
        private const val MAX_OUTGOING = 16
        private const val MAX_OWN_WRITES = 16
    }
}

/** Clipboard text could not be sent for [reason]. */
public class ClipTextException(public val reason: ClipReason) : Exception(reason.wire)
