// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.AttentionLevel
import app.semaphorechat.android.screens.AttentionRow
import app.semaphorechat.android.screens.AttentionTarget
import app.semaphorechat.android.screens.DashboardModel
import app.semaphorechat.android.screens.DashboardStorage
import app.semaphorechat.android.screens.InfoLine
import app.semaphorechat.android.screens.InstanceAdminSection
import app.semaphorechat.android.screens.InstanceAdminText
import app.semaphorechat.android.screens.InstanceInviteRow
import app.semaphorechat.android.screens.InstanceInviteStatus
import app.semaphorechat.android.screens.InstanceInvitesPage
import app.semaphorechat.android.screens.InstanceRoleItem
import app.semaphorechat.android.screens.InstanceRolesModel
import app.semaphorechat.android.screens.InstanceRights
import app.semaphorechat.android.screens.InstanceSettingsForm
import app.semaphorechat.android.screens.InstanceSettingsLimits
import app.semaphorechat.android.screens.InstanceSettingsText
import app.semaphorechat.android.screens.InstanceUserRow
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
import app.semaphorechat.android.screens.contains
import app.semaphorechat.android.screens.UsersQuery
import app.semaphorechat.android.screens.UsersRoleFilter
import app.semaphorechat.android.screens.UsersStatusFilter
import app.semaphorechat.android.screens.parseMaxUses
import app.semaphorechat.android.screens.settingsDescriptionError
import app.semaphorechat.android.screens.settingsMaxFileError
import app.semaphorechat.android.screens.settingsNameError
import app.semaphorechat.android.screens.settingsQuotaError
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.errorText
import app.semaphorechat.android.screens.fileSizeText
import app.semaphorechat.android.screens.validUntil
import java.time.ZoneId
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import uniffi.semaphore.AdminDashboardView
import uniffi.semaphore.AdminInvitesView
import uniffi.semaphore.AdminNotAllowed
import uniffi.semaphore.AdminPage
import uniffi.semaphore.AdminUserQuery
import uniffi.semaphore.AdminUserRolesView
import uniffi.semaphore.AdminUserRow
import uniffi.semaphore.AdminUsersView
import uniffi.semaphore.AttentionId
import uniffi.semaphore.AttentionSeverity
import uniffi.semaphore.AttentionTarget as CoreAttentionTarget
import uniffi.semaphore.CoreException
import uniffi.semaphore.InstanceAdminCaps
import uniffi.semaphore.InstanceInviteDraft
import uniffi.semaphore.InstanceInviteRow as CoreInstanceInviteRow
import uniffi.semaphore.InstancePermissionsView
import uniffi.semaphore.InstanceSettingsPatch
import uniffi.semaphore.InstanceSettingsView
import uniffi.semaphore.LoadState
import uniffi.semaphore.RegistrationMode
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey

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
    suspend fun deleteUser(userId: String)
    suspend fun assignInstanceRole(userId: String, roleId: String)
    suspend fun unassignInstanceRole(userId: String, roleId: String)
    fun invites(rights: InstanceRights): Load<List<InstanceInviteRow>>
    suspend fun createInvite(draft: InviteDraftValues): String
    suspend fun deleteInvite(code: String)
    fun inviteLink(code: String): String?
    fun communities(): List<InviteCommunityChoice>
    fun settings(): Load<SettingsValues>
    suspend fun updateSettings(patch: SettingsPatchValues)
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
            )
        }
    } else {
        null
    }

private fun AdminPage.section(): InstanceAdminSection? = when (this) {
    AdminPage.DASHBOARD -> InstanceAdminSection.Dashboard
    AdminPage.USERS -> InstanceAdminSection.Users
    AdminPage.INVITES -> InstanceAdminSection.Invites
    AdminPage.SETTINGS -> InstanceAdminSection.Settings
    AdminPage.COMMUNITIES, AdminPage.ROLES, AdminPage.STORAGE -> null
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

/** A tile's number: grouped below a million, else compact with one decimal ("1.2M"), as the web. */
internal fun countLabel(count: Long): String {
    if (count < 1_000_000) return grouped(count)
    val units = listOf(1e6 to "M", 1e9 to "B", 1e12 to "T")
    var unit = 0
    while (unit + 1 < units.size && count >= units[unit + 1].first) unit++
    var scaled = Math.round(count / units[unit].first * 10.0) / 10.0
    if (scaled >= 1000 && unit + 1 < units.size) {
        unit++
        scaled = Math.round(count / units[unit].first * 10.0) / 10.0
    }
    return "$scaled${units[unit].second}"
}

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
            StatTile(StatKind.Communities, InstanceAdminText.TILE_COMMUNITIES, countLabel(it.totalCommunities.toLong()), null),
            StatTile(StatKind.Channels, InstanceAdminText.TILE_CHANNELS, countLabel(it.totalChannels.toLong()), null),
            StatTile(StatKind.Messages, InstanceAdminText.TILE_MESSAGES, countLabel(it.totalMessages.toLong()), null),
            StatTile(StatKind.Invites, InstanceAdminText.TILE_INVITES, countLabel(it.activeInvites.toLong()), InstanceAdminSection.Invites.takeIf { rights.invitesRead }),
            StatTile(StatKind.Banned, InstanceAdminText.TILE_BANNED, countLabel(it.bannedUsers.toLong()), InstanceAdminSection.Users.takeIf { rights.usersRead }),
        )
    }
    val storageUnavailable = view.attention.any { it.id == AttentionId.STORAGE_UNAVAILABLE }
    val diskLevel = view.attention.firstOrNull { it.id == AttentionId.DISK }?.severity?.level()
    val attention = view.attention.map { item ->
        val target = when (val coreTarget = item.target) {
            is CoreAttentionTarget.Page -> AttentionTarget.Page(coreTarget.page.section())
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
    joined = InstanceAdminText.joined(form.date(row.createdAtMs)),
    actions = UserActionsModel(
        ban = notAllowed(row.actions.ban),
        unban = notAllowed(row.actions.unban),
        delete = notAllowed(row.actions.delete),
        resetPassword = notAllowed(row.actions.resetPassword),
        setOwner = notAllowed(row.actions.setOwner),
        roles = notAllowed(row.actions.editRoles),
    ),
)

private fun statusOf(row: CoreInstanceInviteRow, now: Long): InstanceInviteStatus {
    val expired = row.validUntilMs?.let { now > it } == true
    val maxed = row.maxUses?.let { it > 0u && row.uses >= it } == true
    return when {
        expired -> InstanceInviteStatus.Expired
        maxed -> InstanceInviteStatus.UsedUp
        row.disabled -> InstanceInviteStatus.Disabled
        else -> InstanceInviteStatus.Active
    }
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
            is LoadState.Failed -> Load.Failed(errorText(state.error.code, state.error.message))
            LoadState.Loading -> if (view.stats != null) Load.Ready(model) else Load.Loading
            LoadState.Ready -> Load.Ready(model)
        }
    }

    override fun users(query: UsersQuery, rights: InstanceRights): UsersRead {
        val view: AdminUsersView = core.adminUsers(coreQuery(query))
        val mapped = view.rows.map { userRow(it, format()) }
        val state = view.state
        val rows = when (state) {
            is LoadState.Failed -> if (view.rows.isEmpty()) Load.Failed(errorText(state.error.code, state.error.message)) else Load.Ready(mapped)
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
            is LoadState.Failed -> Load.Failed(errorText(state.error.code, state.error.message))
            LoadState.Ready -> view.user?.let { Load.Ready(userRow(it, format())) } ?: Load.Loading
            LoadState.Loading -> view.user?.let { Load.Ready(userRow(it, format())) } ?: Load.Loading
        }
    }

    override fun userRoles(userId: String): Load<InstanceRolesModel> {
        val view: AdminUserRolesView = core.adminUserRoles(userId)
        val state = view.state
        return when (state) {
            is LoadState.Failed -> Load.Failed(errorText(state.error.code, state.error.message))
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
    override suspend fun deleteUser(userId: String) = core.deleteUser(userId)
    override suspend fun assignInstanceRole(userId: String, roleId: String) = core.assignInstanceRole(userId, roleId)
    override suspend fun unassignInstanceRole(userId: String, roleId: String) = core.unassignInstanceRole(userId, roleId)

    override fun invites(rights: InstanceRights): Load<List<InstanceInviteRow>> {
        val view: AdminInvitesView = core.adminInvites()
        val mapped = view.rows.map { inviteRow(it, now(), format(), inviteLink(it.code), rights.invitesDelete) }
        val state = view.state
        return when (state) {
            is LoadState.Failed -> if (view.rows.isEmpty()) Load.Failed(errorText(state.error.code, state.error.message)) else Load.Ready(mapped)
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

    override fun communities(): List<InviteCommunityChoice> =
        core.communities().map { InviteCommunityChoice(it.id, it.name) }

    override fun settings(): Load<SettingsValues> {
        val view: InstanceSettingsView = core.instanceSettings()
        val state = view.state
        return when (state) {
            is LoadState.Failed -> Load.Failed(errorText(state.error.code, state.error.message))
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
            defaultQuotaBytes = patch.quotaBytes?.toULong(),
            maxFileBytes = patch.maxFileBytes?.toULong(),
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
    private val state = MutableStateFlow(InstanceAdminState())
    val model: StateFlow<InstanceAdminState> = state
    private var base: SettingsValues? = null
    private var searchJob: Job? = null
    /** One user's action running, kept across their page closing and reopening (a rotation). */
    private val busyUsers = mutableSetOf<String>()

    fun read() {
        val rights = backend.rights()
        synchronized(lock) {
            state.value = state.value.copy(rights = rights)
        }
        readOpen()
    }

    /** The page [section] is shown: read it now and from here on. */
    fun open(section: InstanceAdminSection) {
        synchronized(lock) {
            if (state.value.section == section) return
            state.value = state.value.copy(section = section)
        }
        readOpen()
    }

    /** The page went off screen (another page, or the activity for a rotation): keep its state. */
    fun close(section: InstanceAdminSection) {
        synchronized(lock) {
            if (state.value.section == section) state.value = state.value.copy(section = null)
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
            InstanceAdminSection.Invites -> if (all || ViewKey.AdminInvites in views) readInvites()
            InstanceAdminSection.Settings -> if (all || ViewKey.InstanceSettings in views) readSettings()
            null -> Unit
        }
        val open = current.openUserId
        if (open != null && (all || views.any { (it is ViewKey.AdminUser && it.userId == open) || (it is ViewKey.AdminUserRoles && it.userId == open) })) {
            readUser()
        }
    }

    /** Core retries what failed; the read after it asks again. */
    fun retry() = readOpen()

    private fun readOpen() {
        when (state.value.section) {
            InstanceAdminSection.Dashboard -> readDashboard()
            InstanceAdminSection.Users -> readUsers()
            InstanceAdminSection.Invites -> readInvites()
            InstanceAdminSection.Settings -> readSettings()
            null -> Unit
        }
        if (state.value.openUserId != null) readUser()
    }

    // ----- dashboard -----------------------------------------------------------------------------

    private fun readDashboard() {
        val rights = state.value.rights ?: return
        if (!rights.dashboard) return
        val dashboard = backend.dashboard(rights)
        synchronized(lock) {
            if (state.value.section != InstanceAdminSection.Dashboard) return
            state.value = state.value.copy(dashboard = dashboard)
        }
    }

    // ----- users ---------------------------------------------------------------------------------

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

    private fun readUsers() {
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

    private fun InstanceRoleItem.merge(roles: Load<InstanceRolesModel>, held: Boolean): InstanceRoleItem {
        val old = ((roles as? Load.Ready)?.value?.let { if (held) it.held else it.available })?.firstOrNull { it.id == id }
        return copy(held = held, busy = old?.busy == true, error = old?.error)
    }

    fun askPanel(panel: UserPanel): Unit = synchronized(lock) {
        state.value = state.value.copy(user = state.value.user.copy(panel = panel, error = null, password = if (panel == UserPanel.ResetPassword) "" else state.value.user.password))
    }

    fun cancelPanel(): Unit = synchronized(lock) {
        if (state.value.user.busy) return
        state.value = state.value.copy(user = state.value.user.copy(panel = null, error = null, password = "", notice = null))
    }

    fun setPassword(text: String): Unit = synchronized(lock) {
        state.value = state.value.copy(user = state.value.user.copy(password = text, error = null))
    }

    /** The open dialog's confirm: ban, delete, owner or a new password. */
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
        // Core says the action isn't offered (the rights went while the dialog was open): send nothing.
        if (row != null && row.actions.reason(panel) != null) return
        val action: suspend () -> Unit = when (panel) {
            UserPanel.Ban -> suspend { backend.banUser(id) }
            UserPanel.Delete -> suspend { backend.deleteUser(id) }
            UserPanel.Owner -> {
                val owner = row?.isOwner != true
                suspend { backend.setUserOwner(id, owner) }
            }
            UserPanel.ResetPassword -> {
                val password = page.password
                if (app.semaphorechat.android.screens.passwordError(password) != null || password.isEmpty()) return
                suspend { backend.resetUserPassword(id, password) }
            }
        }
        send(action, panel, id)
    }

    /** Core's reason the row's [panel] action is off, if it gave one. */
    private fun UserActionsModel.reason(panel: UserPanel): String? = when (panel) {
        UserPanel.Ban -> ban
        UserPanel.Delete -> delete
        UserPanel.Owner -> setOwner
        UserPanel.ResetPassword -> resetPassword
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
                state.value = if (deleted) {
                    state.value.copy(openUserId = null, deletedUserId = id, user = UserPageModel())
                } else {
                    state.value.copy(
                        user = current.copy(
                            busy = false,
                            panel = if (failure == null) null else panel,
                            error = failure?.let { failureText(it, InstanceAdminText.LOAD_FAILED) },
                            notice = if (panel == UserPanel.ResetPassword && failure == null) InstanceAdminText.PASSWORD_RESET else null,
                            // The typed password was sent: nothing keeps holding it.
                            password = if (panel == UserPanel.ResetPassword && failure == null) "" else current.password,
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

    // ----- invites -------------------------------------------------------------------------------

    private fun readInvites() {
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

    fun openCreate() {
        val communities = backend.communities()
        val default = communities.firstOrNull { it.name.equals("default", ignoreCase = true) }
        synchronized(lock) {
            val picked = if (default != null) setOf(default.id) else communities.map { it.id }.toSet()
            state.value = state.value.copy(
                invites = state.value.invites.copy(
                    create = InviteCreateModel(communities = communities, picked = picked),
                    error = null,
                ),
            )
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
        state.value = state.value.copy(invites = state.value.invites.copy(create = create.copy(picked = picked, error = null)))
    }

    fun submitCreate() {
        val create = state.value.invites.create ?: return
        if (create.busy || state.value.rights?.invitesCreate != true) return
        val maxUses = parseMaxUses(create.maxUses).getOrElse {
            synchronized(lock) { state.value = state.value.copy(invites = state.value.invites.copy(create = create.copy(tried = true))) }
            return
        }
        if (create.picked.isEmpty()) {
            synchronized(lock) { state.value = state.value.copy(invites = state.value.invites.copy(create = create.copy(tried = true))) }
            return
        }
        synchronized(lock) { state.value = state.value.copy(invites = state.value.invites.copy(create = create.copy(busy = true, tried = true, error = null))) }
        scope.launch {
            val failure = try {
                backend.createInvite(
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
            synchronized(lock) {
                val open = state.value.invites.create ?: return@launch
                state.value = state.value.copy(
                    invites = state.value.invites.copy(
                        create = if (failure == null) null else open.copy(busy = false, error = failureText(failure, InstanceAdminText.LOAD_FAILED)),
                    ),
                )
            }
            if (failure == null) readInvites()
        }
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

    // ----- instance settings ---------------------------------------------------------------------

    private fun readSettings() {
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
        state.value = state.value.copy(settings = Load.Ready(next.checked().copy(saved = false, saveError = null)))
    }

    fun setRegistration(choice: RegistrationChoice) = synchronized(lock) {
        val ready = state.value.settings as? Load.Ready ?: return
        val form = ready.value
        if (!form.canWrite || form.saving) return
        state.value = state.value.copy(settings = Load.Ready(form.copy(registration = choice, saved = false, saveError = null).checked()))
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
        searchJob?.cancel()
        searchJob = null
        busyUsers.clear()
        base = null
        state.value = InstanceAdminState()
    }

    private companion object {
        const val SEARCH_DEBOUNCE_MS = 300L
    }
}
