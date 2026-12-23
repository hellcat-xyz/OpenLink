package io.github.hellcatxyz.openlink.core.connection

import kotlin.random.Random
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.minutes
import kotlin.time.Duration.Companion.seconds

/**
 * Exponential backoff with full jitter for reconnection attempts. Provisional values until the
 * physical-device background measurements (spike S3) are done; kept internal to the app.
 */
public class ReconnectPolicy(
    private val initial: Duration = 1.seconds,
    private val maximum: Duration = 5.minutes,
    private val random: Random = Random.Default,
) {
    private var attempt = 0

    /** Delay before the next attempt: uniform in `[initial/2, min(maximum, initial * 2^attempt)]`. */
    public fun nextDelay(): Duration {
        val cap = (initial.inWholeMilliseconds shl attempt.coerceAtMost(20)).coerceAtMost(maximum.inWholeMilliseconds)
        attempt++
        val low = initial.inWholeMilliseconds / 2
        return (low + random.nextLong((cap - low).coerceAtLeast(1))).milliseconds
    }

    /** Call after a successful session or when the network changes, so the next try is fast. */
    public fun reset() {
        attempt = 0
    }

    public val attempts: Int get() = attempt
}
