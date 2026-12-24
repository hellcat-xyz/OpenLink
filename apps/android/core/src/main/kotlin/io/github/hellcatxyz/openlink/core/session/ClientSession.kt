package io.github.hellcatxyz.openlink.core.session

import io.github.hellcatxyz.openlink.core.framing.FrameErrorKind
import io.github.hellcatxyz.openlink.core.framing.FrameException
import io.github.hellcatxyz.openlink.core.framing.FrameReader
import io.github.hellcatxyz.openlink.core.framing.FrameWriter
import io.github.hellcatxyz.openlink.core.protocol.ConnState
import io.github.hellcatxyz.openlink.core.protocol.DecodeResult
import io.github.hellcatxyz.openlink.core.protocol.Envelope
import io.github.hellcatxyz.openlink.core.protocol.ErrorCode
import io.github.hellcatxyz.openlink.core.protocol.FeatureState
import io.github.hellcatxyz.openlink.core.protocol.GoodbyeReason
import io.github.hellcatxyz.openlink.core.protocol.Limits
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.MessageId
import io.github.hellcatxyz.openlink.core.protocol.ProtocolCodec
import io.github.hellcatxyz.openlink.core.protocol.capability
import java.io.BufferedInputStream
import java.io.IOException
import java.net.Socket
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import kotlin.coroutines.cancellation.CancellationException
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
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.job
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
 *
 * The session never waits on its consumers: lifecycle changes are published on [state], and
 * informational [events] are dropped when nobody reads them. However the actor ends (normally,
 * through an I/O failure or an unexpected exception), the socket is closed, every session
 * coroutine finishes, and only then do [state] become [SessionState.Closed] and [awaitClosed]
 * return.
 */
public class ClientSession private constructor(
    private val socket: Socket,
    private val config: SessionConfig,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO + CoroutineName("openlink-session"))
    private val inbox = Channel<Input>(INBOX_CAPACITY)
    private val rearm = Channel<Unit>(Channel.CONFLATED)
    private val reschedule = Channel<Unit>(Channel.CONFLATED)
    private val eventChannel = Channel<SessionEvent>(EVENT_CAPACITY)
    private val stateFlow = MutableStateFlow<SessionState>(SessionState.AwaitingHello)
    private val result = CompletableDeferred<CloseReason>()
    private val reader = FrameReader(BufferedInputStream(socket.getInputStream()))
    private val writer = FrameWriter(socket.getOutputStream())

    /** Informational events. Dropped when the channel is full; closed when the session ends. */
    public val events: ReceiveChannel<SessionEvent> get() = eventChannel

    /** Lifecycle state, ending with [SessionState.Closed]. */
    public val state: StateFlow<SessionState> = stateFlow.asStateFlow()

    private val unpairedFlow = MutableStateFlow(false)

    /**
     * Becomes `true` when the PC sent `unpair`. A control signal, never dropped under event
     * backpressure, and set before any later frame (such as `goodbye`) is processed.
     */
    public val peerUnpaired: StateFlow<Boolean> = unpairedFlow.asStateFlow()

    private val peerFeatureFlow = MutableStateFlow(FeatureState())

    /**
     * The PC's latest `feature_state` (§11.4), all flags `false` until the first one arrives.
     * Authorization state, so it is a `StateFlow`, never dropped under event backpressure.
     */
    public val peerFeatures: StateFlow<FeatureState> = peerFeatureFlow.asStateFlow()

    private val droppedFlow = MutableStateFlow(0L)

    /**
     * Number of feature messages dropped because [events] was full. Owners that keep state
     * derived from feature messages resynchronize when it changes.
     */
    public val droppedFeatureEvents: StateFlow<Long> = droppedFlow.asStateFlow()

    // Actor-owned state.
    private var conn = ConnState.AWAITING_HELLO
    private var receiveDeadline = 0L
    private var nextPing: Long? = null
    private var nextId = 1L
    private val pings = ArrayDeque<Pair<MessageId, Long>>()
    private var readerDone = false
    private var droppedEvents = 0L

    // Shared with the timer and watchdog coroutines.
    private val wakeAt = AtomicLong(Long.MAX_VALUE)

    @Volatile
    private var writeTimedOut = false

    /** Sends a `ping` now. Ignored before the session is established or after it closed. */
    public suspend fun ping() {
        deliver(Input.PingCommand)
    }

    /**
     * Sends `goodbye` (`shutdown`), closes, and returns why the session ended. Cancelling the
     * caller does not cancel the close once it was queued.
     */
    public suspend fun close(): CloseReason {
        deliver(Input.CloseCommand)
        return result.await()
    }

    /** Waits for the session to end. */
    public suspend fun awaitClosed(): CloseReason = result.await()

    /**
     * Sends a feature message or `unpair`. Dropped before the session is established and when the
     * PC did not list the message's capability (specification §11).
     */
    public suspend fun send(message: Message) {
        deliver(Input.SendCommand(message, null))
    }

    /**
     * Like [send], but [gate] is evaluated by the session right before writing: a message whose
     * gate returns `false` (for example because the user revoked the feature while it waited in
     * the queue) is dropped.
     */
    public suspend fun send(message: Message, gate: () -> Boolean) {
        deliver(Input.SendCommand(message, gate))
    }

    /** Sends `goodbye` with [reason] (for example `unpaired` or `disconnected`) and closes. */
    public suspend fun closeWith(reason: GoodbyeReason): CloseReason {
        deliver(Input.CloseWithCommand(reason))
        return result.await()
    }

    /** Queues [input] for the actor; `false` if the session already ended. */
    private suspend fun deliver(input: Input): Boolean = try {
        inbox.send(input)
        true
    } catch (e: ClosedSendChannelException) {
        false
    }

    private fun start() {
        receiveDeadline = now() + config.timing.helloTimeout.inWholeNanoseconds
        wakeAt.set(receiveDeadline)
        scope.launch { readLoop() }
        scope.launch { timerLoop() }
        scope.launch { runActor() }
    }

    private suspend fun runActor() {
        var reason: CloseReason = CloseReason.Internal(null)
        try {
            reason = try {
                actor()
            } catch (e: SessionClosed) {
                e.reason
            }
        } catch (e: CancellationException) {
            reason = CloseReason.LocalShutdown
            throw e
        } catch (e: Exception) {
            reason = CloseReason.Internal(e::class.java.name)
        } finally {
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
            } catch (e: RuntimeException) {
                // A blocking read cannot throw CancellationException; anything else is a failure.
                Input.ReadFailed(e::class.java.name)
            }
            if (!deliver(next) || next !is Input.Frame) return
        }
    }

    /**
     * Sends a tick when the earliest deadline passes, then waits until the actor handled it. The
     * actor signals [reschedule] when it moves the deadline earlier, so the timer never oversleeps.
     */
    private suspend fun timerLoop() {
        while (true) {
            val wait = wakeAt.get() - now()
            if (wait > 0) {
                withTimeoutOrNull(wait.nanoseconds) { reschedule.receive() }
                continue
            }
            if (!deliver(Input.Tick)) return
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
                Input.PingCommand -> if (conn == ConnState.ESTABLISHED) sendPing()
                Input.CloseCommand -> return close(null, GoodbyeReason.SHUTDOWN, CloseReason.LocalShutdown)
                is Input.CloseWithCommand -> return close(null, input.reason, CloseReason.LocalShutdown)
                is Input.SendCommand -> if (input.gate?.invoke() != false) sendFeature(input.message)
            }
        }
        return CloseReason.LocalShutdown
    }

    private suspend fun onTick(): CloseReason? {
        val now = now()
        if (now >= receiveDeadline) {
            return when (conn) {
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
        val envelope = when (val decoded = ProtocolCodec.decode(payload, conn)) {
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
            conn == ConnState.AWAITING_HELLO && message is Message.Hello -> {
                conn = ConnState.ESTABLISHED
                nextPing = now() + config.timing.pingInterval.inWholeNanoseconds
                stateFlow.value = SessionState.Established(message)
            }
            message is Message.Goodbye -> {
                // Close without sending anything further; a clean FIN is best effort.
                shutdownOutputQuietly()
                return CloseReason.PeerGoodbye(message.reason)
            }
            conn == ConnState.ESTABLISHED && message == Message.Ping -> send(Message.Pong, envelope.id)
            conn == ConnState.ESTABLISHED && message == Message.Pong -> {
                val sentAt = envelope.replyTo?.let { id -> pings.firstOrNull { it.first == id } }
                if (sentAt != null) {
                    pings.remove(sentAt)
                    notify(SessionEvent.PongReceived((now() - sentAt.second).nanoseconds))
                }
            }
            conn == ConnState.ESTABLISHED && message is Message.Error ->
                notify(SessionEvent.PeerError(message.code, envelope.replyTo))
            conn == ConnState.ESTABLISHED && message == Message.Unpair -> {
                unpairedFlow.value = true
                notify(SessionEvent.Received(message))
            }
            conn == ConnState.ESTABLISHED && message.capability != null -> {
                if (message.capability in config.localHello.capabilities) {
                    if (message is Message.Features) peerFeatureFlow.value = message.state
                    notify(SessionEvent.Received(message))
                } else {
                    send(Message.Error(ErrorCode.UNSUPPORTED_MESSAGE), envelope.id)
                }
            }
            // The decoder already rejects every other combination.
            else -> return close(
                ErrorCode.INVALID_STATE to envelope.id,
                GoodbyeReason.PROTOCOL_ERROR,
                CloseReason.ProtocolError(ErrorCode.INVALID_STATE),
            )
        }
        return null
    }

    private fun sendFeature(message: Message) {
        val peer = (stateFlow.value as? SessionState.Established)?.peer ?: return
        val allowed = when (message) {
            Message.Unpair -> true
            else -> message.capability?.let { it in peer.capabilities } ?: false
        }
        if (allowed) send(message, null)
    }

    /** Queues an informational event without waiting; drops it when the channel is full. */
    private fun notify(event: SessionEvent) {
        if (eventChannel.trySend(event).isFailure) {
            droppedEvents++
            if (event is SessionEvent.Received) droppedFlow.value = droppedFlow.value + 1
        }
    }

    private suspend fun sendPing() {
        val id = send(Message.Ping, null)
        if (pings.size == MAX_OUTSTANDING_PINGS) pings.removeFirst()
        pings.addLast(id to now())
    }

    private fun updateWake() {
        val next = minOf(receiveDeadline, nextPing ?: Long.MAX_VALUE)
        if (next < wakeAt.getAndSet(next)) reschedule.trySend(Unit)
    }

    /**
     * Writes one message within [limit] and returns its id. The write and its watchdog race for
     * one outcome: exactly one of them wins, so a write that completes at the moment the limit
     * expires is either a success or a [CloseReason.WriteTimeout], never both.
     */
    private fun send(message: Message, replyTo: MessageId?, limit: Duration = config.timing.writeTimeout): MessageId {
        if (nextId > Limits.MAX_MESSAGE_ID) throw SessionClosed(CloseReason.IdsExhausted)
        val id = MessageId(nextId++)
        val payload = ProtocolCodec.encode(Envelope(id, replyTo, message))
        val outcome = AtomicInteger(WRITING)
        val watchdog = scope.launch {
            delay(limit)
            if (outcome.compareAndSet(WRITING, TIMED_OUT)) {
                writeTimedOut = true
                closeQuietly()
            }
        }
        try {
            writer.write(payload)
        } catch (e: IOException) {
            val reason = if (outcome.compareAndSet(WRITING, FINISHED)) CloseReason.Io(e.message) else CloseReason.WriteTimeout
            throw SessionClosed(reason)
        } finally {
            watchdog.cancel()
        }
        // The watchdog fired first and closed the socket, even though the write returned.
        if (!outcome.compareAndSet(WRITING, FINISHED)) throw SessionClosed(CloseReason.WriteTimeout)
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

    /**
     * Releases everything. Not suspending, so it also runs when the actor is cancelled. The
     * terminal state is published only after every session coroutine has finished.
     */
    private fun finish(reason: CloseReason) {
        closeQuietly()
        inbox.close()
        eventChannel.close()
        val job = scope.coroutineContext.job
        job.invokeOnCompletion {
            stateFlow.value = SessionState.Closed(reason)
            result.complete(reason)
        }
        // Closing the socket above unblocks the reader; cancelling stops the timer and watchdogs.
        scope.cancel()
    }

    private fun now(): Long = System.nanoTime()

    /**
     * Best effort: the socket may already be closed or reset. TLS sockets are not half-closed:
     * Conscrypt's `shutdownOutput()` sends no `close_notify` (spike S1), so the session waits for
     * the PC's `close_notify` and then closes, which sends its own (specification §5 step 6).
     */
    private fun shutdownOutputQuietly() {
        if (socket is javax.net.ssl.SSLSocket) return
        try {
            socket.shutdownOutput()
        } catch (e: IOException) {
            // Nothing left to do on a broken socket.
        } catch (e: UnsupportedOperationException) {
            // Not supported by this socket type.
        }
    }

    private fun closeQuietly() = closeQuietly(socket)

    private class SessionClosed(val reason: CloseReason) : Exception(null, null, false, false)

    private sealed interface Input {
        class Frame(val payload: ByteArray) : Input
        data object Eof : Input
        class FrameFailed(val kind: FrameErrorKind) : Input
        class ReadFailed(val message: String?) : Input
        data object Tick : Input
        data object PingCommand : Input
        data object CloseCommand : Input
        class CloseWithCommand(val reason: GoodbyeReason) : Input
        class SendCommand(val message: Message, val gate: (() -> Boolean)?) : Input
    }

    public companion object {
        /** Capacity of the informational event channel. Further events are dropped until it drains. */
        public const val EVENT_CAPACITY: Int = 32

        /** Capacity of the inbox shared by inbound frames, ticks and commands. */
        public const val INBOX_CAPACITY: Int = 32

        /** Maximum pings awaiting a pong; the oldest is forgotten first. */
        public const val MAX_OUTSTANDING_PINGS: Int = 4

        // Outcomes of one write, decided once by the writer or the watchdog.
        private const val WRITING = 0
        private const val FINISHED = 1
        private const val TIMED_OUT = 2

        /**
         * Starts a session on a connected socket. The session owns the socket and eventually
         * closes it, also when this function throws.
         */
        public fun start(socket: Socket, config: SessionConfig): ClientSession {
            val session = try {
                ClientSession(socket, config)
            } catch (e: Exception) {
                closeQuietly(socket)
                throw e
            }
            session.start()
            return session
        }

        private fun closeQuietly(socket: Socket) {
            try {
                socket.close()
            } catch (e: IOException) {
                // Closing is best effort.
            }
        }
    }
}
