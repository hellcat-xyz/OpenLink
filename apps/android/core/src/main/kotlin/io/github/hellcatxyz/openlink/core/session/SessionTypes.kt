package io.github.hellcatxyz.openlink.core.session

import io.github.hellcatxyz.openlink.core.protocol.ErrorCode
import io.github.hellcatxyz.openlink.core.protocol.GoodbyeReason
import io.github.hellcatxyz.openlink.core.protocol.Message
import io.github.hellcatxyz.openlink.core.protocol.MessageId
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

/** Session timing. Defaults are the specification values (§6.3); tests shorten them. */
public data class Timing(
    val helloTimeout: Duration = 10.seconds,
    val pingInterval: Duration = 30.seconds,
    val idleTimeout: Duration = 90.seconds,
    val writeTimeout: Duration = 10.seconds,
    val closeGrace: Duration = 2.seconds,
)

/** Configuration of a client session. */
public data class SessionConfig(
    val localHello: Message.Hello,
    val timing: Timing = Timing(),
)

/** Lifecycle state of a session, published as a `StateFlow`. Moves only forward. */
public sealed interface SessionState {
    /** Our hello is sent or being sent; the peer's hello has not arrived. */
    public data object AwaitingHello : SessionState

    /** Both hellos were exchanged. */
    public data class Established(val peer: Message.Hello) : SessionState

    /** The session ended: its socket is closed and its coroutines have finished. Terminal. */
    public data class Closed(val reason: CloseReason) : SessionState
}

/**
 * Informational notifications from a running session. Disposable: dropped when the event channel
 * is full. Lifecycle changes are reported through [SessionState] instead.
 */
public sealed interface SessionEvent {
    /** A pong answered one of our pings. */
    public data class PongReceived(val rtt: Duration) : SessionEvent

    /** The peer reported a non-fatal error. */
    public data class PeerError(val code: ErrorCode, val replyTo: MessageId?) : SessionEvent

    /** A feature message or `unpair` arrived. `unpair` is also reported on `peerUnpaired`. */
    public data class Received(val message: Message) : SessionEvent
}

/** Why a session ended. */
public sealed interface CloseReason {
    /** Closed locally; `goodbye` (`shutdown`) was sent. */
    public data object LocalShutdown : CloseReason

    /** The peer sent `goodbye`. */
    public data class PeerGoodbye(val reason: GoodbyeReason) : CloseReason

    /** The peer closed the stream between frames without `goodbye`. */
    public data object PeerClosed : CloseReason

    /** The peer's `hello` did not arrive in time. */
    public data object HelloTimeout : CloseReason

    /** No complete frame arrived within the idle timeout. */
    public data object IdleTimeout : CloseReason

    /** The peer violated the protocol; we reported [code] and closed. */
    public data class ProtocolError(val code: ErrorCode) : CloseReason

    /** The peer speaks another major version. */
    public data object UnsupportedVersion : CloseReason

    /** A frame write did not complete in time. */
    public data object WriteTimeout : CloseReason

    /** The stream ended inside a frame. */
    public data object Truncated : CloseReason

    /** Transport error. */
    public data class Io(val message: String?) : CloseReason

    /** All message ids were used. */
    public data object IdsExhausted : CloseReason

    /**
     * An unexpected local failure (a bug, not a peer or network condition). The socket was closed.
     * [type] is the exception class name. Has no Rust counterpart, where such a bug is a panic.
     */
    public data class Internal(val type: String?) : CloseReason
}
