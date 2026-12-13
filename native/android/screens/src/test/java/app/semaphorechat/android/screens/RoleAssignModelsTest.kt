// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Manage roles' rows and locks, the people search, and the member actions' Manage roles row. */
class RoleAssignModelsTest {
    private val roles = listOf(
        RoleItem("admin", "Admin", assignBlocked = RoleBlock.Rank),
        RoleItem("bots", "Bots", assignBlocked = RoleBlock.HoldsUngrantable),
        RoleItem("mods", "Mods", assignable = true),
        RoleItem("member", "Member", isDefault = true, fixed = true, assignable = true),
    )

    @Test
    fun rowsFollowWhatIsHeldThenWhatIsOnItsWay() {
        val member = MemberRolesInfo(held = setOf("member"), changeable = setOf("mods", "member"))
        val rows = memberRoleRows(roles, member, pending = mapOf("mods" to true, "member" to false), errors = mapOf("bots" to "No"))
        assertEquals(listOf(false, false, true, false), rows.map { it.checked })
        assertEquals(listOf(false, false, true, true), rows.map { it.busy })
        assertEquals("No", rows[1].error)
        // Busy rows don't take another tap.
        assertFalse(rows[2].enabled)
    }

    @Test
    fun aLockedRoleSaysCoresReasonElseTheMembersRank() {
        val rows = memberRoleRows(roles, MemberRolesInfo(held = setOf("member"), changeable = setOf("member")))
        assertEquals(RoleText.RANK, rows[0].blocked)
        assertEquals(RoleText.UNGRANTABLE, rows[1].blocked)
        // Assignable, but not to this member: their rank.
        assertEquals(RoleAssignText.MEMBER_RANK, rows[2].blocked)
        assertNull(rows[3].blocked)
        assertTrue(rows[3].enabled)
    }

    @Test
    fun aMemberLockedAsAWholeLocksEveryRow() {
        val rows = memberRoleRows(roles, MemberRolesInfo(held = setOf("member"), notAllowed = Blocked.Missing))
        assertTrue(rows.all { it.blocked == RoleAssignText.MEMBER_MISSING })
        assertEquals(RoleAssignText.SELF, RoleAssignText.memberBlock(Blocked.SelfTarget))
        assertEquals(RoleAssignText.MEMBER_RANK, RoleAssignText.memberBlock(Blocked.Rank))
    }

    @Test
    fun anAssignBlockReadsAsGivingTheRole() {
        assertEquals(RoleText.needs("UPDATE_MEMBER"), roleBlockReason(RoleBlock.Missing, RoleChange.Assign))
        assertEquals(RoleText.NO_ASSIGN, roleBlockReason(null, RoleChange.Assign))
    }

    @Test
    fun peopleMatchByNameOrUsernameWithOrWithoutTheAt() {
        val people = listOf(PersonRow("1", "Ada Lovelace", "@ada"), PersonRow("2", "bo"), PersonRow("3", "Cy", "@cyrus"))
        assertEquals(people, matchPeople(people, "  "))
        assertEquals(listOf("1"), matchPeople(people, "LOVE").map { it.id })
        assertEquals(listOf("3"), matchPeople(people, "@cyr").map { it.id })
        assertEquals(listOf("2"), matchPeople(people, "bo").map { it.id })
    }

    @Test
    fun manageRolesShowsOnlyWithTheRightAndYourselfAlways() {
        val them = ModerationTarget(canChangeRoles = true)
        assertNull(manageRolesEntry(them, assignRoles = false))
        assertNull(manageRolesEntry(null, assignRoles = true))
        assertEquals(ManageRolesEntry(), manageRolesEntry(them, assignRoles = true))
        // Their rank: shown, off, with why.
        assertEquals(ManageRolesEntry(Blocked.Rank), manageRolesEntry(ModerationTarget(rolesNotAllowed = Blocked.Rank), assignRoles = true))
        // Core says the permission is missing: none.
        assertNull(manageRolesEntry(ModerationTarget(rolesNotAllowed = Blocked.Missing), assignRoles = true))
        // Yourself: core lets anyone with it change their own roles below theirs.
        val self = ModerationTarget(notAllowed = Blocked.SelfTarget, rolesNotAllowed = Blocked.SelfTarget)
        assertEquals(ManageRolesEntry(), manageRolesEntry(self, assignRoles = true))
    }

    @Test
    fun theMemberGroupCarriesManageRolesOnceCoreHasChecked() {
        val format = ChatFormat(java.time.ZoneId.of("UTC"), use24Hour = true) { 0L }
        assertNull(memberModeration(null, format, assignRoles = true).manageRoles)
        assertNull(memberModeration(Load.Failed("x"), format, assignRoles = true).manageRoles)
        val ready = memberModeration(Load.Ready(ModerationTarget(canChangeRoles = true)), format, assignRoles = true)
        assertEquals(ManageRolesEntry(), ready.manageRoles)
        assertEquals(emptyList<ModerationRow>(), ready.rows)
    }

    @Test
    fun aRolesMembersPageChangesOnlyOnceTheRoleIsKnownAndUnlocked() {
        assertFalse(RoleMembersModel().canChange)
        assertTrue(RoleMembersModel(role = roles[2]).canChange)
        assertFalse(RoleMembersModel(role = roles[0], locked = RoleText.RANK).canChange)
    }
}
