// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import android.telecom.DisconnectCause
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

/** How an [EndCause] and a `DisconnectCause` code map to each other. */
class CoreTelecomPlatformTest {
    /**
     * core-telecom 1.0.0's `CallControlScope.disconnect` takes these four codes only, and the
     * platform throws on any other, which leaves the call up (#1570).
     */
    @Test
    fun everyCauseDisconnectsWithACodeTelecomAccepts() {
        val expected = mapOf(
            EndCause.LOCAL to DisconnectCause.LOCAL,
            EndCause.REMOTE to DisconnectCause.REMOTE,
            EndCause.REJECTED to DisconnectCause.REJECTED,
            EndCause.MISSED to DisconnectCause.MISSED,
            EndCause.ANSWERED_ELSEWHERE to DisconnectCause.REMOTE,
            EndCause.ERROR to DisconnectCause.LOCAL,
            EndCause.BUSY to DisconnectCause.REJECTED,
        )
        assertEquals(expected, EndCause.values().associateWith { CoreTelecomPlatform.code(it) })
    }

    @Test
    fun aCodeTelecomReportsReadsAsItsCause() {
        assertEquals(EndCause.LOCAL, CoreTelecomPlatform.endCause(DisconnectCause.LOCAL))
        assertEquals(EndCause.REJECTED, CoreTelecomPlatform.endCause(DisconnectCause.REJECTED))
        assertEquals(EndCause.MISSED, CoreTelecomPlatform.endCause(DisconnectCause.MISSED))
        assertEquals(EndCause.ANSWERED_ELSEWHERE, CoreTelecomPlatform.endCause(DisconnectCause.ANSWERED_ELSEWHERE))
        assertEquals(EndCause.ERROR, CoreTelecomPlatform.endCause(DisconnectCause.ERROR))
        assertEquals(EndCause.BUSY, CoreTelecomPlatform.endCause(DisconnectCause.BUSY))
    }

    @Test
    fun aCodeWeNeverAskForReadsAsARemoteHangUp() {
        assertEquals(EndCause.REMOTE, CoreTelecomPlatform.endCause(999))
    }

    private fun disconnecting(code: Int, accepts: Set<Int>): List<String> {
        val log = mutableListOf<String>()
        runBlocking {
            CoreTelecomPlatform.disconnectCall(
                code,
                { log.add("disconnect $it"); it in accepts },
                { log += "abandon" },
            )
        }
        return log
    }

    @Test
    fun aRefusedDisconnectIsTriedAgainAsLocalAndThenGivenUp() {
        val missed = DisconnectCause.MISSED
        val local = DisconnectCause.LOCAL
        assertEquals(listOf("disconnect $missed"), disconnecting(missed, setOf(missed)))
        assertEquals(listOf("disconnect $missed", "disconnect $local"), disconnecting(missed, setOf(local)))
        assertEquals(listOf("disconnect $missed", "disconnect $local", "abandon"), disconnecting(missed, emptySet()))
        assertEquals(listOf("disconnect $local", "abandon"), disconnecting(local, emptySet()))
    }
}
