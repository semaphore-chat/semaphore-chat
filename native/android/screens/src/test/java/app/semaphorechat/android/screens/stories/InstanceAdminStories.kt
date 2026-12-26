// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import app.semaphorechat.android.screens.RemoveLinkModel
import app.semaphorechat.android.screens.InstanceSignInModel
import app.semaphorechat.android.screens.CodeSwitchModel
import androidx.compose.runtime.Composable
import app.semaphorechat.android.kit.stories.ALL_STORY_SIZES
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.RoleText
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
import app.semaphorechat.android.screens.InstanceCommunitiesPage
import app.semaphorechat.android.screens.InstanceCommunitiesScreen
import app.semaphorechat.android.screens.InstanceCommunityDetail
import app.semaphorechat.android.screens.InstanceCommunityRow
import app.semaphorechat.android.screens.InstanceCommunityScreen
import app.semaphorechat.android.screens.InstanceDashboardScreen
import app.semaphorechat.android.screens.InstanceInviteRow
import app.semaphorechat.android.screens.InstanceInviteStatus
import app.semaphorechat.android.screens.InstanceInvitesPage
import app.semaphorechat.android.screens.InstanceInvitesScreen
import app.semaphorechat.android.screens.InstanceRoleEditor
import app.semaphorechat.android.screens.InstanceRoleEditorScreen
import app.semaphorechat.android.screens.InstanceRoleItem
import app.semaphorechat.android.screens.InstanceRoleRow
import app.semaphorechat.android.screens.InstanceRolesModel
import app.semaphorechat.android.screens.InstanceRolesPage
import app.semaphorechat.android.screens.InstanceRolesScreen
import app.semaphorechat.android.screens.InstanceRights
import app.semaphorechat.android.screens.InstanceSettingsForm
import app.semaphorechat.android.screens.InstanceSettingsScreen
import app.semaphorechat.android.screens.InstanceSettingsText
import app.semaphorechat.android.screens.InstanceStoragePage
import app.semaphorechat.android.screens.InstanceStorageScreen
import app.semaphorechat.android.screens.InstanceUserRow
import app.semaphorechat.android.screens.InstanceUsersPage
import app.semaphorechat.android.screens.InstanceUsersScreen
import app.semaphorechat.android.screens.InviteCommunitiesState
import app.semaphorechat.android.screens.InviteCommunityChoice
import app.semaphorechat.android.screens.InviteCreateModel
import app.semaphorechat.android.screens.InviteExpiryChoice
import app.semaphorechat.android.screens.InvitesActions
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PermissionGroup
import app.semaphorechat.android.screens.RegistrationChoice
import app.semaphorechat.android.screens.RoleUserRow
import app.semaphorechat.android.screens.RolesActions
import app.semaphorechat.android.screens.StorageActions
import app.semaphorechat.android.screens.StorageFilter
import app.semaphorechat.android.screens.StorageRowModel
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
    storage = true,
    communitiesRead = true,
    communitiesDelete = true,
    rolesRead = true,
    rolesWrite = true,
)

private fun user(
    id: String,
    username: String,
    displayName: String? = null,
    email: String? = null,
    owner: Boolean = false,
    banned: Boolean = false,
    lastSeen: String? = "Last seen Dec 18, 2026",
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
    lastSeen = lastSeen,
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

private val LINKED = ADA.copy(
    signInNotes = listOf("Linked to the provider", "No password"),
    deleteWarning = "If new accounts are made automatically, they can sign in with the provider again and get a new, empty account. Ban them instead to keep them out.",
    removeLink = RemoveLinkModel(
        "Remove provider link",
        "Remove Ada Lovelace's provider link?",
        "This signs them out everywhere. They have no password, so reset their password so they can sign in.",
        "Remove link",
    ),
)

private fun signInPage(
    rows: Load<List<InfoLine>>,
    on: Boolean = true,
    busy: Boolean = false,
    error: String? = null,
) = InstanceSignInModel(
    caption = "Let people sign in with your own identity provider, using OpenID Connect (OIDC).",
    changeLabel = "Change in browser",
    changeUrl = "https://chat.lumen.studio/#/admin/sign-in",
    failed = "Couldn't load the sign-in settings",
    rows = rows,
    codeSwitch = CodeSwitchModel(
        "Sign in with a code",
        "People can sign in on a phone by scanning a code on a device where they're already signed in.",
        on = on,
        busy = busy,
        error = error,
    ),
)

private val SIGN_IN_ROWS = listOf(
    InfoLine("Sign-in provider", "On"),
    InfoLine("Issuer URL", "https://auth.lumen.studio/application/o/semaphore-chat/"),
    InfoLine("Client ID", "semaphore-chat"),
    InfoLine("Password sign-in", "Off"),
)

@Composable
private fun signInScreen(model: InstanceSignInModel?) =
    app.semaphorechat.android.screens.InstanceSignInScreen(model, onOpen = {}, onRetry = {}, onBack = {})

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
        AttentionTarget.Page(InstanceAdminSection.Storage, 90),
        enabled = true,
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

private val COMMUNITY = InstanceCommunityRow(
    id = "c1",
    name = "Lumen Studio",
    description = "Photographers and writers",
    avatarFileId = null,
    memberCount = 128,
    channelCount = 12,
    created = "Nov 3, 2025",
)

private val COMMUNITIES = listOf(
    COMMUNITY,
    InstanceCommunityRow("c2", "A Community With A Name That Goes On And On", null, null, 1, 1, "Jan 1, 2024"),
    InstanceCommunityRow("c3", "Design Guild", "Weekly critiques", null, 12_402, 240, "Feb 9, 2023"),
)

private val GROUPS = listOf(
    PermissionGroup("Instance", listOf("READ_INSTANCE_SETTINGS", "UPDATE_INSTANCE_SETTINGS", "READ_INSTANCE_STATS", "MANAGE_USER_STORAGE")),
    PermissionGroup("Users", listOf("READ_USER", "UPDATE_USER", "BAN_USER", "DELETE_USER")),
    PermissionGroup("Invites", listOf("READ_INSTANCE_INVITE", "CREATE_INSTANCE_INVITE", "DELETE_INSTANCE_INVITE", "UPDATE_INSTANCE_INVITE")),
)

private val ALL_ACTIONS = GROUPS.flatMap { it.actions }.toSet()

private val ROLE = InstanceRoleRow(
    id = "r1",
    name = "Instance Admin",
    actions = listOf("READ_INSTANCE_SETTINGS", "UPDATE_INSTANCE_SETTINGS", "READ_INSTANCE_STATS", "MANAGE_USER_STORAGE", "READ_USER"),
    isDefault = true,
    editable = true,
    deletable = false,
)

private val SUPPORT = InstanceRoleRow(
    id = "r2",
    name = "Support",
    actions = listOf("READ_USER", "READ_INSTANCE_INVITE"),
    isDefault = false,
    editable = true,
    deletable = true,
)

private val ROLES = listOf(ROLE, SUPPORT, ROLE.copy(id = "r3", name = "A Role With A Very Long Name That Runs On", actions = emptyList(), isDefault = false))

private val STORAGE_ROWS = listOf(
    StorageRowModel("u1", "ada", 5L * 1024 * 1024 * 1024, 10L * 1024 * 1024 * 1024, 50.0, 3),
    StorageRowModel("u2", "someone_with_a_very_long_username_that_never_ends", 9_500L * 1024 * 1024, 10L * 1024 * 1024 * 1024, 95.0, 1_204),
    StorageRowModel("u3", "kai", 2L * 1024 * 1024 * 1024, 10L * 1024 * 1024 * 1024, 20.0, 12, error = "Couldn't recalculate the storage. Try again."),
)

@Composable
private fun communityPage(page: InstanceCommunitiesPage) =
    InstanceCommunitiesScreen(page, app.semaphorechat.android.screens.CommunitiesActions(), onBack = {})

@Composable
private fun community(detail: Load<InstanceCommunityDetail>, rights: InstanceRights = ALL, confirm: Boolean = false, deleting: Boolean = false, error: String? = null, phrase: String = "") =
    InstanceCommunityScreen(detail, rights, confirm, deleting, error, phrase, app.semaphorechat.android.screens.CommunityActions(), onBack = {})

@Composable
private fun roles(page: InstanceRolesPage, rights: InstanceRights = ALL) =
    InstanceRolesScreen(page, rights, RolesActions(), onBack = {})

@Composable
private fun role(page: InstanceRolesPage, rights: InstanceRights = ALL) =
    InstanceRoleEditorScreen(page, rights, app.semaphorechat.android.screens.RoleActions(), onBack = {})

@Composable
private fun storage(page: InstanceStoragePage, rights: InstanceRights = ALL) =
    InstanceStorageScreen(page, rights, StorageActions(), onBack = {})

private fun editor(
    name: String = "",
    actions: Set<String> = emptySet(),
    isDefault: Boolean = false,
    roleId: String? = null,
    groups: List<PermissionGroup> = GROUPS,
) = InstanceRolesPage(
    rows = Load.Ready(ROLES),
    grantable = ALL_ACTIONS,
    groups = groups,
    editor = InstanceRoleEditor(
        roleId = roleId,
        isDefault = isDefault,
        name = name,
        originalName = roleId?.let { name } ?: if (isDefault) name else null,
        actions = actions,
        originalActions = actions,
        groups = groups,
        grantable = ALL_ACTIONS,
        touched = true,
    ),
)

val INSTANCE_ADMIN_STORIES: List<Story> = listOf(
    Story("screen-instance-admin-wide", ALL_STORY_SIZES) {
        WideSettings(
            list = { InstanceAdminListScreen(ALL, onOpen = {}, onBack = {}, selected = InstanceAdminSection.Dashboard) },
            content = { dashboard(DashboardModel(tiles = TILES, attention = ATTENTION, storage = STORAGE)) },
        )
    },
    // The section list.
    Story("instance-admin-list") { InstanceAdminListScreen(ALL, onOpen = {}, onBack = {}) },
    Story("instance-admin-list-sign-in") { InstanceAdminListScreen(ALL.copy(signIn = true), onOpen = {}, onBack = {}) },
    Story("instance-admin-sign-in") { signInScreen(signInPage(Load.Ready(SIGN_IN_ROWS))) },
    Story("instance-admin-sign-in-code-saving") { signInScreen(signInPage(Load.Ready(SIGN_IN_ROWS), on = false, busy = true)) },
    Story("instance-admin-sign-in-code-refused") {
        signInScreen(signInPage(Load.Ready(SIGN_IN_ROWS), on = false, error = "You don't have permission to do that."))
    },
    // A server without sign-in by code has no switch.
    Story("instance-admin-sign-in-no-code") { signInScreen(signInPage(Load.Ready(SIGN_IN_ROWS)).copy(codeSwitch = null)) },
    Story("instance-admin-sign-in-long") {
        signInScreen(
            signInPage(
                Load.Ready(
                    listOf(InfoLine("Issuer URL", "https://a-very-long-subdomain.of-a-long-domain.example.com/application/o/semaphore-chat-production-instance/")) +
                        SIGN_IN_ROWS.filter { it.label != "Issuer URL" } + InfoLine("Button text", "Sign in with the Northwind Makers Guild single sign-on service"),
                ),
            ),
        )
    },
    Story("instance-admin-sign-in-loading") { signInScreen(signInPage(Load.Loading)) },
    Story("instance-admin-sign-in-failed") { signInScreen(signInPage(Load.Failed("The server didn't answer."))) },
    Story("instance-admin-users-sign-in") { users(InstanceUsersPage(rows = Load.Ready(listOf(LINKED, ADA.copy(id = "u9", signInNotes = listOf("No password")), LONG_USER.copy(signInNotes = listOf("Linked to the provider")))))) },
    Story("instance-admin-user-sign-in") { userPage(UserPageModel(user = Load.Ready(LINKED), roles = Load.Ready(InstanceRolesModel()))) },
    Story("instance-admin-user-delete-provider") { userPage(UserPageModel(user = Load.Ready(LINKED), panel = UserPanel.Delete)) },
    Story("instance-admin-user-remove-link") { userPage(UserPageModel(user = Load.Ready(LINKED), panel = UserPanel.RemoveLink)) },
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
    Story("instance-admin-user-no-activity") { userPage(UserPageModel(user = Load.Ready(ADA.copy(lastSeen = null)))) },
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
    Story("instance-admin-user-password-generated") {
        userPage(
            UserPageModel(
                user = Load.Ready(ADA),
                panel = UserPanel.ResetPassword,
                password = "aB3x9Qk2Lm7Pw4Rt",
                passwordVisible = true,
            ),
        )
    },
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
    Story("instance-admin-invites-create-no-community") {
        InstanceInvitesScreen(
            InstanceInvitesPage(
                Load.Ready(INVITES),
                create = InviteCreateModel(
                    communities = listOf(InviteCommunityChoice("c1", "Lumen Studio"), InviteCommunityChoice("c2", "Design Guild")),
                    picked = emptySet(),
                ),
            ),
            ALL,
            InvitesActions(),
            onBack = {},
        )
    },
    Story("instance-admin-invites-create-none-exist") {
        InstanceInvitesScreen(
            InstanceInvitesPage(
                Load.Ready(INVITES),
                create = InviteCreateModel(communities = emptyList(), picked = emptySet()),
            ),
            ALL,
            InvitesActions(),
            onBack = {},
        )
    },
    Story("instance-admin-invites-create-communities-loading") {
        InstanceInvitesScreen(
            InstanceInvitesPage(
                Load.Ready(INVITES),
                create = InviteCreateModel(communitiesState = InviteCommunitiesState.Loading),
            ),
            ALL,
            InvitesActions(),
            onBack = {},
        )
    },
    Story("instance-admin-invites-create-communities-failed") {
        InstanceInvitesScreen(
            InstanceInvitesPage(
                Load.Ready(INVITES),
                create = InviteCreateModel(communitiesState = InviteCommunitiesState.Failed),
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
                create = InviteCreateModel(maxUses = "x", communities = listOf(InviteCommunityChoice("c1", "Lumen Studio"))),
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
    Story("instance-admin-settings-flagged") {
        InstanceSettingsScreen(Load.Ready(SETTINGS.copy(name = "Lumen Lab", dirty = true, flagged = true)), ALL, SettingsActions(), onBack = {})
    },
    Story("instance-admin-settings-saved") { InstanceSettingsScreen(Load.Ready(SETTINGS.copy(saved = true)), ALL, SettingsActions(), onBack = {}) },
    Story("instance-admin-settings-closed") {
        InstanceSettingsScreen(Load.Ready(SETTINGS.copy(registration = RegistrationChoice.Closed, name = "Lumen Chat With A Very Long Instance Name That Runs On")), ALL, SettingsActions(), onBack = {})
    },
    // Communities.
    Story("instance-admin-communities") { communityPage(InstanceCommunitiesPage(rows = Load.Ready(COMMUNITIES), more = true)) },
    Story("instance-admin-communities-loading") { communityPage(InstanceCommunitiesPage()) },
    Story("instance-admin-communities-empty") { communityPage(InstanceCommunitiesPage(rows = Load.Ready(emptyList()))) },
    Story("instance-admin-communities-search-empty") {
        communityPage(InstanceCommunitiesPage(search = "nowhere", rows = Load.Ready(emptyList())))
    },
    Story("instance-admin-communities-failed") { communityPage(InstanceCommunitiesPage(rows = Load.Failed("The server didn't answer."))) },
    Story("instance-admin-communities-more") {
        communityPage(InstanceCommunitiesPage(rows = Load.Ready(COMMUNITIES), more = true, loadingMore = true))
    },
    Story("instance-admin-communities-more-failed") {
        communityPage(
            InstanceCommunitiesPage(
                rows = Load.Ready(COMMUNITIES),
                more = true,
                moreError = InstanceAdminText.LOAD_MORE_COMMUNITIES_FAILED,
            ),
        )
    },
    Story("instance-admin-communities-long") {
        communityPage(InstanceCommunitiesPage(rows = Load.Ready(List(14) { i -> communityWith(i) })))
    },
    // One community.
    Story("instance-admin-community") {
        community(Load.Ready(InstanceCommunityDetail(COMMUNITY, 12_402)))
    },
    Story("instance-admin-community-long") {
        community(Load.Ready(InstanceCommunityDetail(COMMUNITY.copy(name = "A Community With A Name That Goes On And On And On", description = "A description that keeps going for a couple of lines on a narrow phone so it wraps."), 1_204_902)))
    },
    Story("instance-admin-community-loading") { community(Load.Loading) },
    Story("instance-admin-community-failed") { community(Load.Failed("The server didn't answer.")) },
    Story("instance-admin-community-no-right") {
        community(Load.Ready(InstanceCommunityDetail(COMMUNITY, 100)), ALL.copy(communitiesDelete = false))
    },
    Story("instance-admin-community-delete") {
        community(Load.Ready(InstanceCommunityDetail(COMMUNITY, 100)), confirm = true, phrase = COMMUNITY.name)
    },
    Story("instance-admin-community-deleting") {
        community(Load.Ready(InstanceCommunityDetail(COMMUNITY, 100)), confirm = true, deleting = true, phrase = COMMUNITY.name)
    },
    Story("instance-admin-community-delete-failed") {
        community(
            Load.Ready(InstanceCommunityDetail(COMMUNITY, 100)),
            confirm = true,
            phrase = COMMUNITY.name,
            error = InstanceAdminText.DELETE_COMMUNITY_FAILED,
        )
    },
    // Instance roles.
    Story("instance-admin-roles-merged") { roles(InstanceRolesPage(rows = Load.Ready(ROLES), notice = RoleText.MERGED)) },
    Story("instance-admin-roles") { roles(InstanceRolesPage(rows = Load.Ready(ROLES), grantable = ALL_ACTIONS, groups = GROUPS)) },
    Story("instance-admin-roles-loading") { roles(InstanceRolesPage()) },
    Story("instance-admin-roles-empty") { roles(InstanceRolesPage(rows = Load.Ready(emptyList()))) },
    Story("instance-admin-roles-failed") { roles(InstanceRolesPage(rows = Load.Failed("The server didn't answer."))) },
    Story("instance-admin-roles-read-only") {
        roles(InstanceRolesPage(rows = Load.Ready(ROLES)), ALL.copy(rolesWrite = false))
    },
    Story("instance-admin-roles-long") {
        roles(InstanceRolesPage(rows = Load.Ready(List(12) { i -> SUPPORT.copy(id = "r$i", name = "Role number $i with a long name", actions = SUPPORT.actions) })))
    },
    Story("instance-admin-roles-delete") {
        roles(InstanceRolesPage(rows = Load.Ready(ROLES), confirmDelete = "r2"))
    },
    Story("instance-admin-roles-delete-failed") {
        roles(InstanceRolesPage(rows = Load.Ready(listOf(SUPPORT.copy(error = InstanceAdminText.ROLE_DELETE_FAILED, busy = true))), confirmDelete = "r2"))
    },
    Story("instance-admin-roles-users") {
        roles(
            InstanceRolesPage(
                rows = Load.Ready(ROLES),
                usersRoleId = "r2",
                users = Load.Ready(listOf(RoleUserRow("u1", "Ada Lovelace"), RoleUserRow("u2", "Someone With A Very Long Display Name That Keeps Going"))),
            ),
        )
    },
    Story("instance-admin-roles-users-empty") {
        roles(InstanceRolesPage(rows = Load.Ready(ROLES), usersRoleId = "r2", users = Load.Ready(emptyList())))
    },
    // The role editor.
    Story("instance-admin-role") {
        role(editor(name = "Support", actions = setOf("READ_USER", "READ_INSTANCE_INVITE"), roleId = "r2"))
    },
    Story("instance-admin-role-new") { role(editor()) },
    Story("instance-admin-role-default") {
        role(editor(name = "Instance Admin", actions = ALL_ACTIONS, isDefault = true, roleId = "r1"))
    },
    Story("instance-admin-role-ungrantable") {
        val page = editor(name = "Support", actions = setOf("READ_USER"), roleId = "r2")
        role(page.copy(grantable = setOf("READ_USER"), editor = page.editor!!.copy(grantable = setOf("READ_USER"))))
    },
    Story("instance-admin-role-invalid") {
        role(editor(name = "", actions = emptySet()))
    },
    Story("instance-admin-role-saving") {
        val page = editor(name = "Support team", actions = setOf("READ_USER"), roleId = "r2")
        role(page.copy(editor = page.editor!!.copy(busy = true, originalName = "Support")))
    },
    Story("instance-admin-role-failed") {
        val page = editor(name = "Support team", actions = setOf("READ_USER"), roleId = "r2")
        role(page.copy(editor = page.editor!!.copy(error = InstanceAdminText.ROLE_SAVE_FAILED, originalName = "Support")))
    },
    Story("instance-admin-role-dirty") {
        val page = editor(name = "Support team", actions = setOf("READ_USER", "READ_INSTANCE_INVITE"), roleId = "r2")
        role(page.copy(editor = page.editor!!.copy(originalName = "Support", originalActions = setOf("READ_USER"))))
    },
    Story("instance-admin-role-flagged") {
        val page = editor(name = "Support team", actions = setOf("READ_USER", "READ_INSTANCE_INVITE"), roleId = "r2")
        role(page.copy(editor = page.editor!!.copy(originalName = "Support", originalActions = setOf("READ_USER"), flagged = true)))
    },
    Story("instance-admin-role-actions") {
        role(editor(name = "Support", actions = setOf("READ_USER"), roleId = "r2", groups = listOf(GROUPS[1])))
    },
    Story("instance-admin-role-read-only") {
        role(
            editor(name = "Support", actions = setOf("READ_USER"), roleId = "r2", groups = listOf(GROUPS[1])),
            ALL.copy(rolesWrite = false),
        )
    },
    Story("instance-admin-role-not-editable") {
        val page = editor(name = "Support", actions = setOf("READ_USER"), roleId = "r2")
        role(page.copy(rows = Load.Ready(listOf(SUPPORT.copy(editable = false), ROLE)), editor = page.editor!!.copy(editable = false)))
    },
    Story("instance-admin-role-delete") {
        role(
            editor(name = "Support", actions = setOf("READ_USER"), roleId = "r2").copy(confirmDelete = "r2", rows = Load.Ready(listOf(SUPPORT, ROLE))),
        )
    },
    // Storage.
    Story("instance-admin-storage") {
        storage(InstanceStoragePage(rows = Load.Ready(STORAGE_ROWS), total = 3, more = true))
    },
    Story("instance-admin-storage-loading") { storage(InstanceStoragePage()) },
    Story("instance-admin-storage-empty") { storage(InstanceStoragePage(rows = Load.Ready(emptyList()))) },
    Story("instance-admin-storage-filtered") {
        storage(InstanceStoragePage(filter = StorageFilter.Over90, rows = Load.Ready(STORAGE_ROWS.take(2)), total = 2))
    },
    Story("instance-admin-storage-failed") { storage(InstanceStoragePage(rows = Load.Failed("The server didn't answer."))) },
    Story("instance-admin-storage-no-right") { storage(InstanceStoragePage(rows = Load.Ready(STORAGE_ROWS)), ALL.copy(storage = false)) },
    Story("instance-admin-storage-long") {
        storage(InstanceStoragePage(rows = Load.Ready(List(14) { i -> STORAGE_ROWS[0].copy(userId = "u$i", username = "user$i", percent = 90.0) }), total = 14))
    },
    Story("instance-admin-storage-quota") {
        storage(InstanceStoragePage(rows = Load.Ready(STORAGE_ROWS), quotaFor = "u1", quotaText = "10"))
    },
    Story("instance-admin-storage-quota-invalid") {
        storage(InstanceStoragePage(rows = Load.Ready(STORAGE_ROWS), quotaFor = "u1", quotaText = "x"))
    },
    Story("instance-admin-storage-quota-failed") {
        storage(
            InstanceStoragePage(
                rows = Load.Ready(STORAGE_ROWS),
                quotaFor = "u1",
                quotaText = "10",
                quotaError = InstanceAdminText.STORAGE_QUOTA_FAILED,
            ),
        )
    },
    Story("instance-admin-storage-recalc-busy") {
        storage(InstanceStoragePage(rows = Load.Ready(listOf(STORAGE_ROWS[0].copy(busy = true))), total = 1))
    },
    Story("instance-admin-storage-menu") {
        storage(InstanceStoragePage(rows = Load.Ready(STORAGE_ROWS), total = 3, actionsFor = "u2"))
    },
)

private fun communityWith(index: Int) = InstanceCommunityRow(
    id = "c$index",
    name = "Community $index with a long name",
    description = null,
    avatarFileId = null,
    memberCount = index.toLong(),
    channelCount = index.toLong() * 2,
    created = "Jan $index, 2026",
)
