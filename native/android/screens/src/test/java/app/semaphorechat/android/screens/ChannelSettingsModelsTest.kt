// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Channel settings' pure rules: names, slowmode, places, rights and the draft's changes. */
class ChannelSettingsModelsTest {
    private val text = listOf(
        ChannelAdminItem("a", "general"),
        ChannelAdminItem("b", "clips"),
        ChannelAdminItem("v", "Lounge", ChannelType.Voice),
        ChannelAdminItem("c", "news"),
    )

    @Test
    fun aNameIsTrimmedAndBetweenOneAndAHundredCharacters() {
        assertEquals(ChannelText.NAME_EMPTY, channelNameError(""))
        assertEquals(ChannelText.NAME_EMPTY, channelNameError("   "))
        assertNull(channelNameError(" a "))
        assertNull(channelNameError("x".repeat(100)))
        assertNull(channelNameError(" " + "x".repeat(100) + " "))
        assertEquals(ChannelText.NAME_LONG, channelNameError("x".repeat(101)))
    }

    @Test
    fun slowmodeLabelsUseThePresetOrTheLargestWholeUnit() {
        assertEquals("Off", slowmodeLabel(0))
        assertEquals("30 seconds", slowmodeLabel(30))
        assertEquals("6 hours", slowmodeLabel(21_600))
        assertEquals("1 second", slowmodeLabel(1))
        assertEquals("7 seconds", slowmodeLabel(7))
        assertEquals("3 minutes", slowmodeLabel(180))
        assertEquals("1 minute", slowmodeLabel(60))
        assertEquals("4 hours", slowmodeLabel(14_400))
        assertEquals("90 seconds", slowmodeLabel(90))
    }

    @Test
    fun slowmodeOptionsAreThePresetsPlusAnOddValueInItsPlace() {
        assertEquals(Slowmode.entries.map { it.seconds }, slowmodeOptions(30).map { it.first })
        val odd = slowmodeOptions(45)
        assertEquals(Slowmode.entries.size + 1, odd.size)
        assertEquals(30 to "30 seconds", odd[odd.indexOfFirst { it.first == 45 } - 1])
        assertEquals("45 seconds", odd.first { it.first == 45 }.second)
        assertTrue(Slowmode.entries.all { it.seconds <= ChannelLimits.SLOWMODE_MAX })
    }

    @Test
    fun aPlaceCountsOnlyTheChannelsOfItsKind() {
        assertEquals(ChannelPlace(0, 3), channelPlace(text, "a"))
        assertEquals(ChannelPlace(2, 3), channelPlace(text, "c"))
        assertEquals(ChannelPlace(0, 1), channelPlace(text, "v"))
        assertEquals("3 of 3", channelPlace(text, "c")!!.label)
        assertTrue(channelPlace(text, "a")!!.first)
        assertTrue(channelPlace(text, "c")!!.last)
        assertFalse(channelPlace(text, "b")!!.first || channelPlace(text, "b")!!.last)
        assertNull(channelPlace(text, "missing"))
    }

    @Test
    fun generalIsNeverOfferedForDeletion() {
        val all = ChannelRights(create = true, update = true, delete = true)
        assertFalse(canDeleteChannel(text[0], all))
        assertTrue(canDeleteChannel(text[1], all))
        assertFalse(canDeleteChannel(text[1], all.copy(delete = false)))
    }

    @Test
    fun aRowOpensItsSheetOnlyWhenTheSheetHasSomething() {
        val page = ChannelsPageModel(rights = ChannelRights(create = true))
        assertFalse(page.actionable(text[1]))
        assertTrue(page.copy(rights = ChannelRights(delete = true)).actionable(text[1]))
        assertFalse(page.copy(rights = ChannelRights(delete = true)).actionable(text[0]))
        assertTrue(page.copy(rights = ChannelRights(update = true)).actionable(text[0]))
    }

    @Test
    fun labelsAreHashedForTextOnly() {
        assertEquals("#clips", channelLabel(text[1]))
        assertEquals("Lounge", channelLabel(text[2]))
    }

    @Test
    fun theDraftCountsEachChangedFieldWithTheNameTrimmed() {
        val saved = ChannelAdminItem("b", "clips", slowmodeSeconds = 10)
        assertEquals(0, channelChanges(saved, ChannelEdits.of(saved)))
        assertEquals(0, channelChanges(saved, ChannelEdits(" clips ", 10, false)))
        assertEquals(1, channelChanges(saved, ChannelEdits("clips2", 10, false)))
        assertEquals(3, channelChanges(saved, ChannelEdits("x", 0, true)))
    }

    @Test
    fun privateNeedsTheChannelsPermissionsRightToo() {
        val channel = ChannelAdminItem("b", "clips", managePermissions = true)
        assertTrue(ChannelEditForm(channel, canEdit = true).canChangePrivate)
        assertFalse(ChannelEditForm(channel, canEdit = false).canChangePrivate)
        assertFalse(ChannelEditForm(channel.copy(managePermissions = false), canEdit = true).canChangePrivate)
        assertFalse(ChannelEditForm(channel.copy(managePermissions = null), canEdit = true).canChangePrivate)
    }

    @Test
    fun theChannelsSectionAndTheMenuFollowTheChannelRights() {
        assertFalse(CommunitySection.Channels in CommunityRights().sections())
        assertTrue(CommunitySection.Channels in CommunityRights(createChannel = true).sections())
        assertTrue(CommunitySection.Channels in CommunityRights(updateChannel = true).sections())
        assertTrue(CommunitySection.Channels in CommunityRights(deleteChannel = true).sections())
        val menu = CommunityMenuModel.of(CommunityRights(createChannel = true))
        assertTrue(menu.createChannel)
        assertTrue(menu.settings)
        assertFalse(CommunityMenuModel.of(CommunityRights(updateChannel = true)).createChannel)
        assertFalse(CommunityMenuModel.of(null).createChannel)
    }

    @Test
    fun membersAreForPrivateChannelsAndWebhooksForTextOnes() {
        val hidden = ChannelAdminItem("p", "secret", isPrivate = true)
        val voice = ChannelAdminItem("v", "Lounge", ChannelType.Voice)
        val rights = ChannelRights(addMembers = true, webhooks = true)
        assertTrue(canManageMembers(hidden, rights))
        assertFalse(canManageMembers(text[0], rights))
        assertTrue(canManageWebhooks(text[0], rights))
        assertFalse(canManageWebhooks(voice, rights))
        assertFalse(canManageWebhooks(text[0], ChannelRights(update = true)))
        // Either member right reaches a private channel's Members, and only with one of them.
        val addOnly = ChannelRights(addMembers = true)
        val removeOnly = ChannelRights(removeMembers = true)
        assertTrue(canManageMembers(hidden, addOnly))
        assertTrue(canManageMembers(hidden, removeOnly))
        assertFalse(canManageMembers(text[0], removeOnly))
        assertFalse(canManageMembers(hidden, ChannelRights(update = true)))
        assertTrue(ChannelsPageModel(rights = addOnly).actionable(hidden))
        assertTrue(ChannelsPageModel(rights = removeOnly).actionable(hidden))
        assertFalse(ChannelsPageModel(rights = removeOnly).actionable(text[0]))
        // A webhooks-only user can open a text channel, not a voice room.
        assertTrue(canOpenChannel(text[0], ChannelRights(webhooks = true)))
        assertFalse(canOpenChannel(voice, ChannelRights(webhooks = true)))
        assertTrue(ChannelsPageModel(rights = ChannelRights(webhooks = true)).actionable(text[1]))
        val of = ChannelRights.of(CommunityRights(addPrivateMembers = true, manageWebhooks = true))
        assertTrue(of.addMembers && !of.removeMembers && of.webhooks && !of.update)
        val ofRemove = ChannelRights.of(CommunityRights(removePrivateMembers = true))
        assertTrue(ofRemove.removeMembers && !ofRemove.addMembers)
    }

    @Test
    fun aPersonIsTheirDisplayNameWithTheUsernameUnlessTheyMatch() {
        assertEquals(PersonRow("1", "Ada", "@ada", "f"), personRow("1", "ada", "Ada", "f"))
        assertEquals(PersonRow("2", "bob"), personRow("2", "bob", null, null))
        assertEquals(PersonRow("3", "cy"), personRow("3", "cy", "  ", null))
        assertEquals(PersonRow("4", "dee"), personRow("4", "dee", "dee", null))
    }

    @Test
    fun candidatesLeaveOutMembersAndMatchNameOrUsername() {
        val community = listOf(PersonRow("1", "Ada", "@ada"), PersonRow("2", "bob"), PersonRow("3", "Cy", "@cyrus"))
        val members = listOf(PersonRow("1", "Ada", "@ada"))
        assertEquals(listOf("2", "3"), addCandidates(community, members, "").map { it.id })
        assertEquals(listOf("3"), addCandidates(community, members, " CYR ").map { it.id })
        assertEquals(listOf("3"), addCandidates(community, members, "@cy").map { it.id })
        assertEquals(listOf("2"), addCandidates(community, members, "Bo").map { it.id })
        assertEquals(emptyList<String>(), addCandidates(community, members, "ada").map { it.id })
    }

    @Test
    fun aWebhookNameIsTrimmedAndAtMostEightyCharacters() {
        assertEquals(WebhookText.NAME_EMPTY, webhookNameError("  "))
        assertNull(webhookNameError(" CI "))
        assertNull(webhookNameError("x".repeat(80)))
        assertEquals(WebhookText.NAME_LONG, webhookNameError("x".repeat(81)))
        assertNull(WebhookDraft("").nameError)
        assertEquals(WebhookText.NAME_EMPTY, WebhookDraft("", tried = true).nameError)
    }

    @Test
    fun theUrlIsUnsavedUntilCopiedAndAWebhookShowsItsDate() {
        val channel = ChannelAdminItem("t", "deploys")
        assertFalse(WebhooksModel(channel).unsaved)
        assertTrue(WebhooksModel(channel, secret = WebhookSecret("w", "CI", "https://x")).unsaved)
        assertFalse(WebhooksModel(channel, secret = WebhookSecret("w", "CI", "https://x", copied = true)).unsaved)
        assertEquals("Created Nov 10, 2026", webhookCreated(1_794_312_000_000, java.time.ZoneOffset.UTC))
    }
}
