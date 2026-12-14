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
)

/**
 * The admin sections, in the web's order (`AdminLayout.tsx`). #1191 part 1 ships the four urgent
 * ones; Communities, Roles and Storage join this list when their pages land.
 */
enum class InstanceAdminSection(val title: String) {
    Dashboard(InstanceAdminText.DASHBOARD),
    Users(InstanceAdminText.USERS),
    Invites(InstanceAdminText.INVITES),
    Settings(InstanceAdminText.SETTINGS),
}

/** The sections [rights] opens. */
fun InstanceRights.sections(): List<InstanceAdminSection> =
    InstanceAdminSection.entries.filter { it in this }

operator fun InstanceRights.contains(section: InstanceAdminSection): Boolean = when (section) {
    InstanceAdminSection.Dashboard -> dashboard
    InstanceAdminSection.Users -> usersRead
    InstanceAdminSection.Invites -> invitesRead
    InstanceAdminSection.Settings -> settingsRead
}

/** The permission a section needs, in the admin pages' words (desktop's `page_locked`). */
fun sectionPermission(section: InstanceAdminSection): String = when (section) {
    InstanceAdminSection.Dashboard -> InstanceAdminText.PERM_READ_STATS
    InstanceAdminSection.Users -> InstanceAdminText.PERM_READ_USERS
    InstanceAdminSection.Invites -> InstanceAdminText.PERM_READ_INVITES
    InstanceAdminSection.Settings -> InstanceAdminText.PERM_READ_SETTINGS
}

/** A section the rights don't open says what it needs, as desktop's `needs` note; null when it opens. */
fun sectionLockedReason(section: InstanceAdminSection, rights: InstanceRights): String? =
    if (rights.contains(section)) null else InstanceAdminText.joinPermission(sectionPermission(section))

/** The words the instance admin screens share with their tests. */
object InstanceAdminText {
    const val TITLE = "Instance admin"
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
    const val NO_COMMUNITIES = "No communities to add people to yet."
    const val PICK_COMMUNITY = "Pick at least one community"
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
    const val PERM_READ_INVITES = "Read instance invites"
    const val PERM_READ_SETTINGS = "Read instance settings"
    const val PERM_UPDATE_SETTINGS = "Update instance settings"
    const val PERM_UPDATE_USERS = "Update users"
    const val PERM_CREATE_INVITES = "Create instance invites"
    fun inviteCount(count: Int) = "Invites ($count)"
    fun userCount(count: Int) = "Users ($count)"
    fun inviteTitle(code: String) = "Invite $code"
    fun joinPermission(label: String) = "You need the “$label” permission"
    fun joined(date: String) = "Joined $date"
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

/** Where an attention item's action goes; a page this build has is [Page] with its section. */
sealed interface AttentionTarget {
    /** A section of this build, or null for Communities, Roles and Storage (part 2). */
    data class Page(val section: InstanceAdminSection?) : AttentionTarget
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
    /** "Joined Nov 3, 2025". */
    val joined: String,
    val actions: UserActionsModel = UserActionsModel(),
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
enum class UserPanel { Ban, Delete, Owner, ResetPassword }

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
    val busy: Boolean = false,
    val error: String? = null,
    val notice: String? = null,
) {
    /** The typed password is a secret, and a data class would print it in logs and test failures. */
    override fun toString(): String =
        "UserPageModel(user=$user, roles=$roles, panel=$panel, password=${if (password.isEmpty()) "\"\"" else "\"***\""}, busy=$busy, error=$error, notice=$notice)"
}

/** The password's rule, as `ResetPasswordDto` counts it; an empty field isn't wrong yet. */
fun passwordError(typed: String): String? = when {
    typed.isEmpty() -> null
    typed.length < 8 -> InstanceAdminText.PASSWORD_SHORT
    typed.length > 128 -> InstanceAdminText.PASSWORD_LONG
    else -> null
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

data class InviteCreateModel(
    val maxUses: String = "",
    val expiry: InviteExpiryChoice = InviteExpiryChoice.Never,
    val picked: Set<String> = emptySet(),
    val communities: List<InviteCommunityChoice> = emptyList(),
    val tried: Boolean = false,
    val busy: Boolean = false,
    val error: String? = null,
)

data class InstanceInvitesPage(
    val invites: Load<List<InstanceInviteRow>> = Load.Loading,
    val create: InviteCreateModel? = null,
    val confirmDelete: String? = null,
    val deleting: Boolean = false,
    val error: String? = null,
    val copied: String? = null,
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
    const val FILE_MAX_MB = 1024L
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
    /** The saved values the draft is compared with; not drawn. */
    val baseName: String = "",
    val baseDescription: String = "",
    val baseRegistration: RegistrationChoice = RegistrationChoice.InviteOnly,
    val baseQuotaGb: String = "1",
    val baseMaxFileMb: String = "25",
)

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
    const val MAX_FILE_HELP = "Largest file users may upload (1 MB to 1 GB)"
    const val SAVE = "Save"
    const val SAVED = "Instance settings saved"
    const val SAVE_FAILED = "Couldn't save the instance settings. Try again."
    fun nameLong() = "Name must be ${InstanceSettingsLimits.NAME_MAX} characters or fewer"
    fun descriptionLong() = "Description must be ${InstanceSettingsLimits.DESCRIPTION_MAX} characters or fewer"
    fun quotaSmall() = "Quota must be at least ${InstanceSettingsLimits.QUOTA_MIN_GB} GB"
    fun fileLarge() = "Largest upload must be 1,024 MB or less"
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
