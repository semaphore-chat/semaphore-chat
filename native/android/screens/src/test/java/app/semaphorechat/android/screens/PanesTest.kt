// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.layout.WidthRange
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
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
}
