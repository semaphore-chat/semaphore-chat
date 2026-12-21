// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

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
    fun showing(count: Int): String = "Showing the first $count"
    fun groupTitle(group: MemberGroup): String = "${group.title} — ${group.members.size}"
}

/** One member of the community. */
data class MemberItem(
    val id: String,
    /** The display name, or the username when it has none. */
    val name: String,
    /** Their avatar's file, once the kit Avatar can draw a picture. */
    val avatarFileId: String? = null,
    /** Their highest role other than the defaults, and its position (lower ranks higher). */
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
)

/** One group of the sheet: a role's name, "Online" or "Offline", and its members. */
data class MemberGroup(val title: String, val members: List<MemberItem>)

/** The community's members as far as they've loaded. [truncated]: core lists only the first page. */
data class MembersModel(val members: Load<List<MemberItem>> = Load.Loading, val truncated: Boolean = false)

/**
 * Discord's groups (`group_summaries` in the native shell): one per role (named as the role is,
 * by position, lower first, then by name) holding its **online** members; "Online" for the
 * online members without a role; "Offline" for every offline member, role or not. Each group by
 * name, ignoring case; empty ones are left out.
 */
fun groupMembers(members: List<MemberItem>): List<MemberGroup> {
    val roles = sortedMapOf<Pair<Int, String>, MutableList<MemberItem>>(compareBy({ it.first }, { it.second }))
    val online = mutableListOf<MemberItem>()
    val offline = mutableListOf<MemberItem>()
    for (member in members) {
        val role = member.role
        val position = member.rolePosition
        when {
            !member.online -> offline += member
            role != null && position != null -> roles.getOrPut(position to role) { mutableListOf() } += member
            else -> online += member
        }
    }
    val byName = compareBy<MemberItem> { it.name.lowercase() }
    return (
        roles.map { (key, list) -> MemberGroup(key.second, list.sortedWith(byName)) } +
            MemberGroup(MembersText.ONLINE, online.sortedWith(byName)) +
            MemberGroup(MembersText.OFFLINE, offline.sortedWith(byName))
        ).filter { it.members.isNotEmpty() }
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
 * The community's "N online": only when the list holds every member (core has no community-wide
 * count); null while loading, failed, or truncated.
 */
fun onlineCount(model: MembersModel): Int? {
    val members = (model.members as? Load.Ready)?.value ?: return null
    return if (model.truncated) null else members.count { it.online }
}
