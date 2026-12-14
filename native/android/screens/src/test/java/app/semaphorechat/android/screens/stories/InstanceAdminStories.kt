// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.AttentionLevel
import app.semaphorechat.android.screens.AttentionRow
import app.semaphorechat.android.screens.AttentionTarget
import app.semaphorechat.android.screens.DashboardActions
import app.semaphorechat.android.screens.DashboardModel
import app.semaphorechat.android.screens.DashboardStorage
import app.semaphorechat.android.screens.InfoLine
import app.semaphorechat.android.screens.InstanceAdminListScreen
import app.semaphorechat.android.screens.InstanceAdminSection
import app.semaphorechat.android.screens.InstanceAdminText
import app.semaphorechat.android.screens.InstanceDashboardScreen
import app.semaphorechat.android.screens.InstanceInviteRow
import app.semaphorechat.android.screens.InstanceInviteStatus
import app.semaphorechat.android.screens.InstanceInvitesPage
import app.semaphorechat.android.screens.InstanceInvitesScreen
import app.semaphorechat.android.screens.InstanceRoleItem
import app.semaphorechat.android.screens.InstanceRolesModel
import app.semaphorechat.android.screens.InstanceRights
import app.semaphorechat.android.screens.InstanceSettingsForm
import app.semaphorechat.android.screens.InstanceSettingsScreen
import app.semaphorechat.android.screens.InstanceSettingsText
import app.semaphorechat.android.screens.InstanceUserRow
import app.semaphorechat.android.screens.InstanceUsersPage
import app.semaphorechat.android.screens.InstanceUsersScreen
import app.semaphorechat.android.screens.InviteCommunityChoice
import app.semaphorechat.android.screens.InviteCreateModel
import app.semaphorechat.android.screens.InviteExpiryChoice
import app.semaphorechat.android.screens.InvitesActions
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.RegistrationChoice
import app.semaphorechat.android.screens.SettingsActions
import app.semaphorechat.android.screens.SettingsField
import app.semaphorechat.android.screens.StatKind
import app.semaphorechat.android.screens.StatTile
import app.semaphorechat.android.screens.UsageLine
import app.semaphorechat.android.screens.UserActions
import app.semaphorechat.android.screens.UserActionsModel
import app.semaphorechat.android.screens.UserPageModel
import app.semaphorechat.android.screens.UserPanel
import app.semaphorechat.android.screens.UsersActions
import app.semaphorechat.android.screens.UsersQuery
import app.semaphorechat.android.screens.UsersRoleFilter
import app.semaphorechat.android.screens.UsersStatusFilter

private val ALL = InstanceRights(
    showAdmin = true,
    dashboard = true,
    settingsRead = true,
    settingsWrite = true,
    usersRead = true,
    usersUpdate = true,
    usersBan = true,
    usersDelete = true,
    invitesRead = true,
    invitesCreate = true,
    invitesDelete = true,
)

private fun user(
    id: String,
    username: String,
    displayName: String? = null,
    email: String? = null,
    owner: Boolean = false,
    banned: Boolean = false,
    actions: UserActionsModel = UserActionsModel(),
) = InstanceUserRow(
    id = id,
    username = username,
    displayName = displayName,
    email = email,
    isOwner = owner,
    banned = banned,
    storage = "1.2 GB of 50 GB",
    joined = "Joined Nov 3, 2025",
    actions = actions,
)

private val ADA = user("u1", "ada", "Ada Lovelace", "ada@example.com")
private val LONG_USER = user(
    "u2",
    "someone_with_a_very_long_username_that_never_ends",
    "Someone With A Very Long Display Name That Keeps Going",
    "a-very-long-address@somewhere.example.org",
)
private val BANNED = user("u3", "kai", banned = true)

private val ROWS = listOf(ADA, LONG_USER, BANNED, user("u4", "samira", "Samira Chen", "samira@example.com", owner = true))

private fun blocked(reason: String) = UserActionsModel(
    ban = reason,
    delete = reason,
    resetPassword = reason,
    setOwner = reason,
    roles = reason,
)

private val TILES = listOf(
    StatTile(StatKind.Users, InstanceAdminText.TILE_USERS, "1,204", InstanceAdminSection.Users),
    StatTile(StatKind.Communities, InstanceAdminText.TILE_COMMUNITIES, "38", null),
    StatTile(StatKind.Channels, InstanceAdminText.TILE_CHANNELS, "412", null),
    StatTile(StatKind.Messages, InstanceAdminText.TILE_MESSAGES, "1.2M", null),
    StatTile(StatKind.Invites, InstanceAdminText.TILE_INVITES, "7", InstanceAdminSection.Invites),
    StatTile(StatKind.Banned, InstanceAdminText.TILE_BANNED, "3", InstanceAdminSection.Users),
)

private val STORAGE = DashboardStorage(
    disk = UsageLine(InstanceAdminText.SERVER_DISK, "90 GB", "100 GB", 90, AttentionLevel.Warning),
    memory = UsageLine(InstanceAdminText.SERVER_MEMORY, "4 GB", "16 GB", 25),
    server = listOf(
        InfoLine(InstanceAdminText.CPU, "8 cores"),
        InfoLine(InstanceAdminText.LOAD_AVERAGE, "0.42, 0.31, 0.28"),
        InfoLine(InstanceAdminText.UPTIME, "12d 4h"),
        InfoLine(InstanceAdminText.PLATFORM, "linux (lumen-01)"),
    ),
    files = listOf(
        InfoLine(InstanceAdminText.FILES_STORED, "420 GB in 12,402 files"),
        InfoLine(InstanceAdminText.AVG_PER_USER, "348 MB"),
        InfoLine(InstanceAdminText.DEFAULT_QUOTA, "10 GB"),
        InfoLine(InstanceAdminText.MAX_FILE_SIZE, "25 MB"),
        InfoLine(InstanceAdminText.APPROACHING_QUOTA, "4"),
    ),
    kinds = listOf(
        InfoLine("Profile pictures", "2 GB · 120 files"),
        InfoLine("Message attachments", "400 GB · 12,000 files"),
        InfoLine("Replay clips", "18 GB · 282 files"),
    ),
)

private val ATTENTION = listOf(
    AttentionRow(
        AttentionLevel.Error,
        "Storage is unavailable",
        "The storage service didn't answer.",
        "Try again",
        AttentionTarget.Retry,
        enabled = true,
    ),
    AttentionRow(
        AttentionLevel.Warning,
        "Server disk is 90% full",
        "Clean up storage or move the instance to a larger disk.",
        "View storage",
        AttentionTarget.Page(null),
        enabled = false,
    ),
    AttentionRow(
        AttentionLevel.Warning,
        "LiveKit isn't configured",
        "Voice and video need a LiveKit server.",
        "Setup guide",
        AttentionTarget.Url("https://docs.semaphorechat.app/voice"),
        enabled = true,
    ),
)

@Composable
private fun dashboard(model: DashboardModel, rights: InstanceRights = ALL) =
    InstanceDashboardScreen(Load.Ready(model), rights, DashboardActions(), onBack = {})

@Composable
private fun users(page: InstanceUsersPage) =
    InstanceUsersScreen(page, UsersActions(), onBack = {})

@Composable
private fun userPage(page: UserPageModel, rights: InstanceRights = ALL) =
    app.semaphorechat.android.screens.InstanceUserScreen(page, rights, UserActions(), onBack = {})

private fun invite(
    code: String,
    status: InstanceInviteStatus = InstanceInviteStatus.Active,
    uses: String = "2/10 uses",
    expires: String? = "expires Nov 10, 2026",
    created: String = "Created: Nov 3, 2025 by Ada Lovelace",
    communities: List<String> = listOf("Lumen Studio"),
    deletable: Boolean = true,
    deleting: Boolean = false,
    error: String? = null,
) = InstanceInviteRow(code, status, uses, expires, created, communities, "https://chat.lumen.example/#/join/$code", deletable, deleting, error)

private val INVITES = listOf(
    invite("aB3x9Q"),
    invite("fr33Pass", uses = "14 uses", expires = null, communities = listOf("Lumen Studio", "Design Guild", "Writers")),
    invite("oldLink", InstanceInviteStatus.Expired, "1/5 uses", "expires Jan 2, 2026"),
    invite("fullUp", InstanceInviteStatus.UsedUp, "5/5 uses", deletable = false),
    invite("paused", InstanceInviteStatus.Disabled, "0 uses", expires = null),
)

private val SETTINGS = InstanceSettingsForm(
    name = "Lumen Chat",
    description = "A small instance for photographers and writers.",
    registration = RegistrationChoice.InviteOnly,
    quotaGb = "10",
    maxFileMb = "25",
    canWrite = true,
    baseName = "Lumen Chat",
    baseDescription = "A small instance for photographers and writers.",
)

val INSTANCE_ADMIN_STORIES: List<Story> = listOf(
    // The section list.
    Story("instance-admin-list") { InstanceAdminListScreen(ALL, onOpen = {}, onBack = {}) },
    Story("instance-admin-list-some") {
        InstanceAdminListScreen(InstanceRights(showAdmin = true, usersRead = true, invitesRead = true), onOpen = {}, onBack = {})
    },
    Story("instance-admin-list-locked") {
        InstanceAdminListScreen(InstanceRights(showAdmin = true), onOpen = {}, onBack = {})
    },
    Story("instance-admin-list-loading") { InstanceAdminListScreen(null, onOpen = {}, onBack = {}) },
    // Dashboard.
    Story("instance-admin-dashboard") { dashboard(DashboardModel(tiles = TILES, attention = ATTENTION, storage = STORAGE)) },
    Story("instance-admin-dashboard-all-good") { dashboard(DashboardModel(tiles = TILES, storage = STORAGE)) },
    Story("instance-admin-dashboard-loading") {
        InstanceDashboardScreen(Load.Loading, ALL, DashboardActions(), onBack = {})
    },
    Story("instance-admin-dashboard-failed") {
        InstanceDashboardScreen(Load.Failed("The server didn't answer. Check your connection."), ALL, DashboardActions(), onBack = {})
    },
    Story("instance-admin-dashboard-checking") { dashboard(DashboardModel(tiles = TILES, checkingAttention = true)) },
    Story("instance-admin-dashboard-no-right") { dashboard(DashboardModel(tiles = TILES), ALL.copy(dashboard = false)) },
    Story("instance-admin-dashboard-long") {
        dashboard(
            DashboardModel(
                tiles = TILES,
                attention = ATTENTION.map { it.copy(title = it.title + " — and a very long sentence that wraps on a narrow phone so the action goes under it") },
                storage = STORAGE,
            ),
        )
    },
    // Users.
    Story("instance-admin-users") { users(InstanceUsersPage(rows = Load.Ready(ROWS), more = true)) },
    Story("instance-admin-users-loading") { users(InstanceUsersPage()) },
    Story("instance-admin-users-empty") { users(InstanceUsersPage(rows = Load.Ready(emptyList()))) },
    Story("instance-admin-users-failed") { users(InstanceUsersPage(rows = Load.Failed("The server didn't answer."))) },
    Story("instance-admin-users-more") { users(InstanceUsersPage(rows = Load.Ready(ROWS), more = true, loadingMore = true)) },
    Story("instance-admin-users-filtered") {
        users(InstanceUsersPage(query = UsersQuery("ada", UsersStatusFilter.Banned, UsersRoleFilter.Owner), rows = Load.Ready(ROWS)))
    },
    Story("instance-admin-users-long") { users(InstanceUsersPage(rows = Load.Ready(List(14) { i -> user("u$i", "user$i", "A Long Display Name Number $i", "user$i@example.com") }))) },
    // One user.
    Story("instance-admin-user") { userPage(UserPageModel(user = Load.Ready(ADA), roles = Load.Ready(InstanceRolesModel()))) },
    Story("instance-admin-user-banned") { userPage(UserPageModel(user = Load.Ready(BANNED))) },
    Story("instance-admin-user-owner") { userPage(UserPageModel(user = Load.Ready(ADA.copy(isOwner = true)))) },
    Story("instance-admin-user-blocked") {
        userPage(
            UserPageModel(user = Load.Ready(ADA.copy(isOwner = true, actions = blocked(InstanceAdminText.TARGET_OWNER)))),
            InstanceRights(showAdmin = true, usersRead = true),
        )
    },
    Story("instance-admin-user-loading") { userPage(UserPageModel()) },
    Story("instance-admin-user-failed") { userPage(UserPageModel(user = Load.Failed("The server didn't answer."))) },
    Story("instance-admin-user-roles") {
        userPage(
            UserPageModel(
                user = Load.Ready(ADA),
                roles = Load.Ready(
                    InstanceRolesModel(
                        held = listOf(InstanceRoleItem("r1", "Instance Admin", held = true)),
                        available = listOf(InstanceRoleItem("r2", "Moderator", held = false), InstanceRoleItem("r3", "Support", held = false)),
                    ),
                ),
            ),
        )
    },
    Story("instance-admin-user-roles-owner") {
        userPage(
            UserPageModel(
                user = Load.Ready(ADA.copy(isOwner = true)),
                roles = Load.Ready(InstanceRolesModel(owner = true, held = listOf(InstanceRoleItem("r1", "Instance Admin", held = true)))),
            ),
        )
    },
    Story("instance-admin-user-roles-loading") { userPage(UserPageModel(user = Load.Ready(ADA))) },
    Story("instance-admin-user-roles-failed") { userPage(UserPageModel(user = Load.Ready(ADA), roles = Load.Failed("The server didn't answer."))) },
    Story("instance-admin-user-roles-empty") { userPage(UserPageModel(user = Load.Ready(ADA), roles = Load.Ready(InstanceRolesModel()))) },
    Story("instance-admin-user-roles-busy") {
        userPage(
            UserPageModel(
                user = Load.Ready(ADA),
                roles = Load.Ready(
                    InstanceRolesModel(
                        available = listOf(InstanceRoleItem("r2", "Moderator", held = false, busy = true)),
                        held = listOf(InstanceRoleItem("r1", "Support", held = true, error = InstanceAdminText.lastTryFailed("Missing permissions"))),
                    ),
                ),
            ),
        )
    },
    Story("instance-admin-user-ban") { userPage(UserPageModel(user = Load.Ready(ADA), panel = UserPanel.Ban)) },
    Story("instance-admin-user-ban-failed") {
        userPage(UserPageModel(user = Load.Ready(ADA), panel = UserPanel.Ban, busy = true))
    },
    Story("instance-admin-user-delete") { userPage(UserPageModel(user = Load.Ready(ADA), panel = UserPanel.Delete)) },
    Story("instance-admin-user-owner-dialog") { userPage(UserPageModel(user = Load.Ready(ADA), panel = UserPanel.Owner)) },
    Story("instance-admin-user-owner-dialog-remove") { userPage(UserPageModel(user = Load.Ready(ADA.copy(isOwner = true)), panel = UserPanel.Owner)) },
    Story("instance-admin-user-password") { userPage(UserPageModel(user = Load.Ready(ADA), panel = UserPanel.ResetPassword)) },
    Story("instance-admin-user-password-short") {
        userPage(UserPageModel(user = Load.Ready(ADA), panel = UserPanel.ResetPassword, password = "short"))
    },
    Story("instance-admin-user-password-failed") {
        userPage(UserPageModel(user = Load.Ready(ADA), panel = UserPanel.ResetPassword, password = "a-long-password", error = "The server refused the change."))
    },
    // Invites.
    Story("instance-admin-invites") { InstanceInvitesScreen(InstanceInvitesPage(Load.Ready(INVITES), canCreate = true), ALL, InvitesActions(), onBack = {}) },
    Story("instance-admin-invites-loading") { InstanceInvitesScreen(InstanceInvitesPage(), ALL, InvitesActions(), onBack = {}) },
    Story("instance-admin-invites-empty") { InstanceInvitesScreen(InstanceInvitesPage(Load.Ready(emptyList()), canCreate = true), ALL, InvitesActions(), onBack = {}) },
    Story("instance-admin-invites-failed") { InstanceInvitesScreen(InstanceInvitesPage(Load.Failed("The server didn't answer.")), ALL, InvitesActions(), onBack = {}) },
    Story("instance-admin-invites-copied") { InstanceInvitesScreen(InstanceInvitesPage(Load.Ready(INVITES), copied = "aB3x9Q"), ALL, InvitesActions(), onBack = {}) },
    Story("instance-admin-invites-read-only") {
        InstanceInvitesScreen(InstanceInvitesPage(Load.Ready(INVITES)), InstanceRights(showAdmin = true, invitesRead = true), InvitesActions(), onBack = {})
    },
    Story("instance-admin-invites-create") {
        InstanceInvitesScreen(
            InstanceInvitesPage(
                Load.Ready(INVITES),
                create = InviteCreateModel(
                    communities = listOf(InviteCommunityChoice("c1", "Lumen Studio"), InviteCommunityChoice("c2", "Design Guild"), InviteCommunityChoice("c3", "Default")),
                    picked = setOf("c1"),
                ),
            ),
            ALL,
            InvitesActions(),
            onBack = {},
        )
    },
    Story("instance-admin-invites-create-chosen") {
        InstanceInvitesScreen(
            InstanceInvitesPage(
                Load.Ready(INVITES),
                create = InviteCreateModel(
                    maxUses = "5",
                    expiry = InviteExpiryChoice.Week,
                    communities = listOf(InviteCommunityChoice("c1", "Lumen Studio")),
                    picked = setOf("c1"),
                ),
            ),
            ALL,
            InvitesActions(),
            onBack = {},
        )
    },
    Story("instance-admin-invites-create-invalid") {
        InstanceInvitesScreen(
            InstanceInvitesPage(
                Load.Ready(INVITES),
                create = InviteCreateModel(maxUses = "x", communities = listOf(InviteCommunityChoice("c1", "Lumen Studio")), tried = true),
            ),
            ALL,
            InvitesActions(),
            onBack = {},
        )
    },
    Story("instance-admin-invites-create-failed") {
        InstanceInvitesScreen(
            InstanceInvitesPage(
                Load.Ready(INVITES),
                create = InviteCreateModel(communities = listOf(InviteCommunityChoice("c1", "Lumen Studio")), picked = setOf("c1"), error = "Missing permissions"),
            ),
            ALL,
            InvitesActions(),
            onBack = {},
        )
    },
    Story("instance-admin-invites-delete") { InstanceInvitesScreen(InstanceInvitesPage(Load.Ready(INVITES), confirmDelete = "aB3x9Q"), ALL, InvitesActions(), onBack = {}) },
    Story("instance-admin-invites-deleting") { InstanceInvitesScreen(InstanceInvitesPage(Load.Ready(INVITES), confirmDelete = "aB3x9Q", deleting = true), ALL, InvitesActions(), onBack = {}) },
    Story("instance-admin-invites-delete-failed") {
        InstanceInvitesScreen(InstanceInvitesPage(Load.Ready(INVITES), confirmDelete = "aB3x9Q", error = "Service Unavailable"), ALL, InvitesActions(), onBack = {})
    },
    Story("instance-admin-invites-long") {
        InstanceInvitesScreen(
            InstanceInvitesPage(Load.Ready(List(10) { i -> invite("veryLongInviteCodeNumber$i", communities = List(6) { "Community $i-$it" }) })),
            ALL,
            InvitesActions(),
            onBack = {},
        )
    },
    // Instance settings.
    Story("instance-admin-settings") { InstanceSettingsScreen(Load.Ready(SETTINGS), ALL, SettingsActions(), onBack = {}) },
    Story("instance-admin-settings-loading") { InstanceSettingsScreen(Load.Loading, ALL, SettingsActions(), onBack = {}) },
    Story("instance-admin-settings-failed") { InstanceSettingsScreen(Load.Failed("The server didn't answer."), ALL, SettingsActions(), onBack = {}) },
    Story("instance-admin-settings-read-only") { InstanceSettingsScreen(Load.Ready(SETTINGS.copy(canWrite = false)), InstanceRights(showAdmin = true, settingsRead = true), SettingsActions(), onBack = {}) },
    Story("instance-admin-settings-dirty") { InstanceSettingsScreen(Load.Ready(SETTINGS.copy(name = "Lumen Lab", dirty = true)), ALL, SettingsActions(), onBack = {}) },
    Story("instance-admin-settings-invalid") {
        InstanceSettingsScreen(
            Load.Ready(
                SETTINGS.copy(
                    quotaGb = "0",
                    maxFileMb = "2048",
                    errors = mapOf(SettingsField.Quota to InstanceSettingsText.quotaSmall(), SettingsField.MaxFile to InstanceSettingsText.fileLarge()),
                    dirty = true,
                ),
            ),
            ALL,
            SettingsActions(),
            onBack = {},
        )
    },
    Story("instance-admin-settings-saving") { InstanceSettingsScreen(Load.Ready(SETTINGS.copy(name = "Lumen Lab", dirty = true, saving = true)), ALL, SettingsActions(), onBack = {}) },
    Story("instance-admin-settings-save-failed") {
        InstanceSettingsScreen(Load.Ready(SETTINGS.copy(name = "Lumen Lab", dirty = true, saveError = InstanceSettingsText.SAVE_FAILED)), ALL, SettingsActions(), onBack = {})
    },
    Story("instance-admin-settings-saved") { InstanceSettingsScreen(Load.Ready(SETTINGS.copy(saved = true)), ALL, SettingsActions(), onBack = {}) },
    Story("instance-admin-settings-closed") {
        InstanceSettingsScreen(Load.Ready(SETTINGS.copy(registration = RegistrationChoice.Closed, name = "Lumen Chat With A Very Long Instance Name That Runs On")), ALL, SettingsActions(), onBack = {})
    },
)
