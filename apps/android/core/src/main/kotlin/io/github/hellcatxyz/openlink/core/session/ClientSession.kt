package io.github.hellcatxyz.openlink.core.session

import io.github.hellcatxyz.openlink.core.framing.FrameErrorKind
import io.github.hellcatxyz.openlink.core.framing.FrameException
import io.github.hellcatxyz.openlink.core.framing.FrameReader
import io.github.hellcatxyz.openlink.core.framing.FrameWriter
import io.github.hellcatxyz.openlink.core.protocol.ConnState
import io.github.hellcatxyz.openlink.core.protocol.DecodeResult
import io.github.hellcatxyz.openlink.core.protocol.Envelope
import io.github.hellcatxyz.openlink.core.protocol.ErrorCode
import io.github.hellcatxyz.openlink.core.protocol.GoodbyeReason
import io.github.hellcatxyz.openlink.core.protocol.Limits
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.MessageId
import io.github.hellcatxyz.openlink.core.protocol.ProtocolCodec
import java.io.BufferedInputStream
import java.io.IOException
import java.net.Socket
import java.util.concurrent.atomic.AtomicLong
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.nanoseconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineName
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.ClosedSendChannelException
import kotlinx.coroutines.channels.ReceiveChannel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/**
 * The client (phone) side of one protocol session (specification §5).
 *
 * One actor coroutine owns all session state and processes, in order, everything from a single
 * bounded inbox: frames from the reader coroutine, deadline ticks from the timer coroutine and
 * commands from callers. No locks are needed. Writes are blocking socket writes guarded by a
 * watchdog that closes the socket when a write exceeds its time limit, because a coroutine
 * timeout cannot interrupt a blocking write.
 */
public class ClientSession private constructor(
    private val socket: Socket,
    private val config: SessionConfig,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO + CoroutineName("openlink-session"))
    private val inbox = Channel<Input>(INBOX_CAPACITY)
    private val rearm = Channel<Unit>(Channel.CONFLATED)
    private val eventChannel = Channel<SessionEvent>(EVENT_CAPACITY)
    private val result = CompletableDeferred<CloseReason>()
    private val reader = FrameReader(BufferedInputStream(socket.getInputStream()))
    private val writer = FrameWriter(socket.getOutputStream())

    /** Session events, ending with [SessionEvent.Closed]. */
    public val events: ReceiveChannel<SessionEvent> get() = eventChannel

    // Actor-owned state.
    private var state = ConnState.AWAITING_HELLO
    private var receiveDeadline = 0L
    private var nextPing: Long? = null
    private var nextId = 1L
    private val pings = ArrayDeque<Pair<MessageId, Long>>()
    private var readerDone = false

    // Shared with the timer and watchdog coroutines.
    private val wakeAt = AtomicLong(Long.MAX_VALUE)

    @Volatile
    private var writeTimedOut = false

    /** Sends a `ping` now. Ignored before the session is established or after it closed. */
    public suspend fun ping() {
        offer(Input.PingCommand)
    }

    /** Sends `goodbye` (`shutdown`), closes, and returns why the session ended. */
    public suspend fun close(): CloseReason {
        offer(Input.CloseCommand)
        return result.await()
    }

    /** Waits for the session to end. */
    public suspend fun awaitClosed(): CloseReason = result.await()

    private suspend fun offer(input: Input) {
        try {
            inbox.send(input)
        } catch (e: ClosedSendChannelException) {
            // The session already ended.
        }
    }

    private fun start() {
        receiveDeadline = now() + config.timing.helloTimeout.inWholeNanoseconds
        wakeAt.set(receiveDeadline)
        scope.launch { readLoop() }
        scope.launch { timerLoop() }
        scope.launch {
            val reason = try {
                actor()
            } catch (e: SessionClosed) {
                e.reason
            }
            finish(reason)
        }
    }

    private suspend fun readLoop() {
        while (true) {
            val next = try {
                reader.read()?.let { Input.Frame(it) } ?: Input.Eof
            } catch (e: FrameException) {
                Input.FrameFailed(e.kind)
            } catch (e: IOException) {
                Input.ReadFailed(e.message)
            }
            try {
                inbox.send(next)
            } catch (e: ClosedSendChannelException) {
                return
            }
            if (next !is Input.Frame) return
        }
    }

    /** Sends a tick when the earliest deadline passes, then waits until the actor handled it. */
    private suspend fun timerLoop() {
        while (true) {
            val wait = wakeAt.get() - now()
            if (wait > 0) {
                delay(wait.nanoseconds)
                continue
            }
            inbox.send(Input.Tick)
            rearm.receive()
        }
    }

    private suspend fun actor(): CloseReason {
        send(config.localHello, null)
        for (input in inbox) {
            when (input) {
                is Input.Frame -> {
                    // Only complete frames move the deadline (specification §3).
                    receiveDeadline = now() + config.timing.idleTimeout.inWholeNanoseconds
                    onPayload(input.payload)?.let { return it }
                    updateWake()
                }
                Input.Eof -> return CloseReason.PeerClosed
                is Input.FrameFailed -> {
                    readerDone = true
                    val code = input.kind.peerCode ?: return CloseReason.Truncated
                    return close(code to null, GoodbyeReason.PROTOCOL_ERROR, CloseReason.ProtocolError(code))
                }
                is Input.ReadFailed -> return if (writeTimedOut) CloseReason.WriteTimeout else CloseReason.Io(input.message)
                Input.Tick -> {
                    onTick()?.let { return it }
                    updateWake()
                    rearm.trySend(Unit)
                }
                Input.PingCommand -> if (state == ConnState.ESTABLISHED) sendPing()
                Input.CloseCommand -> return close(null, GoodbyeReason.SHUTDOWN, CloseReason.LocalShutdown)
            }
        }
        return CloseReason.LocalShutdown
    }

    private suspend fun onTick(): CloseReason? {
        val now = now()
        if (now >= receiveDeadline) {
            return when (state) {
                ConnState.AWAITING_HELLO -> close(null, GoodbyeReason.PROTOCOL_ERROR, CloseReason.HelloTimeout)
                ConnState.ESTABLISHED -> close(null, GoodbyeReason.IDLE_TIMEOUT, CloseReason.IdleTimeout)
            }
        }
        val due = nextPing
        if (due != null && now >= due) {
            sendPing()
            nextPing = now + config.timing.pingInterval.inWholeNanoseconds
        }
        return null
    }

    private suspend fun onPayload(payload: ByteArray): CloseReason? {
        val envelope = when (val decoded = ProtocolCodec.decode(payload, state)) {
            is DecodeResult.Ok -> decoded.envelope
            is DecodeResult.Failed -> {
                val error = decoded.error
                if (!error.fatal) {
                    send(Message.Error(error.code), error.replyTo)
                    return null
                }
                return if (error.code == ErrorCode.UNSUPPORTED_VERSION) {
                    close(error.code to error.replyTo, GoodbyeReason.UNSUPPORTED_VERSION, CloseReason.UnsupportedVersion)
                } else {
                    close(error.code to error.replyTo, GoodbyeReason.PROTOCOL_ERROR, CloseReason.ProtocolError(error.code))
                }
            }
        }
        val message = envelope.message
        when {
            state == ConnState.AWAITING_HELLO && message is Message.Hello -> {
                state = ConnState.ESTABLISHED
                nextPing = now() + config.timing.pingInterval.inWholeNanoseconds
                eventChannel.send(SessionEvent.Established(message))
            }
            message is Message.Goodbye -> {
                // Close without sending anything further; a clean FIN is best effort.
                shutdownOutputQuietly()
                return CloseReason.PeerGoodbye(message.reason)
            }
            state == ConnState.ESTABLISHED && message == Message.Ping -> send(Message.Pong, envelope.id)
            state == ConnState.ESTABLISHED && message == Message.Pong -> {
                val sentAt = envelope.replyTo?.let { id -> pings.firstOrNull { it.first == id } }
                if (sentAt != null) {
                    pings.remove(sentAt)
                    eventChannel.trySend(SessionEvent.PongReceived((now() - sentAt.second).nanoseconds))
                }
            }
            state == ConnState.ESTABLISHED && message is Message.Error ->
                eventChannel.send(SessionEvent.PeerError(message.code, envelope.replyTo))
            // The decoder already rejects every other combination.
            else -> return close(
                ErrorCode.INVALID_STATE to envelope.id,
                GoodbyeReason.PROTOCOL_ERROR,
                CloseReason.ProtocolError(ErrorCode.INVALID_STATE),
            )
        }
        return null
    }

    private suspend fun sendPing() {
        val id = send(Message.Ping, null)
        if (pings.size == MAX_OUTSTANDING_PINGS) pings.removeFirst()
        pings.addLast(id to now())
    }

    private fun updateWake() {
        wakeAt.set(minOf(receiveDeadline, nextPing ?: Long.MAX_VALUE))
    }

    /** Writes one message within [limit] and returns its id. */
    private suspend fun send(message: Message, replyTo: MessageId?, limit: Duration = config.timing.writeTimeout): MessageId {
        if (nextId > Limits.MAX_MESSAGE_ID) throw SessionClosed(CloseReason.IdsExhausted)
        val id = MessageId(nextId++)
        val payload = ProtocolCodec.encode(Envelope(id, replyTo, message))
        val watchdog = scope.launch {
            delay(limit)
            writeTimedOut = true
            closeQuietly()
        }
        try {
            writer.write(payload)
        } catch (e: IOException) {
            throw SessionClosed(if (writeTimedOut) CloseReason.WriteTimeout else CloseReason.Io(e.message))
        } finally {
            watchdog.cancel()
        }
        return id
    }

    /**
     * Optionally reports an error, sends `goodbye`, half-closes and waits for the peer to close,
     * all within the close grace period (specification §5 step 6). Returns [reason].
     */
    private suspend fun close(
        error: Pair<ErrorCode, MessageId?>?,
        goodbye: GoodbyeReason,
        reason: CloseReason,
    ): CloseReason {
        val deadline = now() + config.timing.closeGrace.inWholeNanoseconds
        fun remaining(): Duration = (deadline - now()).nanoseconds.coerceAtLeast(1.milliseconds)
        try {
            error?.let { (code, replyTo) -> send(Message.Error(code), replyTo, remaining()) }
            send(Message.Goodbye(goodbye), null, remaining())
            shutdownOutputQuietly()
            // Wait for the peer to close, unless the reader already stopped.
            if (!readerDone) {
                withTimeoutOrNull(remaining()) {
                    for (input in inbox) {
                        if (input is Input.Eof || input is Input.FrameFailed || input is Input.ReadFailed) break
                    }
                }
            }
        } catch (e: SessionClosed) {
            // Best effort while closing.
        }
        return reason
    }

    private suspend fun finish(reason: CloseReason) {
        closeQuietly()
        inbox.close()
        withTimeoutOrNull(config.timing.closeGrace) { eventChannel.send(SessionEvent.Closed(reason)) }
        eventChannel.close()
        result.complete(reason)
        scope.cancel()
    }

    private fun now(): Long = System.nanoTime()

    /** Best effort: the socket may already be closed or reset. */
    private fun shutdownOutputQuietly() {
        try {
            socket.shutdownOutput()
        } catch (e: IOException) {
            // Nothing left to do on a broken socket.
        }
    }

    private fun closeQuietly() {
        try {
            socket.close()
        } catch (e: IOException) {
            // Closing is best effort.
        }
    }

    private class SessionClosed(val reason: CloseReason) : Exception(null, null, false, false)

    private sealed interface Input {
        class Frame(val payload: ByteArray) : Input
        data object Eof : Input
        class FrameFailed(val kind: FrameErrorKind) : Input
        class ReadFailed(val message: String?) : Input
        data object Tick : Input
        data object PingCommand : Input
        data object CloseCommand : Input
    }

    public companion object {
        /** Capacity of the event channel. */
        public const val EVENT_CAPACITY: Int = 32

        /** Capacity of the inbox shared by inbound frames, ticks and commands. */
        public const val INBOX_CAPACITY: Int = 32

        /** Maximum pings awaiting a pong; the oldest is forgotten first. */
        public const val MAX_OUTSTANDING_PINGS: Int = 4

        /** Starts a session on a connected socket. The session owns and eventually closes it. */
        public fun start(socket: Socket, config: SessionConfig): ClientSession =
            ClientSession(socket, config).also { it.start() }
    }
}
