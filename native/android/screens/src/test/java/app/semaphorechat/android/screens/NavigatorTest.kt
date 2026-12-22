// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.layout.WidthRange
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NavigatorTest {
    @Test
    fun aSearchIsItsCommunitysScreenAndADmsIsNone() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.push(Route.Channel("c1", "general"))
        navigator.push(Route.Search("c1", "general"))
        assertEquals("c1", navigator.community)
        navigator.reset(Route.Inbox)
        navigator.push(Route.Dm("g1"))
        navigator.push(Route.Search(dmId = "g1"))
        assertNull(navigator.community)
    }

    @Test
    fun aRemovedChannelTakesItsSearchAndItsChatAway() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.push(Route.Channel("c1", "general"))
        navigator.push(Route.Search("c1", "general"))
        navigator.closeChannel("design")
        assertEquals("another channel's removal leaves it", Route.Search("c1", "general"), navigator.top)
        navigator.closeChannel("general")
        assertEquals(listOf<Route>(Route.Community("c1")), navigator.stack.value)
        // Its chat alone, as before.
        navigator.push(Route.Channel("c1", "general"))
        navigator.closeChannel("general")
        assertEquals(Route.Community("c1"), navigator.top)
        // A DM's search stays.
        navigator.reset(Route.Inbox)
        navigator.push(Route.Dm("g1"))
        navigator.push(Route.Search(dmId = "g1"))
        navigator.closeChannel("general")
        assertEquals(Route.Search(dmId = "g1"), navigator.top)
    }

    @Test
    fun backPopsToTheRootAndThenLeavesItToThePlatform() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.push(Route.Channel("c1", "general"))
        assertTrue(navigator.canPop)
        assertEquals("c1", navigator.community)
        assertTrue(navigator.pop())
        assertEquals(Route.Community("c1"), navigator.top)
        assertFalse(navigator.canPop)
        assertFalse("the root goes to the platform", navigator.pop())
        assertEquals(listOf<Route>(Route.Community("c1")), navigator.stack.value)
    }

    @Test
    fun theCallScreenIsACommunityScreenAndBackLeavesItNotTheCall() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.push(Route.Voice("c1", "vc-squad"))
        assertEquals("c1", navigator.community)
        assertTrue(navigator.canPop)
        assertTrue(navigator.pop())
        assertEquals(Route.Community("c1"), navigator.top)
    }

    @Test
    fun pushingTheTopAgainAddsNothing() {
        val navigator = Navigator(Route.Connect)
        navigator.push(Route.SignIn)
        navigator.push(Route.SignIn)
        assertEquals(listOf(Route.Connect, Route.SignIn), navigator.stack.value)
    }

    @Test
    fun switchingCommunityStartsItsStackAfresh() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.push(Route.Channel("c1", "general"))
        navigator.openCommunity("c2")
        assertEquals(listOf<Route>(Route.Community("c2")), navigator.stack.value)
        navigator.reset(Route.Connect)
        assertNull(navigator.community)
    }

    @Test
    fun theTextsTheScreensDeriveFromTheModels() {
        assertEquals("Quiet", communityStateLine(CommunitySummary("a", "A")))
        assertEquals("New messages", communityStateLine(CommunitySummary("a", "A", unread = true)))
        assertEquals("1 mention", communityStateLine(CommunitySummary("a", "A", mentions = 1, unread = true)))
        assertEquals("3 mentions", communityStateLine(CommunitySummary("a", "A", mentions = 3)))
        assertEquals(
            "clips, unread, 2 mentions",
            channelRowLabel(TextChannelItem("c", "clips", unread = true, mentions = 2)),
        )
        assertEquals("Nobody here", peopleLine(emptyList()))
        assertEquals("2 people here", peopleLine(listOf(PersonItem("a", "A"), PersonItem("b", "B"))))
        val all = listOf(CommunitySummary("1", "Lumen Studio"), CommunitySummary("2", "Synth Club"))
        assertEquals(listOf("Synth Club"), filterCommunities(all, " synth ").map { it.name })
        assertEquals(all, filterCommunities(all, ""))
        assertEquals("chat.example.com", hostOf("https://chat.example.com/"))
        assertTrue(ServerSummary("http://x", null, false, false).insecure)
        assertFalse(ServerSummary("https://x", null, false, false).insecure)
    }

    @Test
    fun theInboxIsAPlaceAndAConversationSitsOverIt() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.push(Route.Channel("c1", "general"))
        navigator.openInbox()
        assertEquals(listOf<Route>(Route.Inbox), navigator.stack.value)
        assertTrue(navigator.inInbox)
        assertNull("the inbox is no community", navigator.community)
        navigator.openDm("dm-a")
        assertEquals(listOf(Route.Inbox, Route.Dm("dm-a")), navigator.stack.value)
        // Another conversation (a notification) replaces it, over the inbox still.
        navigator.openDm("dm-b")
        assertEquals(listOf(Route.Inbox, Route.Dm("dm-b")), navigator.stack.value)
        navigator.openDm("dm-b")
        assertEquals(listOf(Route.Inbox, Route.Dm("dm-b")), navigator.stack.value)
        assertTrue(navigator.pop())
        assertEquals(Route.Inbox, navigator.top)
        assertFalse("the inbox's root goes to the platform", navigator.pop())

        // From a community's channel, a conversation starts the inbox's stack afresh.
        navigator.openCommunity("c1")
        navigator.push(Route.Channel("c1", "general"))
        assertFalse(navigator.inInbox)
        navigator.openDm("dm-a")
        assertEquals(listOf(Route.Inbox, Route.Dm("dm-a")), navigator.stack.value)
    }

    @Test
    fun aCreatedConversationOpensOverTheInboxAndBackReturnsThere() {
        val navigator = Navigator(Route.Inbox)
        navigator.openDm("dm-new")
        assertEquals(listOf(Route.Inbox, Route.Dm("dm-new")), navigator.stack.value)
        assertTrue(navigator.pop())
        assertEquals(Route.Inbox, navigator.top)
    }

    @Test
    fun aLeftConversationLeavesTheStackAndTheInboxStays() {
        val navigator = Navigator(Route.Inbox)
        navigator.openDm("dm-a")
        navigator.closeDm("dm-a")
        assertEquals(listOf<Route>(Route.Inbox), navigator.stack.value)
        // Another conversation, or none in the stack: nothing changes.
        navigator.openDm("dm-b")
        navigator.closeDm("dm-a")
        assertEquals(listOf(Route.Inbox, Route.Dm("dm-b")), navigator.stack.value)
        // Never an empty stack.
        val lone = Navigator(Route.Dm("dm-c"))
        lone.closeDm("dm-c")
        assertEquals(listOf<Route>(Route.Inbox), lone.stack.value)
    }

    @Test
    fun routesThatLeaveTheStackAreReportedAndOnesCoveredAreNot() {
        val gone = mutableListOf<Route>()
        val navigator = Navigator(Route.Community("c1"), onGone = { gone += it })
        fun taken(): List<Route> = gone.toList().also { gone.clear() }
        val design = Route.Channel("c1", "design")
        val general = Route.Channel("c1", "general")
        val thread = Route.Thread("p1", communityId = "c1", channelId = "general")

        // Pushed over: still there for Back.
        navigator.openChannelFromList("c1", "design")
        navigator.push(Route.Search("c1", "design"))
        navigator.push(Route.Settings())
        assertEquals(emptyList<Route>(), taken())
        navigator.pop()
        assertEquals(listOf<Route>(Route.Settings()), taken())
        navigator.pop()
        assertEquals(listOf<Route>(Route.Search("c1", "design")), taken())

        // Another channel from the list replaces the one shown.
        navigator.openChannelFromList("c1", "general")
        assertEquals(listOf<Route>(design), taken())
        navigator.push(thread)
        assertEquals(emptyList<Route>(), taken())

        // Replaced (a link, a notification): only what isn't in the new stack is gone.
        navigator.replace(Route.Community("c1"), general)
        assertEquals(listOf<Route>(thread), taken())
        navigator.reset(Route.Inbox)
        assertEquals(listOf(Route.Community("c1"), general), taken())
    }

    @Test
    fun aThreadSitsOverItsChannelOrConversationAndBackReturnsThere() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.push(Route.Channel("c1", "general"))
        navigator.push(Route.Thread("p1", communityId = "c1", channelId = "general"))
        assertEquals("c1", navigator.community)
        assertEquals(Route.Thread("p1", communityId = "c1", channelId = "general"), navigator.top)
        assertTrue(navigator.pop())
        assertEquals(Route.Channel("c1", "general"), navigator.top)

        // A thread in a DM sits over its conversation, over the inbox.
        navigator.openInbox()
        navigator.openDm("dm-a")
        navigator.push(Route.Thread("p2", dmId = "dm-a"))
        assertTrue("a DM's thread is no community", navigator.community == null)
        assertTrue(navigator.pop())
        assertEquals(Route.Dm("dm-a"), navigator.top)
    }

    @Test
    fun settingsOpenOverTheScreenTheyCameFromAndBackReturnsStepByStep() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.openSettings()
        navigator.openSettings()
        assertEquals("a second open adds nothing", listOf(Route.Community("c1"), Route.Settings()), navigator.stack.value)
        navigator.openSettingsSection(SettingsSection.Sessions)
        assertEquals(Route.Settings(SettingsSection.Sessions), navigator.top)
        assertNull("no community is shown inside settings", navigator.community)
        assertTrue(navigator.pop())
        assertEquals(Route.Settings(), navigator.top)
        assertTrue(navigator.pop())
        assertEquals(Route.Community("c1"), navigator.top)
    }

    @Test
    fun theSessionEndingClosesSettings() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.openSettings()
        navigator.openSettingsSection(SettingsSection.Profile)
        navigator.reset(Route.Connect)
        assertEquals(listOf<Route>(Route.Connect), navigator.stack.value)
    }

    @Test
    fun communitySettingsAreTheirCommunitysAndCloseToItsHome() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.openCommunitySettings("c1")
        navigator.openCommunitySection("c1", CommunitySection.Invites)
        assertEquals("a community's settings are that community's", "c1", navigator.community)
        navigator.closeCommunitySettings("c1", CommunitySection.Invites)
        assertEquals(Route.CommunitySettings("c1"), navigator.top)
        navigator.closeCommunitySettings("c1")
        assertEquals(listOf(Route.Community("c1")), navigator.stack.value)
        // Closed with nothing under them: the community's home.
        navigator.reset(Route.CommunitySettings("c2"))
        navigator.closeCommunitySettings("c2")
        assertEquals(listOf(Route.Community("c2")), navigator.stack.value)
    }

    @Test
    fun editChannelSitsOverChannelsAndClosesWithItOrItsChannel() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.openCommunitySettings("c1")
        navigator.openCommunitySection("c1", CommunitySection.Channels)
        navigator.openChannelSettings("c1", "ch1")
        navigator.openChannelSettings("c1", "ch1")
        assertEquals(Route.ChannelSettings("c1", "ch1"), navigator.top)
        assertEquals("c1", navigator.community)
        assertEquals(4, navigator.stack.value.size)
        // Another section closing leaves it.
        navigator.closeCommunitySettings("c1", CommunitySection.Invites)
        assertEquals(Route.ChannelSettings("c1", "ch1"), navigator.top)
        // Its channel gone: it goes, Back's place is the list.
        navigator.closeChannelSettings("ch1")
        assertEquals(Route.CommunitySettings("c1", CommunitySection.Channels), navigator.top)
        // Channels closing takes the channel's page with it.
        navigator.openChannelSettings("c1", "ch2")
        navigator.closeCommunitySettings("c1", CommunitySection.Channels)
        assertEquals(listOf(Route.Community("c1"), Route.CommunitySettings("c1")), navigator.stack.value)
        navigator.openCommunitySection("c1", CommunitySection.Channels)
        navigator.openChannelSettings("c1", "ch2")
        navigator.closeCommunitySettings("c1")
        assertEquals(listOf(Route.Community("c1")), navigator.stack.value)
        // With nothing under it: the community's home.
        navigator.reset(Route.ChannelSettings("c1", "ch3"))
        navigator.closeChannelSettings("ch3")
        assertEquals(listOf<Route>(Route.Community("c1")), navigator.stack.value)
        // Another channel's page changes nothing.
        navigator.closeChannelSettings("ch9")
        assertEquals(listOf<Route>(Route.Community("c1")), navigator.stack.value)
    }

    @Test
    fun aMentionGroupsEditorSitsOverItsListAndClosesWithItOrAlone() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.openCommunitySettings("c1")
        navigator.openCommunitySection("c1", CommunitySection.MentionGroups)
        navigator.openMentionGroupSettings("c1", "g1")
        navigator.openMentionGroupSettings("c1", "g1")
        assertEquals(Route.MentionGroupSettings("c1", "g1"), navigator.top)
        assertEquals("c1", navigator.community)
        assertEquals(4, navigator.stack.value.size)
        // Another section closing leaves it.
        navigator.closeCommunitySettings("c1", CommunitySection.Members)
        assertEquals(Route.MentionGroupSettings("c1", "g1"), navigator.top)
        // Saved or deleted: it goes, Back's place is the list; another group's changes nothing.
        navigator.closeMentionGroupSettings("c1", "g9")
        navigator.closeMentionGroupSettings("c1", "g1")
        assertEquals(Route.CommunitySettings("c1", CommunitySection.MentionGroups), navigator.top)
        // Mention groups closing takes New mention group with it.
        navigator.openMentionGroupSettings("c1", null)
        navigator.closeCommunitySettings("c1", CommunitySection.MentionGroups)
        assertEquals(listOf(Route.Community("c1"), Route.CommunitySettings("c1")), navigator.stack.value)
        // With nothing under it: the community's home.
        navigator.reset(Route.MentionGroupSettings("c1", null))
        navigator.closeMentionGroupSettings("c1", null)
        assertEquals(listOf<Route>(Route.Community("c1")), navigator.stack.value)
    }

    @Test
    fun aRoleEditorSitsOverRolesAndClosesWithItOrItsRole() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.openCommunitySettings("c1")
        navigator.openCommunitySection("c1", CommunitySection.Roles)
        navigator.openRoleSettings("c1", "mods")
        navigator.openRoleSettings("c1", "mods")
        assertEquals(Route.RoleSettings("c1", "mods"), navigator.top)
        assertEquals("c1", navigator.community)
        assertEquals(4, navigator.stack.value.size)
        // Another section closing leaves it.
        navigator.closeCommunitySettings("c1", CommunitySection.Channels)
        assertEquals(Route.RoleSettings("c1", "mods"), navigator.top)
        // Its role gone: it goes, Back's place is the list; another role's changes nothing.
        navigator.closeRoleSettings("c1", "crew")
        assertEquals(Route.RoleSettings("c1", "mods"), navigator.top)
        navigator.closeRoleSettings("c1", "mods")
        assertEquals(Route.CommunitySettings("c1", CommunitySection.Roles), navigator.top)
        // Create role (no id) closes once made.
        navigator.openRoleSettings("c1", null)
        navigator.closeRoleSettings("c1", null)
        assertEquals(Route.CommunitySettings("c1", CommunitySection.Roles), navigator.top)
        // Roles closing takes the editor with it.
        navigator.openRoleSettings("c1", "mods")
        navigator.closeCommunitySettings("c1", CommunitySection.Roles)
        assertEquals(listOf(Route.Community("c1"), Route.CommunitySettings("c1")), navigator.stack.value)
        // With nothing under it: the community's home.
        navigator.reset(Route.RoleSettings("c1", "x"))
        navigator.closeRoleSettings("c1", "x")
        assertEquals(listOf<Route>(Route.Community("c1")), navigator.stack.value)
    }

    @Test
    fun aRolesMembersSitsOverItsOpenerAndClosesWithRolesOrItsRole() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.openCommunitySettings("c1")
        navigator.openCommunitySection("c1", CommunitySection.Roles)
        navigator.openRoleSettings("c1", "mods")
        navigator.openRoleMembers("c1", "mods")
        navigator.openRoleMembers("c1", "mods")
        assertEquals(Route.RoleMembers("c1", "mods"), navigator.top)
        assertEquals("c1", navigator.community)
        assertEquals(5, navigator.stack.value.size)
        // Another role's changes nothing; its own role gone, Back's place is the editor.
        navigator.closeRoleMembers("c1", "crew")
        assertEquals(Route.RoleMembers("c1", "mods"), navigator.top)
        navigator.closeRoleMembers("c1", "mods")
        assertEquals(Route.RoleSettings("c1", "mods"), navigator.top)
        // Another section closing leaves it; Roles closing takes it.
        navigator.openRoleMembers("c1", "mods")
        navigator.closeCommunitySettings("c1", CommunitySection.Channels)
        assertEquals(Route.RoleMembers("c1", "mods"), navigator.top)
        navigator.closeCommunitySettings("c1", CommunitySection.Roles)
        assertEquals(listOf(Route.Community("c1"), Route.CommunitySettings("c1")), navigator.stack.value)
        navigator.reset(Route.RoleMembers("c1", "x"))
        navigator.closeRoleMembers("c1", "x")
        assertEquals(listOf<Route>(Route.Community("c1")), navigator.stack.value)
    }

    @Test
    fun aMembersManageRolesClosesForThemForEveryoneOrWithTheSettings() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.openMemberRoles("c1", "ada")
        assertEquals(Route.MemberRoles("c1", "ada"), navigator.top)
        assertEquals("c1", navigator.community)
        // Someone else leaving changes nothing; they leaving closes it.
        navigator.closeMemberRoles("c1", "bo")
        assertEquals(Route.MemberRoles("c1", "ada"), navigator.top)
        navigator.closeMemberRoles("c1", "ada")
        assertEquals(listOf<Route>(Route.Community("c1")), navigator.stack.value)
        // The right gone: every member's goes; another community's stays.
        navigator.openMemberRoles("c2", "cy")
        navigator.openMemberRoles("c1", "ada")
        navigator.openMemberRoles("c1", "bo")
        navigator.closeMemberRoles("c1")
        assertEquals(listOf(Route.Community("c1"), Route.MemberRoles("c2", "cy")), navigator.stack.value)
        // A section closing leaves it; all the community's settings closing takes it.
        navigator.openCommunitySettings("c1")
        navigator.openMemberRoles("c1", "ada")
        navigator.closeCommunitySettings("c1", CommunitySection.Roles)
        assertEquals(Route.MemberRoles("c1", "ada"), navigator.top)
        navigator.closeCommunitySettings("c1")
        assertEquals(listOf(Route.Community("c1"), Route.MemberRoles("c2", "cy")), navigator.stack.value)
        navigator.reset(Route.MemberRoles("c1", "x"))
        navigator.closeMemberRoles("c1", "x")
        assertEquals(listOf<Route>(Route.Community("c1")), navigator.stack.value)
    }

    @Test
    fun aChannelsMembersAndWebhooksCloseWithTheirOwnSection() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.openCommunitySettings("c1")
        navigator.openCommunitySection("c1", CommunitySection.PrivateChannels)
        navigator.openChannelSettings("c1", "p1", ChannelPage.Members)
        assertEquals(Route.ChannelSettings("c1", "p1", ChannelPage.Members), navigator.top)
        // Channels closing leaves Members (it belongs to Private channels).
        navigator.closeCommunitySettings("c1", CommunitySection.Channels)
        assertEquals(Route.ChannelSettings("c1", "p1", ChannelPage.Members), navigator.top)
        navigator.closeCommunitySettings("c1", CommunitySection.PrivateChannels)
        assertEquals(listOf(Route.Community("c1"), Route.CommunitySettings("c1")), navigator.stack.value)
        // Edit channel, then its Webhooks over it: closing only Webhooks keeps the editor.
        navigator.openCommunitySection("c1", CommunitySection.Channels)
        navigator.openChannelSettings("c1", "t1")
        navigator.openChannelSettings("c1", "t1", ChannelPage.Webhooks)
        navigator.closeChannelSettings("t1", ChannelPage.Webhooks)
        assertEquals(Route.ChannelSettings("c1", "t1"), navigator.top)
        // The channel gone: every page of it goes.
        navigator.openChannelSettings("c1", "t1", ChannelPage.Webhooks)
        navigator.closeChannelSettings("t1")
        assertEquals(Route.CommunitySettings("c1", CommunitySection.Channels), navigator.top)
        assertEquals("c1", Navigator.communityOf(Route.ChannelSettings("c1", "t1", ChannelPage.Webhooks)))
    }

    @Test
    fun friendsSitOverTheInboxAndAMessageFromThereReturnsToFriends() {
        val navigator = Navigator(Route.Inbox)
        navigator.openFriends()
        navigator.openFriends()
        assertEquals(listOf(Route.Inbox, Route.Friends), navigator.stack.value)
        assertTrue(navigator.inInbox)
        navigator.openDm("dm-ava")
        assertEquals(listOf(Route.Inbox, Route.Friends, Route.Dm("dm-ava")), navigator.stack.value)
        assertTrue(navigator.pop())
        assertEquals(Route.Friends, navigator.top)
        assertTrue(navigator.pop())
        assertEquals(Route.Inbox, navigator.top)
        // From a community, Friends still sits over the inbox.
        navigator.openCommunity("c1")
        navigator.openFriends()
        assertEquals(listOf(Route.Inbox, Route.Friends), navigator.stack.value)
    }

    @Test
    fun resetIfAndPopIfDecideOnTheTopTheyChange() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.push(Route.CommunitySettings("c1"))
        assertFalse(navigator.resetIf(Route.Community("c2")) { Navigator.communityOf(it) == "c2" })
        assertEquals(Route.CommunitySettings("c1"), navigator.top)
        assertTrue(navigator.resetIf(Route.Community("c2")) { Navigator.communityOf(it) == "c1" })
        assertEquals(listOf(Route.Community("c2")), navigator.stack.value)
        navigator.push(Route.Voice("c2", "lounge"))
        assertFalse(navigator.popIf { it is Route.DmCall })
        assertTrue(navigator.popIf { it is Route.Voice })
        assertFalse("never past the root", navigator.popIf { true })
        assertEquals(listOf(Route.Community("c2")), navigator.stack.value)
    }

    @Test
    fun revisionsMoveOnWhenTheStackComesBackToTheSameList() {
        val navigator = Navigator(Route.Community("c1"))
        val start = navigator.revisions.value
        navigator.openCommunitySettings("c1")
        navigator.closeCommunitySettings("c1")
        // The stack is the list it was, a value its StateFlow skips; the revisions are not.
        assertEquals(listOf<Route>(Route.Community("c1")), navigator.stack.value)
        assertEquals(start + 2, navigator.revisions.value)
        // A change that changes nothing is no revision.
        navigator.closeCommunitySettings("c1")
        navigator.push(Route.Community("c1"))
        assertFalse(navigator.pop())
        assertEquals(start + 2, navigator.revisions.value)
    }

    @Test
    fun aChannelFromTheListReplacesTheDetailOverItsCommunityAndMentionsStillPush() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.openChannelFromList("c1", "general")
        assertEquals(listOf<Route>(Route.Community("c1"), Route.Channel("c1", "general")), navigator.stack.value)
        // Another list tap replaces the channel rather than stacking channel after channel.
        navigator.openChannelFromList("c1", "design")
        assertEquals(listOf<Route>(Route.Community("c1"), Route.Channel("c1", "design")), navigator.stack.value)
        // Whatever detail was over the root leaves with it.
        navigator.push(Route.Thread("p1", communityId = "c1", channelId = "design"))
        navigator.openChannelFromList("c1", "general")
        assertEquals(listOf<Route>(Route.Community("c1"), Route.Channel("c1", "general")), navigator.stack.value)
        // It truncates above the right community, keeping what came before that root.
        navigator.reset(Route.Community("c2"))
        navigator.push(Route.Channel("c2", "other"))
        navigator.push(Route.Community("c1"))
        navigator.push(Route.Channel("c1", "design"))
        navigator.openChannelFromList("c1", "general")
        assertEquals(
            listOf(
                Route.Community("c2"),
                Route.Channel("c2", "other"),
                Route.Community("c1"),
                Route.Channel("c1", "general"),
            ),
            navigator.stack.value,
        )
        // A mention in a chat still pushes: Back returns to the channel it was in.
        navigator.reset(Route.Community("c1"))
        navigator.push(Route.Channel("c1", "general"))
        navigator.push(Route.Channel("c1", "design"))
        assertEquals(
            listOf(Route.Community("c1"), Route.Channel("c1", "general"), Route.Channel("c1", "design")),
            navigator.stack.value,
        )
    }

    @Test
    fun aSettingsListRowReplacesTheSectionOverThatList() {
        val navigator = Navigator(Route.Community("c1"))
        navigator.push(Route.Channel("c1", "general"))
        navigator.openSettings()
        navigator.openSettingsSection(SettingsSection.Profile)
        navigator.openSectionFromList(Route.Settings(SettingsSection.Sessions))
        assertEquals(
            listOf(
                Route.Community("c1"),
                Route.Channel("c1", "general"),
                Route.Settings(),
                Route.Settings(SettingsSection.Sessions),
            ),
            navigator.stack.value,
        )
        // A page over the current section is replaced too.
        navigator.push(Route.Licences)
        navigator.openSectionFromList(Route.Settings(SettingsSection.About))
        assertEquals(
            listOf(
                Route.Community("c1"),
                Route.Channel("c1", "general"),
                Route.Settings(),
                Route.Settings(SettingsSection.About),
            ),
            navigator.stack.value,
        )
        // On a phone's stack (the list and the section alone) it is today's push.
        navigator.reset(Route.Settings())
        navigator.openSectionFromList(Route.Settings(SettingsSection.Profile))
        navigator.openSectionFromList(Route.Settings(SettingsSection.Sessions))
        assertEquals(listOf(Route.Settings(), Route.Settings(SettingsSection.Sessions)), navigator.stack.value)

        // A community's settings list.
        navigator.reset(Route.Community("c1"))
        navigator.push(Route.Channel("c1", "general"))
        navigator.openCommunitySettings("c1")
        navigator.openCommunitySection("c1", CommunitySection.Roles)
        navigator.openSectionFromList(Route.CommunitySettings("c1", CommunitySection.Invites))
        assertEquals(
            listOf(
                Route.Community("c1"),
                Route.Channel("c1", "general"),
                Route.CommunitySettings("c1"),
                Route.CommunitySettings("c1", CommunitySection.Invites),
            ),
            navigator.stack.value,
        )

        // The instance admin's list.
        navigator.reset(Route.Settings())
        navigator.openSettingsSection(SettingsSection.Profile)
        navigator.openInstanceAdmin()
        navigator.openInstanceAdminSection(InstanceAdminSection.Dashboard)
        navigator.openSectionFromList(Route.InstanceAdmin(InstanceAdminSection.Users))
        assertEquals(
            listOf(
                Route.Settings(),
                Route.Settings(SettingsSection.Profile),
                Route.InstanceAdmin(),
                Route.InstanceAdmin(InstanceAdminSection.Users),
            ),
            navigator.stack.value,
        )
    }

    @Test
    fun twoPaneBackFromAThreadOrSearchOverItsRootPopsToTheRoot() {
        for (range in listOf(WidthRange.Compact, WidthRange.Wide)) {
            val community = Navigator(Route.Community("c1"))
            community.push(Route.Thread("p1", communityId = "c1", channelId = "general"))
            assertTrue(community.canBack(range))
            assertTrue(community.back(range))
            assertEquals(listOf<Route>(Route.Community("c1")), community.stack.value)

            val search = Navigator(Route.Community("c1"))
            search.push(Route.Search("c1", "general"))
            assertTrue(search.back(range))
            assertEquals(listOf<Route>(Route.Community("c1")), search.stack.value)

            val inbox = Navigator(Route.Inbox)
            inbox.push(Route.Search(dmId = "dm1"))
            assertTrue(inbox.back(range))
            assertEquals(listOf<Route>(Route.Inbox), inbox.stack.value)
        }
    }

    @Test
    fun replaceAndPushIfChangeTheWholeStackAtomically() {
        val navigator = Navigator(Route.Inbox)
        navigator.replace(Route.Community("c1"), Route.Channel("c1", "general"))
        assertEquals(
            listOf(Route.Community("c1"), Route.Channel("c1", "general")),
            navigator.stack.value,
        )
        val expected = navigator.stack.value
        assertFalse("a different stack is not pushed over", navigator.pushIf(listOf(Route.Community("c1")), Route.Channel("c1", "design")))
        assertEquals(expected, navigator.stack.value)
        assertTrue(navigator.pushIf(expected, Route.Thread("p1", "c1", "general")))
        assertEquals(expected + Route.Thread("p1", "c1", "general"), navigator.stack.value)
    }

    @Test
    fun twoPaneBackNeverPopsTheBottomRootAndLeavesTheAppThere() {
        for (range in listOf(WidthRange.Compact, WidthRange.Wide)) {
            val lounge = Navigator(Route.Community("c1"))
            lounge.push(Route.Channel("c1", "general"))
            assertFalse("Back leaves the app at [Community, Channel]", lounge.canBack(range))
            assertFalse(lounge.back(range))
            assertEquals(listOf(Route.Community("c1"), Route.Channel("c1", "general")), lounge.stack.value)

            val inbox = Navigator(Route.Inbox)
            inbox.openFriends()
            assertFalse("Back leaves the app at [Inbox, Friends]", inbox.canBack(range))
            assertFalse(inbox.back(range))
            assertEquals(listOf(Route.Inbox, Route.Friends), inbox.stack.value)

            val root = Navigator(Route.Community("c1"))
            assertFalse(root.canBack(range))
            assertFalse(root.back(range))
            assertEquals(listOf<Route>(Route.Community("c1")), root.stack.value)
        }
        // Phone keeps today's pop.
        val phone = Navigator(Route.Community("c1"))
        phone.push(Route.Channel("c1", "general"))
        assertTrue(phone.canBack(WidthRange.Phone))
        assertTrue(phone.back(WidthRange.Phone))
        assertEquals(Route.Community("c1"), phone.top)
        assertFalse(phone.canBack(WidthRange.Phone))
        assertFalse(phone.back(WidthRange.Phone))
    }

    @Test
    fun twoPaneBackPopsDeeperPagesOneStepAndClosesSettingsInOneBack() {
        val inbox = Navigator(Route.Inbox)
        inbox.openFriends()
        inbox.openDm("dm-a")
        assertTrue(inbox.canBack(WidthRange.Compact))
        assertTrue(inbox.back(WidthRange.Compact))
        assertEquals(listOf(Route.Inbox, Route.Friends), inbox.stack.value)
        assertFalse(inbox.canBack(WidthRange.Compact))
        assertFalse(inbox.back(WidthRange.Compact))

        val chat = Navigator(Route.Community("c1"))
        chat.push(Route.Channel("c1", "general"))
        chat.push(Route.Channel("c1", "design"))
        chat.push(Route.Thread("p1", communityId = "c1", channelId = "design"))
        assertTrue(chat.back(WidthRange.Wide))
        assertEquals(Route.Channel("c1", "design"), chat.top)
        assertTrue(chat.back(WidthRange.Wide))
        assertEquals(Route.Channel("c1", "general"), chat.top)
        // At [Community, Channel], Back leaves the app.
        assertFalse(chat.back(WidthRange.Wide))
        assertEquals(listOf(Route.Community("c1"), Route.Channel("c1", "general")), chat.stack.value)

        // Settings over a chat: one Back closes the section and its list together.
        chat.openSettings()
        chat.openSettingsSection(SettingsSection.Profile)
        assertTrue(chat.canBack(WidthRange.Compact))
        assertTrue(chat.back(WidthRange.Compact))
        assertEquals(listOf(Route.Community("c1"), Route.Channel("c1", "general")), chat.stack.value)

        // A settings list root over a chat pops itself.
        chat.openSettings()
        assertTrue(chat.canBack(WidthRange.Compact))
        assertTrue(chat.back(WidthRange.Compact))
        assertEquals(listOf(Route.Community("c1"), Route.Channel("c1", "general")), chat.stack.value)

        // On a phone the same stack takes two Backs.
        val phone = Navigator(Route.Community("c1"))
        phone.push(Route.Channel("c1", "general"))
        phone.openSettings()
        phone.openSettingsSection(SettingsSection.Profile)
        assertTrue(phone.back(WidthRange.Phone))
        assertEquals(Route.Settings(), phone.top)
        assertTrue(phone.back(WidthRange.Phone))
        assertEquals(Route.Channel("c1", "general"), phone.top)

        // A role editor returns to the Roles section; the section then closes settings in one Back.
        val settings = Navigator(Route.Community("c1"))
        settings.push(Route.Channel("c1", "general"))
        settings.openCommunitySettings("c1")
        settings.openCommunitySection("c1", CommunitySection.Roles)
        settings.openRoleSettings("c1", "mods")
        assertTrue(settings.back(WidthRange.Wide))
        assertEquals(Route.CommunitySettings("c1", CommunitySection.Roles), settings.top)
        assertTrue(settings.back(WidthRange.Wide))
        assertEquals(listOf(Route.Community("c1"), Route.Channel("c1", "general")), settings.stack.value)

        // Instance admin: a user page returns to the Users section, the section closes the admin
        // back to Settings, and the settings section closes back to the chat.
        val admin = Navigator(Route.Community("c1"))
        admin.push(Route.Channel("c1", "general"))
        admin.openSettings()
        admin.openSettingsSection(SettingsSection.Profile)
        admin.openInstanceAdmin()
        admin.openInstanceAdminSection(InstanceAdminSection.Users)
        admin.openInstanceAdminUser("u1")
        assertTrue(admin.back(WidthRange.Wide))
        assertEquals(Route.InstanceAdmin(InstanceAdminSection.Users), admin.top)
        assertTrue(admin.back(WidthRange.Wide))
        assertEquals(Route.Settings(SettingsSection.Profile), admin.top)
        assertTrue(admin.back(WidthRange.Wide))
        assertEquals(listOf(Route.Community("c1"), Route.Channel("c1", "general")), admin.stack.value)
    }

    @Test
    fun twoPaneBackFromAListRootOverAnotherPlacePopsOnlyThatRoot() {
        // A community with no text channel stays a bare root; settings over it, opened or still
        // waiting for their rights, close back to it instead of leaving the app.
        val empty = Navigator(Route.Community("c1"))
        empty.openCommunitySettings("c1")
        assertTrue(empty.canBack(WidthRange.Compact))
        assertTrue(empty.back(WidthRange.Compact))
        assertEquals(listOf<Route>(Route.Community("c1")), empty.stack.value)
        empty.openSettings()
        empty.openSettingsSection(SettingsSection.Profile)
        assertTrue(empty.back(WidthRange.Compact))
        assertEquals(listOf<Route>(Route.Community("c1")), empty.stack.value)

        // The admin's list over a bare Settings list (a phone unfolded there) returns to Settings.
        val admin = Navigator(Route.Community("c1"))
        admin.openSettings()
        admin.openInstanceAdmin()
        assertTrue(admin.back(WidthRange.Wide))
        assertEquals(listOf(Route.Community("c1"), Route.Settings()), admin.stack.value)
    }

    @Test
    fun aListTapAddsItsListWhenTheDetailWasOpenedWithoutOne() {
        val thread = Route.Thread("p1", communityId = "c1", channelId = "general")
        val navigator = Navigator(Route.Inbox)
        navigator.push(thread)
        navigator.openChannelFromList("c1", "general")
        navigator.openChannelFromList("c1", "design")
        assertEquals(
            listOf(Route.Inbox, thread, Route.Community("c1"), Route.Channel("c1", "design")),
            navigator.stack.value,
        )
        assertTrue(navigator.back(WidthRange.Compact))
        assertEquals(listOf(Route.Inbox, thread), navigator.stack.value)

        navigator.reset(Route.Inbox)
        navigator.push(Route.PushSetup)
        navigator.openSectionFromList(Route.Settings(SettingsSection.Profile))
        navigator.openSectionFromList(Route.Settings(SettingsSection.Sessions))
        assertEquals(
            listOf(Route.Inbox, Route.PushSetup, Route.Settings(), Route.Settings(SettingsSection.Sessions)),
            navigator.stack.value,
        )
    }
}
