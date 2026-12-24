package io.github.hellcatxyz.openlink.core.pairing

import io.github.hellcatxyz.openlink.core.framing.FrameReader
import io.github.hellcatxyz.openlink.core.framing.FrameWriter
import io.github.hellcatxyz.openlink.core.protocol.ConnState
import io.github.hellcatxyz.openlink.core.protocol.DecodeResult
import io.github.hellcatxyz.openlink.core.protocol.Envelope
import io.github.hellcatxyz.openlink.core.protocol.ErrorCode
import io.github.hellcatxyz.openlink.core.protocol.GoodbyeReason
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.MessageId
import io.github.hellcatxyz.openlink.core.protocol.PairRejectReason
import io.github.hellcatxyz.openlink.core.protocol.ProtocolCodec
import java.io.BufferedInputStream
import java.io.IOException
import java.net.SocketTimeoutException
import javax.net.ssl.SSLSocket
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** How a pairing attempt ended. */
public sealed interface PairResult {
    /** The PC stored this phone; the phone must now store the PC, then reconnect as trusted. */
    public data class Accepted(val pcHello: Message.Hello, val sas: String) : PairResult

    /** The PC sent `pair_rejected`. */
    public data class Rejected(val reason: PairRejectReason) : PairResult

    /** The PC refused the proof or its window closed (`pairing_failed`). */
    public data object Failed : PairResult

    /** Another phone is pairing (`busy`); retry after 2 s. */
    public data object Busy : PairResult

    /** The user cancelled on the phone. */
    public data object Cancelled : PairResult

    /** No answer in time. */
    public data object Timeout : PairResult

    /** The connection broke or the PC violated the protocol. */
    public data class Broken(val detail: String) : PairResult
}

/**
 * The phone's side of a pairing-only connection (specification §8.2, §8.5) on a socket opened with
 * ALPN `openlink-pair/1` and the PC fingerprint from the QR code pinned. Blocking I/O on
 * [Dispatchers.IO]; every wait is bounded by a socket read timeout.
 */
public class PairingClient(
    private val pcHelloTimeout: Duration = 10.seconds,
    private val decisionTimeout: Duration = 130.seconds,
) {
    /**
     * Runs the exchange. [onSas] receives the code to show; [userDecision] completes when the
     * user confirms (`true`) or cancels (`false`) on the phone. The PC decides; a cancel on the
     * phone sends `goodbye` and ends the attempt.
     */
    public suspend fun run(
        socket: SSLSocket,
        payload: QrPayload,
        phoneFingerprint: ByteArray,
        hello: Message.Hello,
        onSas: (String) -> Unit,
        userDecision: CompletableDeferred<Boolean>,
    ): PairResult = withContext(Dispatchers.IO) {
        val reader = FrameReader(BufferedInputStream(socket.inputStream))
        val writer = FrameWriter(socket.outputStream)
        var nextId = 1L
        fun send(message: Message) {
            writer.write(ProtocolCodec.encode(Envelope(MessageId(nextId++), null, message)))
        }
        fun receive(state: ConnState, timeout: Duration): Message? {
            socket.soTimeout = timeout.inWholeMilliseconds.coerceIn(1, Int.MAX_VALUE.toLong()).toInt()
            val frame = reader.read() ?: return null
            return when (val decoded = ProtocolCodec.decode(frame, state)) {
                is DecodeResult.Ok -> decoded.envelope.message
                // Before the PC's hello, `error` is allowed on a pairing connection (§8.5).
                is DecodeResult.Failed -> if (state == ConnState.AWAITING_HELLO) {
                    (ProtocolCodec.decode(frame, ConnState.ESTABLISHED) as? DecodeResult.Ok)?.envelope?.message
                } else {
                    null
                }
            }
        }
        val secret = payload.secret
        try {
            send(hello)
            send(Message.PairRequest(PairingCrypto.proof(secret, payload.pc, phoneFingerprint)))
            val first = receive(ConnState.AWAITING_HELLO, pcHelloTimeout)
            val pcHello = when (first) {
                is Message.Hello -> first
                is Message.Error -> return@withContext if (first.code == ErrorCode.BUSY) PairResult.Busy else PairResult.Failed
                null -> return@withContext PairResult.Broken("connection closed before the PC answered")
                else -> return@withContext PairResult.Broken("unexpected ${first.typeName}")
            }
            val challenge = receive(ConnState.ESTABLISHED, pcHelloTimeout) as? Message.PairChallenge
                ?: return@withContext PairResult.Broken("expected pair_challenge")
            val sas = PairingCrypto.formatSas(PairingCrypto.sas(payload.pc, phoneFingerprint, challenge.nonce))
            onSas(sas)
            // The PC's answer and the user's cancel race; a read thread reports the answer.
            val answer = CompletableDeferred<Message?>()
            val readThread = Thread {
                answer.complete(runCatching { receive(ConnState.ESTABLISHED, decisionTimeout) }.getOrNull())
            }.apply {
                isDaemon = true
                start()
            }
            val result = kotlinx.coroutines.selects.select<PairResult> {
                answer.onAwait { message ->
                    when (message) {
                        Message.PairAccepted -> PairResult.Accepted(pcHello, sas)
                        is Message.PairRejected -> PairResult.Rejected(message.reason)
                        null -> PairResult.Timeout
                        else -> PairResult.Broken("unexpected ${message.typeName}")
                    }
                }
                userDecision.onAwait { confirmed ->
                    if (confirmed) {
                        // Confirming on the phone only records the user's view; the PC decides.
                        val message = answer.await()
                        when (message) {
                            Message.PairAccepted -> PairResult.Accepted(pcHello, sas)
                            is Message.PairRejected -> PairResult.Rejected(message.reason)
                            null -> PairResult.Timeout
                            else -> PairResult.Broken("unexpected ${message.typeName}")
                        }
                    } else {
                        PairResult.Cancelled
                    }
                }
            }
            try {
                send(Message.Goodbye(GoodbyeReason.SHUTDOWN))
            } catch (e: IOException) {
                // The PC may already have closed.
            }
            readThread.interrupt()
            result
        } catch (e: SocketTimeoutException) {
            PairResult.Timeout
        } catch (e: IOException) {
            PairResult.Broken(e.javaClass.simpleName)
        } finally {
            secret.fill(0)
            // Closing an SSLSocket sends close_notify (§5 step 6).
            try {
                socket.close()
            } catch (e: IOException) {
                // Already closed.
            }
        }
    }
}
