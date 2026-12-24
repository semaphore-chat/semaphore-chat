// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import android.telecom.DisconnectCause
import androidx.core.telecom.CallControlResult
import androidx.core.telecom.CallException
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

    /** What [CoreTelecomPlatform.stillTracked] says to Telecom's [replies], in order, and how many it asked for. */
    private fun asking(vararg replies: CallControlResult): Pair<Boolean, Int> {
        var asked = 0
        val held = runBlocking { CoreTelecomPlatform.stillTracked { replies[asked++] } }
        return held to asked
    }

    /**
     * An answer joined within Telecom's 5 seconds is asked about while Telecom still waits: when it
     * drops the call, the question gets error 1 (seen on Android 14), and only the next one error 3 (#1634).
     */
    @Test
    fun aCallDroppedWhileTheQuestionWaitedIsNoLongerHeld() {
        val unknown = CallControlResult.Error(CallException.ERROR_UNKNOWN)
        val notTracked = CallControlResult.Error(CallException.ERROR_CALL_IS_NOT_BEING_TRACKED)
        assertEquals(false to 2, asking(unknown, notTracked))
        assertEquals(false to 1, asking(notTracked))
    }

    @Test
    fun aCallTelecomKeepsIsStillHeld() {
        val refused = CallControlResult.Error(CallException.ERROR_CALL_CANNOT_BE_SET_TO_ACTIVE)
        assertEquals("taken as no change", true to 1, asking(CallControlResult.Success()))
        assertEquals("refused, twice", true to 2, asking(refused, refused))
    }
}
