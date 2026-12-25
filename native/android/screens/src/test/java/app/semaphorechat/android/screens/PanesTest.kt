// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.layout.WidthRange
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PanesTest {
    @Test
    fun frameOfHandlesEveryRouteKind() {
        val thread = Route.Thread("p1", communityId = "c1", channelId = "general")
        val dmThread = Route.Thread("p2", dmId = "dm1")
        val channelSearch = Route.Search("c1", "general")
        val dmSearch = Route.Search(dmId = "dm1")
        val cases: List<Pair<Route, Frame>> = listOf(
            Route.Start to Frame.Single(Route.Start),
            Route.Connect to Frame.Single(Route.Connect),
            Route.SignIn to Frame.Single(Route.SignIn),
            Route.Register to Frame.Single(Route.Register),
            Route.ForgotPassword to Frame.Single(Route.ForgotPassword),
            Route.ResetPassword to Frame.Single(Route.ResetPassword),
            Route.Community("c1") to Frame.Lounge(Route.Community("c1"), null),
            Route.Community(null) to Frame.Lounge(Route.Community(null), null),
            Route.Channel("c1", "general") to Frame.Lounge(Route.Community("c1"), Route.Channel("c1", "general")),
            Route.Voice("c1", "lounge") to Frame.Lounge(Route.Community("c1"), Route.Voice("c1", "lounge")),
            Route.Inbox to Frame.Lounge(Route.Inbox, null),
            Route.Friends to Frame.Lounge(Route.Inbox, Route.Friends),
            Route.Dm("dm1") to Frame.Lounge(Route.Inbox, Route.Dm("dm1")),
            thread to Frame.Lounge(Route.Community("c1"), thread),
            dmThread to Frame.Lounge(Route.Inbox, dmThread),
            channelSearch to Frame.Lounge(Route.Community("c1"), channelSearch),
            dmSearch to Frame.Lounge(Route.Inbox, dmSearch),
            Route.DmCall("g1") to Frame.Lounge(Route.Inbox, Route.DmCall("g1")),
            Route.Settings() to Frame.SettingsPages(Route.Settings(), null),
            Route.Settings(SettingsSection.Sessions) to Frame.SettingsPages(Route.Settings(), Route.Settings(SettingsSection.Sessions)),
            Route.Licences to Frame.SettingsPages(Route.Settings(), Route.Licences),
            Route.PushSetup to Frame.SettingsPages(Route.Settings(), Route.PushSetup),
            Route.PushTroubleshoot to Frame.SettingsPages(Route.Settings(), Route.PushTroubleshoot),
            Route.CommunitySettings("c1") to Frame.SettingsPages(Route.CommunitySettings("c1"), null),
            Route.CommunitySettings("c1", CommunitySection.Roles) to
                Frame.SettingsPages(Route.CommunitySettings("c1"), Route.CommunitySettings("c1", CommunitySection.Roles)),
            Route.ChannelSettings("c1", "ch1") to
                Frame.SettingsPages(Route.CommunitySettings("c1"), Route.ChannelSettings("c1", "ch1")),
            Route.MentionGroupSettings("c1", "g1") to
                Frame.SettingsPages(Route.CommunitySettings("c1"), Route.MentionGroupSettings("c1", "g1")),
            Route.RoleSettings("c1", "r1") to
                Frame.SettingsPages(Route.CommunitySettings("c1"), Route.RoleSettings("c1", "r1")),
            Route.RoleMembers("c1", "r1") to
                Frame.SettingsPages(Route.CommunitySettings("c1"), Route.RoleMembers("c1", "r1")),
            Route.MemberRoles("c1", "u1") to
                Frame.SettingsPages(Route.CommunitySettings("c1"), Route.MemberRoles("c1", "u1")),
            Route.InstanceAdmin() to Frame.SettingsPages(Route.InstanceAdmin(), null),
            Route.InstanceAdmin(InstanceAdminSection.Dashboard) to
                Frame.SettingsPages(Route.InstanceAdmin(), Route.InstanceAdmin(InstanceAdminSection.Dashboard)),
            Route.InstanceAdmin(InstanceAdminSection.Users, userId = "u1") to
                Frame.SettingsPages(Route.InstanceAdmin(), Route.InstanceAdmin(InstanceAdminSection.Users, userId = "u1")),
            Route.InstanceAdmin(InstanceAdminSection.Communities, communityId = "c1") to
                Frame.SettingsPages(Route.InstanceAdmin(), Route.InstanceAdmin(InstanceAdminSection.Communities, communityId = "c1")),
            Route.InstanceAdmin(InstanceAdminSection.Roles, roleId = "r1") to
                Frame.SettingsPages(Route.InstanceAdmin(), Route.InstanceAdmin(InstanceAdminSection.Roles, roleId = "r1")),
            Route.InstanceAdmin(InstanceAdminSection.Roles, newRole = true) to
                Frame.SettingsPages(Route.InstanceAdmin(), Route.InstanceAdmin(InstanceAdminSection.Roles, newRole = true)),
        )
        for ((route, frame) in cases) {
            assertEquals("frame of $route", frame, frameOf(listOf(route)))
        }
    }

    @Test
    fun aThreadOrSearchWithNoPlaceTakesTheNearestPlaceUnderItElseTheInbox() {
        val thread = Route.Thread("p1")
        assertEquals(
            Frame.Lounge(Route.Community("c1"), thread),
            frameOf(listOf(Route.Community("c1"), Route.Channel("c1", "general"), thread)),
        )
        assertEquals(
            Frame.Lounge(Route.Inbox, thread),
            frameOf(listOf(Route.Community("c1"), Route.Inbox, Route.Dm("dm1"), thread)),
        )
        assertEquals(
            Frame.Lounge(Route.Community("c1"), thread),
            frameOf(listOf(Route.Community("c1"), Route.Settings(), thread)),
        )
        assertEquals(Frame.Lounge(Route.Inbox, thread), frameOf(listOf(thread)))
        val search = Route.Search()
        assertEquals(
            Frame.Lounge(Route.Inbox, search),
            frameOf(listOf(Route.Start, Route.CommunitySettings("c1"), search)),
        )
        // A DM named on the route itself wins over the community under it.
        val dmThread = Route.Thread("p2", dmId = "dm1")
        assertEquals(
            Frame.Lounge(Route.Inbox, dmThread),
            frameOf(listOf(Route.Community("c1"), dmThread)),
        )
    }

    @Test
    fun thePhoneShowsTheListWithoutADetailAndTheCentreWithOne() {
        assertEquals(PhonePane.Left, phonePaneOf(Frame.Lounge(Route.Community("c1"), null)))
        assertEquals(PhonePane.Centre, phonePaneOf(Frame.Lounge(Route.Community("c1"), Route.Channel("c1", "general"))))
        assertEquals(PhonePane.Left, phonePaneOf(Frame.SettingsPages(Route.Settings(), null)))
        assertEquals(
            PhonePane.Centre,
            phonePaneOf(Frame.SettingsPages(Route.Settings(), Route.Settings(SettingsSection.Profile))),
        )
        assertEquals(PhonePane.Centre, phonePaneOf(Frame.Single(Route.Start)))
    }

    @Test
    fun sectionOfNamesTheNavRowEachSettingsPageBelongsTo() {
        assertEquals(NavSection.Settings(SettingsSection.Profile), sectionOf(Route.Settings(SettingsSection.Profile)))
        assertNull(sectionOf(Route.Settings()))
        assertEquals(NavSection.Settings(SettingsSection.About), sectionOf(Route.Licences))
        assertEquals(NavSection.Settings(SettingsSection.Notifications), sectionOf(Route.PushSetup))
        assertEquals(NavSection.Settings(SettingsSection.Notifications), sectionOf(Route.PushTroubleshoot))

        assertEquals(
            NavSection.Community(CommunitySection.Invites),
            sectionOf(Route.CommunitySettings("c1", CommunitySection.Invites)),
        )
        assertNull(sectionOf(Route.CommunitySettings("c1")))
        assertEquals(
            NavSection.Community(CommunitySection.Channels),
            sectionOf(Route.ChannelSettings("c1", "ch1", ChannelPage.Edit)),
        )
        assertEquals(
            NavSection.Community(CommunitySection.Channels),
            sectionOf(Route.ChannelSettings("c1", "ch1", ChannelPage.Webhooks)),
        )
        assertEquals(
            NavSection.Community(CommunitySection.Channels),
            sectionOf(Route.ChannelSettings("c1", "ch1", ChannelPage.Permissions)),
        )
        assertEquals(
            NavSection.Community(CommunitySection.PrivateChannels),
            sectionOf(Route.ChannelSettings("c1", "ch1", ChannelPage.Members)),
        )
        assertEquals(
            NavSection.Community(CommunitySection.MentionGroups),
            sectionOf(Route.MentionGroupSettings("c1", "g1")),
        )
        assertEquals(NavSection.Community(CommunitySection.Roles), sectionOf(Route.RoleSettings("c1", "r1")))
        assertEquals(NavSection.Community(CommunitySection.Roles), sectionOf(Route.RoleMembers("c1", "r1")))
        assertEquals(NavSection.Community(CommunitySection.Members), sectionOf(Route.MemberRoles("c1", "u1")))

        assertEquals(
            NavSection.InstanceAdmin(InstanceAdminSection.Users),
            sectionOf(Route.InstanceAdmin(InstanceAdminSection.Users)),
        )
        assertNull(sectionOf(Route.InstanceAdmin()))
        assertEquals(
            NavSection.InstanceAdmin(InstanceAdminSection.Users),
            sectionOf(Route.InstanceAdmin(userId = "u1")),
        )
        assertEquals(
            NavSection.InstanceAdmin(InstanceAdminSection.Communities),
            sectionOf(Route.InstanceAdmin(communityId = "c1")),
        )
        assertEquals(
            NavSection.InstanceAdmin(InstanceAdminSection.Roles),
            sectionOf(Route.InstanceAdmin(roleId = "r1")),
        )
        assertEquals(
            NavSection.InstanceAdmin(InstanceAdminSection.Roles),
            sectionOf(Route.InstanceAdmin(newRole = true)),
        )

        assertNull(sectionOf(Route.Community("c1")))
        assertNull(sectionOf(Route.Inbox))
        assertNull(sectionOf(Route.Start))
    }

    private val channels = CommunityChannels(
        text = listOf(TextChannelItem("general", "general"), TextChannelItem("design", "design")),
        voice = listOf(VoiceRoomItem("lounge", "Lounge")),
    )

    private val defaults = SettleDefaults(
        channels = mapOf("c1" to Load.Ready(channels)),
        lastViewed = mapOf("c1" to "design"),
        communityRights = mapOf("c1" to CommunityRights(createInvite = true)),
        instanceRights = InstanceRights(dashboard = true, usersRead = true),
    )

    @Test
    fun settleNeverFiresAtPhone() {
        val roots = listOf(
            Route.Community("c1"),
            Route.Inbox,
            Route.Settings(),
            Route.CommunitySettings("c1"),
            Route.InstanceAdmin(),
        )
        for (root in roots) assertNull("$root at Phone", settle(listOf(root), WidthRange.Phone, defaults))
    }

    @Test
    fun settleOpensEachListsDefaultDetailAtTwoPane() {
        for (range in listOf(WidthRange.Compact, WidthRange.Wide)) {
            assertEquals(Route.Channel("c1", "design"), settle(listOf(Route.Community("c1")), range, defaults))
            assertEquals(Route.Friends, settle(listOf(Route.Inbox), range, defaults))
            assertEquals(Route.Settings(SettingsSection.Profile), settle(listOf(Route.Settings()), range, defaults))
            assertEquals(
                Route.CommunitySettings("c1", CommunitySection.Invites),
                settle(listOf(Route.CommunitySettings("c1")), range, defaults),
            )
            assertEquals(
                Route.InstanceAdmin(InstanceAdminSection.Dashboard),
                settle(listOf(Route.InstanceAdmin()), range, defaults),
            )
            // A detail or page already over the list settles nothing.
            assertNull(settle(listOf(Route.Community("c1"), Route.Channel("c1", "general")), range, defaults))
            assertNull(settle(listOf(Route.Inbox, Route.Friends), range, defaults))
            assertNull(settle(listOf(Route.Settings(SettingsSection.Profile)), range, defaults))
            assertNull(settle(listOf(Route.CommunitySettings("c1", CommunitySection.Invites)), range, defaults))
            assertNull(settle(listOf(Route.InstanceAdmin(InstanceAdminSection.Dashboard)), range, defaults))
            assertNull(settle(listOf(Route.Start), range, defaults))
        }
    }

    @Test
    fun settlePicksTheLastViewedChannelOnlyWhenItIsStillATextChannel() {
        val ready = defaults
        assertEquals(Route.Channel("c1", "design"), settle(listOf(Route.Community("c1")), WidthRange.Compact, ready))
        assertEquals(
            Route.Channel("c1", "general"),
            settle(listOf(Route.Community("c1")), WidthRange.Compact, ready.copy(lastViewed = emptyMap())),
        )
        assertEquals(
            Route.Channel("c1", "general"),
            settle(listOf(Route.Community("c1")), WidthRange.Compact, ready.copy(lastViewed = mapOf("c1" to "gone"))),
        )
        assertEquals(
            Route.Channel("c1", "general"),
            settle(listOf(Route.Community("c1")), WidthRange.Compact, ready.copy(lastViewed = mapOf("c1" to "lounge"))),
        )
    }

    @Test
    fun settleWaitsForReadyTextChannelsAndNeedsAnId() {
        assertNull(
            settle(
                listOf(Route.Community("c1")),
                WidthRange.Wide,
                defaults.copy(channels = mapOf("c1" to Load.Loading)),
            ),
        )
        assertNull(
            settle(
                listOf(Route.Community("c1")),
                WidthRange.Wide,
                defaults.copy(channels = mapOf("c1" to Load.Failed("offline"))),
            ),
        )
        assertNull(settle(listOf(Route.Community("c1")), WidthRange.Wide, defaults.copy(channels = emptyMap())))
        assertNull(
            settle(
                listOf(Route.Community("c1")),
                WidthRange.Wide,
                defaults.copy(channels = mapOf("c1" to Load.Ready(CommunityChannels(emptyList(), channels.voice)))),
            ),
        )
        assertNull(settle(listOf(Route.Community(null)), WidthRange.Wide, defaults))
    }

    @Test
    fun theCentrePaneIsNamedByWhatItShows() {
        assertEquals(LoungePaneText.CENTRE, loungeCentreLabel(Route.Channel("c1", "general")))
        assertEquals(LoungePaneText.CENTRE, loungeCentreLabel(Route.Dm("dm1")))
        assertEquals(LoungePaneText.CENTRE, loungeCentreLabel(null))
        assertEquals(LoungePaneText.THREAD, loungeCentreLabel(Route.Thread("p1", communityId = "c1", channelId = "general")))
        assertEquals(LoungePaneText.FRIENDS, loungeCentreLabel(Route.Friends))
        assertEquals(LoungePaneText.SEARCH, loungeCentreLabel(Route.Search("c1", "general")))
        assertEquals(LoungePaneText.CALL, loungeCentreLabel(Route.Voice("c1", "lounge")))
        assertEquals(LoungePaneText.CALL, loungeCentreLabel(Route.DmCall("g1")))
    }

    @Test
    fun theNewMessagePickerBelongsToTheInboxListWhateverDetailIsBesideIt() {
        assertTrue(isInboxPlace(Frame.Lounge(Route.Inbox, null)))
        assertTrue(isInboxPlace(Frame.Lounge(Route.Inbox, Route.Friends)))
        assertTrue(isInboxPlace(Frame.Lounge(Route.Inbox, Route.Dm("dm1"))))
        assertTrue(isInboxPlace(Frame.Lounge(Route.Inbox, Route.Search(dmId = "dm1"))))
        assertFalse(isInboxPlace(Frame.Lounge(Route.Community("c1"), Route.Channel("c1", "general"))))
        assertFalse(isInboxPlace(Frame.SettingsPages(Route.Settings(), null)))
    }

    @Test
    fun membersAndChannelMenuUseTheFramesCommunityAtTwoPane() {
        val community = Route.Community("c1")
        val channel = Route.Channel("c1", "general")
        val thread = Route.Thread("p1", communityId = "c1", channelId = "general")
        val voice = Route.Voice("c1", "lounge")
        val search = Route.Search("c1", "general")
        for (range in listOf(WidthRange.Compact, WidthRange.Wide)) {
            for (top in listOf(community, channel, thread, voice, search)) {
                val stack = if (top == community) listOf(community) else listOf(community, top)
                assertEquals("c1", membersCommunityOf(frameOf(stack), top, range))
            }
            assertNull(membersCommunityOf(frameOf(listOf(Route.Inbox, Route.Friends)), Route.Friends, range))
            assertNull(membersCommunityOf(frameOf(listOf(Route.Inbox, Route.Dm("dm1"))), Route.Dm("dm1"), range))
        }
        // A phone keeps the top route's community only.
        assertEquals("c1", membersCommunityOf(frameOf(listOf(community, channel)), channel, WidthRange.Phone))
        assertEquals("c1", membersCommunityOf(frameOf(listOf(community)), community, WidthRange.Phone))
        assertNull(membersCommunityOf(frameOf(listOf(community, thread)), thread, WidthRange.Phone))
        assertNull(membersCommunityOf(frameOf(listOf(community, voice)), voice, WidthRange.Phone))
        assertNull(membersCommunityOf(frameOf(listOf(community, search)), search, WidthRange.Phone))
    }

    @Test
    fun aPageOverFriendsIsFirstLevelOnlyWhenItIsADm() {
        val community = Route.Community("c1")
        val channel = Route.Channel("c1", "general")
        val friends = listOf(Route.Inbox, Route.Friends)
        assertTrue(isFirstLevelPage(listOf(community, channel), frameOf(listOf(community, channel)) as Frame.Lounge))
        assertTrue(isFirstLevelPage(friends, frameOf(friends) as Frame.Lounge))
        val threadStack = listOf(community, channel, Route.Thread("p1", "c1", "general"))
        assertFalse(isFirstLevelPage(threadStack, frameOf(threadStack) as Frame.Lounge))
        assertTrue(
            isFirstLevelPage(
                listOf(Route.Inbox, Route.Friends, Route.Dm("dm1")),
                frameOf(listOf(Route.Inbox, Route.Friends, Route.Dm("dm1"))) as Frame.Lounge,
            ),
        )
        // A channel opened from an inbox mention over Friends keeps its Back arrow.
        val overFriends = listOf(Route.Inbox, Route.Friends, Route.Channel("c1", "general"))
        assertFalse(isFirstLevelPage(overFriends, frameOf(overFriends) as Frame.Lounge))
        val overInbox = listOf(Route.Inbox, Route.Channel("c1", "general"))
        assertFalse(isFirstLevelPage(overInbox, frameOf(overInbox) as Frame.Lounge))
    }

    @Test
    fun settleOpensTheFirstSettingsSectionTheUserMayOpen() {
        assertNull(
            settle(
                listOf(Route.CommunitySettings("c1")),
                WidthRange.Wide,
                defaults.copy(communityRights = emptyMap()),
            ),
        )
        assertNull(
            settle(
                listOf(Route.CommunitySettings("c1")),
                WidthRange.Wide,
                defaults.copy(communityRights = mapOf("c1" to CommunityRights())),
            ),
        )
        assertEquals(
            Route.CommunitySettings("c1", CommunitySection.Roles),
            settle(
                listOf(Route.CommunitySettings("c1")),
                WidthRange.Wide,
                defaults.copy(communityRights = mapOf("c1" to CommunityRights(deleteRole = true))),
            ),
        )
        assertNull(settle(listOf(Route.InstanceAdmin()), WidthRange.Wide, defaults.copy(instanceRights = null)))
        assertNull(
            settle(
                listOf(Route.InstanceAdmin()),
                WidthRange.Wide,
                defaults.copy(instanceRights = InstanceRights()),
            ),
        )
        assertEquals(
            Route.InstanceAdmin(InstanceAdminSection.Users),
            settle(
                listOf(Route.InstanceAdmin()),
                WidthRange.Wide,
                defaults.copy(instanceRights = InstanceRights(usersRead = true)),
            ),
        )
    }

    @Test
    fun aSettingsPageIsFirstLevelOnlyWhenItSitsDirectlyOverItsList() {
        fun first(vararg stack: Route): Boolean {
            val frame = frameOf(stack.toList()) as Frame.SettingsPages
            return isFirstLevelSection(stack.toList(), frame)
        }
        val chat = listOf(Route.Community("c1"), Route.Channel("c1", "general"))
        assertTrue(first(*chat.toTypedArray(), Route.Settings(), Route.Settings(SettingsSection.Profile)))
        assertFalse("the bare list has no page", first(*chat.toTypedArray(), Route.Settings()))
        assertFalse("licences sit over About", first(Route.Settings(), Route.Settings(SettingsSection.About), Route.Licences))
        assertTrue(first(Route.Community("c1"), Route.CommunitySettings("c1"), Route.CommunitySettings("c1", CommunitySection.Roles)))
        assertFalse(
            "a role editor is deeper",
            first(
                Route.Community("c1"),
                Route.CommunitySettings("c1"),
                Route.CommunitySettings("c1", CommunitySection.Roles),
                Route.RoleSettings("c1", "r1"),
            ),
        )
        assertTrue(first(Route.Settings(), Route.InstanceAdmin(), Route.InstanceAdmin(InstanceAdminSection.Users)))
        assertFalse(
            "a user's page is deeper",
            first(
                Route.Settings(),
                Route.InstanceAdmin(),
                Route.InstanceAdmin(InstanceAdminSection.Users),
                Route.InstanceAdmin(InstanceAdminSection.Users, userId = "u1"),
            ),
        )
    }

    private val channel = listOf(Route.Community("c1"), Route.Channel("c1", "general"))

    private fun panel(stack: List<Route>, list: Boolean = true, asked: Boolean = false, pins: String? = null) =
        sidePanelOf(WidthRange.Wide, stack, list, asked, pins)

    @Test
    fun theSidePanelIsOnlyAtWide() {
        for (range in listOf(WidthRange.Phone, WidthRange.Compact)) {
            assertNull(sidePanelOf(range, channel, listOpen = true, asked = true, pinsFor = "general"))
        }
    }

    @Test
    fun theSidePanelShowsOneThing() {
        val members = SidePanel.Members("c1", "general")
        assertEquals(members, panel(channel))
        assertNull("closed on this device", panel(channel, list = false))
        assertEquals("asked for here", members, panel(channel, list = false, asked = true))
        assertEquals(SidePanel.Pins("c1", "general"), panel(channel, pins = "general"))
        assertEquals("pins without the members", SidePanel.Pins("c1", "general"), panel(channel, list = false, pins = "general"))
        val search = Route.Search("c1", "general")
        assertEquals("a search comes first", SidePanel.Search(search), panel(channel + search, pins = "general"))
        assertEquals(SidePanel.Members("c1", null), panel(listOf(Route.Community("c1"))))
        assertEquals(SidePanel.Details("dm1"), panel(listOf(Route.Inbox, Route.Dm("dm1"))))
        assertNull(panel(listOf(Route.Inbox, Route.Dm("dm1")), list = false))
    }

    @Test
    fun aThreadACallAndFriendsHaveNoSidePanel() {
        for (top in listOf(Route.Thread("p1", "c1", "general"), Route.Voice("c1", "lounge"), Route.Friends, Route.Inbox, Route.Settings())) {
            assertNull("$top", panel(listOf<Route>(Route.Community("c1"), top), pins = "general"))
        }
    }

    @Test
    fun aSearchOverItsConversationKeepsThatConversationsPlace() {
        val search = Route.Search("c1", "general")
        assertEquals(Route.Channel("c1", "general"), anchorOf(channel + search))
        val dm = listOf(Route.Inbox, Route.Dm("dm1"))
        assertEquals(Route.Dm("dm1"), anchorOf(dm + Route.Search(dmId = "dm1")))
        // Another channel's search is a page of its own, at Wide too.
        val other = Route.Search("c1", "design")
        assertEquals(other, anchorOf(channel + other))
        assertNull(panel(channel + other))
        assertEquals(search, anchorOf(listOf(Route.Community("c1"), search)))
    }
}
