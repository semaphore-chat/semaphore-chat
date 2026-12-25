// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.InviteItem
import app.semaphorechat.android.screens.InviteStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test

/** A community invite's chip (core's rule, over the bindings) and the link Invite people reuses. */
class CommunityInvitesTest {
    private val now = 1_800_000_000_000L
    private val day = 24 * 60 * 60 * 1000L

    private fun invite(
        code: String = "c",
        uses: Int = 0,
        maxUses: Int? = 10,
        createdAt: Long = now - day,
        validUntil: Long? = createdAt + 7 * day,
        mine: Boolean = true,
        disabled: Boolean = false,
    ) = InviteItem(code, uses, maxUses, validUntil, disabled, createdAt, "Ada", mine = mine)

    @Before
    fun needsCore() {
        assumeTrue("needs semaphore.hostLibDir (native/scripts/android.sh)", System.getProperty("semaphore.hostLibDir") != null)
    }

    @Test
    fun theChipIsCores() {
        assertEquals(InviteStatus.Active, communityInviteStatus(invite(validUntil = now), now))
        assertEquals(InviteStatus.Expired, communityInviteStatus(invite(uses = 10, disabled = true, validUntil = now - 1), now))
        assertEquals(InviteStatus.UsedUp, communityInviteStatus(invite(uses = 10, disabled = true), now))
        assertEquals(InviteStatus.Disabled, communityInviteStatus(invite(disabled = true), now))
        assertEquals(InviteStatus.Active, communityInviteStatus(invite(uses = 99, maxUses = null), now))
        assertEquals(InviteStatus.Active, communityInviteStatus(invite(uses = 99, maxUses = 0), now))
    }

    @Test
    fun reusesMyNewestGoodDefaultLinkOnly() {
        val older = invite("older", createdAt = now - 2 * day)
        val newer = invite("newer", createdAt = now - day)
        assertEquals("newer", reusableInvite(listOf(older, newer), now)?.code)
        // Someone else's, used up, expired, disabled, other limits or lifetimes: none of them.
        assertNull(reusableInvite(listOf(invite(mine = false)), now))
        assertNull(reusableInvite(listOf(invite(uses = 10)), now))
        assertNull(reusableInvite(listOf(invite(createdAt = now - 8 * day)), now))
        assertNull(reusableInvite(listOf(invite(disabled = true)), now))
        assertNull(reusableInvite(listOf(invite(maxUses = 25)), now))
        assertNull(reusableInvite(listOf(invite(maxUses = null)), now))
        assertNull(reusableInvite(listOf(invite(validUntil = null)), now))
        assertNull(reusableInvite(listOf(invite(validUntil = now - day + day)), now))
        // A few seconds between the client's clock and the server's still counts as 7 days.
        assertEquals("c", reusableInvite(listOf(invite(validUntil = now - day + 7 * day + 5_000)), now)?.code)
        assertNull(reusableInvite(emptyList(), now))
    }
}
