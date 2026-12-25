// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChannelPage
import app.semaphorechat.android.screens.CommunitySection
import app.semaphorechat.android.screens.InstanceAdminSection
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SettingsSection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The saved screen stack: ids only, there and back. */
class SavedPlaceTest {
    private fun back(vararg routes: Route): List<Route>? =
        SavedPlace.decode(SavedPlace("https://chat.example", "u1", routes.toList()).encode())?.routes

    @Test
    fun everyPlaceThatIsKeptComesBack() {
        val routes = arrayOf<Route>(
            Route.Community("c1"),
            Route.Channel("c1", "ch1"),
            Route.Thread("m1", "c1", "ch1"),
            Route.Inbox,
            Route.Friends,
            Route.Dm("d1"),
            Route.Thread("m2", dmId = "d1"),
            Route.Settings(),
            Route.Settings(SettingsSection.entries.last()),
            Route.Licences,
            Route.PushSetup,
            Route.PushTroubleshoot,
            Route.CommunitySettings("c1"),
            Route.CommunitySettings("c1", CommunitySection.Roles),
            Route.ChannelSettings("c1", "ch1", ChannelPage.Members),
            Route.MentionGroupSettings("c1", null),
            Route.MentionGroupSettings("c1", "g1"),
            Route.RoleSettings("c1", null),
            Route.RoleMembers("c1", "r1"),
            Route.MemberRoles("c1", "u2"),
            Route.InstanceAdmin(),
            Route.InstanceAdmin(InstanceAdminSection.Users, userId = "u2"),
            Route.InstanceAdmin(InstanceAdminSection.Roles, newRole = true),
        )
        assertEquals(routes.toList(), back(*routes))
        val saved = SavedPlace.decode(SavedPlace("https://chat.example", "u1", listOf(Route.Inbox)).encode())!!
        assertEquals("https://chat.example", saved.server)
        assertEquals("u1", saved.userId)
    }

    @Test
    fun aCallIsNotAPlaceToComeBackToAndASearchEndsTheStack() {
        val dm = arrayOf<Route>(Route.Inbox, Route.Dm("d1"))
        assertEquals(dm.toList(), back(*dm, Route.DmCall("d1")))
        assertEquals(dm.toList(), back(*dm, Route.Search(dmId = "d1")))
        // A thread opened from a search result stays: it comes back without the search under it.
        val thread = Route.Thread("m", dmId = "d1")
        assertEquals(dm.toList() + thread, back(*dm, Route.Search(dmId = "d1"), thread))
        val channel = listOf<Route>(Route.Community("c1"))
        assertEquals(channel, back(Route.Community("c1"), Route.Voice("c1", "v1")))
    }

    @Test
    fun nothingKeptOrNotOursIsNull() {
        assertNull(back(Route.SignIn))
        assertNull(SavedPlace.decode(null))
        assertNull(SavedPlace.decode(""))
        assertNull(SavedPlace.decode("garbage"))
    }
}
