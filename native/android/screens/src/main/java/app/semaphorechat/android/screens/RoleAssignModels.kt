// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/*
 * Giving and taking roles (#1188, part B), as Discord mobile has it: a member's Manage roles (a
 * box per role, each tap saved on its own) and a role's Members (who holds it, Remove on each,
 * and Add from the community's members). The web's `RoleAssignmentDialog` and the role editor's
 * `RoleMembersPanel`; desktop's `roles/assign.rs`. What may be changed is core's
 * (`MemberRolesView`, `RoleRow.assignable`), never ranks worked out here.
 */

/** One member's roles as core gives them for Manage roles (`MemberRolesView`). */
data class MemberRolesInfo(
    val held: Set<String> = emptySet(),
    /** The roles the user may give this member or take from them. */
    val changeable: Set<String> = emptySet(),
    /** Why none of their roles may be changed (core's), or null. */
    val notAllowed: Blocked? = null,
    /**
     * The gives (true) and takes (false) core has on their way for this member, by role: one
     * started before this page (or this app's store for it) came back still shows.
     */
    val running: Map<String, Boolean> = emptyMap(),
)

/** A role's row on Manage roles: its box as it shows, and why it is off. */
data class MemberRoleRow(
    val role: RoleItem,
    val checked: Boolean,
    /** Why this role's box is off for this member, or null. */
    val blocked: String? = null,
    /** Its give or take is on its way (or the server took it and core's list doesn't show it yet). */
    val busy: Boolean = false,
    /** The server's words for its last give or take. */
    val error: String? = null,
) {
    val enabled: Boolean get() = blocked == null && !busy
}

/**
 * The rows of Manage roles, highest first: each box shows what is on its way ([pending], by role:
 * true gives it) over what core says they hold. A role outside core's changeable set is off with
 * core's reason for the role, else the member's rank.
 */
fun memberRoleRows(
    roles: List<RoleItem>,
    member: MemberRolesInfo,
    pending: Map<String, Boolean> = emptyMap(),
    errors: Map<String, String> = emptyMap(),
): List<MemberRoleRow> = roles.map { role ->
    val blocked = when {
        member.notAllowed != null -> RoleAssignText.memberBlock(member.notAllowed)
        role.id in member.changeable -> null
        !role.assignable -> roleBlockReason(role.assignBlocked, RoleChange.Assign)
        else -> RoleAssignText.MEMBER_RANK
    }
    MemberRoleRow(
        role = role,
        checked = (pending[role.id] ?: member.running[role.id]) ?: (role.id in member.held),
        blocked = blocked,
        busy = role.id in pending || role.id in member.running,
        error = errors[role.id],
    )
}

/** Manage roles for one member. */
data class MemberRolesModel(
    /** Whose roles: their row from the community's members, once known. */
    val person: PersonRow? = null,
    val rows: Load<List<MemberRoleRow>> = Load.Loading,
    /** Why none of the boxes may change (core's reason for this member), or null. */
    val locked: String? = null,
)

class MemberRolesActions(
    /** A role's box tapped: true gives it. */
    val onToggle: (String, Boolean) -> Unit = { _, _ -> },
    val onRetry: () -> Unit = {},
)

/** A holder's row on a role's Members. */
data class RoleHolderRow(
    val person: PersonRow,
    /** Their removal is on its way (or the server took it and core's list doesn't show it yet). */
    val removing: Boolean = false,
    val error: String? = null,
)

/** A role's Members. */
data class RoleMembersModel(
    /** The role, once the roles have loaded (its name is the title). */
    val role: RoleItem? = null,
    /** Who holds it, filtered by [query]. */
    val holders: Load<List<RoleHolderRow>> = Load.Loading,
    /** Everyone who holds it, before the filter. */
    val total: Int = 0,
    /** The community's members who don't hold it, filtered by [query]; Loading while either list is. */
    val candidates: Load<List<PersonRow>> = Load.Loading,
    /** Core read only the community's first 1000 members: the rest can't be found here. */
    val truncated: Boolean = false,
    val query: String = "",
    /** The people being given the role now. */
    val adding: Set<String> = emptySet(),
    /** The server's words for a person's last add, by their id. */
    val addErrors: Map<String, String> = emptyMap(),
    /** Why the user can't give or take this role (core's), or null: the page is read-only. */
    val locked: String? = null,
) {
    /** Remove and Add show: the role is known and the user may give it. */
    val canChange: Boolean get() = role != null && locked == null
}

class RoleMembersActions(
    val onQuery: (String) -> Unit = {},
    val onAdd: (PersonRow) -> Unit = {},
    val onRemove: (PersonRow) -> Unit = {},
    val onRetry: () -> Unit = {},
)

/** [people] whose name or username [query] finds ("@ada" too); everyone for a blank one. */
fun matchPeople(people: List<PersonRow>, query: String): List<PersonRow> {
    val needle = query.trim().removePrefix("@").lowercase()
    if (needle.isEmpty()) return people
    return people.filter { it.name.lowercase().contains(needle) || it.handle?.lowercase()?.contains(needle) == true }
}

object RoleAssignText {
    const val MANAGE_ROLES = "Manage roles"
    const val ROLES = "Roles"
    const val LOADING = "Loading roles"
    const val LOAD_FAILED = "Couldn't load the roles."
    const val MEMBERS_LOADING = "Loading members"
    const val MEMBERS_LOAD_FAILED = "Couldn't load this role's members."
    const val COMMUNITY_LOADING = "Loading the community's members"
    const val MEMBER_RANK = "This member ranks at or above you."
    const val MEMBER_MISSING = "You need the “Edit members” permission."
    const val SELF = "You can't change your own roles here."
    const val DESCRIPTION = "Tap a role to give it or take it away. Each change saves at once."
    const val EMPTY = "No one has this role yet."
    const val NO_HOLDER_MATCH = "No one with this role matches."
    const val ADD = "Add members"
    const val ADD_BUTTON = "Add"
    const val SEARCH = "Search members"
    const val SEARCH_PLACEHOLDER = "Name or username"
    const val NO_MATCH = "No community members match."
    const val ALL_IN = "Everyone in the community has this role."
    const val TRUNCATED = "Only the community's first 1,000 members can be found here."
    const val GIVE_FAILED = "Couldn't give the role. Try again."
    const val TAKE_FAILED = "Couldn't take the role away. Try again."

    fun holders(n: Int) = "With this role ($n)"
    fun more(shown: Int, all: Int) = "Showing $shown of $all. Search to find the rest."
    fun removeLabel(name: String) = "Remove $name from this role"
    fun memberDescription(name: String) = "$name's roles. Tap one to give it or take it away; each change saves at once."
    fun recheckFailed(message: String) = "Couldn't check the change: $message"

    /** Core's reason the member's roles can't be changed at all. */
    fun memberBlock(reason: Blocked): String = when (reason) {
        Blocked.Missing -> MEMBER_MISSING
        Blocked.Rank -> MEMBER_RANK
        Blocked.SelfTarget -> SELF
    }
}

/** Test tags of Manage roles and a role's Members (the device test finds them by these). */
object RoleAssignTags {
    const val SEARCH = "role-members-search"
    const val LOCKED = "role-assign-locked"
    fun role(id: String) = "member-role-$id"
    fun holder(id: String) = "role-holder-$id"
    fun remove(id: String) = "role-holder-remove-$id"
    fun candidate(id: String) = "role-candidate-$id"
    fun add(id: String) = "role-candidate-add-$id"
}
