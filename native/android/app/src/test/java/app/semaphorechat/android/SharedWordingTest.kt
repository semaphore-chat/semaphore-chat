// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.InstanceInviteStatus
import app.semaphorechat.android.screens.InviteStatus
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.semaphore.usedUpLabel

/** `:screens` has no bindings, so its copies of core's words are pinned to them here. */
class SharedWordingTest {
    @Test
    fun theScreensSayWhatCoreSays() {
        assertEquals(usedUpLabel(), InviteStatus.UsedUp.label)
        assertEquals(usedUpLabel(), InstanceInviteStatus.UsedUp.label)
    }

    @Test
    fun countsAreCores() {
        assertEquals("1M", countLabel(1_000_000))
        assertEquals("1.2M", countLabel(1_200_000))
        assertEquals("999,999", countLabel(999_999))
    }
}
