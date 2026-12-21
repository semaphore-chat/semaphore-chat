// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import org.junit.Assert.assertEquals
import org.junit.Test

/** How a decline reaches the server: through core, with the push's token, or only here. */
class DeclinePlanTest {
    @Test
    fun coreDeclinesARingItHolds() {
        assertEquals(DeclinePlan.Core, declinePlan(true, "dm-1", "dm-1", "tok", "https://s"))
    }

    @Test
    fun aRingCoreDoesNotHoldTakesTheTokenWhenThereIsOne() {
        assertEquals(DeclinePlan.Token, declinePlan(true, "dm-2", "dm-1", "tok", "https://s"))
        assertEquals(DeclinePlan.Token, declinePlan(false, null, "dm-1", "tok", "https://s"))
    }

    @Test
    fun noTokenOrNoServerOnlyStopsTheRingHere() {
        assertEquals(DeclinePlan.LocalOnly, declinePlan(false, null, "dm-1", null, "https://s"))
        assertEquals(DeclinePlan.LocalOnly, declinePlan(false, null, "dm-1", "tok", null))
    }

    @Test
    fun aSignedOutCoreNeverDeclines() {
        assertEquals(DeclinePlan.LocalOnly, declinePlan(false, "dm-1", "dm-1", null, "https://s"))
    }
}
