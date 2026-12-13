// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/** A mention group, as core lists it (`AliasGroupRow`). */
data class MentionGroupItem(val id: String, val name: String, val memberCount: Int)

/** One group with its members, as its editor reads it (`AliasGroupView`). */
data class MentionGroupDetail(val id: String, val name: String, val members: List<PersonRow>)

/** The server's limit on a group's name (`CreateAliasGroupDto`). */
object MentionGroupLimits {
    const val NAME = 50
}

/**
 * The name's problem, in the web's words (`AliasGroupEditor.tsx`), or null: 1 to 50 letters,
 * digits, hyphens or underscores. Core trims it before sending, so the check does too.
 */
fun mentionGroupNameError(name: String): String? {
    val trimmed = name.trim()
    return when {
        trimmed.isEmpty() -> MentionGroupText.NAME_REQUIRED
        trimmed.length > MentionGroupLimits.NAME -> MentionGroupText.NAME_TOO_LONG
        !trimmed.all { it in 'a'..'z' || it in 'A'..'Z' || it in '0'..'9' || it == '_' || it == '-' } -> MentionGroupText.NAME_CHARACTERS
        else -> null
    }
}

/** What the user may do with mention groups (core's caps). */
data class MentionGroupRights(
    val create: Boolean = false,
    /** UPDATE_ALIAS_GROUP: rename. */
    val rename: Boolean = false,
    /** UPDATE_ALIAS_GROUP_MEMBER: change who is in a group. */
    val members: Boolean = false,
    val delete: Boolean = false,
) {
    /** A group's editor has something to do: rename, its members, or delete it. */
    val open: Boolean get() = rename || members || delete

    companion object {
        fun of(rights: CommunityRights?) = MentionGroupRights(
            create = rights?.createAliasGroup == true,
            rename = rights?.updateAliasGroup == true,
            members = rights?.manageAliasMembers == true,
            delete = rights?.deleteAliasGroup == true,
        )
    }
}

/**
 * Whom the editor offers: the community's members, then the group's own members the loaded page
 * of the community lacks (so they can still be unticked), narrowed by [query] on name or
 * username.
 */
fun groupCandidates(community: List<PersonRow>, group: List<PersonRow>, query: String): List<PersonRow> {
    val known = community.mapTo(HashSet()) { it.id }
    val all = (community + group.filter { it.id !in known }).distinctBy { it.id }
    val needle = query.trim().removePrefix("@").lowercase()
    if (needle.isEmpty()) return all
    return all.filter { it.name.lowercase().contains(needle) || it.handle?.lowercase()?.contains(needle) == true }
}

// ----- the list ------------------------------------------------------------------------------------

data class MentionGroupsPageModel(
    val groups: Load<List<MentionGroupItem>> = Load.Loading,
    val rights: MentionGroupRights = MentionGroupRights(),
)

class MentionGroupsPageActions(
    val onCreate: () -> Unit = {},
    val onOpen: (MentionGroupItem) -> Unit = {},
    val onRetry: () -> Unit = {},
)

// ----- the editor ----------------------------------------------------------------------------------

/** The editor of one group ([groupId]) or of a new one (null). */
data class MentionGroupForm(
    val groupId: String? = null,
    /** The saved name ("" for a new group): the title's, and what Reset goes back to. */
    val savedName: String = "",
    val name: String = "",
    val selected: Set<String> = emptySet(),
    val query: String = "",
    /** Whom the picker shows: [groupCandidates] for [query]. */
    val people: Load<List<PersonRow>> = Load.Loading,
    /** The community has more members than core lists. */
    val truncated: Boolean = false,
    /** The community has no one to pick at all (not just no match for [query]). */
    val noMembers: Boolean = false,
    val canRename: Boolean = false,
    val canPick: Boolean = false,
    val canDelete: Boolean = false,
    val nameError: String? = null,
    /** Unsaved changes (an edited group's; a new group shows Create group instead). */
    val changes: Int = 0,
    val saving: Boolean = false,
    val saveError: String? = null,
    val flagged: Boolean = false,
    val confirmDelete: Boolean = false,
    val deleting: Boolean = false,
    val deleteError: String? = null,
) {
    val creating: Boolean get() = groupId == null
    val dirty: Boolean get() = !creating && changes > 0
    val readOnly: Boolean get() = !canRename && !canPick
}

class MentionGroupActions(
    val onName: (String) -> Unit = {},
    val onQuery: (String) -> Unit = {},
    val onToggle: (String) -> Unit = {},
    /** Select all ([true]) or none of the people shown. */
    val onAll: (Boolean) -> Unit = {},
    val onSave: () -> Unit = {},
    val onReset: () -> Unit = {},
    val onFlag: () -> Unit = {},
    val onAskDelete: () -> Unit = {},
    val onConfirmDelete: () -> Unit = {},
    val onCancelDelete: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

object MentionGroupText {
    const val DESCRIPTION = "Mention several people at once, like @designers."
    const val CREATE = "Create group"
    const val NEW = "New mention group"
    const val LOADING = "Loading mention groups"
    const val LOAD_FAILED = "Couldn't load the mention groups."
    const val GROUP_LOADING = "Loading the group"
    const val GROUP_FAILED = "Couldn't load this group."
    const val EMPTY = "No mention groups yet"
    const val EMPTY_BODY = "Create a group so members can mention several people at once, like @designers."
    const val NAME = "Group name"
    const val NAME_HELPER = "Used for @mentions, like @designers"
    const val NAME_REQUIRED = "Group name is required"
    const val NAME_TOO_LONG = "Group name must not exceed 50 characters"
    const val NAME_CHARACTERS = "Group name can only contain letters, numbers, hyphens, and underscores"
    const val MEMBERS = "Members"
    const val SEARCH = "Search members"
    const val NO_MEMBERS = "No members in this community yet. Add members to the community first."
    const val NO_MATCH = "No members match your search."
    const val TRUNCATED = "This community has more members than are shown here."
    const val READ_ONLY = "You can't change this group."
    const val CREATE_FAILED = "Couldn't create the group"
    const val SAVE_FAILED = "Couldn't save the group"
    const val DELETE = "Delete group"
    const val DELETE_BODY = "Mentions of it stop notifying anyone. It can't be undone."
    const val DELETE_FAILED = "Couldn't delete the group"
    const val NO_LONGER_RENAME = "You can no longer rename this group."
    const val NO_LONGER = "You can no longer manage mention groups."

    fun handle(name: String) = "@$name"
    fun count(n: Int) = "Mention groups ($n)"
    fun members(n: Int) = if (n == 1) "1 member" else "$n members"
    fun selected(n: Int) = "$n selected"
    fun selectAll(n: Int) = "Select all ($n)"
    fun deleteTitle(name: String) = "Delete @$name?"
}
