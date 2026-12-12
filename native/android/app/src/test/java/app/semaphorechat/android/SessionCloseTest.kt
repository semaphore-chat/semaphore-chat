// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import org.junit.Assert.assertEquals
import org.junit.Test

/** Closing a session releases its LiveKit room after the disconnect (#1260). */
class SessionCloseTest {
    @Test
    fun closeReleasesTheGatewayAfterDisconnectingIt() {
        val calls = mutableListOf<String>()
        SemaphoreHost.closeSession(
            unregisterNetwork = { calls += "unregisterNetwork" },
            disconnectGateway = { calls += "disconnect" },
            releaseGateway = { calls += "release" },
            closeEvents = { calls += "events" },
            cancelScope = { calls += "scope" },
            shutdownHost = { calls += "host" },
        )

        assertEquals(listOf("unregisterNetwork", "disconnect", "release", "events", "scope", "host"), calls)
    }

    @Test
    fun aGatewayThatFailsToDisconnectIsStillReleased() {
        val calls = mutableListOf<String>()
        SemaphoreHost.closeSession(
            unregisterNetwork = {},
            disconnectGateway = { error("boom") },
            releaseGateway = { calls += "release" },
            closeEvents = { calls += "events" },
            cancelScope = {},
            shutdownHost = { calls += "host" },
        )

        assertEquals(listOf("release", "events", "host"), calls)
    }
}
