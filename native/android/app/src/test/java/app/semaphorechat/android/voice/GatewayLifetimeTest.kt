// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlinx.coroutines.CancellationException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

/** The gateway's room is released once, in order, and nothing reaches it afterwards (#1260). */
class GatewayLifetimeTest {
    private val calls = java.util.Collections.synchronizedList(mutableListOf<String>())

    private fun lifetime() = GatewayLifetime(
        disconnect = { calls += "disconnect" },
        cancelScope = { calls += "cancelScope" },
        unregisterNetwork = { calls += "unregisterNetwork" },
        releaseRoom = { calls += "releaseRoom" },
    )

    @Test
    fun releaseDisconnectsCancelsUnregistersAndReleasesTheRoomInOrder() {
        val lifetime = lifetime()
        lifetime.release()

        assertEquals(listOf("disconnect", "cancelScope", "unregisterNetwork", "releaseRoom"), calls)
        assertTrue(lifetime.isReleased)
    }

    @Test
    fun aSecondReleaseDoesNothing() {
        val lifetime = lifetime()
        lifetime.release()
        lifetime.release()

        assertEquals(1, calls.count { it == "releaseRoom" })
        assertEquals(4, calls.size)
    }

    @Test
    fun aFailingStepDoesNotStopTheRest() {
        val lifetime = GatewayLifetime(
            disconnect = { error("disconnect failed") },
            cancelScope = { calls += "cancelScope" },
            unregisterNetwork = { error("unregister failed") },
            releaseRoom = { calls += "releaseRoom" },
        )
        lifetime.release()

        assertEquals(listOf("cancelScope", "releaseRoom"), calls)
    }

    @Test
    fun useAfterReleaseNeverRunsAndChecksCancel() {
        val lifetime = lifetime()
        lifetime.release()
        var used = false

        assertNull(lifetime.whileLive { used = true })
        assertFalse(used)
        try {
            lifetime.check()
            fail("a released gateway must cancel")
        } catch (_: CancellationException) {
        }
    }

    @Test
    fun aUseInFlightFinishesBeforeTheRoomIsReleased() {
        val inside = CountDownLatch(1)
        val go = CountDownLatch(1)
        val lifetime = lifetime()
        val user = thread {
            lifetime.whileLive {
                calls += "use:start"
                inside.countDown()
                go.await(5, TimeUnit.SECONDS)
                calls += "use:end"
            }
        }
        assertTrue(inside.await(5, TimeUnit.SECONDS))
        val releaser = thread { lifetime.release() }
        // The releaser is blocked on the write lock until the use ends.
        val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        while (releaser.state == Thread.State.RUNNABLE && System.nanoTime() < deadline) Thread.yield()
        assertFalse("releaseRoom ran during a use", "releaseRoom" in calls)
        go.countDown()
        user.join(5_000)
        releaser.join(5_000)

        assertTrue(calls.indexOf("use:end") < calls.indexOf("releaseRoom"))
    }
}
