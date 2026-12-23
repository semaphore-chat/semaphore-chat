// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** Discord's grouping, as the native shell's `group_summaries` and its tests. */
class MembersModelsTest {
    private fun m(
        id: String,
        name: String = id,
        online: Boolean = true,
        role: String? = null,
        position: Int? = null,
        status: String? = null,
        inRoom: String? = null,
        idle: Boolean = false,
    ) = MemberItem(id, name, role = role, rolePosition = position, online = online, status = status, inRoom = inRoom, idle = idle)

    private fun titles(groups: List<MemberGroup>) = groups.map { MembersText.groupTitle(it) }
    private fun names(group: MemberGroup) = group.members.map { it.name }

    @Test
    fun rolesComeFirstByPositionThenOnlineThenOffline() {
        val groups = groupMembers(
            listOf(
                m("a", "Ann", role = "Mod", position = 5),
                m("b", "Bo", role = "Admin", position = 1),
                m("c", "Cy"),
                m("d", "Di", online = false),
            ),
        )
        assertEquals(listOf("Admin — 1", "Mod — 1", "Online — 1", "Offline — 1"), titles(groups))
    }

    @Test
    fun anOfflineMemberWithARoleIsUnderOfflineNotTheRole() {
        val groups = groupMembers(listOf(m("a", "Ann", online = false, role = "Admin", position = 1), m("b", "Bo")))
        assertEquals(listOf("Online — 1", "Offline — 1"), titles(groups))
        assertEquals("Admin", groups[1].members.single().role)
    }

    @Test
    fun rolesWithTheSamePositionSplitByName() {
        val groups = groupMembers(listOf(m("a", role = "Zeta", position = 1), m("b", role = "Alpha", position = 1)))
        assertEquals(listOf("Alpha", "Zeta"), groups.map { it.title })
    }

    @Test
    fun aRoleWithNoPositionCountsAsNoRole() {
        val groups = groupMembers(listOf(m("a", role = "Ghost", position = null)))
        assertEquals(listOf("Online — 1"), titles(groups))
    }

    @Test
    fun eachGroupIsByNameIgnoringCase() {
        val groups = groupMembers(listOf(m("1", "bea"), m("2", "Al"), m("3", "Cid"), m("4", "zed", online = false), m("5", "Ada", online = false)))
        assertEquals(listOf("Al", "bea", "Cid"), names(groups[0]))
        assertEquals(listOf("Ada", "zed"), names(groups[1]))
    }

    @Test
    fun emptyGroupsAreLeftOutAndNoMembersIsNoGroups() {
        assertEquals(listOf("Offline — 1"), titles(groupMembers(listOf(m("a", online = false)))))
        assertEquals(emptyList<MemberGroup>(), groupMembers(emptyList()))
    }

    @Test
    fun theLineIsTheStatusElseTheRoomAndABlankStatusIsNone() {
        assertEquals("Busy", memberLine(m("a", status = "Busy", inRoom = "Lounge")))
        assertEquals("In Lounge", memberLine(m("a", status = "  ", inRoom = "Lounge")))
        assertNull(memberLine(m("a")))
    }

    @Test
    fun theSpokenStateCarriesTheRole() {
        assertEquals("Admin, online", memberStateLabel(m("a", role = "Admin", position = 1)))
        assertEquals("offline", memberStateLabel(m("a", online = false)))
    }

    @Test
    fun idleMembersStayInTheOnlineGroupCountAndSayIdle() {
        val idle = m("a", idle = true)
        val groups = groupMembers(listOf(idle, m("b", online = false)))
        assertEquals(listOf("Online — 1", "Offline — 1"), titles(groups))
        assertEquals(listOf("a"), names(groups[0]))
        assertEquals("idle", memberStateLabel(idle))
        assertEquals(1, onlineCount(MembersModel(Load.Ready(listOf(idle)))))
        assertEquals(app.semaphorechat.android.kit.Presence.Away, presenceOf(idle.online, idle.idle))
        assertEquals(app.semaphorechat.android.kit.Presence.Offline, presenceOf(false, true))
    }

    @Test
    fun theOnlineCountNeedsTheWholeLoadedList() {
        val list = listOf(m("a"), m("b"), m("c", online = false))
        assertEquals(2, onlineCount(MembersModel(Load.Ready(list))))
        assertNull(onlineCount(MembersModel(Load.Ready(list), truncated = true)))
        assertNull(onlineCount(MembersModel(Load.Loading)))
        assertNull(onlineCount(MembersModel(Load.Failed("x"))))
        assertEquals("2 online", MembersText.around(2))
    }

    @Test
    fun groupsAreByRoleIdRankedByPositionThenIdWithNamesIgnoringCase() {
        val groups = groupMembers(
            listOf(
                MemberItem("u1", "zed", role = "Crew", roleId = "r2", rolePosition = 1, online = true),
                MemberItem("u2", "Ann", role = "Crew", roleId = "r1", rolePosition = 1, online = true),
                MemberItem("u3", "bob", role = "Crew", roleId = "r1", rolePosition = 1, online = true),
                MemberItem("u4", "Cat", role = "Crew", roleId = "r1", rolePosition = 1, online = false),
            ),
        )
        assertEquals(listOf("Crew", "Crew", MembersText.OFFLINE), groups.map { it.title })
        assertEquals(listOf(listOf("u2", "u3"), listOf("u1"), listOf("u4")), groups.map { group -> group.members.map { it.id } })
    }

    @Test
    fun aCutOnlineListHeadsOnlineWithTheTrueCountAndSaysHowManyShow() {
        val members = listOf(
            MemberItem("u1", "Ann", role = "Admin", roleId = "a", rolePosition = 1, online = true),
            MemberItem("u2", "Bob", online = true),
        )
        val model = MembersModel(Load.Ready(members), truncated = true, onlineTotal = 1_240, onlineTruncated = true)
        assertEquals(listOf("Admin — 1", "Online — 1239"), groupMembers(members, model.onlineTotal).map(MembersText::groupTitle))
        assertEquals(1_240, onlineCount(model))
        assertEquals("Showing 2 online members", cutLine(model))
        assertEquals("Showing 1,000 online members", MembersText.showingOnline(1_000))
        // Only offline people are missing: everyone online is counted.
        val offlineCut = model.copy(onlineTotal = 2, onlineTruncated = false)
        assertEquals(2, onlineCount(offlineCut))
        assertEquals(MembersText.OFFLINE_CUT, cutLine(offlineCut))
        // An older server gives no total.
        val old = offlineCut.copy(onlineTotal = null)
        assertEquals(null, onlineCount(old))
        assertEquals("Showing the first 2", cutLine(old))
    }
}
