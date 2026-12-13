// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/** A member as Settings > Members lists them (core's `MemberView`). */
data class MemberAdminRow(
    val person: PersonRow,
    /** Their highest role but the default one; null shows "Member". */
    val role: String? = null,
    val joinedAtMs: Long? = null,
    /** This user's own row: no actions. */
    val me: Boolean = false,
)

/** Discord's member filter: the loaded members whose name or username has [query] in it. */
fun filterMembers(members: List<MemberAdminRow>, query: String): List<MemberAdminRow> {
    val needle = query.trim().removePrefix("@").lowercase()
    if (needle.isEmpty()) return members
    return members.filter { it.person.name.lowercase().contains(needle) || it.person.handle?.lowercase()?.contains(needle) == true }
}

/** "Joined Nov 10, 2026", in [zone]. */
fun joinedLabel(ms: Long, zone: ZoneId = ZoneId.systemDefault()): String =
    "Joined " + DateTimeFormatter.ofPattern("MMM d, yyyy", Locale.US).withZone(zone).format(Instant.ofEpochMilli(ms))

/** Add members' search: nothing typed ([results] null), on its way, or answered. */
data class MemberSearch(
    val query: String = "",
    val results: Load<List<PersonRow>>? = null,
)

data class MembersPageModel(
    val members: Load<List<MemberAdminRow>> = Load.Loading,
    val truncated: Boolean = false,
    /** The list's own filter. */
    val filter: String = "",
    /** CREATE_MEMBER: the Add members search. */
    val canAdd: Boolean = false,
    /** KICK, TIMEOUT or BAN: a member's row opens their actions. */
    val canModerate: Boolean = false,
    /** UPDATE_MEMBER: every row opens their actions for Manage roles, your own too (#1188). */
    val canAssignRoles: Boolean = false,
    val search: MemberSearch = MemberSearch(),
    /** Adds on their way. */
    val adding: Set<String> = emptySet(),
    /** People added from here, until the list has them. */
    val added: Set<String> = emptySet(),
    val addError: String? = null,
) {
    /** [id] is in the community, or was just added. */
    fun isMember(id: String): Boolean = id in added || (members as? Load.Ready)?.value?.any { it.person.id == id } == true
}

class MembersPageActions(
    val onFilter: (String) -> Unit = {},
    val onSearch: (String) -> Unit = {},
    val onAdd: (PersonRow) -> Unit = {},
    val onOpen: (MemberAdminRow) -> Unit = {},
    val onDismissError: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

object MembersSettingsText {
    const val ADD = "Add members"
    const val ADD_BUTTON = "Add"
    const val ADDED = "Added"
    const val SEARCH_USERS = "Search by username"
    const val SEARCH_HINT = "Search by username to find someone to add."
    const val NO_USERS = "No users found"
    const val SEARCH_FAILED = "Couldn't search users"
    const val ADD_FAILED = "Couldn't add the member"
    const val FILTER = "Search members"
    const val LOADING = "Loading members"
    const val LOAD_FAILED = "Couldn't load the members."
    const val EMPTY = "No members yet"
    const val NO_MATCH = "No members match your search."
    const val TRUNCATED = "This community has more members than are shown here."
    const val MEMBER = "Member"
    const val YOU = "You"
    const val SEARCHING = "Searching"

    fun count(n: Int) = "Members ($n)"
}
