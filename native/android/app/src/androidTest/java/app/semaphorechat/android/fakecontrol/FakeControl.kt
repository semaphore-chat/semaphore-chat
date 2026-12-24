package app.semaphorechat.android.fakecontrol

import java.io.IOException
import java.net.InetSocketAddress
import java.net.Socket
import java.net.URI

/*
 * The device tests' request to the fake server's control API (`POST /__control/{name}`), over a
 * plain socket: Android's cleartext policy covers the platform's HTTP stacks, not this.
 * src/test compiles this directory too (FakeControlTest), so it uses nothing from Android.
 */

/** Controls that only read, or that leave the same state when sent twice. */
private val REPEATABLE = setOf(
    "requests", "upload_digests", "dm_call_declines", "push_last",
    "count_uploads", "delay_route", "public_settings", "set_unread", "sign_in_as", "reset",
)

/**
 * The emulator's own network sometimes loses a connection's reply and resends it after about 6 s
 * (measured: 5.5 to 6.5 s), so an attempt waits long enough to get that resend.
 */
private const val CONNECT_TIMEOUT_MS = 10_000

/** A connection that never opened carried nothing, so any control may try it again. */
private const val CONNECT_ATTEMPTS = 3

private const val LOG_TAG = "SemaphoreFakeControl"

// A control answers in milliseconds; the slack is for a loaded CI runner.
private const val READ_TIMEOUT_MS = 15_000

/**
 * Sends one control and returns the answer's body. A refusal is an [AssertionError]. A connection
 * that doesn't open is tried [CONNECT_ATTEMPTS] times; one that stalls after that is an
 * [IOException] after the timeout, once more only for [REPEATABLE] ones. Every retry goes to
 * [log]: stdout is logcat on the device, where android-device-test.sh prints these lines.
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
    val body = json.toByteArray(Charsets.UTF_8)
    val head = "POST /__control/$name HTTP/1.1\r\nHost: ${url.host}\r\nContent-Type: application/json\r\n" +
        "Content-Length: ${body.size}\r\nConnection: close\r\n\r\n"
    val attempts = if (name in REPEATABLE) 2 else 1
    val started = System.nanoTime()
    var attempt = 1
    while (true) {
        val response = try {
            val connect = { open(InetSocketAddress(url.host, url.port), connectTimeoutMs) }
            openWithRetry(connect) { failed, e ->
                log("$LOG_TAG: $name: connection attempt $failed of $CONNECT_ATTEMPTS failed, trying again: $e")
            }.use { socket ->
                socket.soTimeout = readTimeoutMs
                socket.getOutputStream().apply {
                    write(head.toByteArray(Charsets.UTF_8))
                    write(body)
                    flush()
                }
                socket.getInputStream().readBytes().toString(Charsets.UTF_8)
            }
        } catch (e: IOException) {
            if (attempt++ < attempts) {
                log("$LOG_TAG: $name: no answer, sending it again: $e")
                continue
            }
            val waited = (System.nanoTime() - started) / 1_000_000
            throw IOException(
                "fake server control $name ($server) got no answer: waited $waited ms, attempts: $attempts; $e",
                e,
            )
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
