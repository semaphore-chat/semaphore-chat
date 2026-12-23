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
    /** A server that accepts, then writes [answer] and closes, or with no answer says nothing. */
    private fun withServer(answer: String?, test: (server: String, accepted: List<Socket>) -> Unit) {
        val listener = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
        val accepted = CopyOnWriteArrayList<Socket>()
        val acceptor = thread {
            while (true) {
                val socket = runCatching { listener.accept() }.getOrNull() ?: break
                accepted += socket
                if (answer != null) {
                    // The whole request first: closing with unread bytes resets the connection.
                    val input = socket.getInputStream()
                    var seen = ""
                    while (!seen.endsWith("\r\n\r\n{}")) seen += input.read().toChar()
                    socket.getOutputStream().write(answer.toByteArray())
                    socket.close()
                }
            }
        }
        try {
            test("http://127.0.0.1:${listener.localPort}", accepted)
        } finally {
            listener.close()
            acceptor.join(5_000)
            accepted.forEach { it.close() }
        }
    }

    /** The accept loop can lag the client's connect. */
    private fun assertAccepted(count: Int, accepted: List<Socket>) {
        val deadline = System.nanoTime() + 5_000_000_000
        while (accepted.size < count && System.nanoTime() < deadline) Thread.yield()
        assertEquals(count, accepted.size)
    }

    private fun stall(server: String, name: String): String = assertThrows(IOException::class.java) {
        fakeControl(server, name, "{}", readTimeoutMs = 300)
    }.message.orEmpty()

    @Test(timeout = 10_000)
    fun aStalledControlFailsAtTheReadTimeoutAndIsNotSentAgain() = withServer(null) { server, accepted ->
        val message = stall(server, "friend_request")
        assertTrue(message, message.startsWith("fake server control friend_request"))
        assertTrue(message, Regex("waited \\d+ ms, attempts: 1;").containsMatchIn(message))
        assertAccepted(1, accepted)
    }

    @Test(timeout = 10_000)
    fun aStalledRepeatableControlIsSentTwice() = withServer(null) { server, accepted ->
        val message = stall(server, "requests")
        assertTrue(message, message.contains("attempts: 2;"))
        assertAccepted(2, accepted)
    }

    @Test(timeout = 10_000)
    fun aConnectionThatDoesNotOpenIsTriedAgainForAnyControl() =
        withServer("HTTP/1.1 200 OK\r\n\r\n{}") { server, accepted ->
            var opened = 0
            fun send(failures: Int) = fakeControl(server, "friend_request", "{}") { address, _ ->
                if (++opened <= failures) throw SocketTimeoutException("no connection $opened")
                Socket(address.address, address.port)
            }
            assertEquals("{}", send(failures = 2))
            assertEquals(3, opened)
            assertAccepted(1, accepted)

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
