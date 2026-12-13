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

    private val info = ChannelPermissionsInfo(
        stored = PresetChoice(PresetCard.Normal),
        editable = true,
        roles = roles,
        defaultPosters = listOf("mods"),
    )

    @Test
    fun keptRolesInTheStoredPostersDontMakeAChoiceDifferent() {
        val stored = PresetChoice(PresetCard.ReadOnly, listOf("admin", "mods"))
        val picked = PresetChoice(PresetCard.ReadOnly, listOf("mods"))
        assertTrue(sameChoice(stored, picked, info.pickable))
        assertFalse(presetDirty(picked, stored, info.pickable))
        assertTrue(presetDirty(picked.copy(postRoleIds = listOf("member", "mods")), stored, info.pickable))
        assertTrue(presetDirty(PresetChoice(PresetCard.Announcement, listOf("mods")), stored, info.pickable))
        assertTrue(presetDirty(PresetChoice(PresetCard.Normal, membersCanAttach = false), PresetChoice(PresetCard.Normal), info.pickable))
    }

    @Test
    fun theAttachSwitchCountsOnlyOnNormal() {
        // Core reads a read-only kind back with attach off, whatever the choice carried.
        val sent = PresetChoice(PresetCard.ReadOnly, listOf("mods"), membersCanAttach = true)
        val stored = PresetChoice(PresetCard.ReadOnly, listOf("admin", "mods"), membersCanAttach = false)
        assertTrue(sameChoice(stored, sent, info.pickable))
        assertFalse(sameChoice(PresetChoice(PresetCard.Normal, membersCanAttach = false), PresetChoice(PresetCard.Normal), info.pickable))
    }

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
    fun onlyAPresetThatBuildsCanBeSaved() {
        val stored = PresetChoice(PresetCard.Normal)
        assertFalse(presetDirty(PresetChoice(PresetCard.Custom), stored, info.pickable))
        assertFalse(presetDirty(PresetChoice(PresetCard.ModsOnly), stored, info.pickable))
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
    fun keptRolesFollowCoresPreviewElseTheStoredAllows() {
        val stored = info.copy(
            stored = PresetChoice(PresetCard.ReadOnly, listOf("admin", "mods")),
            overrides = listOf(
                OverrideRow(OverrideTarget.Everyone, deny = listOf("CREATE_MESSAGE")),
                OverrideRow(OverrideTarget.Role("admin", "Admin"), allow = listOf("CREATE_MESSAGE")),
                OverrideRow(OverrideTarget.Role("mods", "Mods"), allow = listOf("CREATE_MESSAGE")),
            ),
        )
        // Before the preview: the stored set's allows, only roles at or above the user.
        assertEquals(listOf("admin"), keptRoles(stored, stored.stored, null))
        // A changed choice waits for the preview.
        assertEquals(emptyList<String>(), keptRoles(stored, PresetChoice(PresetCard.Announcement, listOf("mods")), null))
        assertEquals(listOf("owner", "admin"), keptRoles(stored, PresetChoice(PresetCard.Announcement), listOf("owner", "admin", "mods")))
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
    fun theModelIsDirtyOnlyWithADraftThatDiffers() {
        val model = ChannelPermissionsModel(ChannelAdminItem("c", "general"), Load.Ready(info))
        assertFalse(model.dirty)
        assertEquals(PresetCard.Normal, model.choice?.card)
        assertFalse(model.copy(draft = PresetChoice(PresetCard.Normal)).dirty)
        assertTrue(model.copy(draft = PresetChoice(PresetCard.ReadOnly, listOf("mods"))).dirty)
        assertFalse(model.copy(saving = true).editable)
        assertFalse(model.copy(info = Load.Ready(info.copy(editable = false))).editable)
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
