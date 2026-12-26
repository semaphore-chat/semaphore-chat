// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import uniffi.semaphore.signInWords
import uniffi.semaphore.SignInWords
import uniffi.semaphore.SignInSettingsView
import app.semaphorechat.android.screens.RemoveLinkModel
import app.semaphorechat.android.screens.InstanceSignInModel
import app.semaphorechat.android.screens.AttentionLevel
import app.semaphorechat.android.screens.AttentionRow
import app.semaphorechat.android.screens.AttentionTarget
import app.semaphorechat.android.screens.DashboardModel
import app.semaphorechat.android.screens.DashboardStorage
import app.semaphorechat.android.screens.InfoLine
import app.semaphorechat.android.screens.InstanceAdminSection
import app.semaphorechat.android.screens.InstanceAdminText
import app.semaphorechat.android.screens.InstanceCommunitiesPage
import app.semaphorechat.android.screens.InstanceCommunityDetail
import app.semaphorechat.android.screens.InstanceCommunityRow
import app.semaphorechat.android.screens.InstanceInviteRow
import app.semaphorechat.android.screens.InstanceInviteStatus
import app.semaphorechat.android.screens.InstanceInvitesPage
import app.semaphorechat.android.screens.InstanceRoleEditor
import app.semaphorechat.android.screens.InstanceRoleItem
import app.semaphorechat.android.screens.InstanceRoleRow
import app.semaphorechat.android.screens.InstanceRolesModel
import app.semaphorechat.android.screens.InstanceRolesPage
import app.semaphorechat.android.screens.InstanceRights
import app.semaphorechat.android.screens.InstanceSettingsForm
import app.semaphorechat.android.screens.InstanceSettingsLimits
import app.semaphorechat.android.screens.InstanceSettingsText
import app.semaphorechat.android.screens.InstanceStoragePage
import app.semaphorechat.android.screens.InstanceUserRow
import app.semaphorechat.android.screens.PermissionGroup
import app.semaphorechat.android.screens.RoleDraftValues
import app.semaphorechat.android.screens.ROLE_NAME_MAX
import app.semaphorechat.android.screens.RoleText
import app.semaphorechat.android.screens.RoleUserRow
import app.semaphorechat.android.screens.StorageFilter
import app.semaphorechat.android.screens.StorageRowModel
import app.semaphorechat.android.screens.InviteCommunitiesState
import app.semaphorechat.android.screens.InviteCommunityChoice
import app.semaphorechat.android.screens.InviteCreateModel
import app.semaphorechat.android.screens.InviteExpiryChoice
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.RegistrationChoice
import app.semaphorechat.android.screens.SettingsField
import app.semaphorechat.android.screens.StatKind
import app.semaphorechat.android.screens.StatTile
import app.semaphorechat.android.screens.UsageLine
import app.semaphorechat.android.screens.UserActionsModel
import app.semaphorechat.android.screens.UserPageModel
import app.semaphorechat.android.screens.UserPanel
import app.semaphorechat.android.screens.confirmsCommunityName
import app.semaphorechat.android.screens.contains
import app.semaphorechat.android.screens.permissionPreview
import app.semaphorechat.android.screens.roleNameError
import app.semaphorechat.android.screens.storageQuotaBytes
import app.semaphorechat.android.screens.storageQuotaError
import app.semaphorechat.android.screens.UsersQuery
import app.semaphorechat.android.screens.UsersRoleFilter
import app.semaphorechat.android.screens.UsersStatusFilter
import app.semaphorechat.android.screens.parseMaxUses
import app.semaphorechat.android.screens.settingsDescriptionError
import app.semaphorechat.android.screens.settingsMaxFileError
import app.semaphorechat.android.screens.settingsNameError
import app.semaphorechat.android.screens.settingsQuotaError
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.defaultInvitePicks
import app.semaphorechat.android.screens.fileSizeText
import app.semaphorechat.android.screens.validUntil
import java.time.ZoneId
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import uniffi.semaphore.AdminCommunitiesView
import uniffi.semaphore.AdminCommunityRow as CoreCommunityRow
import uniffi.semaphore.AdminCommunityView
import uniffi.semaphore.AdminDashboardView
import uniffi.semaphore.AdminInvitesView
import uniffi.semaphore.AdminNotAllowed
import uniffi.semaphore.AdminPage
import uniffi.semaphore.AdminUserQuery
import uniffi.semaphore.AdminUserRolesView
import uniffi.semaphore.AdminUserRow
import uniffi.semaphore.AdminStorageView
import uniffi.semaphore.AdminUsersView
import uniffi.semaphore.AttentionId
import uniffi.semaphore.AttentionSeverity
import uniffi.semaphore.AttentionTarget as CoreAttentionTarget
import uniffi.semaphore.CoreException
import uniffi.semaphore.InstanceAdminCaps
import uniffi.semaphore.InstanceInviteDraft
import uniffi.semaphore.InviteStatus as CoreInviteStatus
import uniffi.semaphore.inviteStatus
import uniffi.semaphore.InstanceRoleDraft
import uniffi.semaphore.InstanceRoleRow as CoreInstanceRoleRow
import uniffi.semaphore.InstanceRoleUsersView
import uniffi.semaphore.InstanceRolesView
import uniffi.semaphore.InstanceInviteRow as CoreInstanceInviteRow
import uniffi.semaphore.InstancePermissionsView
import uniffi.semaphore.InstanceSettingsPatch
import app.semaphorechat.android.screens.CodeSwitchModel
import uniffi.semaphore.AdminActionKind
import uniffi.semaphore.InstanceSettingsView
import uniffi.semaphore.LoadState
import uniffi.semaphore.RegistrationMode
import uniffi.semaphore.StorageRow as CoreStorageRow
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey
import uniffi.semaphore.generatePassword as coreGeneratePassword
import uniffi.semaphore.instanceActionGroups

/** The settings' saved values, as core reports them. */
data class SettingsValues(
    val name: String,
    val description: String,
    val registration: RegistrationChoice,
    val quotaGb: String,
    val maxFileMb: String,
)

/** The users' first page: what core answered and whether more waits. */
data class UsersRead(val rows: Load<List<InstanceUserRow>>, val more: Boolean)

/** The communities' first page: what core answered and whether more waits. */
data class CommunitiesRead(val rows: Load<List<InstanceCommunityRow>>, val more: Boolean)

/** The instance roles: the list, the actions I may grant, and the editor's groups. */
data class InstanceRolesRead(
    val rows: Load<List<InstanceRoleRow>>,
    val grantable: Set<String>,
    val groups: List<PermissionGroup>,
)

/** The storage page's first answer: the rows, the count and whether more waits. */
data class StorageRead(val rows: Load<List<StorageRowModel>>, val total: Long, val more: Boolean)

/** A new instance invite, in the screens' terms. */
data class InviteDraftValues(val communityIds: List<String>, val maxUses: Int?, val validUntilMs: Long?)

/** What an instance settings Save changes; null leaves a field as it is. */
data class SettingsPatchValues(
    val name: String? = null,
    val description: String? = null,
    val registration: RegistrationChoice? = null,
    val quotaBytes: Long? = null,
    val maxFileBytes: Long? = null,
)

/** The admin's own communities, and how reading them went. */
data class InviteCommunitiesRead(val choices: List<InviteCommunityChoice>, val state: InviteCommunitiesState)

/** The calls the instance admin pages make on core; a fake in the unit tests. */
interface InstanceAdminBackend {
    /** The user's instance rights, or null until core knows them. */
    fun rights(): InstanceRights?
    fun dashboard(rights: InstanceRights): Load<DashboardModel>
    fun users(query: UsersQuery, rights: InstanceRights): UsersRead
    suspend fun loadMoreUsers(query: UsersQuery)
    fun user(userId: String): Load<InstanceUserRow>
    fun userRoles(userId: String): Load<InstanceRolesModel>
    suspend fun setUserOwner(userId: String, owner: Boolean)
    suspend fun banUser(userId: String)
    suspend fun unbanUser(userId: String)
    suspend fun resetUserPassword(userId: String, password: String)
    fun generatePassword(): String
    suspend fun deleteUser(userId: String)
    suspend fun assignInstanceRole(userId: String, roleId: String)
    suspend fun unassignInstanceRole(userId: String, roleId: String)
    fun invites(rights: InstanceRights): Load<List<InstanceInviteRow>>
    suspend fun createInvite(draft: InviteDraftValues): String
    suspend fun deleteInvite(code: String)
    fun inviteLink(code: String): String?
    fun communities(): InviteCommunitiesRead
    fun adminCommunities(search: String): CommunitiesRead
    suspend fun loadMoreCommunities(search: String)
    fun community(communityId: String): Load<InstanceCommunityDetail>
    suspend fun forceDeleteCommunity(communityId: String)
    fun instanceRoles(): InstanceRolesRead
    suspend fun createInstanceRole(draft: RoleDraftValues)
    /** True when the server kept changes another admin made meanwhile. */
    suspend fun updateInstanceRole(roleId: String, draft: RoleDraftValues): Boolean
    suspend fun deleteInstanceRole(roleId: String)
    fun roleUsers(roleId: String): Load<List<RoleUserRow>>
    fun storage(minPercent: Int): StorageRead
    suspend fun loadMoreStorage(minPercent: Int)
    suspend fun setUserQuota(userId: String, quotaBytes: Long)
    suspend fun recalculateStorage(userId: String)
    fun settings(): Load<SettingsValues>
    fun signInSettings(): InstanceSignInModel
    suspend fun removeProviderLink(userId: String)
    suspend fun updateSettings(patch: SettingsPatchValues)
    /** The "Sign in with a code" switch on the Sign-in page. */
    suspend fun setCodeSignIn(on: Boolean)
    fun now(): Long = System.currentTimeMillis()
    fun zone(): ZoneId = ZoneId.systemDefault()
}

/** Core's caps as the screens name them; null until they are known (a failed read too: core retries). */
fun instanceRights(view: InstancePermissionsView): InstanceRights? =
    if (view.state is LoadState.Ready) {
        view.admin.let { caps ->
            InstanceRights(
                showAdmin = caps.showAdmin,
                dashboard = caps.dashboard,
                settingsRead = caps.settingsRead,
                settingsWrite = caps.settingsWrite,
                usersRead = caps.usersRead,
                usersUpdate = caps.usersUpdate,
                usersBan = caps.usersBan,
                usersDelete = caps.usersDelete,
                invitesRead = caps.invitesRead,
                invitesCreate = caps.invitesCreate,
                invitesDelete = caps.invitesDelete,
                storage = caps.storage,
                communitiesRead = caps.communitiesRead,
                communitiesDelete = caps.communitiesDelete,
                rolesRead = caps.rolesRead,
                rolesWrite = caps.rolesWrite,
                signIn = caps.signIn,
            )
        }
    } else {
        null
    }

private fun AdminPage.section(): InstanceAdminSection = when (this) {
    AdminPage.DASHBOARD -> InstanceAdminSection.Dashboard
    AdminPage.USERS -> InstanceAdminSection.Users
    AdminPage.COMMUNITIES -> InstanceAdminSection.Communities
    AdminPage.INVITES -> InstanceAdminSection.Invites
    AdminPage.ROLES -> InstanceAdminSection.Roles
    AdminPage.STORAGE -> InstanceAdminSection.Storage
    AdminPage.SETTINGS -> InstanceAdminSection.Settings
    AdminPage.SIGN_IN -> InstanceAdminSection.SignIn
}

private fun AttentionSeverity.level(): AttentionLevel =
    if (this == AttentionSeverity.ERROR) AttentionLevel.Error else AttentionLevel.Warning

/** "1,234": a count with thousands separators. */
internal fun grouped(count: Long): String {
    val digits = count.toString()
    val out = StringBuilder(digits.length + digits.length / 3)
    digits.forEachIndexed { index, digit ->
        if (index > 0 && (digits.length - index) % 3 == 0) out.append(',')
        out.append(digit)
    }
    return out.toString()
}

/** A tile's number ("1,234", "1.2M"): core's, as desktop's. */
internal fun countLabel(count: Long): String = uniffi.semaphore.countLabel(count.toULong())

/** The dashboard's stats and storage, as the screen draws them. */
internal fun dashboardModel(
    view: AdminDashboardView,
    rights: InstanceRights,
    form: ChatFormat,
    zone: ZoneId,
): DashboardModel {
    val stats = view.stats
    val tiles = stats?.let {
        listOf(
            StatTile(StatKind.Users, InstanceAdminText.TILE_USERS, countLabel(it.totalUsers.toLong()), InstanceAdminSection.Users.takeIf { rights.usersRead }),
            StatTile(StatKind.Communities, InstanceAdminText.TILE_COMMUNITIES, countLabel(it.totalCommunities.toLong()), InstanceAdminSection.Communities.takeIf { rights.communitiesRead }),
            StatTile(StatKind.Channels, InstanceAdminText.TILE_CHANNELS, countLabel(it.totalChannels.toLong()), InstanceAdminSection.Communities.takeIf { rights.communitiesRead }),
            StatTile(StatKind.Messages, InstanceAdminText.TILE_MESSAGES, countLabel(it.totalMessages.toLong()), null),
            StatTile(StatKind.Invites, InstanceAdminText.TILE_INVITES, countLabel(it.activeInvites.toLong()), InstanceAdminSection.Invites.takeIf { rights.invitesRead }),
            StatTile(StatKind.Banned, InstanceAdminText.TILE_BANNED, countLabel(it.bannedUsers.toLong()), InstanceAdminSection.Users.takeIf { rights.usersRead }),
        )
    }
    val storageUnavailable = view.attention.any { it.id == AttentionId.STORAGE_UNAVAILABLE }
    val diskLevel = view.attention.firstOrNull { it.id == AttentionId.DISK }?.severity?.level()
    val attention = view.attention.map { item ->
        val target = when (val coreTarget = item.target) {
            is CoreAttentionTarget.Page -> AttentionTarget.Page(coreTarget.page.section(), coreTarget.storageMinPercent?.toInt())
            is CoreAttentionTarget.Url -> AttentionTarget.Url(coreTarget.url)
            CoreAttentionTarget.Retry -> AttentionTarget.Retry
        }
        val needed = (target as? AttentionTarget.Page)?.section
        val allowed = target !is AttentionTarget.Page || (needed != null && rights.contains(needed))
        AttentionRow(
            level = item.severity.level(),
            title = item.title,
            detail = item.detail,
            action = item.actionLabel,
            target = target,
            enabled = allowed,
            reason = when {
                allowed -> null
                needed == null -> InstanceAdminText.NOT_AVAILABLE
                else -> InstanceAdminText.joinPermission(app.semaphorechat.android.screens.sectionPermission(needed))
            },
        )
    }
    return DashboardModel(
        tiles = tiles,
        attention = attention,
        checkingAttention = view.storage == null && !storageUnavailable,
        storage = view.storage?.let { storage ->
            val server = storage.server
            val load = if (server.loadAverage.isEmpty()) "—" else server.loadAverage.joinToString(", ") { String.format(java.util.Locale.US, "%.2f", it) }
            DashboardStorage(
                disk = if (server.diskTotalBytes > 0uL) UsageLine(
                    InstanceAdminText.SERVER_DISK,
                    fileSizeText(server.diskUsedBytes.toLong()),
                    fileSizeText(server.diskTotalBytes.toLong()),
                    Math.round(server.diskUsedPercent).toInt(),
                    diskLevel,
                ) else null,
                memory = UsageLine(
                    InstanceAdminText.SERVER_MEMORY,
                    fileSizeText(server.memoryUsedBytes.toLong()),
                    fileSizeText(server.memoryTotalBytes.toLong()),
                    Math.round(server.memoryUsedPercent).toInt(),
                    null,
                ),
                server = listOf(
                    InfoLine(InstanceAdminText.CPU, InstanceAdminText.cores(server.cpuCores.toInt())),
                    InfoLine(InstanceAdminText.LOAD_AVERAGE, load),
                    InfoLine(InstanceAdminText.UPTIME, uptimeLabel(server.uptimeSecs.toLong())),
                    InfoLine(InstanceAdminText.PLATFORM, "${server.platform} (${server.hostname})"),
                ),
                files = buildList {
                    add(InfoLine(InstanceAdminText.FILES_STORED, InstanceAdminText.filesStored(fileSizeText(storage.totalUsedBytes.toLong()), grouped(storage.totalFiles.toLong()))))
                    add(InfoLine(InstanceAdminText.AVG_PER_USER, fileSizeText(storage.averagePerUserBytes.toLong())))
                    add(InfoLine(InstanceAdminText.DEFAULT_QUOTA, fileSizeText(storage.defaultQuotaBytes.toLong())))
                    add(InfoLine(InstanceAdminText.MAX_FILE_SIZE, fileSizeText(storage.maxFileBytes.toLong())))
                    add(InfoLine(InstanceAdminText.APPROACHING_QUOTA, grouped(storage.usersApproachingQuota.toLong())))
                },
                kinds = storage.byKind.map { kind ->
                    InfoLine(storageKindLabel(kind.kind), InstanceAdminText.kindLine(fileSizeText(kind.bytes.toLong()), grouped(kind.count.toLong())))
                },
            )
        },
    )
}

/** The web's `formatUptime`: days and hours, hours and minutes, or minutes. */
internal fun uptimeLabel(seconds: Long): String {
    val days = seconds / 86_400
    val hours = seconds % 86_400 / 3_600
    val minutes = seconds % 3_600 / 60
    return when {
        days > 0 -> "${days}d ${hours}h"
        hours > 0 -> "${hours}h ${minutes}m"
        else -> "${minutes}m"
    }
}

/** A storage resource type as a user reads it: the web's `ResourceType` values, in words. */
internal fun storageKindLabel(kind: String): String = when (kind) {
    "USER_AVATAR" -> "Profile pictures"
    "USER_BANNER" -> "Profile banners"
    "COMMUNITY_AVATAR" -> "Community icons"
    "COMMUNITY_BANNER" -> "Community banners"
    "MESSAGE_ATTACHMENT" -> "Message attachments"
    "CUSTOM_EMOJI" -> "Custom emoji"
    "REPLAY_CLIP" -> "Replay clips"
    "SOUNDBOARD_SOUND" -> "Soundboard sounds"
    else -> kind.replace('_', ' ').lowercase().replaceFirstChar { it.uppercase() }
}

/** Core's reason an action is off, in the words desktop uses. */
internal fun notAllowed(reason: AdminNotAllowed?): String? = when (reason) {
    null -> null
    AdminNotAllowed.MYSELF -> InstanceAdminText.MYSELF
    AdminNotAllowed.OWNER -> InstanceAdminText.TARGET_OWNER
    AdminNotAllowed.ONLY_OWNER -> InstanceAdminText.ONLY_OWNER
    AdminNotAllowed.LAST_OWNER -> InstanceAdminText.LAST_OWNER
    AdminNotAllowed.RANK -> InstanceAdminText.RANK
    AdminNotAllowed.NO_PERMISSION -> InstanceAdminText.NO_PERMISSION
}

/** Core's user row as the screens name it. */
internal fun userRow(row: AdminUserRow, form: ChatFormat): InstanceUserRow = InstanceUserRow(
    id = row.user.id,
    username = row.user.username,
    displayName = row.user.displayName,
    email = row.email,
    isOwner = row.isOwner,
    banned = row.banned,
    storage = "${fileSizeText(row.storageUsedBytes.toLong())} of ${fileSizeText(row.storageQuotaBytes.toLong())}",
    storageQuotaBytes = row.storageQuotaBytes.toLong(),
    joined = InstanceAdminText.joined(form.date(row.createdAtMs)),
    lastSeen = row.lastSeenMs?.let { InstanceAdminText.lastSeen(form.date(it)) },
    actions = UserActionsModel(
        ban = notAllowed(row.actions.ban),
        unban = notAllowed(row.actions.unban),
        delete = notAllowed(row.actions.delete),
        resetPassword = notAllowed(row.actions.resetPassword),
        setOwner = notAllowed(row.actions.setOwner),
        roles = notAllowed(row.actions.editRoles),
        setQuota = notAllowed(row.actions.setQuota),
    ),
    signInNotes = row.signInNotes,
    deleteWarning = row.deleteWarning,
    removeLink = row.removeLink?.let { RemoveLinkModel(signInWords().removeProviderLink, it.title, it.description, it.confirm) },
)

/** Core's sign-in settings as the owner's page draws them, in core's words. */
internal fun signInModel(view: SignInSettingsView, words: SignInWords): InstanceSignInModel {
    val state = view.state
    val change = view.op.actions.firstOrNull { it.action.kind == AdminActionKind.UPDATE_INSTANCE_SETTINGS }
    return InstanceSignInModel(
        codeSwitch = view.codeSignIn?.let { on ->
            CodeSwitchModel(
                label = words.codeSwitch,
                hint = words.codeSwitchHint,
                on = on,
                busy = change?.busy == true,
            )
        },
        caption = words.settingsCaption,
        changeLabel = words.changeInBrowser,
        changeUrl = view.changeUrl,
        failed = words.settingsFailed,
        rows = when (state) {
            is LoadState.Failed -> Load.Failed(viewErrorText(state.error))
            LoadState.Loading -> Load.Loading
            LoadState.Ready -> Load.Ready(view.rows.map { InfoLine(it.label, it.value) })
        },
    )
}

/** Core's community row as the screens name it. */
internal fun communityRow(row: CoreCommunityRow, form: ChatFormat): InstanceCommunityRow = InstanceCommunityRow(
    id = row.id,
    name = row.name,
    description = row.description,
    avatarFileId = row.avatarFileId,
    memberCount = row.memberCount.toLong(),
    channelCount = row.channelCount.toLong(),
    created = form.date(row.createdAtMs),
)

/** Core's instance role as the screens name it. */
internal fun roleRow(row: CoreInstanceRoleRow): InstanceRoleRow = InstanceRoleRow(
    id = row.id,
    name = row.name,
    actions = row.actions,
    isDefault = row.isDefault,
    editable = row.editable,
    deletable = row.deletable,
)

/** A role's users read: nothing yet while core still loads an empty list, not an empty role. */
internal fun roleUsersLoad(state: LoadState, users: List<RoleUserRow>): Load<List<RoleUserRow>> = when (state) {
    is LoadState.Failed -> Load.Failed(viewErrorText(state.error))
    LoadState.Loading -> if (users.isEmpty()) Load.Loading else Load.Ready(users)
    else -> Load.Ready(users)
}

/** Core's storage row as the screens name it. */
internal fun storageRow(row: CoreStorageRow): StorageRowModel = StorageRowModel(
    userId = row.userId,
    username = row.username,
    usedBytes = row.usedBytes.toLong(),
    quotaBytes = row.quotaBytes.toLong(),
    percent = row.percentUsed,
    fileCount = row.fileCount.toLong(),
)

private fun statusOf(row: CoreInstanceInviteRow, now: Long): InstanceInviteStatus =
    when (inviteStatus(row.uses, row.maxUses, row.validUntilMs, row.disabled, now)) {
        CoreInviteStatus.ACTIVE -> InstanceInviteStatus.Active
        CoreInviteStatus.EXPIRED -> InstanceInviteStatus.Expired
        CoreInviteStatus.MAXED_OUT -> InstanceInviteStatus.UsedUp
        CoreInviteStatus.DISABLED -> InstanceInviteStatus.Disabled
    }

/** Core's instance invite as the screens name it. */
internal fun inviteRow(row: CoreInstanceInviteRow, now: Long, form: ChatFormat, link: String?, deletable: Boolean): InstanceInviteRow {
    val created = InstanceAdminText.createdAt(form.date(row.createdAtMs))
    val by = row.createdBy?.let { InstanceAdminText.createdBy(form.date(row.createdAtMs), it.displayName ?: it.username) } ?: created
    return InstanceInviteRow(
        code = row.code,
        status = statusOf(row, now),
        uses = InstanceAdminText.uses(row.uses.toInt(), row.maxUses?.toInt()),
        expires = row.validUntilMs?.let { InstanceAdminText.expires(form.date(it)) },
        created = by,
        communities = row.communities.map { it.name },
        link = link,
        deletable = deletable,
    )
}

private fun coreQuery(query: UsersQuery) = AdminUserQuery(
    search = query.search,
    banned = query.status.banned,
    owners = query.role.owners,
)

private fun registrationOf(mode: RegistrationMode): RegistrationChoice = when (mode) {
    RegistrationMode.OPEN -> RegistrationChoice.Open
    RegistrationMode.INVITE_ONLY -> RegistrationChoice.InviteOnly
    RegistrationMode.CLOSED -> RegistrationChoice.Closed
}

private fun registrationMode(choice: RegistrationChoice): RegistrationMode = when (choice) {
    RegistrationChoice.Open -> RegistrationMode.OPEN
    RegistrationChoice.InviteOnly -> RegistrationMode.INVITE_ONLY
    RegistrationChoice.Closed -> RegistrationMode.CLOSED
}

private fun gbText(bytes: ULong): String = Math.round(bytes.toDouble() / InstanceSettingsLimits.GIB).toString()
private fun mbText(bytes: ULong): String = Math.round(bytes.toDouble() / InstanceSettingsLimits.MIB).toString()

/** [InstanceAdminBackend] over core. */
class CoreInstanceAdmin(
    private val core: SemaphoreCoreInterface,
    private val zone: ZoneId = ZoneId.systemDefault(),
) : InstanceAdminBackend {
    private fun format() = ChatFormat(zone, false) { now() }

    override fun rights() = instanceRights(core.instancePermissions())

    override fun dashboard(rights: InstanceRights): Load<DashboardModel> {
        val view = core.adminDashboard()
        val model = dashboardModel(view, rights, format(), zone)
        val state = view.state
        return when (state) {
            is LoadState.Failed -> Load.Failed(viewErrorText(state.error))
            LoadState.Loading -> if (view.stats != null) Load.Ready(model) else Load.Loading
            LoadState.Ready -> Load.Ready(model)
        }
    }

    override fun users(query: UsersQuery, rights: InstanceRights): UsersRead {
        val view: AdminUsersView = core.adminUsers(coreQuery(query))
        val mapped = view.rows.map { userRow(it, format()) }
        val state = view.state
        val rows = when (state) {
            is LoadState.Failed -> if (view.rows.isEmpty()) Load.Failed(viewErrorText(state.error)) else Load.Ready(mapped)
            LoadState.Ready -> Load.Ready(mapped)
            LoadState.Loading -> if (view.rows.isEmpty()) Load.Loading else Load.Ready(mapped)
        }
        return UsersRead(rows, view.more)
    }

    override suspend fun loadMoreUsers(query: UsersQuery) = core.loadMoreAdminUsers(coreQuery(query))

    override fun user(userId: String): Load<InstanceUserRow> {
        val view = core.adminUser(userId)
        val state = view.state
        return when (state) {
            is LoadState.Failed -> Load.Failed(viewErrorText(state.error))
            LoadState.Ready -> view.user?.let { Load.Ready(userRow(it, format())) } ?: Load.Loading
            LoadState.Loading -> view.user?.let { Load.Ready(userRow(it, format())) } ?: Load.Loading
        }
    }

    override fun userRoles(userId: String): Load<InstanceRolesModel> {
        val view: AdminUserRolesView = core.adminUserRoles(userId)
        val state = view.state
        return when (state) {
            is LoadState.Failed -> Load.Failed(viewErrorText(state.error))
            else -> Load.Ready(
                InstanceRolesModel(
                    owner = false,
                    held = view.held.map { InstanceRoleItem(it.id, it.name, held = true) },
                    available = view.available.map { InstanceRoleItem(it.id, it.name, held = false) },
                ),
            )
        }
    }

    override suspend fun setUserOwner(userId: String, owner: Boolean) = core.setUserOwner(userId, owner)
    override suspend fun banUser(userId: String) = core.banUser(userId)
    override suspend fun unbanUser(userId: String) = core.unbanUser(userId)
    override suspend fun resetUserPassword(userId: String, password: String) = core.resetUserPassword(userId, password)
    override fun generatePassword(): String = coreGeneratePassword()
    override suspend fun deleteUser(userId: String) = core.deleteUser(userId)
    override suspend fun assignInstanceRole(userId: String, roleId: String) = core.assignInstanceRole(userId, roleId)
    override suspend fun unassignInstanceRole(userId: String, roleId: String) = core.unassignInstanceRole(userId, roleId)

    override fun invites(rights: InstanceRights): Load<List<InstanceInviteRow>> {
        val view: AdminInvitesView = core.adminInvites()
        val mapped = view.rows.map { inviteRow(it, now(), format(), inviteLink(it.code), rights.invitesDelete) }
        val state = view.state
        return when (state) {
            is LoadState.Failed -> if (view.rows.isEmpty()) Load.Failed(viewErrorText(state.error)) else Load.Ready(mapped)
            LoadState.Ready -> Load.Ready(mapped)
            LoadState.Loading -> if (view.rows.isEmpty()) Load.Loading else Load.Ready(mapped)
        }
    }

    override suspend fun createInvite(draft: InviteDraftValues): String = core.createInstanceInvite(
        InstanceInviteDraft(
            communityIds = draft.communityIds,
            maxUses = draft.maxUses?.toUInt(),
            validUntilMs = draft.validUntilMs,
        ),
    )

    override suspend fun deleteInvite(code: String) = core.deleteInstanceInvite(code)
    override fun inviteLink(code: String) = core.inviteLink(code)

    override fun communities(): InviteCommunitiesRead {
        val choices = core.communities().map { InviteCommunityChoice(it.id, it.name) }
        val state = when (core.loadState(ViewKey.Communities)) {
            is LoadState.Failed -> InviteCommunitiesState.Failed
            LoadState.Ready -> InviteCommunitiesState.Ready
            LoadState.Loading -> InviteCommunitiesState.Loading
        }
        return InviteCommunitiesRead(choices, state)
    }

    override fun adminCommunities(search: String): CommunitiesRead {
        val view: AdminCommunitiesView = core.adminCommunities(search)
        val mapped = view.rows.map { communityRow(it, format()) }
        val state = view.state
        val rows = when (state) {
            is LoadState.Failed -> if (view.rows.isEmpty()) Load.Failed(viewErrorText(state.error)) else Load.Ready(mapped)
            LoadState.Ready -> Load.Ready(mapped)
            LoadState.Loading -> if (view.rows.isEmpty()) Load.Loading else Load.Ready(mapped)
        }
        return CommunitiesRead(rows, view.more)
    }

    override suspend fun loadMoreCommunities(search: String) = core.loadMoreAdminCommunities(search)

    override fun community(communityId: String): Load<InstanceCommunityDetail> {
        val view: AdminCommunityView = core.adminCommunity(communityId)
        val state = view.state
        val community = view.community
        return when {
            state is LoadState.Failed -> Load.Failed(viewErrorText(state.error))
            community != null -> Load.Ready(InstanceCommunityDetail(communityRow(community, format()), view.messageCount.toLong()))
            state == LoadState.Loading -> Load.Loading
            else -> Load.Failed(InstanceAdminText.COMMUNITY_GONE)
        }
    }

    override suspend fun forceDeleteCommunity(communityId: String) = core.forceDeleteCommunity(communityId)

    override fun instanceRoles(): InstanceRolesRead {
        val view: InstanceRolesView = core.instanceRoles()
        val mapped = view.roles.map(::roleRow)
        val state = view.state
        val rows = when (state) {
            is LoadState.Failed -> if (view.roles.isEmpty()) Load.Failed(viewErrorText(state.error)) else Load.Ready(mapped)
            LoadState.Ready -> Load.Ready(mapped)
            LoadState.Loading -> if (view.roles.isEmpty()) Load.Loading else Load.Ready(mapped)
        }
        return InstanceRolesRead(rows, view.grantable.toSet(), permissionGroups)
    }

    override suspend fun createInstanceRole(draft: RoleDraftValues) {
        core.createInstanceRole(InstanceRoleDraft(draft.name, draft.actions, draft.baseName, draft.baseActions))
    }

    override suspend fun updateInstanceRole(roleId: String, draft: RoleDraftValues) =
        core.updateInstanceRole(roleId, InstanceRoleDraft(draft.name, draft.actions, draft.baseName, draft.baseActions))

    override suspend fun deleteInstanceRole(roleId: String) = core.deleteInstanceRole(roleId)

    override fun roleUsers(roleId: String): Load<List<RoleUserRow>> {
        val view: InstanceRoleUsersView = core.instanceRoleUsers(roleId)
        val users = view.users.map { user ->
            val name = user.displayName?.takeIf { it.isNotBlank() } ?: user.username
            RoleUserRow(user.id, name, user.avatarFileId)
        }
        return roleUsersLoad(view.state, users)
    }

    override fun storage(minPercent: Int): StorageRead {
        val view: AdminStorageView = core.adminStorage(minPercent.toUInt())
        val mapped = view.rows.map(::storageRow)
        val state = view.state
        val rows = when (state) {
            is LoadState.Failed -> if (view.rows.isEmpty()) Load.Failed(viewErrorText(state.error)) else Load.Ready(mapped)
            LoadState.Ready -> Load.Ready(mapped)
            LoadState.Loading -> if (view.rows.isEmpty()) Load.Loading else Load.Ready(mapped)
        }
        return StorageRead(rows, view.total.toLong(), view.more)
    }

    override suspend fun loadMoreStorage(minPercent: Int) = core.loadMoreStorage(minPercent.toUInt())
    override suspend fun setUserQuota(userId: String, quotaBytes: Long) =
        core.setUserQuota(userId, quotaBytes.toULong())
    override suspend fun recalculateStorage(userId: String) = core.recalculateStorage(userId)

    private val permissionGroups: List<PermissionGroup>
        get() = instanceActionGroups().map { PermissionGroup(it.label, it.actions) }

    override fun settings(): Load<SettingsValues> {
        val view: InstanceSettingsView = core.instanceSettings()
        val state = view.state
        return when (state) {
            is LoadState.Failed -> Load.Failed(viewErrorText(state.error))
            LoadState.Loading -> Load.Loading
            LoadState.Ready -> Load.Ready(
                SettingsValues(
                    name = view.name,
                    description = view.description.orEmpty(),
                    registration = registrationOf(view.registration),
                    quotaGb = gbText(view.defaultQuotaBytes),
                    maxFileMb = mbText(view.maxFileBytes),
                ),
            )
        }
    }

    override suspend fun updateSettings(patch: SettingsPatchValues) = core.updateInstanceSettings(
        InstanceSettingsPatch(
            name = patch.name,
            description = patch.description,
            registration = patch.registration?.let(::registrationMode),
            codeSignIn = null,
            defaultQuotaBytes = patch.quotaBytes?.toULong(),
            maxFileBytes = patch.maxFileBytes?.toULong(),
        ),
    )

    override fun signInSettings() = signInModel(core.signInSettings(), signInWords())

    override suspend fun removeProviderLink(userId: String) = core.removeProviderLink(userId)

    override suspend fun setCodeSignIn(on: Boolean) = core.updateInstanceSettings(
        InstanceSettingsPatch(
            name = null,
            description = null,
            registration = null,
            defaultQuotaBytes = null,
            maxFileBytes = null,
            codeSignIn = on,
        ),
    )

    override fun now() = System.currentTimeMillis()
    override fun zone() = zone
}

/** What the store holds: the rights, the watched section, and each page's state while it is open. */
data class InstanceAdminState(
    /** Null until core knows them. */
    val rights: InstanceRights? = null,
    /** The page being shown (null: the section list), which decides what is read. */
    val section: InstanceAdminSection? = null,
    val dashboard: Load<DashboardModel> = Load.Loading,
    val users: app.semaphorechat.android.screens.InstanceUsersPage = app.semaphorechat.android.screens.InstanceUsersPage(),
    /** The user page open, if any. */
    val openUserId: String? = null,
    /** A user this page deleted: the host closes their page. */
    val deletedUserId: String? = null,
    val user: UserPageModel = UserPageModel(),
    val invites: InstanceInvitesPage = InstanceInvitesPage(),
    val settings: Load<InstanceSettingsForm> = Load.Loading,
    /** The "Sign-in" page; null before its first read. */
    val signIn: InstanceSignInModel? = null,
    val communities: InstanceCommunitiesPage = InstanceCommunitiesPage(),
    /** The community's page open, if any. */
    val openCommunityId: String? = null,
    val community: Load<InstanceCommunityDetail> = Load.Loading,
    /** A community this page deleted: the host closes its page. */
    val deletedCommunityId: String? = null,
    /** The community whose typed delete confirm is open. */
    val confirmDeleteCommunity: String? = null,
    val deletePhrase: String = "",
    /** A force delete on its way, and the last one's refusal. */
    val deletingCommunity: Boolean = false,
    val communityError: String? = null,
    val roles: InstanceRolesPage = InstanceRolesPage(),
    val storage: InstanceStoragePage = InstanceStoragePage(),
)

/**
 * The instance admin pages (#1191): the rights, and whichever page is open — the dashboard, the
 * users list and one user's page, the invites, or the settings form. A page is read only while it
 * is shown, and again when core's burst names what it shows.
 */
class InstanceAdminStore(
    private val backend: InstanceAdminBackend,
    private val scope: CoroutineScope,
) {
    private val lock = Any()
    /** A read's snapshot and its store must not interleave with another read's; always before [lock]. */
    private val readLock = Any()
    private val state = MutableStateFlow(InstanceAdminState())
    val model: StateFlow<InstanceAdminState> = state
    private var base: SettingsValues? = null
    private var searchJob: Job? = null
    private var communitySearchJob: Job? = null
    /** One user's action running, kept across their page closing and reopening (a rotation). */
    private val busyUsers = mutableSetOf<String>()
    /** Community deletes on their way, keyed by community id, across a rotation. */
    private val busyCommunities = mutableSetOf<String>()
    private val communityErrors = mutableMapOf<String, String>()
    /** Role changes on their way, keyed by role id (or [NEW_ROLE_KEY]). */
    private val busyRoles = mutableSetOf<String>()
    private val roleDeleteErrors = mutableMapOf<String, String>()
    /** Recalculations on their way, keyed by user id. */
    private val recalculating = mutableSetOf<String>()
    private val storageErrors = mutableMapOf<String, String>()
    /** A role's page opened before the list answered. */
    private var pendingRole: Pair<String, Boolean>? = null

    fun read() {
        synchronized(readLock) {
            val rights = backend.rights()
            synchronized(lock) {
                state.value = state.value.copy(rights = rights)
            }
            readOpen()
        }
    }

    /** The page [section] is shown: read it now and from here on. */
    fun open(section: InstanceAdminSection) {
        synchronized(lock) {
            if (state.value.section == section) return
            state.value = state.value.copy(section = section)
        }
        readOpen()
    }

    /** The page went off screen (another page, or the activity being recreated): keep its state. */
    fun close(section: InstanceAdminSection) {
        synchronized(lock) {
            if (state.value.section != section) return
            if (section == InstanceAdminSection.SignIn) codeSwitchError = null
            state.value = if (section == InstanceAdminSection.Invites) {
                state.value.copy(section = null, invites = state.value.invites.copy(createdLink = null))
            } else {
                state.value.copy(section = null)
            }
        }
    }

    /** The user page opened: read the user and their roles. */
    fun openUser(userId: String) {
        synchronized(lock) {
            // An action this user's page sent before a rotation still holds its controls: it is
            // keyed by the user, not the page model the close and reopen reset.
            val busy = userId in busyUsers
            state.value = state.value.copy(
                section = InstanceAdminSection.Users,
                openUserId = userId,
                deletedUserId = null,
                user = UserPageModel(busy = busy),
            )
        }
        readUser()
    }

    fun closeUser() {
        synchronized(lock) {
            state.value = state.value.copy(openUserId = null, user = UserPageModel())
        }
    }

    /** Core's burst named [views] ([requested]: a refresh asks for everything). */
    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        synchronized(readLock) {
            val all = requested || ViewKey.Session in views || ViewKey.InstancePermissions in views
            if (all || state.value.rights == null) {
                val rights = backend.rights()
                synchronized(lock) { state.value = state.value.copy(rights = rights) }
            }
            val current = state.value
            when (current.section) {
                InstanceAdminSection.Dashboard -> if (all || ViewKey.AdminDashboard in views) readDashboard()
                InstanceAdminSection.Users -> {
                    if (all || views.any { it is ViewKey.AdminUsers && it.query == coreQuery(current.users.query) }) readUsers()
                }
                InstanceAdminSection.Communities -> {
                    if (all || views.any { it is ViewKey.AdminCommunities && it.search == current.communities.search }) readCommunities()
                }
                InstanceAdminSection.Invites -> {
                    if (all || ViewKey.AdminInvites in views) readInvites()
                    if (all || ViewKey.Communities in views) readInviteCommunities()
                }
                InstanceAdminSection.Roles -> if (all || ViewKey.InstanceRoles in views) readRoles()
                InstanceAdminSection.Storage -> {
                    if (all || views.any { it is ViewKey.AdminStorage && it.minPercent.toInt() == current.storage.filter.minPercent }) readStorage()
                }
                InstanceAdminSection.Settings -> if (all || ViewKey.InstanceSettings in views) readSettings()
                InstanceAdminSection.SignIn -> if (all || ViewKey.InstanceSettings in views) readSignIn()
                null -> Unit
            }
            val open = current.openUserId
            if (open != null && (all || views.any { (it is ViewKey.AdminUser && it.userId == open) || (it is ViewKey.AdminUserRoles && it.userId == open) })) {
                readUser()
            }
            val community = current.openCommunityId
            if (community != null && (all || views.any { it is ViewKey.AdminCommunity && it.communityId == community })) readCommunity()
            val roleUsers = current.roles.usersRoleId
            if (roleUsers != null && (all || views.any { it is ViewKey.InstanceRoleUsers && it.roleId == roleUsers })) readRoleUsers()
        }
    }

    /** Core retries what failed; the read after it asks again. */
    fun retry() = readOpen()

    private fun readOpen() {
        when (state.value.section) {
            InstanceAdminSection.Dashboard -> readDashboard()
            InstanceAdminSection.Users -> readUsers()
            InstanceAdminSection.Communities -> readCommunities()
            InstanceAdminSection.Invites -> readInvites()
            InstanceAdminSection.Roles -> readRoles()
            InstanceAdminSection.Storage -> readStorage()
            InstanceAdminSection.Settings -> readSettings()
            InstanceAdminSection.SignIn -> readSignIn()
            null -> Unit
        }
        if (state.value.openUserId != null) readUser()
        if (state.value.openCommunityId != null) readCommunity()
        if (state.value.roles.usersRoleId != null) readRoleUsers()
    }

    // ----- dashboard -----------------------------------------------------------------------------

    private fun readDashboard() {
        synchronized(readLock) {
            val rights = state.value.rights ?: return
            if (!rights.dashboard) return
            val dashboard = backend.dashboard(rights)
            synchronized(lock) {
                if (state.value.section != InstanceAdminSection.Dashboard) return
                state.value = state.value.copy(dashboard = dashboard)
            }
        }
    }

    // ----- users ---------------------------------------------------------------------------------

    /**
     * Users picked from the list or the dashboard: no search, no filters. Not in [open], which also
     * runs after a rotation and on the way back from a user's page, where the filters stay.
     */
    fun startUsers() {
        synchronized(lock) {
            searchJob?.cancel()
            state.value = state.value.copy(users = state.value.users.copy(query = UsersQuery()))
        }
        // Users already open: nothing else will read again after the reset.
        if (state.value.section == InstanceAdminSection.Users) readUsers()
    }

    /** The dashboard's Banned tile: Users filtered to banned users, with no search or role filter. */
    fun openBannedUsers() {
        synchronized(lock) {
            state.value = state.value.copy(
                section = InstanceAdminSection.Users,
                users = state.value.users.copy(
                    query = UsersQuery(status = UsersStatusFilter.Banned),
                    moreError = null,
                ),
            )
        }
        readUsers()
    }

    fun setSearch(text: String): Unit = synchronized(lock) {
        state.value = state.value.copy(users = state.value.users.copy(query = state.value.users.query.copy(search = text)))
        searchJob?.cancel()
        searchJob = scope.launch {
            delay(SEARCH_DEBOUNCE_MS)
            readUsers()
        }
    }

    fun setStatus(status: UsersStatusFilter): Unit = synchronized(lock) {
        state.value = state.value.copy(users = state.value.users.copy(query = state.value.users.query.copy(status = status)))
    }.also { readUsers() }

    fun setRole(role: UsersRoleFilter): Unit = synchronized(lock) {
        state.value = state.value.copy(users = state.value.users.copy(query = state.value.users.query.copy(role = role)))
    }.also { readUsers() }

    private fun readUsers(): Unit = synchronized(readLock) {
        val rights = state.value.rights ?: return
        if (!rights.usersRead) return
        if (state.value.section != InstanceAdminSection.Users) return
        val query = state.value.users.query
        val read = backend.users(query, rights)
        synchronized(lock) {
            if (state.value.users.query != query) return
            state.value = state.value.copy(users = state.value.users.copy(rows = read.rows, more = read.more, loadingMore = false))
        }
    }

    fun loadMore() {
        val current = state.value.users
        if (!current.more || current.loadingMore) return
        synchronized(lock) { state.value = state.value.copy(users = current.copy(loadingMore = true, moreError = null)) }
        scope.launch {
            val failure = try {
                backend.loadMoreUsers(current.query)
                null
            } catch (error: CoreException) {
                error
            }
            synchronized(lock) {
                state.value = state.value.copy(
                    users = state.value.users.copy(moreError = failure?.let { failureText(it, InstanceAdminText.LOAD_MORE_FAILED) }),
                )
            }
            readUsers()
        }
    }

    private fun readUser() {
        synchronized(readLock) {
            val id = state.value.openUserId ?: return
            val user = backend.user(id)
            val roles = backend.userRoles(id)
            synchronized(lock) {
                if (state.value.openUserId != id) return
                val current = state.value.user
                // The role rows' own progress and failures survive a re-read.
                val merged = when (val fresh = roles) {
                    is Load.Ready -> Load.Ready(
                        fresh.value.copy(
                            held = fresh.value.held.map { role -> role.merge(current.roles, held = true) },
                            available = fresh.value.available.map { role -> role.merge(current.roles, held = false) },
                        ),
                    )
                    else -> fresh
                }
                val owner = (user as? Load.Ready)?.value?.isOwner == true
                val rolesWithOwner = when (merged) {
                    is Load.Ready -> Load.Ready(merged.value.copy(owner = owner))
                    else -> merged
                }
                state.value = state.value.copy(user = current.copy(user = user, roles = rolesWithOwner))
            }
        }
    }

    private fun InstanceRoleItem.merge(roles: Load<InstanceRolesModel>, held: Boolean): InstanceRoleItem {
        val old = ((roles as? Load.Ready)?.value?.let { if (held) it.held else it.available })?.firstOrNull { it.id == id }
        return copy(held = held, busy = old?.busy == true, error = old?.error)
    }

    fun askPanel(panel: UserPanel): Unit = synchronized(lock) {
        val page = state.value.user
        val quota = if (panel == UserPanel.Quota) {
            ((page.user as? Load.Ready)?.value?.storageQuotaBytes ?: 0L) / InstanceSettingsLimits.GIB
        } else {
            0L
        }
        state.value = state.value.copy(
            user = page.copy(
                panel = panel,
                error = null,
                password = if (panel == UserPanel.ResetPassword) "" else page.password,
                passwordVisible = if (panel == UserPanel.ResetPassword) false else page.passwordVisible,
                quota = if (panel == UserPanel.Quota) quota.toString() else page.quota,
            ),
        )
    }

    fun cancelPanel(): Unit = synchronized(lock) {
        if (state.value.user.busy) return
        state.value = state.value.copy(
            user = state.value.user.copy(panel = null, error = null, password = "", passwordVisible = false, quota = "", notice = null),
        )
    }

    fun setPassword(text: String): Unit = synchronized(lock) {
        state.value = state.value.copy(user = state.value.user.copy(password = text, error = null))
    }

    fun setPasswordVisible(visible: Boolean): Unit = synchronized(lock) {
        state.value = state.value.copy(user = state.value.user.copy(passwordVisible = visible))
    }

    /** A generated password fills the field and shows it; the clipboard is untouched. */
    fun generatePassword() {
        val page = state.value.user
        if (page.panel != UserPanel.ResetPassword || page.busy) return
        val generated = try {
            backend.generatePassword()
        } catch (error: CoreException) {
            synchronized(lock) {
                val current = state.value.user
                if (current.panel != UserPanel.ResetPassword) return
                state.value = state.value.copy(user = current.copy(error = InstanceAdminText.GENERATE_FAILED))
            }
            return
        }
        synchronized(lock) {
            val current = state.value.user
            if (current.panel != UserPanel.ResetPassword || current.busy) return
            state.value = state.value.copy(
                user = current.copy(password = generated, passwordVisible = true, error = null),
            )
        }
    }

    fun setUserQuotaText(text: String): Unit = synchronized(lock) {
        if (state.value.user.busy) return
        state.value = state.value.copy(user = state.value.user.copy(quota = text, error = null))
    }

    /** The open dialog's confirm: ban, delete, owner, a new password or a storage quota. */
    fun confirm() {
        val panel = state.value.user.panel ?: return
        val id = state.value.openUserId ?: return
        val page = state.value.user
        if (page.busy) return
        val row = page.user.readyRow()
        // Someone else banned them while this dialog was open: the Ban panel only ever bans, so
        // there is nothing to send; it closes and the row's refresh shows Unban.
        if (panel == UserPanel.Ban && row?.banned == true) {
            synchronized(lock) { state.value = state.value.copy(user = state.value.user.copy(panel = null, error = null)) }
            return
        }
        // The link went while this dialog was open (removed elsewhere): nothing to send.
        if (panel == UserPanel.RemoveLink && row != null && row.removeLink == null) {
            synchronized(lock) { state.value = state.value.copy(user = state.value.user.copy(panel = null, error = null)) }
            return
        }
        // Core says the action isn't offered (the rights went while the dialog was open): send nothing.
        if (row != null && row.actions.reason(panel) != null) return
        val action: suspend () -> Unit = when (panel) {
            UserPanel.Ban -> suspend { backend.banUser(id) }
            UserPanel.Delete -> suspend { backend.deleteUser(id) }
            UserPanel.RemoveLink -> suspend { backend.removeProviderLink(id) }
            UserPanel.Owner -> {
                val owner = row?.isOwner != true
                suspend { backend.setUserOwner(id, owner) }
            }
            UserPanel.ResetPassword -> {
                val password = page.password
                if (app.semaphorechat.android.screens.passwordError(password) != null || password.isEmpty()) return
                suspend { backend.resetUserPassword(id, password) }
            }
            UserPanel.Quota -> {
                if (app.semaphorechat.android.screens.storageQuotaError(page.quota) != null) return
                val bytes = app.semaphorechat.android.screens.storageQuotaBytes(page.quota) ?: return
                suspend { backend.setUserQuota(id, bytes) }
            }
        }
        send(action, panel, id)
    }

    /** Core's reason the row's [panel] action is off, if it gave one. */
    private fun UserActionsModel.reason(panel: UserPanel): String? = when (panel) {
        UserPanel.Ban -> ban
        UserPanel.Delete -> delete
        // Offered or not is the row's `removeLink`.
        UserPanel.RemoveLink -> null
        UserPanel.Owner -> setOwner
        UserPanel.ResetPassword -> resetPassword
        UserPanel.Quota -> setQuota
    }

    private fun Load<InstanceUserRow>.readyRow(): InstanceUserRow? = (this as? Load.Ready)?.value

    private fun send(action: suspend () -> Unit, panel: UserPanel, id: String) {
        synchronized(lock) {
            busyUsers += id
            state.value = state.value.copy(user = state.value.user.copy(busy = true, error = null, notice = null))
        }
        scope.launch {
            val failure = try {
                action()
                null
            } catch (error: CoreException) {
                error
            }
            val deleted = panel == UserPanel.Delete && failure == null
            synchronized(lock) {
                busyUsers -= id
                if (state.value.openUserId != id) return@launch
                val current = state.value.user
                val passwordSent = panel == UserPanel.ResetPassword && failure == null
                state.value = if (deleted) {
                    state.value.copy(openUserId = null, deletedUserId = id, user = UserPageModel())
                } else {
                    state.value.copy(
                        user = current.copy(
                            busy = false,
                            panel = if (failure == null) null else panel,
                            error = failure?.let { failureText(it, InstanceAdminText.LOAD_FAILED) },
                            notice = if (passwordSent) InstanceAdminText.PASSWORD_RESET else null,
                            // The typed password was sent: nothing keeps holding it.
                            password = if (passwordSent) "" else current.password,
                            passwordVisible = if (passwordSent) false else current.passwordVisible,
                        ),
                    )
                }
            }
            if (failure == null) {
                readUser()
                readUsers()
            }
        }
    }

    /** Unban asks nothing, as desktop's menu does. */
    fun unban() {
        val id = state.value.openUserId ?: return
        val row = state.value.user.user.readyRow() ?: return
        if (row.actions.unban != null || state.value.user.busy) return
        synchronized(lock) {
            busyUsers += id
            state.value = state.value.copy(user = state.value.user.copy(busy = true, error = null))
        }
        scope.launch {
            val failure = try {
                backend.unbanUser(id)
                null
            } catch (error: CoreException) {
                error
            }
            synchronized(lock) {
                busyUsers -= id
                if (state.value.openUserId != id) return@launch
                state.value = state.value.copy(user = state.value.user.copy(busy = false, error = failure?.let { failureText(it, InstanceAdminText.LOAD_FAILED) }))
            }
            if (failure == null) {
                readUser()
                readUsers()
            }
        }
    }

    /** One instance role given or taken; its row spins until core's lists show it. */
    fun toggleRole(roleId: String, held: Boolean) {
        val id = state.value.openUserId ?: return
        synchronized(lock) {
            // Core says roles aren't offered (the right went while the page stayed): send nothing.
            if (state.value.user.user.readyRow()?.actions?.roles != null) return
            val roles = (state.value.user.roles as? Load.Ready)?.value ?: return
            if ((if (held) roles.held else roles.available).any { it.id == roleId && it.busy }) return
            state.value = state.value.copy(user = state.value.user.copy(roles = Load.Ready(roles.withBusy(roleId, held, true, null))))
        }
        scope.launch {
            val failure = try {
                if (held) backend.unassignInstanceRole(id, roleId) else backend.assignInstanceRole(id, roleId)
                null
            } catch (error: CoreException) {
                error
            }
            synchronized(lock) {
                if (state.value.openUserId != id) return@launch
                val roles = (state.value.user.roles as? Load.Ready)?.value ?: return@launch
                state.value = state.value.copy(
                    user = state.value.user.copy(
                        roles = Load.Ready(roles.withBusy(roleId, held, false, failure?.let { InstanceAdminText.lastTryFailed(failureText(it, InstanceAdminText.LOAD_FAILED)) })),
                    ),
                )
            }
            readUser()
        }
    }

    private fun InstanceRolesModel.withBusy(roleId: String, isHeld: Boolean, busy: Boolean, error: String?): InstanceRolesModel = copy(
        held = if (isHeld) held.map { if (it.id == roleId) it.copy(busy = busy, error = error) else it } else held,
        available = if (isHeld) available else available.map { if (it.id == roleId) it.copy(busy = busy, error = error) else it },
    )

    // ----- communities ---------------------------------------------------------------------------

    fun setCommunitySearch(text: String): Unit = synchronized(lock) {
        state.value = state.value.copy(communities = state.value.communities.copy(search = text))
        communitySearchJob?.cancel()
        communitySearchJob = scope.launch {
            delay(SEARCH_DEBOUNCE_MS)
            readCommunities()
        }
    }

    private fun readCommunities() {
        synchronized(readLock) {
            val rights = state.value.rights ?: return
            if (!rights.communitiesRead) return
            if (state.value.section != InstanceAdminSection.Communities) return
            val search = state.value.communities.search
            val read = backend.adminCommunities(search)
            synchronized(lock) {
                if (state.value.communities.search != search) return
                state.value = state.value.copy(
                    communities = state.value.communities.copy(rows = read.rows, more = read.more, loadingMore = false),
                )
            }
        }
    }

    fun loadMoreCommunities() {
        val current = state.value.communities
        if (!current.more || current.loadingMore) return
        synchronized(lock) { state.value = state.value.copy(communities = current.copy(loadingMore = true, moreError = null)) }
        scope.launch {
            val failure = try {
                backend.loadMoreCommunities(current.search)
                null
            } catch (error: CoreException) {
                error
            }
            synchronized(lock) {
                state.value = state.value.copy(
                    communities = state.value.communities.copy(
                        moreError = failure?.let { failureText(it, InstanceAdminText.LOAD_MORE_COMMUNITIES_FAILED) },
                    ),
                )
            }
            readCommunities()
        }
    }

    /** A community's page opened: read it. Its own state survives a rotation. */
    fun openCommunity(communityId: String) {
        synchronized(lock) {
            if (state.value.openCommunityId == communityId) return
            state.value = state.value.copy(
                section = InstanceAdminSection.Communities,
                openCommunityId = communityId,
                deletedCommunityId = null,
                community = Load.Loading,
                confirmDeleteCommunity = null,
                deletePhrase = "",
                deletingCommunity = communityId in busyCommunities,
                communityError = communityErrors[communityId],
            )
        }
        readCommunity()
    }

    fun closeCommunity() {
        synchronized(lock) {
            state.value = state.value.copy(
                openCommunityId = null,
                community = Load.Loading,
                confirmDeleteCommunity = null,
                deletePhrase = "",
            )
        }
    }

    private fun readCommunity() {
        synchronized(readLock) {
            val id = state.value.openCommunityId ?: return
            val read = backend.community(id)
            synchronized(lock) {
                if (state.value.openCommunityId != id) return
                state.value = state.value.copy(community = read)
            }
        }
    }

    /** The detail page's Delete community row: ask, with the typed confirmation. */
    fun askDeleteCommunity(communityId: String) {
        val community = (state.value.community as? Load.Ready)?.value?.community ?: return
        if (community.id != communityId) return
        if (state.value.rights?.communitiesDelete != true) return
        if (communityId in busyCommunities) return
        synchronized(lock) {
            communityErrors.remove(communityId)
            state.value = state.value.copy(confirmDeleteCommunity = communityId, deletePhrase = "", communityError = null)
        }
    }

    fun setDeletePhrase(text: String): Unit = synchronized(lock) {
        state.value = state.value.copy(deletePhrase = text.take(200))
    }

    fun cancelDeleteCommunity(): Unit = synchronized(lock) {
        val id = state.value.confirmDeleteCommunity ?: return
        if (id in busyCommunities) return
        state.value = state.value.copy(confirmDeleteCommunity = null, deletePhrase = "")
    }

    /** The typed confirm: acts on the community the dialog showed, and only if it is still there. */
    fun confirmDeleteCommunity() {
        val id = state.value.confirmDeleteCommunity ?: return
        if (id in busyCommunities) return
        if (state.value.rights?.communitiesDelete != true) return
        val community = (state.value.community as? Load.Ready)?.value?.community
        if (community == null || community.id != id) return
        if (!confirmsCommunityName(state.value.deletePhrase, community.name)) return
        synchronized(lock) {
            busyCommunities += id
            communityErrors.remove(id)
            state.value = state.value.copy(deletingCommunity = true, communityError = null)
        }
        scope.launch {
            val failure = try {
                backend.forceDeleteCommunity(id)
                null
            } catch (error: CoreException) {
                error
            }
            synchronized(lock) {
                busyCommunities -= id
                val stillHere = state.value.openCommunityId == id
                if (failure == null) {
                    // The page the delete started on may be gone: only touch the open page if it is this one.
                    state.value = if (stillHere) {
                        state.value.copy(
                            openCommunityId = null,
                            deletedCommunityId = id,
                            community = Load.Loading,
                            confirmDeleteCommunity = null,
                            deletePhrase = "",
                            communityError = null,
                        )
                    } else {
                        state.value.copy(deletedCommunityId = id)
                    }
                } else if (stillHere) {
                    val message = failureText(failure, InstanceAdminText.DELETE_COMMUNITY_FAILED)
                    communityErrors[id] = message
                    state.value = state.value.copy(communityError = message)
                }
                state.value = state.value.copy(deletingCommunity = state.value.openCommunityId?.let { it in busyCommunities } == true)
            }
            if (failure == null) readCommunities() else readCommunity()
        }
    }

    // ----- instance roles ------------------------------------------------------------------------

    private fun readRoles() {
        synchronized(readLock) {
            val rights = state.value.rights ?: return
            if (!rights.rolesRead) {
                settlePendingRole()
                return
            }
            val read = backend.instanceRoles()
            synchronized(lock) {
                val rows = when (val fresh = read.rows) {
                    is Load.Ready -> Load.Ready(
                        fresh.value.map { row ->
                            row.copy(busy = row.id in busyRoles, error = roleDeleteErrors[row.id])
                        },
                    )
                    else -> fresh
                }
                // An editor nothing was changed in follows its role: what it opened on may have been an old read.
                val editor = state.value.roles.editor
                val role = (rows as? Load.Ready)?.value?.firstOrNull { it.id == editor?.roleId }
                val follows = editor != null && role != null && !editor.busy && !editor.isDirty()
                state.value = state.value.copy(
                    roles = state.value.roles.copy(
                        rows = rows,
                        grantable = read.grantable,
                        groups = read.groups,
                        editor = if (follows) {
                            editor!!.copy(
                                isDefault = role!!.isDefault,
                                editable = role.editable,
                                name = role.name,
                                originalName = role.name,
                                actions = role.actions.toSet(),
                                originalActions = role.actions.toSet(),
                            )
                        } else {
                            editor
                        },
                    ),
                )
            }
            settlePendingRole()
        }
    }

    /**
     * A role page that opened before the list answered gets its answer once, here: the editor if the
     * list holds the role, otherwise nothing (the page leaves: the role is gone, or the list failed
     * and says so). It never asks again, so a missing role cannot loop.
     */
    private fun settlePendingRole() {
        synchronized(lock) {
            val pending = pendingRole ?: return
            // Core has not answered yet: the next read settles it.
            if (state.value.roles.rows is Load.Loading) return
            pendingRole = null
            val role = (state.value.roles.rows as? Load.Ready)?.value?.firstOrNull { it.id == pending.first }
            val editor = role?.let { editorFor(it) }
            state.value = state.value.copy(
                roles = state.value.roles.copy(editor = editor, editorLoading = false, confirmDelete = null),
            )
        }
    }

    /** The role's page opened ([roleId] null with [isNew]: Create role). */
    fun openRole(roleId: String?, isNew: Boolean) {
        if (!isNew && roleId == null) return
        // A recreation reopens the page that is already open: its draft stays.
        state.value.roles.editor?.let { open ->
            if (!state.value.roles.editorLoading && open.roleId == roleId && (open.roleId != null || (isNew && open.isNew))) return
        }
        synchronized(lock) { state.value = state.value.copy(section = InstanceAdminSection.Roles, roles = state.value.roles.copy(notice = null)) }
        val current = state.value.roles
        val role = if (isNew) null else (current.rows as? Load.Ready)?.value?.firstOrNull { it.id == roleId }
        if (!isNew && role == null) {
            pendingRole = roleId!! to false
            synchronized(lock) { state.value = state.value.copy(roles = current.copy(editor = null, editorLoading = true)) }
            readRoles()
            return
        }
        val editor = editorFor(role)
        synchronized(lock) {
            state.value = state.value.copy(
                roles = state.value.roles.copy(
                    editor = editor,
                    editorLoading = false,
                    confirmDelete = null,
                ),
            )
        }
    }

    private fun editorFor(role: InstanceRoleRow?): InstanceRoleEditor {
        val page = state.value.roles
        val key = role?.id ?: NEW_ROLE_KEY
        return if (role == null) {
            InstanceRoleEditor(
                groups = page.groups,
                grantable = page.grantable,
                busy = key in busyRoles,
            )
        } else {
            InstanceRoleEditor(
                roleId = role.id,
                isDefault = role.isDefault,
                editable = role.editable,
                name = role.name,
                originalName = role.name,
                actions = role.actions.toSet(),
                originalActions = role.actions.toSet(),
                groups = page.groups,
                grantable = page.grantable,
                busy = key in busyRoles,
            )
        }
    }

    fun closeRole() {
        pendingRole = null
        synchronized(lock) {
            state.value = state.value.copy(roles = state.value.roles.copy(editor = null, editorLoading = false))
        }
    }

    fun setRoleName(text: String): Unit = synchronized(lock) {
        val editor = state.value.roles.editor ?: return
        if (editor.busy || editor.isDefault || !editor.editable) return
        state.value = state.value.copy(
            roles = state.value.roles.copy(editor = editor.copy(name = text.take(ROLE_NAME_MAX + 20), touched = true, error = null, flagged = false)),
        )
    }

    fun toggleRoleAction(action: String, on: Boolean): Unit = synchronized(lock) {
        val editor = state.value.roles.editor ?: return
        if (editor.busy || !editor.editable || action !in editor.grantable) return
        val actions = if (on) editor.actions + action else editor.actions - action
        state.value = state.value.copy(
            roles = state.value.roles.copy(editor = editor.copy(actions = actions, touched = true, error = null, flagged = false)),
        )
    }

    fun flagRole(): Unit = synchronized(lock) {
        val editor = state.value.roles.editor ?: return
        state.value = state.value.copy(roles = state.value.roles.copy(editor = editor.copy(flagged = true)))
    }

    /** The editor back to the saved role (or an empty new one). */
    fun resetRole() {
        synchronized(lock) {
            val editor = state.value.roles.editor ?: return
            if (editor.busy) return
            val reset = editor.copy(
                name = editor.originalName.orEmpty(), actions = editor.originalActions, touched = false, error = null, flagged = false,
            )
            state.value = state.value.copy(roles = state.value.roles.copy(editor = reset))
        }
        // The role may have changed under the edits: untouched now, the editor follows it.
        readRoles()
    }

    fun toggleRoleGroup(label: String): Unit = synchronized(lock) {
        val editor = state.value.roles.editor ?: return
        if (editor.busy || !editor.editable) return
        val group = editor.groups.firstOrNull { it.label == label } ?: return
        state.value = state.value.copy(roles = state.value.roles.copy(editor = editor.toggleGroup(group)))
    }

    fun saveRole() {
        val editor = state.value.roles.editor ?: return
        if (state.value.rights?.rolesWrite != true || !editor.editable) return
        val key = editor.roleId ?: NEW_ROLE_KEY
        if (key in busyRoles) return
        if (editor.problem() != null || !editor.isDirty()) {
            // Say why: the bar shows the problem once the editor counts as touched.
            if (editor.problem() != null && !editor.touched) {
                synchronized(lock) { state.value = state.value.copy(roles = state.value.roles.copy(editor = editor.copy(touched = true))) }
            }
            return
        }
        val draft = editor.draft()
        val roleId = editor.roleId
        synchronized(lock) {
            busyRoles += key
            state.value = state.value.copy(roles = state.value.roles.copy(editor = editor.copy(busy = true, error = null)))
        }
        scope.launch {
            var merged = false
            val failure = try {
                if (roleId == null) backend.createInstanceRole(draft) else merged = backend.updateInstanceRole(roleId, draft)
                null
            } catch (error: CoreException) {
                error
            }
            synchronized(lock) {
                busyRoles -= key
                val current = state.value.roles.editor
                state.value = state.value.copy(
                    roles = state.value.roles.copy(
                        notice = if (merged) RoleText.MERGED else state.value.roles.notice,
                        editor = when {
                            // Only the editor this save came from: another role's page may be open by now.
                            current == null || (current.roleId ?: NEW_ROLE_KEY) != key -> current
                            failure == null -> null
                            else -> current.copy(busy = false, error = failureText(failure, InstanceAdminText.ROLE_SAVE_FAILED))
                        },
                    ),
                )
            }
            readRoles()
        }
    }

    fun askDeleteRole(roleId: String) {
        val role = (state.value.roles.rows as? Load.Ready)?.value?.firstOrNull { it.id == roleId } ?: return
        if (state.value.rights?.rolesWrite != true) return
        if (!role.deletable || roleId in busyRoles) return
        synchronized(lock) {
            roleDeleteErrors.remove(roleId)
            state.value = state.value.copy(roles = state.value.roles.copy(confirmDelete = roleId))
        }
    }

    fun cancelDeleteRole(): Unit = synchronized(lock) {
        val id = state.value.roles.confirmDelete ?: return
        if (id in busyRoles) return
        state.value = state.value.copy(roles = state.value.roles.copy(confirmDelete = null))
    }

    fun confirmDeleteRole() {
        val id = state.value.roles.confirmDelete ?: return
        if (id in busyRoles) return
        if (state.value.rights?.rolesWrite != true) return
        val role = (state.value.roles.rows as? Load.Ready)?.value?.firstOrNull { it.id == id } ?: return
        if (!role.deletable) return
        synchronized(lock) {
            busyRoles += id
            roleDeleteErrors.remove(id)
            markRoleRow(id, busy = true, error = null)
        }
        scope.launch {
            val failure = try {
                backend.deleteInstanceRole(id)
                null
            } catch (error: CoreException) {
                error
            }
            synchronized(lock) {
                busyRoles -= id
                if (failure == null) {
                    val page = state.value.roles
                    // The page of the deleted role leaves with it.
                    state.value = state.value.copy(
                        roles = page.copy(
                            confirmDelete = null,
                            editor = if (page.editor?.roleId == id) null else page.editor,
                        ),
                    )
                    markRoleRow(id, busy = false, error = null)
                } else {
                    val message = failureText(failure, InstanceAdminText.ROLE_DELETE_FAILED)
                    roleDeleteErrors[id] = message
                    markRoleRow(id, busy = false, error = message)
                }
            }
            readRoles()
        }
    }

    /** A role row's busy and refusal now, without waiting for the list's next read. Call under the lock. */
    private fun markRoleRow(id: String, busy: Boolean, error: String?) {
        val page = state.value.roles
        val rows = page.rows as? Load.Ready ?: return
        state.value = state.value.copy(
            roles = page.copy(rows = Load.Ready(rows.value.map { if (it.id == id) it.copy(busy = busy, error = error) else it })),
        )
    }

    /** Who holds [roleId]: the dialog over the roles list. */
    fun openRoleUsers(roleId: String) {
        synchronized(lock) {
            state.value = state.value.copy(roles = state.value.roles.copy(usersRoleId = roleId, users = Load.Loading))
        }
        readRoleUsers()
    }

    fun closeRoleUsers(): Unit = synchronized(lock) {
        state.value = state.value.copy(roles = state.value.roles.copy(usersRoleId = null))
    }

    private fun readRoleUsers() {
        synchronized(readLock) {
            val id = state.value.roles.usersRoleId ?: return
            if (state.value.rights?.rolesRead != true) return
            val read = backend.roleUsers(id)
            synchronized(lock) {
                if (state.value.roles.usersRoleId != id) return
                state.value = state.value.copy(roles = state.value.roles.copy(users = read))
            }
        }
    }

    // ----- storage -------------------------------------------------------------------------------

    /** The dashboard's storage item: the page, with the usage filter it asked for. */
    fun openStorage(minPercent: Int) {
        val filter = StorageFilter.entries.firstOrNull { it.minPercent == minPercent } ?: StorageFilter.Everyone
        synchronized(lock) {
            state.value = state.value.copy(section = InstanceAdminSection.Storage, storage = state.value.storage.copy(filter = filter))
        }
        readStorage()
    }

    fun setStorageFilter(filter: StorageFilter) {
        synchronized(lock) {
            if (state.value.storage.filter == filter) return
            state.value = state.value.copy(storage = state.value.storage.copy(filter = filter))
        }
        readStorage()
    }

    private fun readStorage() {
        synchronized(readLock) {
            val rights = state.value.rights ?: return
            if (!rights.storage) return
            if (state.value.section != InstanceAdminSection.Storage) return
            val filter = state.value.storage.filter
            val read = backend.storage(filter.minPercent)
            synchronized(lock) {
                if (state.value.storage.filter != filter) return
                val rows = when (val fresh = read.rows) {
                    is Load.Ready -> Load.Ready(
                        fresh.value.map { row ->
                            row.copy(busy = row.userId in recalculating, error = storageErrors[row.userId])
                        },
                    )
                    else -> fresh
                }
                state.value = state.value.copy(
                    storage = state.value.storage.copy(rows = rows, total = read.total, more = read.more, loadingMore = false),
                )
            }
        }
    }

    fun loadMoreStorage() {
        val current = state.value.storage
        if (!current.more || current.loadingMore) return
        synchronized(lock) { state.value = state.value.copy(storage = current.copy(loadingMore = true, moreError = null)) }
        scope.launch {
            val failure = try {
                backend.loadMoreStorage(current.filter.minPercent)
                null
            } catch (error: CoreException) {
                error
            }
            synchronized(lock) {
                state.value = state.value.copy(
                    storage = state.value.storage.copy(
                        moreError = failure?.let { failureText(it, InstanceAdminText.LOAD_MORE_STORAGE_FAILED) },
                    ),
                )
            }
            readStorage()
        }
    }

    /** The user's choices sheet: their quota, or a recount of their files. */
    fun openStorageActions(userId: String) {
        val row = (state.value.storage.rows as? Load.Ready)?.value?.firstOrNull { it.userId == userId } ?: return
        if (state.value.rights?.storage != true) return
        synchronized(lock) {
            state.value = state.value.copy(storage = state.value.storage.copy(actionsFor = row.userId))
        }
    }

    fun closeStorageActions(): Unit = synchronized(lock) {
        state.value = state.value.copy(storage = state.value.storage.copy(actionsFor = null))
    }

    fun askQuota(userId: String) {
        val row = (state.value.storage.rows as? Load.Ready)?.value?.firstOrNull { it.userId == userId } ?: return
        if (state.value.rights?.storage != true) return
        if (state.value.storage.quotaBusy) return
        synchronized(lock) {
            storageErrors.remove(userId)
            state.value = state.value.copy(
                storage = state.value.storage.copy(
                    quotaFor = userId,
                    quotaText = (row.quotaBytes / InstanceSettingsLimits.GIB).toString(),
                    quotaError = null,
                ),
            )
        }
    }

    fun setQuotaText(text: String): Unit = synchronized(lock) {
        val page = state.value.storage
        if (page.quotaBusy) return
        state.value = state.value.copy(storage = page.copy(quotaText = text, quotaError = null))
    }

    fun cancelQuota(): Unit = synchronized(lock) {
        if (state.value.storage.quotaBusy) return
        state.value = state.value.copy(storage = state.value.storage.copy(quotaFor = null, quotaText = "", quotaError = null))
    }

    fun saveQuota() {
        val page = state.value.storage
        val userId = page.quotaFor ?: return
        if (page.quotaBusy) return
        if (state.value.rights?.storage != true) return
        if (storageQuotaError(page.quotaText) != null) return
        val bytes = storageQuotaBytes(page.quotaText) ?: return
        synchronized(lock) {
            state.value = state.value.copy(storage = state.value.storage.copy(quotaBusy = true, quotaError = null))
        }
        scope.launch {
            val failure = try {
                backend.setUserQuota(userId, bytes)
                null
            } catch (error: CoreException) {
                error
            }
            synchronized(lock) {
                if (failure == null) {
                    state.value = state.value.copy(storage = state.value.storage.copy(quotaFor = null, quotaText = "", quotaBusy = false, quotaError = null))
                } else {
                    storageErrors[userId] = failureText(failure, InstanceAdminText.STORAGE_QUOTA_FAILED)
                    state.value = state.value.copy(
                        storage = state.value.storage.copy(quotaBusy = false, quotaError = failureText(failure, InstanceAdminText.STORAGE_QUOTA_FAILED)),
                    )
                }
            }
            if (failure == null) {
                readStorage()
                if (state.value.openUserId != null) readUser()
                readUsers()
            }
        }
    }

    fun recalculate(userId: String) {
        if (state.value.rights?.storage != true) return
        if (userId in recalculating) return
        synchronized(lock) {
            recalculating += userId
            storageErrors.remove(userId)
            val rows = state.value.storage.rows
            if (rows is Load.Ready) {
                state.value = state.value.copy(
                    storage = state.value.storage.copy(
                        rows = Load.Ready(rows.value.map { row -> if (row.userId == userId) row.copy(busy = true, error = null) else row }),
                    ),
                )
            }
        }
        scope.launch {
            val failure = try {
                backend.recalculateStorage(userId)
                null
            } catch (error: CoreException) {
                error
            }
            synchronized(lock) {
                recalculating -= userId
                if (failure != null) storageErrors[userId] = failureText(failure, InstanceAdminText.STORAGE_RECALCULATE_FAILED)
            }
            readStorage()
        }
    }

    // ----- invites -------------------------------------------------------------------------------

    private fun readInvites() {
        synchronized(readLock) {
            val rights = state.value.rights ?: return
            if (!rights.invitesRead) return
            val invites = backend.invites(rights)
            synchronized(lock) {
                if (state.value.section != InstanceAdminSection.Invites) return
                val current = state.value.invites
                val merged = when (val fresh = invites) {
                    is Load.Ready -> Load.Ready(fresh.value.map { row ->
                        val old = (current.invites as? Load.Ready)?.value?.firstOrNull { it.code == row.code }
                        row.copy(deleting = old?.deleting == true)
                    })
                    else -> fresh
                }
                state.value = state.value.copy(invites = current.copy(invites = merged))
            }
        }
    }

    fun openCreate() {
        synchronized(readLock) {
            val read = backend.communities()
            synchronized(lock) {
                state.value = state.value.copy(
                    invites = state.value.invites.copy(
                        create = InviteCreateModel(
                            communities = read.choices,
                            communitiesState = read.state,
                            picked = defaultInvitePicks(read.choices),
                        ),
                        error = null,
                        createdLink = null,
                    ),
                )
            }
        }
    }

    /** The admin's communities changed while the dialog is open: fill them in, with the default picks unless they chose. */
    private fun readInviteCommunities() {
        synchronized(readLock) {
            if (state.value.invites.create == null) return
            val read = backend.communities()
            synchronized(lock) {
                val create = state.value.invites.create ?: return
                val picked = if (create.pickedByHand) create.picked else defaultInvitePicks(read.choices)
                state.value = state.value.copy(
                    invites = state.value.invites.copy(
                        create = create.copy(communities = read.choices, communitiesState = read.state, picked = picked),
                    ),
                )
            }
        }
    }

    fun closeCreate() = synchronized(lock) {
        if (state.value.invites.create?.busy == true) return
        state.value = state.value.copy(invites = state.value.invites.copy(create = null))
    }

    fun setCreateMaxUses(text: String) = synchronized(lock) {
        val create = state.value.invites.create ?: return
        state.value = state.value.copy(invites = state.value.invites.copy(create = create.copy(maxUses = text, error = null)))
    }

    fun setCreateExpiry(expiry: InviteExpiryChoice) = synchronized(lock) {
        val create = state.value.invites.create ?: return
        state.value = state.value.copy(invites = state.value.invites.copy(create = create.copy(expiry = expiry)))
    }

    fun toggleCommunity(id: String, on: Boolean) = synchronized(lock) {
        val create = state.value.invites.create ?: return
        val picked = if (on) create.picked + id else create.picked - id
        state.value = state.value.copy(invites = state.value.invites.copy(create = create.copy(picked = picked, pickedByHand = true, error = null)))
    }

    fun submitCreate() {
        val create = state.value.invites.create ?: return
        if (create.busy || create.communitiesLoading || state.value.rights?.invitesCreate != true) return
        val maxUses = parseMaxUses(create.maxUses).getOrElse { return }
        synchronized(lock) { state.value = state.value.copy(invites = state.value.invites.copy(create = create.copy(busy = true, error = null))) }
        scope.launch {
            var created: String? = null
            val failure = try {
                created = backend.createInvite(
                    InviteDraftValues(
                        communityIds = create.communities.map { it.id }.filter { it in create.picked },
                        maxUses = maxUses,
                        validUntilMs = create.expiry.validUntil(backend.now()),
                    ),
                )
                null
            } catch (error: CoreException) {
                error
            }
            val link = created?.takeIf { failure == null }?.let(backend::inviteLink)
            synchronized(lock) {
                val open = state.value.invites.create ?: return@launch
                if (failure != null) {
                    state.value = state.value.copy(
                        invites = state.value.invites.copy(
                            create = open.copy(busy = false, error = failureText(failure, InstanceAdminText.LOAD_FAILED)),
                        ),
                    )
                } else {
                    val shown = state.value.section == InstanceAdminSection.Invites
                    val copyLink = if (shown) link else null
                    val current = state.value.invites
                    state.value = state.value.copy(
                        invites = current.copy(
                            create = null,
                            copied = if (copyLink != null) created ?: current.copied else current.copied,
                            createdLink = copyLink,
                        ),
                    )
                }
            }
            if (failure == null) readInvites()
        }
    }

    /** The host copied [InstanceInvitesPage.createdLink]: clear it so it is never copied twice. */
    fun consumeCreatedLink(): Unit = synchronized(lock) {
        if (state.value.invites.createdLink == null) return
        state.value = state.value.copy(invites = state.value.invites.copy(createdLink = null))
    }

    fun markCopied(code: String) = synchronized(lock) {
        // The check mark stays until another invite is copied, as desktop's "Copied!" does.
        state.value = state.value.copy(invites = state.value.invites.copy(copied = code))
    }

    fun askDelete(code: String) = synchronized(lock) {
        state.value = state.value.copy(invites = state.value.invites.copy(confirmDelete = code, error = null))
    }

    fun cancelDelete() = synchronized(lock) {
        if (state.value.invites.deleting) return
        state.value = state.value.copy(invites = state.value.invites.copy(confirmDelete = null, error = null))
    }

    fun confirmDelete() {
        val code = state.value.invites.confirmDelete ?: return
        if (state.value.invites.deleting || state.value.rights?.invitesDelete != true) return
        synchronized(lock) {
            state.value = state.value.copy(invites = state.value.invites.copy(deleting = true, error = null))
        }
        scope.launch {
            val failure = try {
                backend.deleteInvite(code)
                null
            } catch (error: CoreException) {
                error
            }
            synchronized(lock) {
                state.value = state.value.copy(
                    invites = state.value.invites.copy(
                        deleting = false,
                        confirmDelete = if (failure == null) null else code,
                        error = failure?.let { failureText(it, InstanceAdminText.LOAD_FAILED) },
                    ),
                )
            }
            if (failure == null) readInvites()
        }
    }

    // ----- sign-in -------------------------------------------------------------------------------

    private fun readSignIn() {
        synchronized(readLock) {
            if (state.value.rights?.signIn != true) return
            val read = backend.signInSettings()
            val page = read.copy(codeSwitch = read.codeSwitch?.copy(error = codeSwitchError))
            synchronized(lock) {
                if (state.value.section != InstanceAdminSection.SignIn) return
                state.value = state.value.copy(signIn = page)
            }
        }
    }

    /**
     * Why the switch's last change was refused, until the page is left. Core keeps one failure for
     * every instance-settings save, so its own would show another page's here.
     */
    @Volatile
    private var codeSwitchError: String? = null

    /** The "Sign in with a code" switch. Core says whether it is on or busy. */
    fun setCodeSignIn(on: Boolean) {
        val switch = state.value.signIn?.codeSwitch ?: return
        if (switch.busy || switch.on == on) return
        codeSwitchError = null
        scope.launch {
            try {
                backend.setCodeSignIn(on)
            } catch (failure: CoreException) {
                codeSwitchError = failureText(failure, InstanceSettingsText.SAVE_FAILED)
            }
            readSignIn()
        }
    }

    // ----- instance settings ---------------------------------------------------------------------

    private fun readSettings() {
        synchronized(readLock) {
            val rights = state.value.rights ?: return
            if (!rights.settingsRead) return
            val load = backend.settings()
            synchronized(lock) {
                if (state.value.section != InstanceAdminSection.Settings) return
                when (load) {
                    is Load.Failed -> state.value = state.value.copy(settings = load)
                    Load.Loading -> if (base == null) state.value = state.value.copy(settings = Load.Loading)
                    is Load.Ready -> {
                        val values = load.value
                        val current = base
                        val form = (state.value.settings as? Load.Ready)?.value
                        val untouched = current == null || form == null || form.untouched(current)
                        if (untouched) {
                            val keepSaved = form?.saved == true
                            base = values
                            state.value = state.value.copy(settings = Load.Ready(formOf(values, rights, saved = keepSaved)))
                        } else {
                            state.value = state.value.copy(settings = Load.Ready(form.copy(canWrite = rights.settingsWrite)))
                        }
                    }
                }
            }
        }
    }

    fun changeField(field: SettingsField, value: String) = synchronized(lock) {
        val ready = state.value.settings as? Load.Ready ?: return
        val form = ready.value
        if (!form.canWrite || form.saving) return
        val next = when (field) {
            SettingsField.Name -> form.copy(name = value.take(InstanceSettingsLimits.NAME_MAX + 20))
            SettingsField.Description -> form.copy(description = value.take(InstanceSettingsLimits.DESCRIPTION_MAX + 50))
            SettingsField.Quota -> form.copy(quotaGb = value)
            SettingsField.MaxFile -> form.copy(maxFileMb = value)
        }
        state.value = state.value.copy(settings = Load.Ready(next.checked().copy(saved = false, saveError = null, flagged = false)))
    }

    fun setRegistration(choice: RegistrationChoice) = synchronized(lock) {
        val ready = state.value.settings as? Load.Ready ?: return
        val form = ready.value
        if (!form.canWrite || form.saving) return
        state.value = state.value.copy(settings = Load.Ready(form.copy(registration = choice, saved = false, saveError = null, flagged = false).checked()))
    }

    fun flagSettings(): Unit = synchronized(lock) {
        val form = (state.value.settings as? Load.Ready)?.value ?: return
        state.value = state.value.copy(settings = Load.Ready(form.copy(flagged = true)))
    }

    /** The form back to the saved values. */
    fun resetSettings(): Unit = synchronized(lock) {
        val form = (state.value.settings as? Load.Ready)?.value ?: return
        val values = base ?: return
        if (form.saving) return
        state.value = state.value.copy(settings = Load.Ready(formOf(values, state.value.rights ?: InstanceRights(), saved = false)))
    }

    fun saveSettings() {
        val ready = state.value.settings as? Load.Ready ?: return
        val form = ready.value
        if (!form.canWrite || form.saving || !form.dirty || form.errors.isNotEmpty()) return
        val savedBase = base ?: return
        val patch = SettingsPatchValues(
            name = form.name.takeIf { it != savedBase.name },
            description = form.description.takeIf { it != savedBase.description },
            registration = form.registration.takeIf { it != savedBase.registration },
            quotaBytes = app.semaphorechat.android.screens.parseWhole(form.quotaGb)?.let { it * InstanceSettingsLimits.GIB }?.takeIf { it != gbBytes(savedBase.quotaGb) },
            maxFileBytes = app.semaphorechat.android.screens.parseWhole(form.maxFileMb)?.let { it * InstanceSettingsLimits.MIB }?.takeIf { it != mbBytes(savedBase.maxFileMb) },
        )
        synchronized(lock) { state.value = state.value.copy(settings = Load.Ready(form.copy(saving = true, saveError = null, saved = false))) }
        scope.launch {
            val failure = try {
                backend.updateSettings(patch)
                null
            } catch (error: CoreException) {
                error
            }
            synchronized(lock) {
                val current = (state.value.settings as? Load.Ready)?.value ?: return@launch
                if (failure == null) {
                    val values = SettingsValues(form.name, form.description, form.registration, form.quotaGb, form.maxFileMb)
                    base = values
                            state.value = state.value.copy(settings = Load.Ready(formOf(values, state.value.rights ?: InstanceRights(), saved = true)))
                } else {
                    state.value = state.value.copy(settings = Load.Ready(current.copy(saving = false, saveError = failureText(failure, InstanceSettingsText.SAVE_FAILED))))
                }
            }
            readSettings()
        }
    }

    private fun gbBytes(text: String) = app.semaphorechat.android.screens.parseWhole(text)?.times(InstanceSettingsLimits.GIB) ?: -1
    private fun mbBytes(text: String) = app.semaphorechat.android.screens.parseWhole(text)?.times(InstanceSettingsLimits.MIB) ?: -1

    private fun InstanceSettingsForm.checked(): InstanceSettingsForm = copy(
        errors = buildMap {
            settingsNameError(name)?.let { put(SettingsField.Name, it) }
            settingsDescriptionError(description)?.let { put(SettingsField.Description, it) }
            settingsQuotaError(quotaGb)?.let { put(SettingsField.Quota, it) }
            settingsMaxFileError(maxFileMb)?.let { put(SettingsField.MaxFile, it) }
        },
        dirty = isDirty(),
    )

    private fun InstanceSettingsForm.isDirty(): Boolean =
        name != baseName || description != baseDescription || registration != baseRegistration || quotaGb != baseQuotaGb || maxFileMb != baseMaxFileMb

    private fun InstanceSettingsForm.untouched(values: SettingsValues): Boolean =
        name == values.name && description == values.description && registration == values.registration &&
            quotaGb == values.quotaGb && maxFileMb == values.maxFileMb

    private fun formOf(values: SettingsValues, rights: InstanceRights, saved: Boolean): InstanceSettingsForm =
        InstanceSettingsForm(
            name = values.name,
            description = values.description,
            registration = values.registration,
            quotaGb = values.quotaGb,
            maxFileMb = values.maxFileMb,
            canWrite = rights.settingsWrite,
            saved = saved,
            baseName = values.name,
            baseDescription = values.description,
            baseRegistration = values.registration,
            baseQuotaGb = values.quotaGb,
            baseMaxFileMb = values.maxFileMb,
        ).checked()

    /** The session ended, or another account or server came: back to the state before any read. */
    fun reset(): Unit = synchronized(lock) {
        codeSwitchError = null
        searchJob?.cancel()
        searchJob = null
        communitySearchJob?.cancel()
        communitySearchJob = null
        busyUsers.clear()
        busyCommunities.clear()
        communityErrors.clear()
        busyRoles.clear()
        roleDeleteErrors.clear()
        recalculating.clear()
        storageErrors.clear()
        pendingRole = null
        base = null
        state.value = InstanceAdminState()
    }

    private companion object {
        const val SEARCH_DEBOUNCE_MS = 300L
        const val NEW_ROLE_KEY = "new"
    }
}
