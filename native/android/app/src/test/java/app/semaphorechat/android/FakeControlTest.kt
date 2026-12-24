package app.semaphorechat.android

import app.semaphorechat.android.fakecontrol.fakeControl
import java.io.IOException
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.net.SocketTimeoutException
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class FakeControlTest {
    /**
     * A server that reads each request, then writes [answer] and closes, or with no answer (always,
     * or for the first [silent] requests) says nothing.
     */
    private fun withServer(
        answer: String?,
        silent: Int = 0,
        test: (server: String, requests: List<String>) -> Unit,
    ) {
        val listener = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
        val accepted = CopyOnWriteArrayList<Socket>()
        val requests = CopyOnWriteArrayList<String>()
        val acceptor = thread {
            while (true) {
                val socket = runCatching { listener.accept() }.getOrNull() ?: break
                accepted += socket
                // The whole request first: closing with unread bytes resets the connection.
                val input = socket.getInputStream()
                var seen = ""
                while (!seen.endsWith("\r\n\r\n{}")) seen += input.read().toChar()
                requests += seen
                if (answer != null && requests.size > silent) {
                    socket.getOutputStream().write(answer.toByteArray())
                    socket.close()
                }
            }
        }
        try {
            test("http://127.0.0.1:${listener.localPort}", requests)
        } finally {
            listener.close()
            acceptor.join(5_000)
            accepted.forEach { it.close() }
        }
    }

    /** The accept loop can lag the client. */
    private fun assertRequests(count: Int, requests: List<String>) {
        val deadline = System.nanoTime() + 5_000_000_000
        while (requests.size < count && System.nanoTime() < deadline) Thread.yield()
        assertEquals(count, requests.size)
    }

    private fun ids(requests: List<String>): Set<String> =
        requests.map { request -> request.lines().single { it.startsWith("X-Control-Id: ") } }.toSet()

    @Test(timeout = 10_000)
    fun aControlWhoseAnswerIsLostIsSentAgainWithTheSameId() =
        withServer("HTTP/1.1 200 OK\r\n\r\n{\"a\":1}", silent = 2) { server, requests ->
            val logged = mutableListOf<String>()
            fun send() = fakeControl(server, "friend_request", "{}", readTimeoutMs = 300, log = logged::add)
            assertEquals("{\"a\":1}", send())
            assertRequests(3, requests)
            assertEquals(1, ids(requests).size)
            assertEquals(2, logged.size)
            logged.forEachIndexed { at, line ->
                val start = "SemaphoreFakeControl: friend_request: no answer to try ${at + 1} of 4, sending it again"
                assertTrue(line, line.startsWith(start))
            }

            send()
            assertEquals("another call has its own id", 2, ids(requests).size)
        }

    @Test(timeout = 10_000)
    fun aControlThatIsNeverAnsweredFailsAfterFourTries() = withServer(null) { server, requests ->
        val logged = mutableListOf<String>()
        val message = assertThrows(IOException::class.java) {
            fakeControl(server, "friend_request", "{}", readTimeoutMs = 300, log = logged::add)
        }.message.orEmpty()
        assertTrue(message, message.startsWith("fake server control friend_request"))
        assertTrue(message, Regex("waited \\d+ ms, attempts: 4, id ").containsMatchIn(message))
        assertEquals(3, logged.size)
        assertRequests(4, requests)
    }

    @Test(timeout = 10_000)
    fun aConnectionThatDoesNotOpenIsTriedThreeTimes() =
        withServer("HTTP/1.1 200 OK\r\n\r\n{}") { server, requests ->
            var opened = 0
            val logged = mutableListOf<String>()
            val timeouts = mutableSetOf<Int>()
            fun send(failures: Int) = fakeControl(server, "friend_request", "{}", log = logged::add) { address, timeout ->
                timeouts += timeout
                if (++opened <= failures) throw SocketTimeoutException("no connection $opened")
                Socket(address.address, address.port)
            }
            assertEquals("{}", send(failures = 2))
            assertEquals(3, opened)
            assertRequests(1, requests)
            assertEquals(setOf(10_000), timeouts)
            assertEquals(
                (1..2).map {
                    "SemaphoreFakeControl: friend_request: connection attempt $it of 3 failed, " +
                        "trying again: java.net.SocketTimeoutException: no connection $it"
                },
                logged,
            )

            opened = 0
            val error = assertThrows(IOException::class.java) { send(failures = 3) }
            assertTrue(error.message, error.message.orEmpty().contains("no connection 3"))
            assertEquals(3, opened)
        }

    @Test(timeout = 10_000)
    fun answersTheBodyAndFailsOnARefusal() {
        withServer("HTTP/1.1 200 OK\r\n\r\n{\"a\":1}") { server, _ ->
            assertEquals("{\"a\":1}", fakeControl(server, "requests", "{}"))
        }
        withServer("HTTP/1.1 400 Bad Request\r\n\r\nno") { server, _ ->
            assertThrows(AssertionError::class.java) { fakeControl(server, "requests", "{}") }
        }
    }
}
