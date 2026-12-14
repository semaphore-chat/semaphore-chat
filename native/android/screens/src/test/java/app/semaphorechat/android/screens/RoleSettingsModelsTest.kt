// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Roles settings' pure rules: names, places, moves, groups, the draft's changes and the reasons. */
class RoleSettingsModelsTest {
    private val roles = listOf(
        RoleItem("admin", "Admin", listOf("UPDATE_ROLE")),
        RoleItem("mods", "Mods"),
        RoleItem("crew", "Crew"),
        RoleItem("member", "Member", isDefault = true, fixed = true),
    )

    @Test
    fun aNameIsTrimmedBetweenOneAndFiftyCharactersAndNotAnotherRoles() {
        assertEquals(RoleText.NAME_EMPTY, roleNameError("  ", emptyList()))
        assertNull(roleNameError(" a ", emptyList()))
        assertNull(roleNameError("x".repeat(50), emptyList()))
        assertEquals(RoleText.NAME_LONG, roleNameError("x".repeat(51), emptyList()))
        // Characters, not UTF-16 units: fifty emoji are fifty.
        assertNull(roleNameError("😀".repeat(50), emptyList()))
        assertEquals(RoleText.NAME_TAKEN, roleNameError(" Mods ", listOf("Mods")))
        // The server compares exactly: another case is another name.
        assertNull(roleNameError("mods", listOf("Mods")))
    }

    @Test
    fun aPlaceCountsOnlyTheRolesThatMove() {
        assertEquals(ChannelPlace(0, 3), rolePlace(roles, "admin"))
        assertEquals("3 of 3", rolePlace(roles, "crew")?.label)
        assertTrue(rolePlace(roles, "crew")!!.last)
        assertNull(rolePlace(roles, "member"))
        assertNull(rolePlace(roles, "nope"))
    }

    @Test
    fun aMoveSwapsWithItsNeighbourAndLeavesMemberOut() {
        assertEquals(listOf("mods", "admin", "crew"), movedRoleOrder(roles, "mods", up = true))
        assertEquals(listOf("admin", "crew", "mods"), movedRoleOrder(roles, "mods", up = false))
        assertNull(movedRoleOrder(roles, "admin", up = true))
        assertNull(movedRoleOrder(roles, "crew", up = false))
        assertNull(movedRoleOrder(roles, "member", up = true))
    }

    @Test
    fun actionsNoGroupListsGoUnderOtherSorted() {
        val catalog = listOf(PermissionGroupItem("messages", listOf("CREATE_MESSAGE")))
        assertEquals(catalog, permissionGroups(catalog, listOf("CREATE_MESSAGE")))
        val groups = permissionGroups(catalog, listOf("ZED", "CREATE_MESSAGE", "ALPHA"))
        assertEquals(PermissionGroupItem(RoleText.OTHER_GROUP, listOf("ALPHA", "ZED")), groups.last())
        assertEquals("Other", RoleText.groupLabel(RoleText.OTHER_GROUP))
        assertEquals("Mention groups", RoleText.groupLabel("alias_groups"))
        assertEquals("Brand new", RoleText.groupLabel("brand_new"))
        assertEquals("Send messages", RoleText.actionLabel("CREATE_MESSAGE"))
        assertEquals("ZED", RoleText.actionLabel("ZED"))
    }

    @Test
    fun theDraftTogglesOnlyWhatTheUserMayGrant() {
        val draft = RoleDraft("Crew", setOf("SPEAK"))
        val grantable = setOf("SPEAK", "VIDEO")
        assertEquals(setOf("SPEAK", "VIDEO"), draft.toggle("VIDEO", true, grantable).actions)
        assertEquals(emptySet<String>(), draft.toggle("SPEAK", false, grantable).actions)
        assertEquals(draft, draft.toggle("BAN_USER", true, grantable))
        // One already on that the user can't grant stays on.
        assertEquals(draft, RoleDraft("Crew", setOf("SPEAK")).toggle("SPEAK", false, setOf("VIDEO")))
    }

    @Test
    fun aSaveSendsOnlyWhatChanged() {
        val crew = RoleItem("crew", "Crew", listOf("VIDEO", "SPEAK"))
        assertEquals(0, roleChanges(crew, RoleDraft.of(crew)).count)
        // Order and spaces around the name don't count.
        assertEquals(0, roleChanges(crew, RoleDraft(" Crew ", setOf("SPEAK", "VIDEO"))).count)
        assertEquals(RoleChanges("Pit crew", null), roleChanges(crew, RoleDraft("Pit crew ", setOf("SPEAK", "VIDEO"))))
        assertEquals(RoleChanges(null, listOf("SPEAK")), roleChanges(crew, RoleDraft("Crew", setOf("SPEAK"))))
        // A default role's name never goes: the server refuses renaming one.
        val member = RoleItem("member", "Member", listOf("SPEAK"), isDefault = true, fixed = true)
        assertEquals(0, roleChanges(member, RoleDraft("Everyone", setOf("SPEAK"))).count)
    }

    @Test
    fun coresReasonsInWords() {
        assertEquals(RoleText.needs("UPDATE_ROLE"), roleBlockReason(RoleBlock.Missing, RoleChange.Edit))
        assertEquals("You need the “Delete roles” permission.", roleBlockReason(RoleBlock.Missing, RoleChange.Delete))
        assertEquals(RoleText.RANK, roleBlockReason(RoleBlock.Rank, RoleChange.Edit))
        assertEquals(RoleText.UNGRANTABLE, roleBlockReason(RoleBlock.HoldsUngrantable, RoleChange.Edit))
        assertEquals(RoleText.DEFAULT_UNDELETABLE, roleBlockReason(RoleBlock.DefaultRole, RoleChange.Delete))
        assertEquals(RoleText.NO_EDIT, roleBlockReason(null, RoleChange.Edit))
        assertEquals("1 permission", RoleText.permissions(1))
        assertEquals("3 permissions", RoleText.permissions(3))
    }

    @Test
    fun theRolesSectionShowsToWhoeverCanChangeARole() {
        assertFalse(CommunitySection.Roles.visible(CommunityRights(createInvite = true)))
        assertTrue(CommunitySection.Roles.visible(CommunityRights(createRole = true)))
        assertTrue(CommunitySection.Roles.visible(CommunityRights(updateRole = true)))
        assertTrue(CommunitySection.Roles.visible(CommunityRights(deleteRole = true)))
        assertEquals(CommunitySection.Roles, CommunityRights(updateRole = true, updateChannel = true).sections().last())
    }

    @Test
    fun aNewRolesFormIsDirtyOnceAnythingIsTyped() {
        val form = RoleEditForm(role = null, draft = RoleDraft(), groups = emptyList())
        assertTrue(form.creating)
        assertFalse(form.dirty)
        assertTrue(form.copy(draft = RoleDraft("C")).dirty)
        val member = RoleItem("member", "Member", isDefault = true)
        assertTrue(RoleEditForm(member, RoleDraft.of(member), emptyList()).nameLocked)
        assertFalse(RoleEditForm(member, RoleDraft.of(member), emptyList()).dirty)
    }
}
