// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/**
 * Why a role is off to this user (core's `RoleBlock`): the rank and permission rules are core's,
 * these only name them.
 */
enum class RoleBlock { Missing, Rank, HoldsUngrantable, DefaultRole }

/** A role as Settings > Roles lists and edits it (core's `RoleRow`, what the pages use). */
data class RoleItem(
    val id: String,
    val name: String,
    val actions: List<String> = emptyList(),
    val isDefault: Boolean = false,
    /** "Member": default, always last, never moved. */
    val fixed: Boolean = false,
    val editable: Boolean = false,
    val deletable: Boolean = false,
    val canMoveUp: Boolean = false,
    val canMoveDown: Boolean = false,
    val editBlocked: RoleBlock? = null,
    val deleteBlocked: RoleBlock? = null,
    /** The user may give it and take it (UPDATE_MEMBER, ranked below theirs, nothing they lack). */
    val assignable: Boolean = false,
    val assignBlocked: RoleBlock? = null,
    /** The stored name colour (`#rrggbb`), or none. */
    val colour: String? = null,
    /** Members show separately in the member list; null on a server without colour and grouping. */
    val hoist: Boolean? = null,
)

/** A permission group of the editor (core's `PermissionGroup`): its id and its actions, in order. */
data class PermissionGroupItem(val id: String, val actions: List<String>)

/** The community's roles, highest first, and what this user may do with them (core's `RolesView`). */
data class RolesInfo(
    val roles: List<RoleItem>,
    /** The actions this user may put on a role: their own (every one for the instance owner). */
    val grantable: Set<String> = emptySet(),
    val canCreate: Boolean = false,
    val canReorder: Boolean = false,
    val canResetDefaults: Boolean = false,
) {
    fun role(id: String?): RoleItem? = id?.let { wanted -> roles.firstOrNull { it.id == wanted } }
}

/** The server's limit (`CreateRoleDto.name`), in characters after trimming. */
object RoleLimits {
    const val NAME = 50
}

/** What is wrong with a role name, or null: empty, too long, or another role's ([others]). Exact, as the server compares. */
fun roleNameError(name: String, others: Collection<String>): String? {
    val trimmed = name.trim()
    return when {
        trimmed.isEmpty() -> RoleText.NAME_EMPTY
        trimmed.codePointCount(0, trimmed.length) > RoleLimits.NAME -> RoleText.NAME_LONG
        others.any { it.trim() == trimmed } -> RoleText.NAME_TAKEN
        else -> null
    }
}

/** A role's place among the roles that move (every one but Member), which is what moving changes. */
fun rolePlace(roles: List<RoleItem>, roleId: String): ChannelPlace? {
    val movable = roles.filterNot { it.fixed }
    val index = movable.indexOfFirst { it.id == roleId }
    return if (index < 0) null else ChannelPlace(index, movable.size)
}

/**
 * The order `reorder_roles` gets when [roleId] moves one place: every role but Member, highest
 * first, with it swapped with its neighbour; null with no neighbour that way.
 */
fun movedRoleOrder(roles: List<RoleItem>, roleId: String, up: Boolean): List<String>? {
    val ids = roles.filterNot { it.fixed }.map { it.id }.toMutableList()
    val from = ids.indexOf(roleId)
    if (from < 0) return null
    val to = if (up) from - 1 else from + 1
    if (to !in ids.indices) return null
    ids[from] = ids[to].also { ids[to] = ids[from] }
    return ids
}

/** The groups the editor shows: the catalog's, then "Other" with [held] actions none of them list (kept, read-only). */
fun permissionGroups(catalog: List<PermissionGroupItem>, held: Collection<String>): List<PermissionGroupItem> {
    val known = catalog.flatMapTo(HashSet()) { it.actions }
    val other = held.filter { it !in known }.distinct().sorted()
    return if (other.isEmpty()) catalog else catalog + PermissionGroupItem(RoleText.OTHER_GROUP, other)
}

/** A role being made ([RoleDraft.name] blank, no actions) or edited. */
data class RoleDraft(
    val name: String = "",
    val actions: Set<String> = emptySet(),
    val colour: String? = null,
    val hoist: Boolean = false,
) {
    companion object {
        fun of(role: RoleItem) = RoleDraft(role.name, role.actions.toSet(), role.colour, role.hoist == true)
    }

    /** [action] on or off; one the user can't grant stays as it is. */
    fun toggle(action: String, on: Boolean, grantable: Set<String>): RoleDraft = when {
        action !in grantable -> this
        on -> copy(actions = actions + action)
        else -> copy(actions = actions - action)
    }
}

/**
 * What a save of an edit sends: the name only when it changed (trimmed), the actions only when the
 * set did. Changed means from [base], what the editor opened with: not from [saved], the role as it
 * is now, which another admin may have changed meanwhile.
 */
data class RoleChanges(
    val name: String?,
    val actions: List<String>?,
    /** The colour changed; [colour] is what it became, null for none. */
    val colourChanged: Boolean = false,
    val colour: String? = null,
    /** The grouping as it became, or null when it didn't change. */
    val hoist: Boolean? = null,
) {
    val count: Int get() = listOfNotNull(name, actions, hoist).size + if (colourChanged) 1 else 0
}

fun roleChanges(saved: RoleItem, draft: RoleDraft, base: RoleDraft = RoleDraft.of(saved)): RoleChanges {
    val name = draft.name.trim()
    return RoleChanges(
        // A default role's name never goes: the server refuses renaming one.
        name = name.takeIf { !saved.isDefault && it != base.name },
        actions = draft.actions.takeIf { it != base.actions }?.sorted(),
        colourChanged = draft.colour != base.colour,
        colour = draft.colour.takeIf { it != base.colour },
        hoist = draft.hoist.takeIf { it != base.hoist },
    )
}

/** Why a role's change is off, in words. */
fun roleBlockReason(block: RoleBlock?, change: RoleChange): String = when (block) {
    RoleBlock.Missing -> RoleText.needs(
        when (change) {
            RoleChange.Edit -> "UPDATE_ROLE"
            RoleChange.Delete -> "DELETE_ROLE"
            RoleChange.Assign -> "UPDATE_MEMBER"
        },
    )
    RoleBlock.Rank -> RoleText.RANK
    RoleBlock.HoldsUngrantable -> RoleText.UNGRANTABLE
    RoleBlock.DefaultRole -> RoleText.DEFAULT_UNDELETABLE
    null -> when (change) {
        RoleChange.Edit -> RoleText.NO_EDIT
        RoleChange.Delete -> RoleText.NO_DELETE
        RoleChange.Assign -> RoleText.NO_ASSIGN
    }
}

enum class RoleChange { Edit, Delete, Assign }

// ----- the Roles page ------------------------------------------------------------------------------

data class RolesPageModel(
    val roles: Load<RolesInfo> = Load.Loading,
    /** The role whose actions sheet is open. */
    val open: String? = null,
    /** The role being moved, while the server has the move. */
    val moving: String? = null,
    val moveError: String? = null,
    /** The role whose deletion is being asked about, held as it was asked. */
    val confirmDelete: RoleItem? = null,
    val deleting: Boolean = false,
    val deleteError: String? = null,
    val confirmReset: Boolean = false,
    val resetting: Boolean = false,
    val resetError: String? = null,
)

class RolesPageActions(
    val onCreate: () -> Unit = {},
    val onOpen: (String?) -> Unit = {},
    val onMove: (String, up: Boolean) -> Unit = { _, _ -> },
    val onEdit: (String) -> Unit = {},
    /** Role > Members, by the role's id. */
    val onMembers: (String) -> Unit = {},
    val onAskDelete: (String) -> Unit = {},
    val onConfirmDelete: () -> Unit = {},
    val onCancelDelete: () -> Unit = {},
    val onAskReset: () -> Unit = {},
    val onConfirmReset: () -> Unit = {},
    val onCancelReset: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

// ----- the role editor -----------------------------------------------------------------------------

/**
 * The role editor: [role] null makes a new one. The draft over the saved role, the groups to show,
 * and what the bar and the delete question need.
 */
data class RoleEditForm(
    val role: RoleItem?,
    val draft: RoleDraft,
    val groups: List<PermissionGroupItem>,
    val grantable: Set<String> = emptySet(),
    /** Why the role opens read-only, or null when the user may change it. */
    val readOnly: String? = null,
    val nameError: String? = null,
    /** No permission chosen, once Save was pressed: the server wants one at least. */
    val actionsError: String? = null,
    val changes: Int = 0,
    val saving: Boolean = false,
    val saveError: String? = null,
    val flagged: Boolean = false,
    /** "Role updated.", until the next edit. */
    val notice: String? = null,
    /** Delete is offered (DELETE_ROLE, and core allows this role); [deleteBlocked] says why not otherwise. */
    val canDelete: Boolean = false,
    val deleteBlocked: String? = null,
    val confirmDelete: Boolean = false,
    val deleting: Boolean = false,
    val deleteError: String? = null,
    /** The role has a name colour and grouping here (not Member, nor on an older server). */
    val showDisplay: Boolean = false,
    /** The hex field holds something that is not a colour: Save waits. */
    val colourInvalid: Boolean = false,
    /** A new value starts the hex field afresh (Reset). */
    val resets: Int = 0,
    /** A save was refused because they changed meanwhile: what is saved now. */
    val stale: StoredDisplay? = null,
) {
    val creating: Boolean get() = role == null

    /** Create shows its bar from the start; an edit once something changed. */
    val dirty: Boolean get() = if (creating) draft != RoleDraft() else changes > 0

    val nameLocked: Boolean get() = role?.isDefault == true
}

/** A role's colour and grouping as they are saved. */
data class StoredDisplay(val colour: String?, val hoist: Boolean)

/** The names of the nine ready-made colours, the people colours in their order. */
val ROLE_COLOUR_NAMES = listOf("Pink", "Orange", "Gold", "Lime", "Green", "Teal", "Blue", "Periwinkle", "Purple")

class RoleEditActions(
    val onName: (String) -> Unit = {},
    val onAction: (String, Boolean) -> Unit = { _, _ -> },
    val onReset: () -> Unit = {},
    val onSave: () -> Unit = {},
    val onFlag: () -> Unit = {},
    /** Role > Members (an existing role only). */
    val onMembers: () -> Unit = {},
    val onAskDelete: () -> Unit = {},
    val onConfirmDelete: () -> Unit = {},
    val onCancelDelete: () -> Unit = {},
    val onRetry: () -> Unit = {},
    val onColour: (String?) -> Unit = {},
    val onHoist: (Boolean) -> Unit = {},
    val onColourInvalid: (Boolean) -> Unit = {},
    /** After a refused save: take what is saved now. */
    val onUseTheirs: () -> Unit = {},
)

object RoleText {
    const val APPEARANCE = "Appearance"
    const val NAME_COLOUR = "Name colour"
    const val NO_COLOUR = "No colour"
    const val COLOUR_HELP = "Adjusted where needed so it stays readable on each theme."
    const val HOIST = "Show members separately in the member list"
    const val CHANGED_ELSEWHERE = "Someone else changed this role's colour or grouping. Saving again replaces their change with yours."
    const val USE_THEIRS = "Use theirs"

    fun nowSaved(stored: StoredDisplay) =
        "Now saved: ${stored.colour ?: "no colour"}, ${if (stored.hoist) "shown separately" else "not shown separately"}."

    const val CREATE = "Create role"
    const val NEW = "New role"
    const val NAME = "Role name"
    const val NAME_PLACEHOLDER = "Moderators"
    const val NAME_EMPTY = "Enter a name for the role."
    const val NAME_LONG = "Use at most ${RoleLimits.NAME} characters."
    const val NAME_TAKEN = "Another role has this name."
    const val NAME_LOCKED = "Default roles keep their name."
    const val NO_ACTIONS = "Turn on at least one permission."
    const val DESCRIPTION = "Roles from highest to lowest. Members get the permissions of every role they have."
    const val LOADING = "Loading roles"
    const val LOAD_FAILED = "Couldn't load the roles."
    const val DEFAULT_TAG = "Default"
    const val MOVE_UP = "Move up"
    const val MOVE_DOWN = "Move down"
    const val MOVE_LIMIT = "You can only move roles below yours."
    const val EDIT = "Edit role"
    const val VIEW = "View role"
    const val DELETE = "Delete role"
    const val DELETE_BODY = "Members with it lose its permissions."
    const val DELETE_FAILED = "Couldn't delete the role. Try again."
    const val DANGER_BODY = "Takes the role from everyone who has it. It can't be undone."
    const val RESET = "Reset default roles"
    const val RESET_TITLE = "Reset default roles?"
    const val RESET_BODY = "The default roles get their original permissions back. Other roles stay as they are."
    const val RESET_CONFIRM = "Reset"
    const val RESET_FAILED = "Couldn't reset the default roles. Try again."
    const val SAVE_FAILED = "Couldn't save the role. Try again."
    const val CREATE_FAILED = "Couldn't create the role. Try again."
    const val SAVED = "Role updated."
    const val MERGED = "Saved. Changes made in the meantime were kept."
    const val CHANGED_WHILE_SAVING = "This role changed while saving. Check it and save again."
    const val NOT_SHOWN = "Saved, but the roles haven't updated yet. Save again if it doesn't show."
    const val CHANGED_BAR = "Someone else changed this role. Check Appearance."
    const val LOCKED = "Can't be edited"
    const val CREATE_HINT = "Name the role and turn on its permissions."
    const val PERMISSIONS = "Permissions"
    const val RANK = "This role ranks at or above yours."
    const val UNGRANTABLE = "This role has permissions you don't have."
    const val DEFAULT_UNDELETABLE = "Default roles can't be deleted."
    const val NO_EDIT = "You can't edit this role."
    const val NO_DELETE = "You can't delete this role."
    const val NO_ASSIGN = "You can't give this role to anyone."
    const val MEMBERS = "Members"
    const val CANT_GRANT = "You don't have this permission."
    const val UNKNOWN = "This app doesn't know this permission. It stays as it is."
    const val OTHER_GROUP = "other"

    fun count(n: Int) = "Roles ($n)"
    fun recheckFailed(message: String) = "Couldn't check the change: $message"
    fun position(place: ChannelPlace) = "Position ${place.label}"
    fun deleteTitle(name: String) = "Delete $name?"
    fun moveFailed(name: String) = "Couldn't move $name. Try again."
    fun permissions(count: Int) = if (count == 1) "1 permission" else "$count permissions"
    fun needs(action: String) = "You need the “${actionLabel(action)}” permission."

    /** The web's `PERMISSION_GROUPS` names, by core's group id. */
    fun groupLabel(id: String): String = when (id) {
        "messages" -> "Messages"
        "channels" -> "Channels"
        "voice" -> "Voice"
        "community" -> "Community"
        "members" -> "Members"
        "roles" -> "Roles"
        "users" -> "Users"
        "invites" -> "Invites"
        "content" -> "Content"
        "alias_groups" -> "Mention groups"
        "moderation" -> "Moderation"
        "soundboard" -> "Soundboard"
        OTHER_GROUP -> "Other"
        else -> id.replace('_', ' ').replaceFirstChar { it.uppercaseChar() }
    }

    /** The web's `ACTION_LABELS`; an action this build doesn't know shows by its wire name. */
    fun actionLabel(action: String): String = ACTION_LABELS[action] ?: action

    private val ACTION_LABELS = mapOf(
        "CREATE_MESSAGE" to "Send messages",
        "DELETE_MESSAGE" to "Delete messages",
        "READ_MESSAGE" to "Read messages",
        "CREATE_CHANNEL" to "Create channels",
        "UPDATE_CHANNEL" to "Edit channels",
        "DELETE_CHANNEL" to "Delete channels",
        "READ_CHANNEL" to "View channels",
        "JOIN_CHANNEL" to "Join channels",
        "MANAGE_CHANNEL_PERMISSIONS" to "Manage channel permissions",
        "MANAGE_WEBHOOKS" to "Manage webhooks",
        "SPEAK" to "Speak in voice",
        "VIDEO" to "Use video",
        "SCREEN_SHARE" to "Share screen",
        "CREATE_COMMUNITY" to "Create communities",
        "UPDATE_COMMUNITY" to "Edit community",
        "DELETE_COMMUNITY" to "Delete community",
        "READ_COMMUNITY" to "View community",
        "READ_ALL_COMMUNITIES" to "View all communities",
        "CREATE_MEMBER" to "Add members",
        "UPDATE_MEMBER" to "Edit members",
        "DELETE_MEMBER" to "Remove members",
        "READ_MEMBER" to "View members",
        "CREATE_ROLE" to "Create roles",
        "UPDATE_ROLE" to "Edit roles",
        "DELETE_ROLE" to "Delete roles",
        "READ_ROLE" to "View roles",
        "UPDATE_USER" to "Edit users",
        "DELETE_USER" to "Delete users",
        "READ_USER" to "View users",
        "CREATE_INVITE" to "Create invites",
        "DELETE_INVITE" to "Delete invites",
        "CREATE_INSTANCE_INVITE" to "Create instance invites",
        "DELETE_INSTANCE_INVITE" to "Delete instance invites",
        "READ_INSTANCE_INVITE" to "View invites",
        "UPDATE_INSTANCE_INVITE" to "Update invites",
        "CREATE_REACTION" to "Add reactions",
        "DELETE_REACTION" to "Remove reactions",
        "ATTACH_FILES" to "Attach files",
        "CREATE_ATTACHMENT" to "Upload files",
        "DELETE_ATTACHMENT" to "Delete files",
        "MANAGE_EMOJIS" to "Manage custom emojis",
        "CREATE_ALIAS_GROUP" to "Create mention groups",
        "UPDATE_ALIAS_GROUP" to "Edit mention groups",
        "DELETE_ALIAS_GROUP" to "Delete mention groups",
        "READ_ALIAS_GROUP" to "View mention groups",
        "CREATE_ALIAS_GROUP_MEMBER" to "Add to mention groups",
        "DELETE_ALIAS_GROUP_MEMBER" to "Remove from mention groups",
        "READ_ALIAS_GROUP_MEMBER" to "View mention group members",
        "UPDATE_ALIAS_GROUP_MEMBER" to "Edit mention group members",
        "BAN_USER" to "Ban users",
        "UNBAN_USER" to "Unban users",
        "KICK_USER" to "Kick users",
        "TIMEOUT_USER" to "Timeout users",
        "PIN_MESSAGE" to "Pin messages",
        "UNPIN_MESSAGE" to "Unpin messages",
        "DELETE_ANY_MESSAGE" to "Delete any message",
        "VIEW_BAN_LIST" to "View ban list",
        "VIEW_MODERATION_LOGS" to "View moderation logs",
        "MUTE_PARTICIPANT" to "Mute voice participants",
        "CAPTURE_REPLAY" to "Capture voice replays",
        "READ_SOUNDBOARD_SOUND" to "View soundboard sounds",
        "CREATE_SOUNDBOARD_SOUND" to "Add soundboard sounds",
        "DELETE_SOUNDBOARD_SOUND" to "Delete soundboard sounds",
        "READ_INSTANCE_SETTINGS" to "View instance settings",
        "UPDATE_INSTANCE_SETTINGS" to "Edit instance settings",
        "READ_INSTANCE_STATS" to "View instance stats",
        "MANAGE_USER_STORAGE" to "Manage user storage",
    )
}

object RoleSettingsTags {
    const val CREATE = "roles-create"
    const val SHEET = "roles-row-sheet"
    const val POSITION = "roles-position"
    const val MOVE_UP = "roles-move-up"
    const val MOVE_DOWN = "roles-move-down"
    const val EDIT = "roles-edit"
    const val DELETE = "roles-delete"
    const val RESET = "roles-reset"
    const val EDIT_NAME = "role-edit-name"
    const val EDIT_DELETE = "role-edit-delete"
    const val MEMBERS = "roles-members"
    const val EDIT_MEMBERS = "role-edit-members"
    const val COLOUR = "role-colour"
    const val HOIST = "role-hoist"

    fun row(id: String) = "roles-row-$id"
    fun action(action: String) = "role-action-$action"
}
