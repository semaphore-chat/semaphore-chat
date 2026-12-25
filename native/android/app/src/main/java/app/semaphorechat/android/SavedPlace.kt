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

/**
 * Where the app was, kept in the activity's saved state so a process Android killed comes back to
 * it: the screen stack as ids only, and whose it was.
 */
internal data class SavedPlace(val server: String, val userId: String, val routes: List<Route>) {
    /** The kept part of [routes] as a string, or "" when none of them is kept. */
    fun encode(): String {
        val kept = mutableListOf<String>()
        for ((index, route) in routes.withIndex()) {
            // A call ends with its process: what was under its screen is the place.
            if (route is Route.Voice || route is Route.DmCall) continue
            // A search with a thread opened from it above: the thread stays, without the search.
            if (route is Route.Search && routes.getOrNull(index + 1) is Route.Thread) continue
            // Anything else not kept (a search, a signed-out screen) ends the place there.
            kept += fieldsOf(route)?.joinToString(FIELD) { it.orEmpty() } ?: break
        }
        if (kept.isEmpty()) return ""
        return (listOf("$server$FIELD$userId") + kept).joinToString(ROUTE)
    }

    companion object {
        private const val FIELD = "\u001f"
        private const val ROUTE = "\u001e"

        fun decode(saved: String?): SavedPlace? {
            val parts = saved?.split(ROUTE)?.takeIf { it.size > 1 } ?: return null
            val (server, userId) = parts.first().split(FIELD).takeIf { it.size == 2 } ?: return null
            // A route that can't be read (another version's) ends the place there.
            val routes = parts.drop(1).map { routeOf(it.split(FIELD)) }.takeWhile { it != null }.filterNotNull()
            return SavedPlace(server, userId, routes).takeIf { routes.isNotEmpty() }
        }

        private fun fieldsOf(route: Route): List<String?>? = when (route) {
            is Route.Community -> listOf("community", route.id)
            is Route.Channel -> listOf("channel", route.communityId, route.channelId)
            Route.Inbox -> listOf("inbox")
            Route.Friends -> listOf("friends")
            is Route.Dm -> listOf("dm", route.id)
            is Route.Thread -> listOf("thread", route.parentMessageId, route.communityId, route.channelId, route.dmId)
            is Route.Settings -> listOf("settings", route.section?.name)
            Route.Licences -> listOf("licences")
            Route.PushSetup -> listOf("pushSetup")
            Route.PushTroubleshoot -> listOf("pushTroubleshoot")
            is Route.CommunitySettings -> listOf("communitySettings", route.communityId, route.section?.name)
            is Route.ChannelSettings -> listOf("channelSettings", route.communityId, route.channelId, route.page.name)
            is Route.MentionGroupSettings -> listOf("mentionGroup", route.communityId, route.groupId)
            is Route.RoleSettings -> listOf("role", route.communityId, route.roleId)
            is Route.RoleMembers -> listOf("roleMembers", route.communityId, route.roleId)
            is Route.MemberRoles -> listOf("memberRoles", route.communityId, route.userId)
            is Route.InstanceAdmin -> listOf(
                "instanceAdmin", route.section?.name, route.userId, route.communityId, route.roleId,
                if (route.newRole) "new" else null,
            )
            else -> null
        }

        private fun routeOf(fields: List<String>): Route? = runCatching {
            fun at(i: Int) = fields[i].ifEmpty { null }
            fun id(i: Int) = fields[i].also { require(it.isNotEmpty()) }
            when (fields[0]) {
                "community" -> Route.Community(at(1))
                "channel" -> Route.Channel(id(1), id(2))
                "inbox" -> Route.Inbox
                "friends" -> Route.Friends
                "dm" -> Route.Dm(id(1))
                "thread" -> Route.Thread(id(1), at(2), at(3), at(4))
                "settings" -> Route.Settings(at(1)?.let(SettingsSection::valueOf))
                "licences" -> Route.Licences
                "pushSetup" -> Route.PushSetup
                "pushTroubleshoot" -> Route.PushTroubleshoot
                "communitySettings" -> Route.CommunitySettings(id(1), at(2)?.let(CommunitySection::valueOf))
                "channelSettings" -> Route.ChannelSettings(id(1), id(2), ChannelPage.valueOf(id(3)))
                "mentionGroup" -> Route.MentionGroupSettings(id(1), at(2))
                "role" -> Route.RoleSettings(id(1), at(2))
                "roleMembers" -> Route.RoleMembers(id(1), id(2))
                "memberRoles" -> Route.MemberRoles(id(1), id(2))
                "instanceAdmin" -> Route.InstanceAdmin(at(1)?.let(InstanceAdminSection::valueOf), at(2), at(3), at(4), at(5) != null)
                else -> null
            }
        }.getOrNull()
    }
}
