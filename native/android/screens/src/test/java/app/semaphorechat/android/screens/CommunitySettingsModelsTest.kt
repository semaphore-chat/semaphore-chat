// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class CommunitySettingsModelsTest {
    private val day = 24 * 60 * 60 * 1000L
    private val now = 1_800_000_000_000L

    private fun invite(
        code: String = "c",
        uses: Int = 0,
        maxUses: Int? = 10,
        createdAt: Long = now - day,
        validUntil: Long? = createdAt + 7 * day,
        mine: Boolean = true,
        disabled: Boolean = false,
    ) = InviteItem(code, uses, maxUses, validUntil, disabled, createdAt, "Ada", mine = mine)

    @Test
    fun theMenuWaitsForTheRightsThenShowsWhatTheyOpen() {
        assertEquals(CommunityMenuModel(invite = false, settings = false), CommunityMenuModel.of(null))
        assertEquals(CommunityMenuModel(invite = false, settings = false, known = true), CommunityMenuModel.of(CommunityRights()))
        assertEquals(CommunityMenuModel(invite = true, settings = true, known = true), CommunityMenuModel.of(CommunityRights(createInvite = true)))
        assertEquals(listOf(CommunitySection.Invites), CommunityRights(createInvite = true).sections())
        // Overview opens to whoever can edit it or delete the community, and comes first.
        assertEquals(listOf(CommunitySection.Overview), CommunityRights(deleteCommunity = true).sections())
        assertEquals(
            CommunitySection.entries,
            CommunityRights(createInvite = true, updateCommunity = true, createChannel = true, addPrivateMembers = true, updateRole = true, viewBans = true, addMembers = true, deleteAliasGroup = true, manageEmoji = true, createSound = true).sections(),
        )
        // Webhooks live on a channel's page: MANAGE_WEBHOOKS alone opens Channels.
        assertEquals(listOf(CommunitySection.Channels), CommunityRights(manageWebhooks = true).sections())
        // Private channels opens with either member right.
        assertEquals(listOf(CommunitySection.PrivateChannels), CommunityRights(addPrivateMembers = true).sections())
        assertEquals(listOf(CommunitySection.PrivateChannels), CommunityRights(removePrivateMembers = true).sections())
        // Members: adding, moderating or giving roles; Mention groups: any of its four rights.
        assertEquals(listOf(CommunitySection.Members), CommunityRights(moderate = true).sections())
        assertEquals(listOf(CommunitySection.Members), CommunityRights(assignRoles = true).sections())
        assertEquals(listOf(CommunitySection.Members), CommunityRights(addMembers = true).sections())
        listOf(
            CommunityRights(createAliasGroup = true),
            CommunityRights(updateAliasGroup = true),
            CommunityRights(manageAliasMembers = true),
            CommunityRights(deleteAliasGroup = true),
        ).forEach { assertEquals(listOf(CommunitySection.MentionGroups), it.sections()) }
        val deleteOnly = CommunityMenuModel.of(CommunityRights(deleteCommunity = true))
        assertTrue(deleteOnly.settings && !deleteOnly.invite)
        assertTrue(CommunityRights().sections().isEmpty())
    }

    @Test
    fun statusFollowsTheWebsPrecedence() {
        assertEquals(InviteStatus.Active, inviteStatus(invite(), now))
        // Expired wins over used up and disabled.
        assertEquals(InviteStatus.Expired, inviteStatus(invite(uses = 10, disabled = true, validUntil = now - 1), now))
        // The end itself still counts as active ("strictly after").
        assertEquals(InviteStatus.Active, inviteStatus(invite(validUntil = now), now))
        assertEquals(InviteStatus.UsedUp, inviteStatus(invite(uses = 10, disabled = true), now))
        assertEquals(InviteStatus.Disabled, inviteStatus(invite(disabled = true), now))
        // No limit, or a limit of 0, is never used up.
        assertEquals(InviteStatus.Active, inviteStatus(invite(uses = 99, maxUses = null), now))
        assertEquals(InviteStatus.Active, inviteStatus(invite(uses = 99, maxUses = 0), now))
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

    @Test
    fun optionsDefaultToTheWebsQuickInvite() {
        val options = InviteOptions()
        assertEquals(InviteExpiry.Week, options.expiry)
        assertEquals(10, options.maxUses.count)
        assertEquals(now + 7 * day, options.validUntil(now))
        assertNull(InviteOptions(expiry = InviteExpiry.Never).validUntil(now))
        assertEquals(now + 60 * 60 * 1000L, InviteOptions(expiry = InviteExpiry.Hour).validUntil(now))
    }

    @Test
    fun theSheetOffersANewLinkOnlyWhenTheOptionsChanged() {
        val ready = InviteLinkState.Ready("c", "https://x/#/join/c", InviteOptions())
        assertFalse(InviteSheetModel("Lumen", link = ready).changed)
        assertTrue(InviteSheetModel("Lumen", options = InviteOptions(maxUses = InviteMaxUses.NoLimit), link = ready).changed)
        assertFalse(InviteSheetModel("Lumen", options = InviteOptions(maxUses = InviteMaxUses.NoLimit)).changed)
    }

    @Test
    fun rowsWriteTheirDatesOut() {
        val zone = ZoneOffset.UTC
        // 1_800_000_000_000 is 15 Jan 2027, 08:00 UTC.
        val row = inviteRow(invite(uses = 3), "link", now, zone)
        assertEquals("Uses 3/10 · Expires Jan 21, 2027", row.details)
        assertEquals("By Ada · Jan 14, 2027", row.createdBy)
        assertEquals("Uses 2 · Never expires", inviteDetails(invite(uses = 2, maxUses = null, validUntil = null), now, zone))
        assertEquals("Uses 0/10 · Expired Jan 14, 2027", inviteDetails(invite(validUntil = now - day), now, zone))
        assertEquals("By Deleted user · Jan 14, 2027", inviteRow(invite().copy(createdBy = null), null, now, zone).createdBy)
    }

    @Test
    fun theShareSheetNamesTheCommunity() {
        assertEquals("Invite people to Lumen Studio", InviteText.shareTitle(" Lumen Studio "))
        assertEquals("Join Lumen Studio on Semaphore Chat: https://x/#/join/c", InviteText.shareText("Lumen Studio", "https://x/#/join/c"))
    }

    @Test
    fun overviewSendsOnlyTheTextThatChanged() {
        val saved = OverviewDraft("Lumen Studio", "Light")
        assertEquals(emptyMap<OverviewField, String>(), overviewChanges(saved, saved))
        // Spaces around the name or the description are no change.
        assertEquals(emptyMap<OverviewField, String>(), overviewChanges(saved, OverviewDraft(" Lumen Studio ", "Light  ")))
        assertEquals(mapOf(OverviewField.Name to "Lumen Lab"), overviewChanges(saved, OverviewDraft(" Lumen Lab ", "Light")))
        assertEquals(mapOf(OverviewField.Description to ""), overviewChanges(saved, OverviewDraft("Lumen Studio", "")))
    }

    @Test
    fun uploadSaysHowFarItGot() {
        assertEquals("Uploading icon.png\u2026 40%", OverviewText.uploading("icon.png", 400, 1000))
        assertEquals("Uploading icon.png\u2026", OverviewText.uploading("icon.png", 0, 0))
        assertEquals("Uploading icon.png\u2026 100%", OverviewText.uploading("icon.png", 2000, 1000))
    }
}
