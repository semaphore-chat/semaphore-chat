// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** A channel's permission presets: the choice, what can be chosen, the kept roles and the summary. */
class ChannelPermissionsModelsTest {
    private val roles = listOf(
        PresetRole("owner", "Owner", belowMe = false),
        PresetRole("admin", "Admin", belowMe = false),
        PresetRole("mods", "Mods", belowMe = true),
        PresetRole("member", "Member", belowMe = true),
    )

    private val info = ChannelPermissionsInfo(editable = true, roles = roles, defaultPosters = listOf("mods"))

    private val access = AccessModel(PresetChoice(PresetCard.Normal), PresetCard.Normal)

    @Test
    fun normalPickedFromAReadOnlyKindLetsMembersAttach() {
        // As core reads Read-only back: attach off.
        val readOnly = PresetChoice(PresetCard.ReadOnly, listOf("mods"), membersCanAttach = false)
        assertTrue(choosePreset(readOnly, PresetCard.Normal, listOf("mods")).membersCanAttach)
        assertTrue(choosePreset(readOnly.copy(card = PresetCard.Announcement), PresetCard.Normal, emptyList()).membersCanAttach)
        // Normal to Normal keeps the switch as it was.
        assertFalse(choosePreset(PresetChoice(PresetCard.Normal, membersCanAttach = false), PresetCard.Normal, emptyList()).membersCanAttach)
    }

    @Test
    fun customShowsOnlyWhenStoredOrChosen() {
        assertEquals(4, presetCards(PresetCard.Normal, PresetCard.ReadOnly).size)
        assertEquals(PresetCard.Custom, presetCards(PresetCard.Custom, PresetCard.Normal).last())
        assertEquals(PresetCard.Custom, presetCards(PresetCard.Normal, PresetCard.Custom).last())
    }

    @Test
    fun normalIsNeverBlockedEvenWithoutAttachFilesAsOnTheWeb() {
        assertNull(presetBlock(PresetCard.Normal, PresetCard.ReadOnly, listOf("ATTACH_FILES")))
        val noAttach = info.copy(missing = mapOf(PresetCard.Normal to listOf("ATTACH_FILES")))
        assertFalse(canTurnOffAttach(noAttach))
        assertTrue(canTurnOffAttach(info))
    }

    @Test
    fun aPresetNeedsEveryActionItTakesAway() {
        assertEquals(
            "You need send messages, add reactions to use this",
            presetBlock(PresetCard.ReadOnly, PresetCard.Normal, listOf("CREATE_MESSAGE", "CREATE_REACTION")),
        )
        assertNull(presetBlock(PresetCard.Announcement, PresetCard.Normal, emptyList()))
        assertEquals(ChannelPermissionsText.COMING_SOON, presetBlock(PresetCard.ModsOnly, PresetCard.Normal, emptyList()))
        assertEquals(ChannelPermissionsText.CUSTOM_ONLY, presetBlock(PresetCard.Custom, PresetCard.Normal, emptyList()))
        assertNull(presetBlock(PresetCard.Custom, PresetCard.Custom, emptyList()))
    }

    @Test
    fun aReadOnlyKindStartsWithTheDefaultPostersAndKeepsChosenOnes() {
        val readOnly = choosePreset(PresetChoice(PresetCard.Normal), PresetCard.ReadOnly, listOf("mods"))
        assertEquals(PresetChoice(PresetCard.ReadOnly, listOf("mods")), readOnly)
        val withMember = togglePoster(readOnly, "member")
        assertEquals(listOf("member", "mods"), withMember.postRoleIds)
        assertEquals(listOf("member", "mods"), choosePreset(withMember, PresetCard.Announcement, listOf("mods")).postRoleIds)
        assertEquals(listOf("member"), togglePoster(withMember, "mods").postRoleIds)
    }

    @Test
    fun theSummaryNamesEachRowInPlainWords() {
        val lines = summarizeOverrides(
            listOf(
                OverrideRow(OverrideTarget.Everyone, deny = listOf("CREATE_MESSAGE", "ATTACH_FILES")),
                OverrideRow(OverrideTarget.Role("x", "x", missing = true), allow = listOf("SPEAK"), deny = listOf("VIDEO")),
                OverrideRow(OverrideTarget.Role("m", "Mods"), allow = listOf("SOMETHING_NEW")),
            ),
        )
        assertEquals("@everyone: can't send messages, attach files", lines[0])
        assertTrue(lines[1], lines[1].startsWith("Deleted role: can "))
        assertTrue(lines[1], lines[1].contains("; can't "))
        assertEquals("Mods: can something_new", lines[2])
    }

    @Test
    fun saveNeedsADirtyDraftTheRightAndNothingInTheWay() {
        val dirty = ChannelPermissionsModel(ChannelAdminItem("c", "general"), Load.Ready(info), access.copy(dirty = true))
        assertTrue(dirty.canSave)
        assertFalse(dirty.copy(access = access).dirty)
        assertFalse(dirty.copy(saving = true).canSave)
        assertFalse(dirty.copy(readingAgain = true).canSave)
        assertFalse(dirty.copy(info = Load.Ready(info.copy(editable = false))).canSave)
        assertFalse(dirty.copy(access = access.copy(dirty = true, hidesMe = true)).canSave)
        assertFalse(dirty.copy(roleLoading = "A new role is still loading.").canSave)
    }

    @Test
    fun whoCanSeeIsSaidInPlainWords() {
        assertEquals("Everyone in the community can see this channel.", audienceText(emptyList(), emptyList(), private = false))
        assertEquals(
            "Everyone in the community can see this channel, except people with Guests. People who also have Mods still see it.",
            audienceText(listOf("Mods"), listOf("Guests"), private = false),
        )
        assertEquals(
            "Only people added in Private channels and people with A, B and C can see this channel.",
            audienceText(listOf("A", "B", "C"), emptyList(), private = true),
        )
        assertNull(audienceWarning(access))
        assertNull(audienceNow(access))
        val warning = audienceWarning(access.copy(privacyChanged = true, isPrivate = true, keptOnList = 1, newlyAllowed = listOf("Mods")))!!
        assertTrue(warning, warning.contains("1 person already on its list keeps seeing it."))
        assertTrue(warning, warning.endsWith("People with Mods can read everything already posted."))
    }

    @Test
    fun theStoredSetIsSaidWithItsPrivacyAndPreset() {
        assertEquals(listOf(ChannelPermissionsText.NOW_NORMAL), storedSetLines(info, access))
        val stored = info.copy(overrides = listOf(OverrideRow(OverrideTarget.Everyone, deny = listOf("READ_CHANNEL"))))
        assertEquals(
            listOf("Private", "Read-only", "@everyone: can't view channel"),
            storedSetLines(stored, access.copy(storedPrivate = true, storedCard = PresetCard.ReadOnly)),
        )
    }

    @Test
    fun permissionsAreOfferedWithTheChannelsCapabilityOnly() {
        val rights = ChannelRights()
        assertTrue(canManagePermissions(ChannelAdminItem("c", "general", managePermissions = true)))
        assertFalse(canManagePermissions(ChannelAdminItem("c", "general", managePermissions = null)))
        assertTrue(canOpenChannel(ChannelAdminItem("c", "general", managePermissions = true), rights))
        assertFalse(canOpenChannel(ChannelAdminItem("c", "general", managePermissions = false), rights))
    }
}
