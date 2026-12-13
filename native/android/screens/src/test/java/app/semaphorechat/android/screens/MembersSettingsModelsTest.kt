// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Settings > Members' and Mention groups' rules: the name check, the filters, the rights. */
class MembersSettingsModelsTest {
    private val ada = PersonRow("ada", "Ada Moreno", "@ada")
    private val bob = PersonRow("bob", "bob")
    private val cy = PersonRow("cy", "Cy", "@cyrus")

    @Test
    fun groupNamesFollowTheServersRule() {
        assertEquals(MentionGroupText.NAME_REQUIRED, mentionGroupNameError(""))
        assertEquals(MentionGroupText.NAME_REQUIRED, mentionGroupNameError("   "))
        assertEquals(MentionGroupText.NAME_CHARACTERS, mentionGroupNameError("the team"))
        assertEquals(MentionGroupText.NAME_CHARACTERS, mentionGroupNameError("@team"))
        assertEquals(MentionGroupText.NAME_CHARACTERS, mentionGroupNameError("équipe"))
        assertEquals(MentionGroupText.NAME_TOO_LONG, mentionGroupNameError("a".repeat(51)))
        assertNull(mentionGroupNameError("a".repeat(50)))
        assertNull(mentionGroupNameError("Front-end_2"))
        // Core trims what it sends: so does the check.
        assertNull(mentionGroupNameError("  design "))
    }

    @Test
    fun candidatesAreTheCommunityThenTheGroupsOwnFilteredByNameOrUsername() {
        val far = PersonRow("far", "Far Away", "@faraway")
        assertEquals(listOf(ada, bob, far), groupCandidates(listOf(ada, bob), listOf(ada, far), ""))
        assertEquals(listOf(cy), groupCandidates(listOf(ada, bob, cy), emptyList(), "@CYR"))
        assertEquals(listOf(ada, far), groupCandidates(listOf(ada, bob), listOf(far), "a"))
        assertEquals(emptyList<PersonRow>(), groupCandidates(listOf(ada), emptyList(), "zed"))
        // Someone the community's list names twice is offered once.
        assertEquals(listOf(ada, bob), groupCandidates(listOf(ada, bob, ada), emptyList(), ""))
    }

    @Test
    fun theMemberFilterLooksAtNameAndUsername() {
        val rows = listOf(MemberAdminRow(ada), MemberAdminRow(bob, "Mod"), MemberAdminRow(cy))
        assertEquals(rows, filterMembers(rows, "  "))
        assertEquals(listOf(rows[2]), filterMembers(rows, "cyrus"))
        assertEquals(listOf(rows[0]), filterMembers(rows, "moreno"))
        assertEquals(emptyList<MemberAdminRow>(), filterMembers(rows, "Mod"))
    }

    @Test
    fun joinedIsWrittenOutInTheZone() {
        assertEquals("Joined Jan 15, 2027", joinedLabel(1_800_000_000_000L, ZoneOffset.UTC))
    }

    @Test
    fun mentionGroupRightsComeFromTheCommunitysRights() {
        assertEquals(MentionGroupRights(), MentionGroupRights.of(null))
        val membersOnly = MentionGroupRights.of(CommunityRights(manageAliasMembers = true))
        assertTrue(membersOnly.open)
        assertFalse(membersOnly.create)
        assertFalse(MentionGroupRights.of(CommunityRights(createAliasGroup = true)).open)
        assertTrue(MentionGroupRights.of(CommunityRights(deleteAliasGroup = true)).open)
    }

    @Test
    fun aMemberIsOneListedOrJustAdded() {
        val page = MembersPageModel(Load.Ready(listOf(MemberAdminRow(ada))), added = setOf("cy"))
        assertTrue(page.isMember("ada"))
        assertTrue(page.isMember("cy"))
        assertFalse(page.isMember("bob"))
        assertFalse(MembersPageModel().isMember("ada"))
    }

    @Test
    fun theFormSaysWhatItIs() {
        assertTrue(MentionGroupForm().creating)
        assertFalse(MentionGroupForm(changes = 2).dirty)
        assertTrue(MentionGroupForm(groupId = "g1", changes = 1).dirty)
        assertTrue(MentionGroupForm(groupId = "g1").readOnly)
        assertEquals("2 members", MentionGroupText.members(2))
        assertEquals("1 member", MentionGroupText.members(1))
    }
}
