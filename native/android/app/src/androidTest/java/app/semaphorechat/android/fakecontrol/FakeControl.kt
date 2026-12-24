package app.semaphorechat.android.fakecontrol

import java.io.IOException
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URI
import java.util.UUID

/*
 * The device tests' request to the fake server's control API (`POST /__control/{name}`), over a
 * plain socket: Android's cleartext policy covers the platform's HTTP stacks, not this.
 * src/test compiles this directory too (FakeControlTest), so it uses nothing from Android.
 */

/**
 * The emulator's own network sometimes loses a connection's reply and resends it after about 6 s
 * (measured: 5.5 to 6.5 s), so an attempt waits long enough to get that resend.
 */
private const val CONNECT_TIMEOUT_MS = 10_000

/** A connection that never opened carried nothing, so it is tried again. */
private const val CONNECT_ATTEMPTS = 3

private const val LOG_TAG = "SemaphoreFakeControl"

/**
 * How often a control is sent before it counts as unanswered. Every try carries the same id, and
 * the fake server runs a control once per id and gives a repeat the same answer (control_ids.rs),
 * so any control can be sent again (#1621).
 */
private const val ATTEMPTS = 4

/**
 * A control answers in milliseconds, and a new connection is quicker than the 6 s resend. One that
 * does take longer has all the tries together (16 s): a repeat waits for the run already going on.
 */
private const val READ_TIMEOUT_MS = 4_000

/**
 * Sends one control and returns the answer's body. A refusal is an [AssertionError]. No answer
 * after [ATTEMPTS] tries, or no connection after [CONNECT_ATTEMPTS], is an [IOException]. Every
 * retry goes to [log]: stdout is logcat on the device, where android-device-test.sh prints these
 * lines.
 */
fun fakeControl(
    server: String,
    name: String,
    json: String,
    connectTimeoutMs: Int = CONNECT_TIMEOUT_MS,
    readTimeoutMs: Int = READ_TIMEOUT_MS,
    log: (String) -> Unit = ::println,
    open: (InetSocketAddress, Int) -> Socket = ::openSocket,
): String {
    val url = URI(server)
    val id = UUID.randomUUID()
    val body = json.toByteArray(Charsets.UTF_8)
    val head = "POST /__control/$name HTTP/1.1\r\nHost: ${url.host}\r\nContent-Type: application/json\r\n" +
        "X-Control-Id: $id\r\nContent-Length: ${body.size}\r\nConnection: close\r\n\r\n"
    val started = System.nanoTime()
    fun unanswered(attempts: Int, e: IOException): IOException {
        val waited = (System.nanoTime() - started) / 1_000_000
        return IOException(
            "fake server control $name ($server) got no answer: waited $waited ms, attempts: $attempts, id $id; $e",
            e,
        )
    }
    var attempt = 1
    while (true) {
        val socket = try {
            openWithRetry({ open(InetSocketAddress(url.host, url.port), connectTimeoutMs) }) { failed, e ->
                log("$LOG_TAG: $name: connection attempt $failed of $CONNECT_ATTEMPTS failed, trying again: $e")
            }
        } catch (e: IOException) {
            throw unanswered(attempt, e)
        }
        val response = try {
            socket.use {
                it.soTimeout = readTimeoutMs
                it.getOutputStream().apply {
                    write(head.toByteArray(Charsets.UTF_8))
                    write(body)
                    flush()
                }
                it.getInputStream().readBytes().toString(Charsets.UTF_8)
            }
        } catch (e: IOException) {
            if (attempt == ATTEMPTS) throw unanswered(attempt, e)
            log("$LOG_TAG: $name: no answer to try $attempt of $ATTEMPTS, sending it again (id $id): $e")
            attempt++
            continue
        }
        val status = response.substringBefore("\r\n")
        if (!status.contains(" 200 ")) {
            throw AssertionError("the fake server refused $name: ${response.take(300)}")
        }
        return response.substringAfter("\r\n\r\n")
    }
}

private fun openSocket(address: InetSocketAddress, timeoutMs: Int): Socket {
    val socket = Socket()
    try {
        socket.connect(address, timeoutMs)
    } catch (e: IOException) {
        socket.close()
        throw e
    }
    return socket
}

private fun openWithRetry(open: () -> Socket, retrying: (Int, IOException) -> Unit): Socket {
    repeat(CONNECT_ATTEMPTS - 1) { failed ->
        try {
            return open()
        } catch (e: IOException) {
            // Tried again; the last attempt's error is the one thrown.
            retrying(failed + 1, e)
        }
    }
    return open()
}
