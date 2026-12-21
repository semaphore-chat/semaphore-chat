// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import org.junit.Assert.assertEquals
import org.junit.Test

/** How an [EndCause] and a `DisconnectCause` code map to each other. */
class CoreTelecomPlatformTest {
    @Test
    fun everyCauseRoundTripsThroughItsCode() {
        for (cause in EndCause.values()) {
            assertEquals(cause, CoreTelecomPlatform.endCause(CoreTelecomPlatform.code(cause)))
        }
    }

    @Test
    fun aCodeWeNeverAskForReadsAsARemoteHangUp() {
        assertEquals(EndCause.REMOTE, CoreTelecomPlatform.endCause(999))
    }
}
