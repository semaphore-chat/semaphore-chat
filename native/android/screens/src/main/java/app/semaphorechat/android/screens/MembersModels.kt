// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import java.util.Locale

/**
 * A community's members as the phone's Members sheet shows them: the native `members_island.rs`
 * and the web's `MembersIsland`, grouped the way Discord does (design/guide/layouts.md, "The
 * members island").
 */

/** The members sheet's texts, shared with the tests. */
object MembersText {
    const val TITLE = "Members"
    const val OPEN = "Members"
    const val ONLINE = "Online"
    const val OFFLINE = "Offline"
    const val EMPTY = "No members yet. People show here once they join."
    const val FAILED = "Couldn't load members"
    const val TRY_AGAIN = "Try again"
    const val LIST_TAG = "members-list"

    fun around(count: Int): String = "$count online"
    const val OFFLINE_CUT = "Some offline members aren't shown"
    fun showing(count: Int): String = "Showing the first $count"
    fun showingOnline(count: Int): String = "Showing ${String.format(Locale.US, "%,d", count)} online members"
    fun groupTitle(group: MemberGroup): String = "${group.title} — ${group.count}"
}

/** One member of the community. */
data class MemberItem(
    val id: String,
    /** The display name, or the username when it has none. */
    val name: String,
    /** Their avatar's file, once the kit Avatar can draw a picture. */
    val avatarFileId: String? = null,
    /** The highest role that shows its members separately, and its position (lower ranks higher). */
    val role: String? = null,
    val rolePosition: Int? = null,
    /** Every role they hold but the default Member one, highest first, for their profile's "Roles". */
    val roles: List<String> = emptyList(),
    val online: Boolean = false,
    /** Their status text. */
    val status: String? = null,
    /** The voice room they are in. */
    val inRoom: String? = null,
    /** When they joined the community, for their profile's "Member since". */
    val joinedAtMs: Long? = null,
    /** Online but idle: still in the Online group and count, with the away dot. */
    val idle: Boolean = false,
    /** [role]'s id: groups are by it, so two roles with one name stay two groups. */
    val roleId: String? = null,
    /** The stored colour of their highest coloured role (core's `MemberView.colour`). */
    val colour: String? = null,
    /** The stored colour of each of [roles], in their order. */
    val roleColours: List<String?> = emptyList(),
)

/** One group of the sheet: a role's name, "Online" or "Offline", and its members; [count] heads it. */
data class MemberGroup(val title: String, val members: List<MemberItem>, val count: Int = members.size)

/** The community's members as far as they've loaded. [truncated]: core lists only the first page. */
data class MembersModel(
    val members: Load<List<MemberItem>> = Load.Loading,
    val truncated: Boolean = false,
    /** How many are online in the community, when the server says (core's `online_total`). */
    val onlineTotal: Int? = null,
    /** The server sent only some of the online members. */
    val onlineTruncated: Boolean = false,
)

/**
 * Discord's groups (`group_summaries` in the native shell): one per role shown separately (by the
 * role's id, ranked by position, then id) holding its **online** members; "Online" for the other
 * online members; "Offline" for every offline member, role or not. Each group by name, ignoring
 * case, then id; empty ones are left out. [onlineTotal], for a cut online list: "Online" heads
 * with everyone online who isn't in a role's group.
 */
fun groupMembers(members: List<MemberItem>, onlineTotal: Int? = null): List<MemberGroup> {
    val roles = HashMap<String, MutableList<MemberItem>>()
    val online = mutableListOf<MemberItem>()
    val offline = mutableListOf<MemberItem>()
    for (member in members) {
        val role = member.role
        when {
            !member.online -> offline += member
            role != null && member.rolePosition != null -> roles.getOrPut(member.roleId ?: role) { mutableListOf() } += member
            else -> online += member
        }
    }
    val byName = compareBy<MemberItem>({ it.name.lowercase() }, { it.id })
    val inRoles = roles.values.sumOf { it.size }
    val around = online.sortedWith(byName)
    return (
        roles.entries
            .sortedWith(compareBy<Map.Entry<String, List<MemberItem>>>({ it.value.first().rolePosition }, { it.key }))
            .map { (_, list) -> MemberGroup(list.first().role.orEmpty(), list.sortedWith(byName)) } +
            MemberGroup(MembersText.ONLINE, around, maxOf(around.size, (onlineTotal ?: 0) - inRoles)) +
            MemberGroup(MembersText.OFFLINE, offline.sortedWith(byName))
        ).filter { it.members.isNotEmpty() }
}

/** The line that says the sheet's list is cut, or null when it holds everyone. */
fun cutLine(model: MembersModel): String? {
    val members = (model.members as? Load.Ready)?.value ?: return null
    return when {
        model.onlineTruncated -> MembersText.showingOnline(members.count { it.online })
        !model.truncated -> null
        // Core's online list holds everyone online, so only offline people are missing.
        model.onlineTotal != null -> MembersText.OFFLINE_CUT
        else -> MembersText.showing(members.size)
    }
}

/** The line under a member's name: their status text, else the voice room they are in. */
fun memberLine(member: MemberItem): String? =
    member.status?.takeIf { it.isNotBlank() } ?: member.inRoom?.let { "In $it" }

/** A row's accessible state after its name: "Admin, online", or "offline". */
fun memberStateLabel(member: MemberItem): String {
    val state = when {
        !member.online -> "offline"
        member.idle -> "idle"
        else -> "online"
    }
    return member.role?.let { "$it, $state" } ?: state
}

/**
 * The community's "N online": the server's total when it cut the online list, else those in the
 * list; null while loading or failed, and for a cut list from a server that gives no total.
 */
fun onlineCount(model: MembersModel): Int? {
    val members = (model.members as? Load.Ready)?.value ?: return null
    return when {
        model.onlineTruncated -> model.onlineTotal
        model.truncated && model.onlineTotal == null -> null
        else -> members.count { it.online }
    }
}
