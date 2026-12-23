package io.github.hellcatxyz.openlink.core.transport

import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/** The address is not a loopback address; plaintext is never used on a network. */
public class NotLoopbackException(address: InetAddress) :
    IOException("${address.hostAddress} is not a loopback address; the plaintext development transport only allows 127.0.0.0/8 and ::1")

/**
 * Plaintext TCP restricted to loopback addresses (specification §2.2). Development and tests only;
 * replaced by the TLS transport in M2. Takes an [InetAddress] rather than a host name so that no
 * DNS lookup can happen before the loopback check.
 */
public object LoopbackTransport {
    public val CONNECT_TIMEOUT: Duration = 5.seconds

    public suspend fun connect(address: InetAddress, port: Int, timeout: Duration = CONNECT_TIMEOUT): Socket {
        if (!address.isLoopbackAddress) throw NotLoopbackException(address)
        require(port in 1..65535) { "port $port" }
        return withContext(Dispatchers.IO) {
            val socket = Socket()
            try {
                socket.tcpNoDelay = true
                socket.connect(InetSocketAddress(address, port), timeout.inWholeMilliseconds.toInt())
                socket
            } catch (e: IOException) {
                socket.close()
                throw e
            }
        }
    }
}
