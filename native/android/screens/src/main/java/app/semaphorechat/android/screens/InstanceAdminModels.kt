// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.PillTone

/**
 * What this user may do across the instance, as core's `InstanceAdminCaps` says it (#1191): the
 * Settings entry, each admin section, and each page's own controls.
 */
data class InstanceRights(
    /** Show the Settings row and the admin list: an owner, or any instance admin action. */
    val showAdmin: Boolean = false,
    /** READ_INSTANCE_STATS: Dashboard. */
    val dashboard: Boolean = false,
    /** READ_INSTANCE_SETTINGS: Instance settings and the roles list. */
    val settingsRead: Boolean = false,
    /** UPDATE_INSTANCE_SETTINGS: Save on Instance settings. */
    val settingsWrite: Boolean = false,
    /** READ_USER: Users. */
    val usersRead: Boolean = false,
    /** UPDATE_USER: a user's password and instance roles. */
    val usersUpdate: Boolean = false,
    /** BAN_USER. */
    val usersBan: Boolean = false,
    /** DELETE_USER. */
    val usersDelete: Boolean = false,
    /** READ_INSTANCE_INVITE. */
    val invitesRead: Boolean = false,
    /** CREATE_INSTANCE_INVITE. */
    val invitesCreate: Boolean = false,
    /** DELETE_INSTANCE_INVITE. */
    val invitesDelete: Boolean = false,
    /** MANAGE_USER_STORAGE: Storage and a user's quota. */
    val storage: Boolean = false,
    /** READ_ALL_COMMUNITIES: Communities. */
    val communitiesRead: Boolean = false,
    /** DELETE_COMMUNITY: a community's Force delete. */
    val communitiesDelete: Boolean = false,
    /** READ_INSTANCE_SETTINGS: the instance roles list. */
    val rolesRead: Boolean = false,
    /** UPDATE_INSTANCE_SETTINGS: create, edit and delete instance roles. */
    val rolesWrite: Boolean = false,
    /** Owner, on a server that knows about sign-in providers: the "Sign-in" page. */
    val signIn: Boolean = false,
)

/** The admin sections, in the web's order (`AdminLayout.tsx`). */
enum class InstanceAdminSection(val title: String) {
    Dashboard(InstanceAdminText.DASHBOARD),
    Users(InstanceAdminText.USERS),
    Communities(InstanceAdminText.COMMUNITIES),
    Invites(InstanceAdminText.INVITES),
    Roles(InstanceAdminText.ROLES),
    Storage(InstanceAdminText.STORAGE),
    Settings(InstanceAdminText.SETTINGS),
    SignIn(InstanceAdminText.SIGN_IN),
}

/** The sections [rights] opens. */
fun InstanceRights.sections(): List<InstanceAdminSection> =
    InstanceAdminSection.entries.filter { it in this }

operator fun InstanceRights.contains(section: InstanceAdminSection): Boolean = when (section) {
    InstanceAdminSection.Dashboard -> dashboard
    InstanceAdminSection.Users -> usersRead
    InstanceAdminSection.Communities -> communitiesRead
    InstanceAdminSection.Invites -> invitesRead
    InstanceAdminSection.Roles -> rolesRead
    InstanceAdminSection.Storage -> storage
    InstanceAdminSection.Settings -> settingsRead
    InstanceAdminSection.SignIn -> signIn
}

/** The permission a section needs, in the admin pages' words (desktop's `page_locked`). */
fun sectionPermission(section: InstanceAdminSection): String = when (section) {
    InstanceAdminSection.Dashboard -> InstanceAdminText.PERM_READ_STATS
    InstanceAdminSection.Users -> InstanceAdminText.PERM_READ_USERS
    InstanceAdminSection.Communities -> InstanceAdminText.PERM_READ_COMMUNITIES
    InstanceAdminSection.Invites -> InstanceAdminText.PERM_READ_INVITES
    InstanceAdminSection.Roles -> InstanceAdminText.PERM_READ_SETTINGS
    InstanceAdminSection.Storage -> InstanceAdminText.PERM_STORAGE
    InstanceAdminSection.Settings -> InstanceAdminText.PERM_READ_SETTINGS
    InstanceAdminSection.SignIn -> InstanceAdminText.PERM_OWNER
}

/** A section the rights don't open says what it needs, as desktop's `needs` note; null when it opens. */
fun sectionLockedReason(section: InstanceAdminSection, rights: InstanceRights): String? =
    if (rights.contains(section)) null else InstanceAdminText.joinPermission(sectionPermission(section))

/** The words the instance admin screens share with their tests. */
object InstanceAdminText {
    const val TITLE = "Instance admin"
    const val SIGN_IN = "Sign-in"
    const val PERM_OWNER = "Instance owner"
    const val ADMIN_ENTRY = "Instance admin"
    const val BACK = "Back"
    const val TRY_AGAIN = "Try again"
    const val LOAD_FAILED = "Something went wrong. Please try again."
    const val COPIED = "Copied"

    /** An attention row's reason when its page isn't in this build; kept for the stores' data. */
    const val NOT_AVAILABLE = "Not available in this version yet"

    // Dashboard.
    const val DASHBOARD = "Dashboard"
    const val DASHBOARD_FAILED = "Couldn't load the admin dashboard"
    const val NEEDS_ATTENTION = "Needs attention"
    const val ALL_GOOD = "All good: nothing needs attention."
    const val CHECKING = "Checking instance health"
    const val TOTALS = "Totals"
    const val STORAGE_AND_SERVER = "Storage & server"
    const val LOADING_STORAGE = "Loading storage and server status"
    const val SERVER_DISK = "Server disk"
    const val SERVER_MEMORY = "Server memory"
    const val CPU = "CPU"
    const val LOAD_AVERAGE = "Load average"
    const val UPTIME = "Uptime"
    const val PLATFORM = "Platform"
    const val FILES_STORED = "Files stored"
    const val AVG_PER_USER = "Avg per user"
    const val DEFAULT_QUOTA = "Default quota"
    const val MAX_FILE_SIZE = "Max file size"
    const val APPROACHING_QUOTA = "Users at 75–90% of quota"
    const val BY_TYPE = "By type"
    const val TILE_USERS = "Users"
    const val TILE_COMMUNITIES = "Communities"
    const val TILE_CHANNELS = "Channels"
    const val TILE_MESSAGES = "Messages"
    const val TILE_INVITES = "Active invites"
    const val TILE_BANNED = "Banned users"

    // Communities.
    const val COMMUNITIES = "Communities"
    const val SEARCH_COMMUNITIES = "Search communities"
    const val SEARCH_COMMUNITIES_PLACEHOLDER = "Search communities…"
    const val LOADING_COMMUNITIES = "Loading communities"
    const val COMMUNITIES_FAILED = "Failed to load communities"
    const val NO_COMMUNITIES_FOUND = "No communities found"
    const val NO_COMMUNITIES_MATCH = "No communities match your search"
    const val LOAD_MORE_COMMUNITIES_FAILED = "Couldn't load more communities."
    const val COMMUNITY = "Community"
    const val COMMUNITY_GONE = "This community is no longer there"
    const val COMMUNITY_DETAILS = "Details"
    const val COMMUNITY_ACTIONS = "Actions"
    const val MEMBERS = "Members"
    const val CHANNELS = "Channels"
    const val MESSAGES = "Messages"
    const val CREATED = "Created"
    const val DELETE_COMMUNITY = "Delete community"
    const val DELETE_COMMUNITY_TITLE = "Delete community?"
    const val DELETE_COMMUNITY_BODY =
        "This deletes the community for everyone: its channels, messages, members and files. This can't be undone."
    const val COMMUNITY_NAME_FIELD = "Community name"
    const val DELETE_COMMUNITY_FAILED = "Couldn't delete the community. Try again."

    // Instance roles.
    const val ROLES = "Roles"
    const val ROLES_FAILED = "Failed to load instance roles"
    const val NEW_ROLE = "New role"
    const val CREATE_ROLE = "Create role"
    const val SAVE_CHANGES = "Save changes"
    const val ROLE_NAME = "Role name"
    const val ROLE_NAME_EMPTY = "Role name must not be empty"
    const val ROLE_NAME_LONG = "Role name must not exceed 50 characters"
    const val ROLE_NO_PERMISSIONS = "Role must have at least one permission"
    const val ROLE_PERMISSIONS = "Permissions"
    const val ROLE_SELECTED = "Selected"
    const val ROLE_NO_MATCH = "No permission matches that search."
    const val ROLE_CANT_GRANT = "You don't have this permission."
    const val ROLE_UNGRANTABLE_NOTE = "Permissions you don't have are off: you can only grant what you hold."
    const val ROLE_DEFAULT_NOTE =
        "You are editing a default role. You can change its permissions but not its name."
    const val ROLE_NOT_EDITABLE = "It has permissions you don't have"
    const val ROLE_NAME_LOCKED = "A default role keeps its name."
    const val ROLE_DEFAULT_TAG = "Default"
    const val ROLE_CUSTOM_TAG = "Custom"
    const val ROLE_NO_PERMISSIONS_TAG = "No permissions"
    const val ROLE_EDIT = "Edit role"
    const val ROLE_DELETE = "Delete role"
    const val ROLE_DELETE_DEFAULT = "The Instance Admin role can't be deleted"
    const val ROLE_DELETE_UNGATED = "It has permissions you don't have"
    const val ROLE_DELETE_FAILED = "Couldn't delete the role. Try again."
    const val ROLE_SAVE_FAILED = "Couldn't save the role. Try again."
    const val ROLE_LOADING = "Loading instance roles"
    const val ROLE_NO_ROLES = "No instance roles found"
    const val ROLE_NO_ROLES_HINT = "Create a role to delegate admin permissions to users."
    const val ROLE_USERS = "Users"
    const val LOADING_ROLE_USERS = "Loading users"
    const val ROLE_USERS_FAILED = "Failed to load this role's users"
    const val ROLE_NO_USERS = "No users have this role yet."
    const val ROLE_ALL = "All"
    const val ROLE_NONE = "None"

    // Storage.
    const val STORAGE = "Storage"
    const val STORAGE_FAILED = "Failed to load user storage data"
    const val LOADING_STORAGE_ROWS = "Loading storage"
    const val STORAGE_NO_USERS = "No users found"
    const val STORAGE_NO_MATCH = "No users found with this usage"
    const val LOAD_MORE_STORAGE_FAILED = "Couldn't load more users."
    const val STORAGE_USAGE = "Usage"
    const val STORAGE_EVERYONE = "Everyone"
    const val STORAGE_OVER_75 = "Over 75%"
    const val STORAGE_OVER_90 = "Over 90%"
    const val STORAGE_QUOTA = "Quota"
    const val STORAGE_RECALCULATE = "Recalculate"
    const val STORAGE_QUOTA_FIELD = "Quota (GB)"
    const val STORAGE_QUOTA_HELP = "The most this user's files may take, in GB. 0 sets no quota."
    const val STORAGE_QUOTA_INVALID = "Enter a whole number of GB"
    const val STORAGE_QUOTA_SAVE = "Save"
    const val STORAGE_QUOTA_FAILED = "Couldn't save the quota. Try again."
    const val STORAGE_RECALCULATE_FAILED = "Couldn't recalculate the storage. Try again."
    const val STORAGE_SET_QUOTA = "Set storage quota"

    // Users.
    const val USERS = "Users"
    const val SEARCH_USERS = "Search users"
    const val SEARCH_USERS_PLACEHOLDER = "Search users…"
    const val STATUS = "Status"
    const val ROLE = "Role"
    const val ALL = "All"
    const val ACTIVE = "Active"
    const val BANNED = "Banned"
    const val OWNER = "Owner"
    const val USER = "User"
    const val LOADING_USERS = "Loading users"
    const val NO_USERS = "No users match these filters"
    const val LOAD_MORE = "Load more"
    const val LOAD_MORE_FAILED = "Couldn't load more users."
    const val OWNER_TAG = "Owner"
    const val BANNED_TAG = "Banned"
    const val ACTIONS = "Actions"

    // A user.
    const val BAN = "Ban"
    const val BAN_USER = "Ban"
    const val UNBAN_USER = "Unban"
    const val DELETE_USER = "Delete user"
    const val DELETE = "Delete"
    const val RESET_PASSWORD = "Reset password"
    const val PASSWORD_RESET = "Password reset"
    const val MAKE_OWNER = "Make owner"
    const val REMOVE_OWNER = "Remove owner"
    const val MANAGE_ROLES = "Instance roles"
    const val CANCEL = "Cancel"
    const val CLOSE = "Close"
    const val THEIR_SESSIONS_END = "Their sessions end."
    const val NEW_PASSWORD = "New password"
    const val GENERATE = "Generate"
    const val COPY = "Copy"
    const val GENERATE_FAILED = "Couldn't generate a password. Try again."
    const val NO_ACTIVITY = "No activity recorded"
    const val PASSWORD_SHORT = "Password must be at least 8 characters"
    const val PASSWORD_LONG = "Password must be at most 128 characters"
    const val LOADING_ROLES = "Loading instance roles"
    const val ASSIGNED_ROLES = "Assigned roles"
    const val AVAILABLE_ROLES = "Available roles"
    const val ASSIGN = "Assign"
    const val REMOVE = "Remove"
    const val ROLES_EMPTY = "No instance roles available."
    const val OWNER_ROLES_NOTE =
        "This user is an instance owner and automatically has all permissions. Assigning roles gives them permissions if they are demoted."

    // Not allowed, core's `AdminNotAllowed` in the words desktop uses.
    const val MYSELF = "That's you"
    const val TARGET_OWNER = "That's an instance owner"
    const val ONLY_OWNER = "Only an instance owner can grant or remove the owner role"
    const val LAST_OWNER = "The last owner can't be demoted"
    const val RANK = "They hold permissions you don't have"
    const val NO_PERMISSION = "You don't have permission to do that"

    // Invites.
    const val INVITES = "Instance invites"
    const val SETTINGS = "Instance settings"
    const val CREATE_INVITE = "Create invite"
    const val CREATE_INSTANCE_INVITE = "Create invite"
    const val MAX_USES = "Max uses"
    const val UNLIMITED = "Unlimited"
    const val MAX_USES_HELP = "Leave empty for unlimited uses"
    const val MAX_USES_WHOLE = "Max uses must be a whole number"
    const val MAX_USES_LARGE = "Max uses is too large"
    const val MAX_USES_MIN = "Max uses must be at least 1"
    const val EXPIRES_AFTER = "Expires after"
    const val NEVER_EXPIRES = "Never"
    const val AUTO_JOIN = "Join these communities"
    const val AUTO_JOIN_HELP = "New users will automatically join the selected communities"
    const val NO_COMMUNITIES = "You're not in any communities yet. New people join this instance only."
    const val COMMUNITIES_FAILED_TO_LOAD = "Couldn't load your communities. New people join this instance only."
    const val LOADING_YOUR_COMMUNITIES = "Loading your communities"
    const val NO_COMMUNITY_PICKED = "No community picked. New people join this instance only."
    const val INVITE_CREATED_COPIED = "Invite created. Link copied."
    const val LOADING_INVITES = "Loading invites"
    const val INVITES_FAILED = "Failed to load invites"
    const val NO_INVITES = "No invites created yet"
    const val COPY_LINK = "Copy link"
    const val COPY_INVITE_LINK = "Copy invite link"
    const val DELETE_INVITE = "Delete invite"
    const val DELETE_INVITE_BODY =
        "Its link stops working at once, and this can't be undone."
    const val COMMUNITIES_LABEL = "Communities:"
    const val PERM_READ_STATS = "Read instance stats"
    const val PERM_READ_USERS = "Read users"
    const val PERM_READ_COMMUNITIES = "Read all communities"
    const val PERM_DELETE_COMMUNITIES = "Delete communities"
    const val PERM_READ_INVITES = "Read instance invites"
    const val PERM_READ_SETTINGS = "Read instance settings"
    const val PERM_UPDATE_SETTINGS = "Update instance settings"
    const val PERM_UPDATE_USERS = "Update users"
    const val PERM_CREATE_INVITES = "Create instance invites"
    const val PERM_STORAGE = "Manage user storage"
    fun inviteCount(count: Int) = "Invites ($count)"
    fun userCount(count: Int) = "Users ($count)"
    fun communityCount(count: Int) = "Communities ($count)"
    fun roleCount(count: Int) = "Roles ($count)"
    fun grouped(count: Long): String {
        val digits = count.toString()
        val out = StringBuilder(digits.length + digits.length / 3)
        digits.forEachIndexed { index, digit ->
            if (index > 0 && (digits.length - index) % 3 == 0) out.append(',')
            out.append(digit)
        }
        return out.toString()
    }
    fun inviteTitle(code: String) = "Invite $code"
    fun joinPermission(label: String) = "You need the “$label” permission"
    fun joined(date: String) = "Joined $date"
    fun lastSeen(date: String) = "Last seen $date"
    fun uses(uses: Int, max: Int?) = if (max == null) "$uses uses" else "$uses/$max uses"
    fun expires(date: String) = "expires $date"
    fun expired(date: String) = "Expired $date"
    fun inviteMeta(uses: String, expires: String?) = if (expires == null) uses else "$uses · $expires"
    fun communities(names: List<String>) = "$COMMUNITIES_LABEL ${names.joinToString(", ")}"
    fun createdAt(date: String) = "Created: $date"
    fun createdBy(date: String, name: String) = "Created: $date by $name"
    fun banBody(name: String) = "Ban $name? They're signed out and can't sign in until unbanned."
    fun deleteBody(name: String) = "Delete $name? This can't be undone."
    fun makeOwnerBody(name: String) = "Make $name an instance owner? Owners can do everything."
    fun removeOwnerBody(name: String) = "Remove $name's owner role?"
    fun resetPasswordTitle(name: String) = "Reset password for $name"
    fun deleteInviteBody(code: String) = "Delete the invite $code? $DELETE_INVITE_BODY"
    fun usage(used: String, total: String, percent: Int) = "$used / $total ($percent%)"
    fun cores(count: Int) = "$count cores"
    fun filesStored(used: String, files: String) = "$used in $files files"
    fun kindLine(size: String, files: String) = "$size · $files files"
    fun rolesTitle(name: String) = "Instance roles for $name"
    fun lastTryFailed(message: String) = "Last try failed: $message"
    fun memberCount(count: Long) = if (count == 1L) "1 member" else "${grouped(count)} members"
    fun channelCount(count: Long) = if (count == 1L) "1 channel" else "${grouped(count)} channels"
    fun communityMeta(members: Long, channels: Long) = "${memberCount(members)} · ${channelCount(channels)}"
    fun deleteCommunityBody(name: String) =
        "This permanently deletes “$name” for everyone: its channels, messages, members and files. This can't be undone."
    fun permissionCount(count: Int) = if (count == 1) "1 permission" else "$count permissions"
    fun roleSelected(count: Int) = "$ROLE_SELECTED: ${permissionCount(count)}"
    fun roleGroupCount(on: Int, total: Int) = "$on/$total"
    fun roleDeleteTitle(name: String?) = if (name == null) "Delete role?" else "Delete the role “$name”?"
    fun roleDeleteBody(name: String?) = if (name == null) {
        "This takes the role from everyone who has it. This can't be undone."
    } else {
        "This takes “$name” from everyone who has it. This can't be undone."
    }
    fun roleUsersTitle(name: String) = "Users with $name"
    fun roleUsersCount(count: Int) = "Assigned users ($count)"
    fun roleNameLength(name: String) = "${name.trim().length} of 50"
    fun storageUsers(count: Long) = if (count == 1L) "1 user" else "$count users"
    fun storageShowing(percent: Int) = "Showing users ≥$percent%"
    fun storageUsage(used: String, quota: String) = "$used of $quota"
    fun storagePercent(percent: Double) = String.format(java.util.Locale.US, "%.1f%%", percent)
    fun storageQuotaFor(name: String) = "Storage quota for $name"
}

/** What a stats tile counts and, for a page this build has, where it opens. */
enum class StatKind { Users, Communities, Channels, Messages, Invites, Banned }

data class StatTile(val kind: StatKind, val label: String, val value: String, val section: InstanceAdminSection?)

/** A label and its value, the value at the row's end (desktop's `info_row`). */
data class InfoLine(val label: String, val value: String)

/** A resource's use: "1.2 GB / 50 GB (24%)". */
data class UsageLine(val label: String, val used: String, val total: String, val percent: Int, val level: AttentionLevel? = null)

data class DashboardStorage(
    val disk: UsageLine?,
    val memory: UsageLine,
    val server: List<InfoLine>,
    val files: List<InfoLine>,
    val kinds: List<InfoLine>,
)

enum class AttentionLevel { Error, Warning }

/** Where an attention item's action goes: an admin page (Storage with its usage filter), or a URL. */
sealed interface AttentionTarget {
    data class Page(val section: InstanceAdminSection, val storageMinPercent: Int? = null) : AttentionTarget
    data class Url(val url: String) : AttentionTarget
    data object Retry : AttentionTarget
}

data class AttentionRow(
    val level: AttentionLevel,
    val title: String,
    val detail: String?,
    val action: String,
    val target: AttentionTarget,
    /** False when the target is a page this user may not open, or one this build hasn't got. */
    val enabled: Boolean,
    val reason: String? = null,
)

/**
 * Dashboard's whole state. [tiles] null while the stats read hasn't answered; [checkingAttention]
 * while the storage read hasn't either (core has no separate flag, as desktop notes).
 */
data class DashboardModel(
    val tiles: List<StatTile>? = null,
    val attention: List<AttentionRow> = emptyList(),
    val checkingAttention: Boolean = false,
    val storage: DashboardStorage? = null,
)

// ----- users ---------------------------------------------------------------------------------

/** The status filter, as core's `AdminUserQuery::banned` (desktop's STATUS_LABELS). */
enum class UsersStatusFilter(val label: String, val banned: Boolean?) {
    All(InstanceAdminText.ALL, null),
    Active(InstanceAdminText.ACTIVE, false),
    Banned(InstanceAdminText.BANNED, true),
}

/** The role filter, as core's `AdminUserQuery::owners` (desktop's ROLE_LABELS). */
enum class UsersRoleFilter(val label: String, val owners: Boolean?) {
    All(InstanceAdminText.ALL, null),
    Owner(InstanceAdminText.OWNER, true),
    User(InstanceAdminText.USER, false),
}

data class UsersQuery(
    val search: String = "",
    val status: UsersStatusFilter = UsersStatusFilter.All,
    val role: UsersRoleFilter = UsersRoleFilter.All,
)

/** Each action's reason when core says it isn't offered; null is allowed. */
data class UserActionsModel(
    val ban: String? = null,
    val unban: String? = null,
    val delete: String? = null,
    val resetPassword: String? = null,
    val setOwner: String? = null,
    val roles: String? = null,
    val setQuota: String? = null,
)

data class InstanceUserRow(
    val id: String,
    val username: String,
    val displayName: String?,
    val email: String?,
    val isOwner: Boolean,
    val banned: Boolean,
    /** "1.2 GB of 50 GB". */
    val storage: String,
    /** The quota in bytes, for the quota dialog to start from. */
    val storageQuotaBytes: Long = 0,
    /** "Joined Nov 3, 2025". */
    val joined: String,
    /** "Last seen Dec 18, 2026"; null when no activity is recorded. */
    val lastSeen: String? = null,
    val actions: UserActionsModel = UserActionsModel(),
    /** How they sign in, when it is worth saying ("No password"); core's words. */
    val signInNotes: List<String> = emptyList(),
    /** Added to "delete this user" while a sign-in provider is on. */
    val deleteWarning: String? = null,
    /** "Remove provider link", when core offers it. */
    val removeLink: RemoveLinkModel? = null,
)

/** The action and its confirm, in core's words. */
data class RemoveLinkModel(val action: String, val title: String, val description: String, val confirm: String)

/** The owner's "Sign-in" page: how people sign in, read only; every sentence is core's. */
data class InstanceSignInModel(
    val caption: String,
    val changeLabel: String,
    /** The web page where it is changed. */
    val changeUrl: String,
    /** The alert's title when the read failed. */
    val failed: String,
    val rows: Load<List<InfoLine>> = Load.Loading,
    /** "Sign in with a code"; null on a server without the feature. */
    val codeSwitch: CodeSwitchModel? = null,
)

/** The one switch on the page, in core's words. */
data class CodeSwitchModel(
    val label: String,
    val hint: String,
    val on: Boolean,
    val busy: Boolean = false,
    /** Why the last change failed. */
    val error: String? = null,
)

data class InstanceUsersPage(
    val query: UsersQuery = UsersQuery(),
    val rows: Load<List<InstanceUserRow>> = Load.Loading,
    val more: Boolean = false,
    val loadingMore: Boolean = false,
    /** Load more failed: the server's words, until the next try. */
    val moreError: String? = null,
)

/** What a user's page has open, if anything. */
enum class UserPanel { Ban, Delete, Owner, ResetPassword, Quota, RemoveLink }

data class InstanceRoleItem(
    val id: String,
    val name: String,
    val held: Boolean,
    val busy: Boolean = false,
    val error: String? = null,
)

data class InstanceRolesModel(
    val owner: Boolean = false,
    val held: List<InstanceRoleItem> = emptyList(),
    val available: List<InstanceRoleItem> = emptyList(),
)

/** One user's page: the row, their instance roles, and the action open (a dialog or the roles). */
data class UserPageModel(
    val user: Load<InstanceUserRow> = Load.Loading,
    val roles: Load<InstanceRolesModel> = Load.Loading,
    val panel: UserPanel? = null,
    val password: String = "",
    /** Whether the reset password field shows its text. */
    val passwordVisible: Boolean = false,
    /** The quota dialog's GiB, as typed. */
    val quota: String = "",
    val busy: Boolean = false,
    val error: String? = null,
    val notice: String? = null,
) {
    /** The typed password is a secret, and a data class would print it in logs and test failures. */
    override fun toString(): String =
        "UserPageModel(user=$user, roles=$roles, panel=$panel, password=${if (password.isEmpty()) "\"\"" else "\"***\""}, passwordVisible=$passwordVisible, quota=$quota, busy=$busy, error=$error, notice=$notice)"
}

/** The password's rule, as `ResetPasswordDto` counts it; an empty field isn't wrong yet. */
fun passwordError(typed: String): String? = when {
    typed.isEmpty() -> null
    typed.length < 8 -> InstanceAdminText.PASSWORD_SHORT
    typed.length > 128 -> InstanceAdminText.PASSWORD_LONG
    else -> null
}

// ----- communities ---------------------------------------------------------------------------

data class InstanceCommunityRow(
    val id: String,
    val name: String,
    val description: String?,
    val avatarFileId: String?,
    val memberCount: Long,
    val channelCount: Long,
    val created: String,
) {
    /** The list row's one secondary line: "12 members · 4 channels". */
    val meta: String get() = InstanceAdminText.communityMeta(memberCount, channelCount)
}

data class InstanceCommunityDetail(val community: InstanceCommunityRow, val messageCount: Long)

data class InstanceCommunitiesPage(
    val search: String = "",
    val rows: Load<List<InstanceCommunityRow>> = Load.Loading,
    val more: Boolean = false,
    val loadingMore: Boolean = false,
    val moreError: String? = null,
)

/** As kit's `confirmsPhrase`, for the store: the name as shown, spaces around it ignored. */
fun confirmsCommunityName(typed: String, name: String): Boolean {
    val wanted = name.trim()
    return wanted.isNotEmpty() && typed.trim() == wanted
}

// ----- instance roles ------------------------------------------------------------------------

/** One group of the role editor, as core's `instance_action_groups()` returns it. */
data class PermissionGroup(val label: String, val actions: List<String>)

/** A new instance role, or an edit of one: the name and the whole action list. */
/** [baseName] and [baseActions]: what an edit's page opened with; null for a new role. */
data class RoleDraftValues(
    val name: String,
    val actions: List<String>,
    val baseName: String? = null,
    val baseActions: List<String>? = null,
)

/** `CreateRoleDto.name`'s bound, counted as core counts it. */
const val ROLE_NAME_MAX = 50

data class InstanceRoleRow(
    val id: String,
    val name: String,
    val actions: List<String>,
    val isDefault: Boolean,
    val editable: Boolean,
    val deletable: Boolean,
    /** A delete on its way. */
    val busy: Boolean = false,
    /** A refused delete. */
    val error: String? = null,
) {
    /** The list row's one secondary line: the first permissions, then how many more. */
    val preview: String get() = permissionPreview(actions)
}

fun permissionPreview(actions: List<String>, shown: Int = 3): String {
    if (actions.isEmpty()) return InstanceAdminText.ROLE_NO_PERMISSIONS_TAG
    val labels = actions.take(shown).map { RoleText.actionLabel(it) }
    val rest = actions.size - labels.size
    return (labels + if (rest > 0) listOf("+$rest more") else emptyList()).joinToString(", ")
}

fun roleNameError(typed: String): String? {
    val name = typed.trim()
    return when {
        name.isEmpty() -> InstanceAdminText.ROLE_NAME_EMPTY
        name.length > ROLE_NAME_MAX -> InstanceAdminText.ROLE_NAME_LONG
        else -> null
    }
}

data class RoleUserRow(val id: String, val name: String, val avatarFileId: String? = null)

data class InstanceRoleEditor(
    val roleId: String? = null,
    val isDefault: Boolean = false,
    /** False when the role holds permissions the user doesn't: it is read-only (core's `editable`). */
    val editable: Boolean = true,
    val name: String = "",
    val originalName: String? = null,
    val actions: Set<String> = emptySet(),
    val originalActions: Set<String> = emptySet(),
    val groups: List<PermissionGroup> = emptyList(),
    val grantable: Set<String> = emptySet(),
    val touched: Boolean = false,
    val busy: Boolean = false,
    val error: String? = null,
    /** Leaving was tried with unsaved changes: the bar says so. */
    val flagged: Boolean = false,
) {
    val isNew: Boolean get() = originalName == null

    /** What would be lost by leaving: a new role counts once it has a name or a permission. */
    fun hasUnsaved(): Boolean = if (isNew) name.isNotBlank() || actions.isNotEmpty() else isDirty()

    /** Changed fields for the bar: the name, and each permission that differs from the saved role. */
    fun changes(): Int = (if (originalName?.trim() != name.trim() && !isNew) 1 else 0) + (actions - originalActions).size +
        (originalActions - actions).size + (if (isNew && name.isNotBlank()) 1 else 0)

    /** The name's message, once it was typed in (or Save pressed). */
    val nameError: String? get() = if (touched && !isDefault) roleNameError(name) else null

    /** Why Save is off, in core's words; a default role keeps its name. */
    fun problem(): String? = when {
        !isDefault && roleNameError(name) != null -> roleNameError(name)
        actions.isEmpty() -> InstanceAdminText.ROLE_NO_PERMISSIONS
        else -> null
    }

    fun isDirty(): Boolean {
        if (isNew) return true
        return (originalName?.trim() != name.trim()) || actions != originalActions
    }

    fun canSave(): Boolean = !busy && problem() == null && isDirty()

    /** What a save sends: the trimmed name, the groups' order, unknown actions kept last. */
    fun draft(): RoleDraftValues {
        val order = groups.flatMap { it.actions }
        val known = order.filter { it in actions }
        val unknown = actions.filter { it !in order }.sorted()
        return RoleDraftValues(
            if (isDefault) originalName.orEmpty() else name.trim(),
            known + unknown,
            baseName = originalName,
            baseActions = originalName?.let { originalActions.sorted() },
        )
    }

    fun toggle(action: String): InstanceRoleEditor {
        if (action !in grantable) return this
        val next = if (action in actions) actions - action else actions + action
        return copy(actions = next, touched = true)
    }

    fun groupOn(group: PermissionGroup): Int = group.actions.count { it in actions }

    fun groupAllOn(group: PermissionGroup): Boolean {
        val mine = group.actions.filter { it in grantable }
        return mine.isNotEmpty() && mine.all { it in actions }
    }

    fun toggleGroup(group: PermissionGroup): InstanceRoleEditor {
        val mine = group.actions.filter { it in grantable }
        if (mine.isEmpty()) return this
        val next = if (mine.all { it in actions }) actions - mine.toSet() else actions + mine
        return copy(actions = next, touched = true)
    }
}

data class InstanceRolesPage(
    val rows: Load<List<InstanceRoleRow>> = Load.Loading,
    val grantable: Set<String> = emptySet(),
    val groups: List<PermissionGroup> = emptyList(),
    /** The role being made or edited, when its page is open. */
    val editor: InstanceRoleEditor? = null,
    /** The role's page opened before the list answered. */
    val editorLoading: Boolean = false,
    /** Said above the list after a save that kept another admin's changes. */
    val notice: String? = null,
    /** The role whose delete confirm is open. */
    val confirmDelete: String? = null,
    /** The role whose users dialog is open. */
    val usersRoleId: String? = null,
    val users: Load<List<RoleUserRow>> = Load.Loading,
)

// ----- storage --------------------------------------------------------------------------------

enum class StorageFilter(val label: String, val minPercent: Int) {
    Everyone(InstanceAdminText.STORAGE_EVERYONE, 0),
    Over75(InstanceAdminText.STORAGE_OVER_75, 75),
    Over90(InstanceAdminText.STORAGE_OVER_90, 90),
}

data class StorageRowModel(
    val userId: String,
    val username: String,
    val usedBytes: Long,
    val quotaBytes: Long,
    val percent: Double,
    val fileCount: Long,
    /** Its recalculate is on its way. */
    val busy: Boolean = false,
    /** The last change on it was refused. */
    val error: String? = null,
) {
    /** The used-of-quota line; the percentage and the file count are the row's other two labels. */
    val usage: String get() = InstanceAdminText.storageUsage(fileSizeText(usedBytes), fileSizeText(quotaBytes))
    val percentText: String get() = InstanceAdminText.storagePercent(percent)
}

data class InstanceStoragePage(
    val filter: StorageFilter = StorageFilter.Everyone,
    val rows: Load<List<StorageRowModel>> = Load.Loading,
    val total: Long = 0,
    val more: Boolean = false,
    val loadingMore: Boolean = false,
    val moreError: String? = null,
    /** The user whose choices sheet (quota or recalculate) is open. */
    val actionsFor: String? = null,
    /** The user whose quota dialog is open. */
    val quotaFor: String? = null,
    val quotaText: String = "",
    val quotaBusy: Boolean = false,
    val quotaError: String? = null,
)

/** The quota field's error: empty says nothing yet, anything but a whole number says why. */
fun storageQuotaError(typed: String): String? {
    val text = typed.trim()
    if (text.isEmpty()) return null
    if (!text.all { it in '0'..'9' }) return InstanceAdminText.STORAGE_QUOTA_INVALID
    val gb = text.toLongOrNull() ?: return InstanceAdminText.STORAGE_QUOTA_INVALID
    return if (gb > Long.MAX_VALUE / InstanceSettingsLimits.GIB) InstanceAdminText.STORAGE_QUOTA_INVALID else null
}

/** The quota in bytes, or null when it isn't a whole number of GB. */
fun storageQuotaBytes(typed: String): Long? {
    if (storageQuotaError(typed) != null) return null
    val text = typed.trim()
    if (text.isEmpty()) return null
    val gb = text.toLongOrNull() ?: return null
    return gb * InstanceSettingsLimits.GIB
}

// ----- invites --------------------------------------------------------------------------------

enum class InstanceInviteStatus(val label: String, val tone: PillTone) {
    Active("Active", PillTone.Positive),
    Expired("Expired", PillTone.Danger),
    UsedUp("Used up", PillTone.Danger),
    Disabled("Disabled", PillTone.Danger),
}

data class InstanceInviteRow(
    val code: String,
    val status: InstanceInviteStatus,
    val uses: String,
    val expires: String?,
    val created: String,
    val communities: List<String>,
    val link: String?,
    val deletable: Boolean,
    val deleting: Boolean = false,
    val error: String? = null,
)

/** When a new instance invite stops working (desktop's `ExpiryPreset`). */
enum class InviteExpiryChoice(val label: String, val spanMs: Long?) {
    Never(InstanceAdminText.NEVER_EXPIRES, null),
    Hour("1 hour", 60 * 60 * 1000L),
    Day("1 day", 24 * 60 * 60 * 1000L),
    Week("7 days", 7 * 24 * 60 * 60 * 1000L),
    Month("30 days", 30 * 24 * 60 * 60 * 1000L),
}

data class InviteCommunityChoice(val id: String, val name: String)

/** How reading the admin's own communities went: the list is empty while it loads and after it fails. */
enum class InviteCommunitiesState { Loading, Failed, Ready }

/** The communities the invite may add people to, and the picks the admin's own change leaves alone. */
fun defaultInvitePicks(communities: List<InviteCommunityChoice>): Set<String> {
    val default = communities.firstOrNull { it.name.equals("default", ignoreCase = true) }
    return if (default != null) setOf(default.id) else communities.map { it.id }.toSet()
}

data class InviteCreateModel(
    val maxUses: String = "",
    val expiry: InviteExpiryChoice = InviteExpiryChoice.Never,
    val picked: Set<String> = emptySet(),
    val communities: List<InviteCommunityChoice> = emptyList(),
    val communitiesState: InviteCommunitiesState = InviteCommunitiesState.Ready,
    /** The admin switched a community: a list that arrives later leaves their picks alone. */
    val pickedByHand: Boolean = false,
    val busy: Boolean = false,
    val error: String? = null,
) {
    /** Still reading, with none to show: Create waits for them. */
    val communitiesLoading: Boolean get() = communities.isEmpty() && communitiesState == InviteCommunitiesState.Loading
}

data class InstanceInvitesPage(
    val invites: Load<List<InstanceInviteRow>> = Load.Loading,
    val create: InviteCreateModel? = null,
    val confirmDelete: String? = null,
    val deleting: Boolean = false,
    val error: String? = null,
    val copied: String? = null,
    /** The link of an invite just created, for the host to copy once. */
    val createdLink: String? = null,
    val canCreate: Boolean = false,
)

/** The uses field's whole number, or why it isn't one; null is unlimited. */
fun parseMaxUses(typed: String): Result<Int?> {
    val text = typed.trim()
    if (text.isEmpty()) return Result.success(null)
    if (!text.all { it in '0'..'9' }) return Result.failure(IllegalArgumentException(InstanceAdminText.MAX_USES_WHOLE))
    val value = text.toLongOrNull() ?: return Result.failure(IllegalArgumentException(InstanceAdminText.MAX_USES_LARGE))
    return when {
        value > Int.MAX_VALUE -> Result.failure(IllegalArgumentException(InstanceAdminText.MAX_USES_LARGE))
        value == 0L -> Result.failure(IllegalArgumentException(InstanceAdminText.MAX_USES_MIN))
        else -> Result.success(value.toInt())
    }
}

/** [expiry]'s end, from [nowMs]. */
fun InviteExpiryChoice.validUntil(nowMs: Long): Long? = spanMs?.let { nowMs + it }

// ----- instance settings ----------------------------------------------------------------------

/** The registration modes, with the web's labels and hints (desktop's `REGISTRATION_LABELS`). */
enum class RegistrationChoice(val label: String, val hint: String) {
    Open("Open", "Anyone can register"),
    InviteOnly("Invite only", "Requires an invite code to register"),
    Closed("Closed", "Registration is disabled"),
}

enum class SettingsField { Name, Description, Quota, MaxFile }

object InstanceSettingsLimits {
    const val NAME_MAX = 100
    const val DESCRIPTION_MAX = 500
    const val FILE_MIN_MB = 1L
    const val FILE_MAX_MB = 2047L
    const val QUOTA_MIN_GB = 1L
    const val GIB = 1_073_741_824L
    const val MIB = 1_048_576L
}

data class InstanceSettingsForm(
    val name: String = "",
    val description: String = "",
    val registration: RegistrationChoice = RegistrationChoice.InviteOnly,
    val quotaGb: String = "1",
    val maxFileMb: String = "25",
    val errors: Map<SettingsField, String> = emptyMap(),
    val canWrite: Boolean = false,
    val dirty: Boolean = false,
    val saving: Boolean = false,
    val saveError: String? = null,
    val saved: Boolean = false,
    /** Leaving was tried with unsaved changes: the bar says so. */
    val flagged: Boolean = false,
    /** The saved values the draft is compared with; not drawn. */
    val baseName: String = "",
    val baseDescription: String = "",
    val baseRegistration: RegistrationChoice = RegistrationChoice.InviteOnly,
    val baseQuotaGb: String = "1",
    val baseMaxFileMb: String = "25",
) {
    /** Fields that differ from the saved values, for the bar. */
    fun changes(): Int = listOf(name != baseName, description != baseDescription, registration != baseRegistration, quotaGb != baseQuotaGb, maxFileMb != baseMaxFileMb).count { it }
}

object InstanceSettingsText {
    const val LOADING = "Loading instance settings"
    const val LOAD_FAILED = "Couldn't load the instance settings"
    const val LOAD_FAILED_BODY = "Please try again."
    const val NAME = "Name"
    const val NAME_HELP = "The name of your instance"
    const val DESCRIPTION = "Description"
    const val DESCRIPTION_PLACEHOLDER = "A brief description of your instance"
    const val DESCRIPTION_HELP = "A brief description of your instance (optional)"
    const val REGISTRATION = "Registration"
    const val STORAGE_SETTINGS = "Storage"
    const val QUOTA = "Default storage quota (GB)"
    const val QUOTA_HELP = "Default storage quota for new users (at least 1 GB)"
    const val MAX_FILE = "Largest upload (MB)"
    const val MAX_FILE_HELP = "Largest file a message may carry (1 MB to 2,047 MB)"
    const val SAVE = "Save"
    const val SAVED = "Instance settings saved"
    const val SAVE_FAILED = "Couldn't save the instance settings. Try again."
    fun nameLong() = "Name must be ${InstanceSettingsLimits.NAME_MAX} characters or fewer"
    fun descriptionLong() = "Description must be ${InstanceSettingsLimits.DESCRIPTION_MAX} characters or fewer"
    fun quotaSmall() = "Quota must be at least ${InstanceSettingsLimits.QUOTA_MIN_GB} GB"
    fun fileLarge() = "Largest upload must be 2,047 MB or less"
    fun fileSmall() = "Largest upload must be at least ${InstanceSettingsLimits.FILE_MIN_MB} MB"
}

/** The name's message, when it is over core's bound. */
fun settingsNameError(typed: String): String? =
    if (typed.length > InstanceSettingsLimits.NAME_MAX) InstanceSettingsText.nameLong() else null

fun settingsDescriptionError(typed: String): String? =
    if (typed.length > InstanceSettingsLimits.DESCRIPTION_MAX) InstanceSettingsText.descriptionLong() else null

/** The GB field's whole number; null when it isn't one, in which case it has no message. */
fun parseWhole(typed: String): Long? {
    val text = typed.trim()
    if (text.isEmpty() || !text.all { it in '0'..'9' }) return null
    return text.toLongOrNull()
}

fun settingsQuotaError(typed: String): String? {
    val gb = parseWhole(typed) ?: return InstanceSettingsText.quotaSmall()
    return if (gb < InstanceSettingsLimits.QUOTA_MIN_GB) InstanceSettingsText.quotaSmall() else null
}

fun settingsMaxFileError(typed: String): String? {
    val mb = parseWhole(typed) ?: return InstanceSettingsText.fileSmall()
    return when {
        mb > InstanceSettingsLimits.FILE_MAX_MB -> InstanceSettingsText.fileLarge()
        mb < InstanceSettingsLimits.FILE_MIN_MB -> InstanceSettingsText.fileSmall()
        else -> null
    }
}
