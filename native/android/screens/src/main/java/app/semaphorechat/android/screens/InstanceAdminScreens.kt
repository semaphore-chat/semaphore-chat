// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Avatar
import app.semaphorechat.android.kit.AvatarShape
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.ConfirmPhrase
import app.semaphorechat.android.kit.ConfirmTone
import app.semaphorechat.android.kit.Dialog
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconButtonVariant
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.PasswordField
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.PillTone
import app.semaphorechat.android.kit.SelectField
import app.semaphorechat.android.kit.SelectOption
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.Switch
import app.semaphorechat.android.kit.Tabs
import app.semaphorechat.android.kit.TabsVariant
import app.semaphorechat.android.kit.TabItem
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextFieldContent
import app.semaphorechat.android.kit.TextFieldType
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.personColour

/** Test tags of the instance admin pages, for the screen tests and the device test. */
object InstanceAdminTags {
    const val LIST = "instance-admin-list"
    const val DASHBOARD = "instance-admin-dashboard"
    const val ATTENTION = "instance-admin-attention"
    const val TOTALS = "instance-admin-totals"
    const val STORAGE = "instance-admin-storage"
    const val USERS = "instance-admin-users"
    const val USERS_SEARCH = "instance-admin-users-search"
    const val USERS_MORE = "instance-admin-users-more"
    const val USER = "instance-admin-user"
    const val COMMUNITIES = "instance-admin-communities"
    const val COMMUNITIES_SEARCH = "instance-admin-communities-search"
    const val COMMUNITIES_MORE = "instance-admin-communities-more"
    const val COMMUNITY = "instance-admin-community"
    const val COMMUNITY_DELETE = "instance-admin-community-delete"
    const val ROLES = "instance-admin-roles"
    const val ROLE_NEW = "instance-admin-role-new"
    const val ROLE_EDITOR = "instance-admin-role-editor"
    const val ROLE_NAME = "instance-admin-role-name"
    const val ROLE_SAVE = "instance-admin-role-save"
    const val ROLE_DELETE = "instance-admin-role-delete"
    const val ROLE_USERS = "instance-admin-role-users"
    const val STORAGE_LIST = "instance-admin-storage-list"
    const val STORAGE_MORE = "instance-admin-storage-more"
    const val STORAGE_QUOTA_FIELD = "instance-admin-storage-quota-field"
    const val STORAGE_QUOTA_SAVE = "instance-admin-storage-quota-save"
    const val INVITES = "instance-admin-invites"
    const val INVITES_CREATE = "instance-admin-invites-create"
    const val INVITES_DELETE = "instance-admin-invites-delete"
    const val SIGN_IN = "instance-admin-sign-in"
    const val SETTINGS = "instance-admin-settings"
    const val SETTINGS_SAVE = "instance-admin-settings-save"
    const val SETTINGS_NAME = "instance-admin-settings-name"
    const val SETTINGS_DESCRIPTION = "instance-admin-settings-description"
    const val SETTINGS_QUOTA = "instance-admin-settings-quota"
    const val SETTINGS_MAX_FILE = "instance-admin-settings-max-file"
    const val RESET_PASSWORD = "instance-admin-reset-password"
    fun section(section: InstanceAdminSection) = "instance-admin-section-${section.name}"
    fun user(id: String) = "instance-admin-user-$id"
    fun invite(code: String) = "instance-admin-invite-$code"
    fun copy(code: String) = "instance-admin-copy-$code"
    fun deleteInvite(code: String) = "instance-admin-delete-$code"
    fun role(id: String) = "instance-admin-role-$id"
    fun action(action: String) = "instance-admin-action-$action"
    fun community(id: String) = "instance-admin-community-$id"
    fun roleRow(id: String) = "instance-admin-role-row-$id"
    fun roleDelete(id: String) = "instance-admin-role-delete-$id"
    fun roleUsers(id: String) = "instance-admin-role-users-$id"
    fun roleAction(action: String) = "instance-admin-role-action-$action"
    fun roleGroup(label: String) = "instance-admin-role-group-$label"
    fun storageRow(id: String) = "instance-admin-storage-$id"
    fun storageMenu(id: String) = "instance-admin-storage-menu-$id"
    fun userQuota(id: String) = "instance-admin-user-quota-$id"
}

/**
 * The admin area's list: every section part 1 ships, a locked one off with the permission it needs
 * (desktop lists every page and disables what the rights don't open).
 */
@Composable
fun InstanceAdminListScreen(
    rights: InstanceRights?,
    onOpen: (InstanceAdminSection) -> Unit,
    onBack: () -> Unit,
    /** The section open beside the list (Compact and Wide): its row is the selected one. */
    selected: InstanceAdminSection? = null,
) {
    SettingsFrame(InstanceAdminText.TITLE, onBack) {
        if (rights == null) {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) { repeat(4) { Skeleton(SkeletonShape.TextLines(1)) } }
            return@SettingsFrame
        }
        Column(Modifier.testTag(InstanceAdminTags.LIST), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            // "Sign-in" is left out rather than locked: most people and older servers have no use for it.
            InstanceAdminSection.entries.filter { it != InstanceAdminSection.SignIn || rights.signIn }.forEach { section ->
                val locked = sectionLockedReason(section, rights)
                ListRow(
                    section.title,
                    secondary = locked,
                    size = ListRowSize.Lg,
                    leading = { Icon(section.icon(), size = IconSize.Md) },
                    chevron = locked == null,
                    enabled = locked == null,
                    selected = section == selected,
                    onClick = { onOpen(section) },
                    modifier = Modifier.testTag(InstanceAdminTags.section(section)),
                )
            }
        }
    }
}

private fun InstanceAdminSection.icon() = when (this) {
    InstanceAdminSection.Dashboard -> Icons.LayoutDashboard
    InstanceAdminSection.Users -> Icons.Users
    InstanceAdminSection.Communities -> Icons.LayoutGrid
    InstanceAdminSection.Invites -> Icons.Link
    InstanceAdminSection.Roles -> Icons.Shield
    InstanceAdminSection.Storage -> Icons.HardDrive
    InstanceAdminSection.Settings -> Icons.Settings
    InstanceAdminSection.SignIn -> Icons.Lock
}

// ----- dashboard --------------------------------------------------------------------------------

/**
 * Settings > Instance admin > Dashboard: what needs attention, the totals, and the server's and
 * storage's figures, as desktop draws them. A tile or an attention action opens the page core
 * named; a page this user may not open, or this build hasn't got, says why and stays off.
 */
@Composable
fun InstanceDashboardScreen(
    dashboard: Load<DashboardModel>,
    rights: InstanceRights,
    actions: DashboardActions,
    onBack: () -> Unit,
) {
    SettingsFrame(InstanceAdminText.DASHBOARD, onBack) {
        when (dashboard) {
            Load.Loading -> SectionSkeleton(InstanceAdminText.CHECKING, 4)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                dashboard.message,
                title = InstanceAdminText.DASHBOARD_FAILED,
                action = AlertAction(InstanceAdminText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> {
                if (!rights.dashboard) {
                    Alert(AlertSeverity.Info, InstanceAdminText.joinPermission(InstanceAdminText.PERM_READ_STATS))
                    return@SettingsFrame
                }
                DashboardBody(dashboard.value, actions)
            }
        }
    }
}

/** What the dashboard's attention rows and tiles do. */
class DashboardActions(
    val onOpen: (InstanceAdminSection) -> Unit = {},
    /** The Banned tile: Users filtered to banned users. */
    val onOpenBanned: () -> Unit = {},
    /** Storage's attention item, with the usage filter it asks for. */
    val onOpenStorage: (Int) -> Unit = {},
    val onOpenUrl: (String) -> Unit = {},
    val onRetry: () -> Unit = {},
)

@Composable
private fun DashboardBody(model: DashboardModel, actions: DashboardActions) {
    Column(Modifier.testTag(InstanceAdminTags.DASHBOARD), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg)) {
        Attention(model, actions)
        Totals(model, actions)
        model.storage?.let { StorageCard(it) }
    }
}

@Composable
private fun Attention(model: DashboardModel, actions: DashboardActions) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        Text(InstanceAdminText.NEEDS_ATTENTION, variant = TextVariant.Name, heading = true)
        when {
            model.checkingAttention -> Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
                modifier = Modifier.semantics { contentDescription = InstanceAdminText.CHECKING },
            ) { Spinner(); Text(InstanceAdminText.CHECKING, tone = TextTone.Secondary) }
            model.attention.isEmpty() -> Alert(AlertSeverity.Success, InstanceAdminText.ALL_GOOD)
            else -> Column(
                Modifier.testTag(InstanceAdminTags.ATTENTION),
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
            ) {
                model.attention.forEach { row -> AttentionItem(row, actions) }
            }
        }
    }
}

@Composable
private fun AttentionItem(row: AttentionRow, actions: DashboardActions) {
    val severity = if (row.level == AttentionLevel.Error) AlertSeverity.Danger else AlertSeverity.Warning
    val action = if (row.enabled) {
        AlertAction(row.action) {
            when (val target = row.target) {
                is AttentionTarget.Page -> {
                    if (target.section == InstanceAdminSection.Storage && target.storageMinPercent != null) {
                        actions.onOpenStorage(target.storageMinPercent)
                    } else {
                        actions.onOpen(target.section)
                    }
                }
                is AttentionTarget.Url -> actions.onOpenUrl(target.url)
                AttentionTarget.Retry -> actions.onRetry()
            }
        }
    } else {
        null
    }
    Alert(severity, row.detail.orEmpty(), title = row.title, action = action)
}

@Composable
private fun Totals(model: DashboardModel, actions: DashboardActions) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        Text(InstanceAdminText.TOTALS, variant = TextVariant.Name, heading = true)
        val tiles = model.tiles
        if (tiles == null) {
            Column(
                modifier = Modifier.semantics { contentDescription = InstanceAdminText.TOTALS },
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
            ) { repeat(3) { row -> Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), modifier = Modifier.fillMaxWidth()) { repeat(2) { Skeleton(SkeletonShape.TextLines(2), Modifier.weight(1f)) } } } }
        } else {
            Column(Modifier.testTag(InstanceAdminTags.TOTALS), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                tiles.chunked(2).forEach { pair ->
                    Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), modifier = Modifier.fillMaxWidth()) {
                        pair.forEach { tile ->
                            Card(
                                modifier = Modifier.weight(1f),
                                onClick = tile.section?.let { section ->
                                    val click: () -> Unit = if (tile.kind == StatKind.Banned) {
                                        { actions.onOpenBanned() }
                                    } else {
                                        { actions.onOpen(section) }
                                    }
                                    click
                                },
                            ) {
                                Icon(tile.kind.icon(), size = IconSize.Md)
                                Text(tile.value, variant = TextVariant.Title)
                                Text(tile.label, variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
                            }
                        }
                        if (pair.size == 1) Box(Modifier.weight(1f))
                    }
                }
            }
        }
    }
}

private fun StatKind.icon() = when (this) {
    StatKind.Users -> Icons.Users
    StatKind.Communities -> Icons.LayoutGrid
    StatKind.Channels -> Icons.MessagesSquare
    StatKind.Messages -> Icons.MessageSquare
    StatKind.Invites -> Icons.Link
    StatKind.Banned -> Icons.Ban
}

@Composable
private fun StorageCard(storage: DashboardStorage) {
    SettingsGroup(InstanceAdminText.STORAGE_AND_SERVER) {
        Card(Modifier.testTag(InstanceAdminTags.STORAGE)) {
            storage.disk?.let { UsageLineRow(it) }
            UsageLineRow(storage.memory)
            storage.server.forEach { InfoRow(it) }
        }
        Card {
            storage.files.forEach { InfoRow(it) }
            if (storage.kinds.isNotEmpty()) {
                Text(InstanceAdminText.BY_TYPE, variant = TextVariant.Meta, tone = TextTone.Secondary)
                storage.kinds.forEach { InfoRow(it) }
            }
        }
    }
}

@Composable
private fun UsageLineRow(line: UsageLine) {
    InfoRow(InfoLine(line.label, InstanceAdminText.usage(line.used, line.total, line.percent)))
}

@Composable
private fun InfoRow(line: InfoLine) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md), verticalAlignment = Alignment.CenterVertically) {
        Text(line.label, variant = TextVariant.Meta, tone = TextTone.Secondary, modifier = Modifier.weight(1f))
        Text(line.value, variant = TextVariant.Meta, modifier = Modifier.weight(1f))
    }
}

// ----- users ------------------------------------------------------------------------------------

/**
 * Settings > Instance admin > Users: the search and the two filters, then a row per user a page at
 * a time, with Load more while the server has more. A row opens the user's page.
 */
@Composable
fun InstanceUsersScreen(
    page: InstanceUsersPage,
    actions: UsersActions,
    onBack: () -> Unit,
) {
    SettingsFrame(InstanceAdminSection.Users.title, onBack) {
        TextField(
            page.query.search,
            { actions.onSearch(it) },
            label = InstanceAdminText.SEARCH_USERS,
            placeholder = InstanceAdminText.SEARCH_USERS_PLACEHOLDER,
            startIcon = Icons.Search,
            modifier = Modifier.testTag(InstanceAdminTags.USERS_SEARCH),
        )
        Text(InstanceAdminText.STATUS, variant = TextVariant.Meta, tone = TextTone.Secondary)
        Tabs(
            tabs = UsersStatusFilter.entries.map { TabItem(it.name, it.label) },
            value = page.query.status.name,
            onChange = { actions.onStatus(UsersStatusFilter.valueOf(it)) },
            label = InstanceAdminText.STATUS,
            variant = TabsVariant.Segmented,
            fullWidth = true,
        )
        Text(InstanceAdminText.ROLE, variant = TextVariant.Meta, tone = TextTone.Secondary)
        Tabs(
            tabs = UsersRoleFilter.entries.map { TabItem(it.name, it.label) },
            value = page.query.role.name,
            onChange = { actions.onRole(UsersRoleFilter.valueOf(it)) },
            label = InstanceAdminText.ROLE,
            variant = TabsVariant.Segmented,
            fullWidth = true,
        )
        when (val rows = page.rows) {
            Load.Loading -> Column(
                modifier = Modifier.semantics { contentDescription = InstanceAdminText.LOADING_USERS },
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
            ) { repeat(5) { Skeleton(SkeletonShape.TextLines(2)) } }
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                rows.message,
                action = AlertAction(InstanceAdminText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> Column(
                Modifier.testTag(InstanceAdminTags.USERS),
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
            ) {
                SettingsGroup(InstanceAdminText.userCount(rows.value.size)) {
                    if (rows.value.isEmpty()) {
                        Card { Text(InstanceAdminText.NO_USERS, variant = TextVariant.Name) }
                    } else {
                        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                            rows.value.forEach { row -> UserRow(row, onOpen = { actions.onOpen(row.id) }) }
                        }
                    }
                }
                page.moreError?.let { Alert(AlertSeverity.Danger, it, action = AlertAction(InstanceAdminText.TRY_AGAIN, actions.onMore)) }
                if (page.more) {
                    Button(
                        InstanceAdminText.LOAD_MORE,
                        onClick = actions.onMore,
                        loading = page.loadingMore,
                        fullWidth = true,
                        modifier = Modifier.testTag(InstanceAdminTags.USERS_MORE),
                    )
                }
            }
        }
    }
}

/** What the users list does. */
class UsersActions(
    val onSearch: (String) -> Unit = {},
    val onStatus: (UsersStatusFilter) -> Unit = {},
    val onRole: (UsersRoleFilter) -> Unit = {},
    val onOpen: (String) -> Unit = {},
    val onMore: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

@Composable
private fun UserRow(row: InstanceUserRow, onOpen: () -> Unit) {
    val name = row.userName()
    val handle = "@${row.username}".takeIf { name != row.username }
    // The sign-in notes lead: a long email would cut them off.
    val secondary = (row.signInNotes + listOfNotNull(handle, row.email?.takeIf { it.isNotBlank() }))
        .joinToString(" · ").ifEmpty { null }
    ListRow(
        name,
        modifier = Modifier.testTag(InstanceAdminTags.user(row.id)),
        secondary = secondary,
        size = ListRowSize.Lg,
        leading = { Avatar(name, colour = personColour(row.id), size = AvatarSize.Md, decorative = true) },
        trailing = {
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs), verticalAlignment = Alignment.CenterVertically) {
                if (row.isOwner) Pill(InstanceAdminText.OWNER_TAG, tone = PillTone.Accent, small = true)
                if (row.banned) Pill(InstanceAdminText.BANNED_TAG, tone = PillTone.Danger, small = true)
            }
        },
        capTrailing = true,
        chevron = true,
        onClick = onOpen,
    )
}

/**
 * One user's page: who they are, then each action core allows (off with its reason), and their
 * instance roles, assigned and removed one at a time.
 */
@Composable
fun InstanceUserScreen(
    page: UserPageModel,
    rights: InstanceRights,
    actions: UserActions,
    onBack: () -> Unit,
) {
    SettingsFrame((page.user as? Load.Ready)?.value?.userName() ?: InstanceAdminText.USER, onBack) {
        when (val user = page.user) {
            Load.Loading -> SectionSkeleton(InstanceAdminText.LOADING_USERS, 4)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                user.message,
                action = AlertAction(InstanceAdminText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> {
                UserHeader(user.value)
                page.notice?.let { Alert(AlertSeverity.Success, it) }
                UserActionRows(user.value, page, actions)
                RolesSection(page, rights, user.value.actions.roles == null, actions)
            }
        }
    }
    val user = (page.user as? Load.Ready)?.value
    if (user != null) {
        ConfirmDialog(
            open = page.panel == UserPanel.Ban,
            title = InstanceAdminText.BAN_USER,
            description = InstanceAdminText.banBody(user.username),
            confirmLabel = InstanceAdminText.BAN,
            onConfirm = actions.onConfirm,
            onCancel = actions.onCancel,
            busy = page.busy,
            error = page.error,
            tone = ConfirmTone.Destructive,
        )
        ConfirmDialog(
            open = page.panel == UserPanel.Delete,
            title = InstanceAdminText.DELETE_USER,
            description = listOfNotNull(InstanceAdminText.deleteBody(user.username), user.deleteWarning).joinToString(" "),
            confirmLabel = InstanceAdminText.DELETE,
            onConfirm = actions.onConfirm,
            onCancel = actions.onCancel,
            busy = page.busy,
            error = page.error,
            tone = ConfirmTone.Destructive,
        )
        ConfirmDialog(
            open = page.panel == UserPanel.Owner,
            title = if (user.isOwner) InstanceAdminText.REMOVE_OWNER else InstanceAdminText.MAKE_OWNER,
            description = if (user.isOwner) InstanceAdminText.removeOwnerBody(user.username) else InstanceAdminText.makeOwnerBody(user.username),
            confirmLabel = if (user.isOwner) InstanceAdminText.REMOVE_OWNER else InstanceAdminText.MAKE_OWNER,
            onConfirm = actions.onConfirm,
            onCancel = actions.onCancel,
            busy = page.busy,
            error = page.error,
            tone = ConfirmTone.Neutral,
        )
        user.removeLink?.let { link ->
            ConfirmDialog(
                open = page.panel == UserPanel.RemoveLink,
                title = link.title,
                description = link.description,
                confirmLabel = link.confirm,
                onConfirm = actions.onConfirm,
                onCancel = actions.onCancel,
                busy = page.busy,
                error = page.error,
                tone = ConfirmTone.Destructive,
            )
        }
        ResetPasswordDialog(open = page.panel == UserPanel.ResetPassword, page = page, userName = user.username, actions = actions)
        QuotaDialog(open = page.panel == UserPanel.Quota, page = page, name = user.userName(), actions = actions)
    }
}

/** What one user's page does. */
class UserActions(
    val onAsk: (UserPanel) -> Unit = {},
    /** Unban asks nothing (desktop's menu): it sends the change and the page reads it again. */
    val onUnban: () -> Unit = {},
    val onCancel: () -> Unit = {},
    val onConfirm: () -> Unit = {},
    val onPassword: (String) -> Unit = {},
    val onPasswordVisible: (Boolean) -> Unit = {},
    val onGeneratePassword: () -> Unit = {},
    val onCopyPassword: () -> Unit = {},
    val onQuota: (String) -> Unit = {},
    val onToggleRole: (String, Boolean) -> Unit = { _, _ -> },
    val onRetry: () -> Unit = {},
)

/** The name a user's page and row lead with: their display name, or their username when it is unset. */
private fun InstanceUserRow.userName(): String =
    displayName?.takeIf { it.isNotBlank() && it != username } ?: username

@Composable
private fun UserHeader(row: InstanceUserRow) {
    val name = row.displayName?.takeIf { it.isNotBlank() && it != row.username }
    Card(Modifier.testTag(InstanceAdminTags.USER)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
            Avatar(name ?: row.username, colour = personColour(row.id), size = AvatarSize.Lg, decorative = true)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Text(name ?: row.username, variant = TextVariant.Name, truncate = true)
                Text("@${row.username}", variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
                row.email?.takeIf { it.isNotBlank() }?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true) }
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
            if (row.isOwner) Pill(InstanceAdminText.OWNER_TAG, tone = app.semaphorechat.android.kit.PillTone.Accent, small = true)
            if (row.banned) Pill(InstanceAdminText.BANNED_TAG, tone = app.semaphorechat.android.kit.PillTone.Danger, small = true)
            Text(row.storage, variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
        Text(row.joined, variant = TextVariant.Meta, tone = TextTone.Secondary)
        Text(row.lastSeen ?: InstanceAdminText.NO_ACTIVITY, variant = TextVariant.Meta, tone = TextTone.Secondary)
        if (row.signInNotes.isNotEmpty()) {
            Text(row.signInNotes.joinToString(" · "), variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
    }
}

@Composable
private fun UserActionRows(row: InstanceUserRow, page: UserPageModel, actions: UserActions) {
    val busy = page.busy
    SettingsGroup(InstanceAdminText.ACTIONS) {
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            UserActionRow(
                if (row.isOwner) InstanceAdminText.REMOVE_OWNER else InstanceAdminText.MAKE_OWNER,
                Icons.Crown,
                row.actions.setOwner,
                busy,
                InstanceAdminTags.action("owner"),
                actions,
                UserPanel.Owner,
            )
            UserActionRow(InstanceAdminText.RESET_PASSWORD, Icons.RotateCcwKey, row.actions.resetPassword, busy, InstanceAdminTags.action("password"), actions, UserPanel.ResetPassword)
            row.removeLink?.let {
                UserActionRow(it.action, Icons.Link, null, busy, InstanceAdminTags.action("remove-link"), actions, UserPanel.RemoveLink, danger = true)
            }
            UserActionRow(InstanceAdminText.STORAGE_SET_QUOTA, Icons.HardDrive, row.actions.setQuota, busy, InstanceAdminTags.action("quota"), actions, UserPanel.Quota)
            if (row.banned) {
                UserActionRow(
                    InstanceAdminText.UNBAN_USER,
                    Icons.Ban,
                    row.actions.unban,
                    busy,
                    InstanceAdminTags.action("unban"),
                    actions,
                    UserPanel.Ban,
                    danger = true,
                    onClick = actions.onUnban,
                )
            } else {
                UserActionRow(InstanceAdminText.BAN, Icons.Ban, row.actions.ban, busy, InstanceAdminTags.action("ban"), actions, UserPanel.Ban, danger = true)
            }
            UserActionRow(InstanceAdminText.DELETE_USER, Icons.Trash2, row.actions.delete, busy, InstanceAdminTags.action("delete"), actions, UserPanel.Delete, danger = true)
        }
    }
}

@Composable
private fun UserActionRow(
    label: String,
    icon: ImageVector,
    reason: String?,
    busy: Boolean,
    tag: String,
    actions: UserActions,
    panel: UserPanel,
    danger: Boolean = false,
    /** Sends at once instead of asking (Unban); the dialog panels leave it null. */
    onClick: (() -> Unit)? = null,
) {
    ListRow(
        label,
        modifier = Modifier.testTag(tag),
        secondary = reason,
        leading = {
            if (danger) Icon(icon, size = IconSize.Md, colour = Kit.palette.danger) else Icon(icon, size = IconSize.Md)
        },
        chevron = reason == null,
        enabled = reason == null && !busy,
        busy = busy,
        onClick = onClick ?: { actions.onAsk(panel) },
    )
}

@Composable
private fun RolesSection(page: UserPageModel, rights: InstanceRights, editable: Boolean, actions: UserActions) {
    SettingsGroup(InstanceAdminText.MANAGE_ROLES) {
        when (val roles = page.roles) {
            Load.Loading -> Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                Spinner()
                Text(InstanceAdminText.LOADING_ROLES, tone = TextTone.Secondary)
            }
            is Load.Failed -> Alert(AlertSeverity.Danger, roles.message, action = AlertAction(InstanceAdminText.TRY_AGAIN, actions.onRetry))
            is Load.Ready -> {
                if (roles.value.owner) Alert(AlertSeverity.Info, InstanceAdminText.OWNER_ROLES_NOTE)
                if (roles.value.held.isEmpty() && roles.value.available.isEmpty()) {
                    Text(InstanceAdminText.ROLES_EMPTY, tone = TextTone.Secondary)
                }
                if (roles.value.held.isNotEmpty()) RoleGroup(InstanceAdminText.ASSIGNED_ROLES, roles.value.held, editable, actions)
                if (roles.value.available.isNotEmpty()) RoleGroup(InstanceAdminText.AVAILABLE_ROLES, roles.value.available, editable, actions)
            }
        }
        if (!rights.usersUpdate) Text(InstanceAdminText.joinPermission(InstanceAdminText.PERM_UPDATE_USERS), variant = TextVariant.Meta, tone = TextTone.Secondary)
    }
}

@Composable
private fun RoleGroup(title: String, roles: List<InstanceRoleItem>, editable: Boolean, actions: UserActions) {
    Text(title, variant = TextVariant.Name)
    roles.forEach { role ->
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs), modifier = Modifier.testTag(InstanceAdminTags.role(role.id))) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), modifier = Modifier.fillMaxWidth()) {
                Text(role.name, variant = TextVariant.Body, modifier = Modifier.weight(1f), truncate = true)
                Button(
                    if (role.held) InstanceAdminText.REMOVE else InstanceAdminText.ASSIGN,
                    onClick = { actions.onToggleRole(role.id, role.held) },
                    variant = if (role.held) ButtonVariant.QuietDanger else ButtonVariant.Primary,
                    size = ButtonSize.Sm,
                    loading = role.busy,
                    enabled = editable,
                )
            }
            role.error?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Danger) }
        }
    }
}

@Composable
private fun QuotaDialog(open: Boolean, page: UserPageModel, name: String, actions: UserActions) {
    val problem = storageQuotaError(page.quota)
    val ready = page.quota.trim().isNotEmpty() && problem == null
    Dialog(
        open = open,
        onClose = { if (!page.busy) actions.onCancel() },
        title = InstanceAdminText.storageQuotaFor(name),
        content = {
            page.error?.let { Alert(AlertSeverity.Danger, it) }
            Text(InstanceAdminText.STORAGE_QUOTA_HELP, variant = TextVariant.Meta, tone = TextTone.Secondary)
            TextField(
                page.quota,
                actions.onQuota,
                label = InstanceAdminText.STORAGE_QUOTA_FIELD,
                error = problem,
                enabled = !page.busy,
                type = TextFieldType.Number,
                modifier = Modifier.testTag(InstanceAdminTags.STORAGE_QUOTA_FIELD),
            )
        },
    ) {
        Button(InstanceAdminText.CANCEL, onClick = { if (!page.busy) actions.onCancel() }, variant = ButtonVariant.Ghost, fullWidth = true, enabled = !page.busy)
        Button(
            InstanceAdminText.STORAGE_QUOTA_SAVE,
            onClick = actions.onConfirm,
            variant = ButtonVariant.Primary,
            fullWidth = true,
            loading = page.busy,
            enabled = ready,
            modifier = Modifier.testTag(InstanceAdminTags.STORAGE_QUOTA_SAVE),
        )
    }
}

@Composable
private fun ResetPasswordDialog(open: Boolean, page: UserPageModel, userName: String, actions: UserActions) {
    val problem = passwordError(page.password)
    Dialog(
        open = open,
        onClose = { if (!page.busy) actions.onCancel() },
        title = InstanceAdminText.resetPasswordTitle(userName),
        description = InstanceAdminText.THEIR_SESSIONS_END,
        content = {
            page.error?.let { Alert(AlertSeverity.Danger, it) }
            PasswordField(
                page.password,
                actions.onPassword,
                label = InstanceAdminText.NEW_PASSWORD,
                error = problem,
                enabled = !page.busy,
                contentType = null, // someone else's password: never offered to the admin's manager
                visible = page.passwordVisible,
                onVisibleChange = actions.onPasswordVisible,
                modifier = Modifier.testTag(InstanceAdminTags.RESET_PASSWORD),
            )
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                Button(
                    InstanceAdminText.GENERATE,
                    onClick = actions.onGeneratePassword,
                    variant = ButtonVariant.Soft,
                    size = ButtonSize.Sm,
                    enabled = !page.busy,
                )
                if (page.password.isNotEmpty()) {
                    Button(
                        InstanceAdminText.COPY,
                        onClick = actions.onCopyPassword,
                        variant = ButtonVariant.Ghost,
                        size = ButtonSize.Sm,
                        startIcon = Icons.Copy,
                        enabled = !page.busy,
                    )
                }
            }
        },
    ) {
        Button(InstanceAdminText.CANCEL, onClick = { if (!page.busy) actions.onCancel() }, variant = ButtonVariant.Ghost, fullWidth = true, enabled = !page.busy)
        Button(
            InstanceAdminText.RESET_PASSWORD,
            onClick = actions.onConfirm,
            variant = ButtonVariant.Primary,
            fullWidth = true,
            loading = page.busy,
            enabled = problem == null && page.password.isNotEmpty(),
        )
    }
}

// ----- communities ------------------------------------------------------------------------------

/**
 * Settings > Instance admin > Communities: the search, then a row per community a page at a time,
 * with Load more while the server has more. A row opens the community's page.
 */
@Composable
fun InstanceCommunitiesScreen(page: InstanceCommunitiesPage, actions: CommunitiesActions, onBack: () -> Unit) {
    SettingsFrame(InstanceAdminSection.Communities.title, onBack) {
        TextField(
            page.search,
            actions.onSearch,
            label = InstanceAdminText.SEARCH_COMMUNITIES,
            placeholder = InstanceAdminText.SEARCH_COMMUNITIES_PLACEHOLDER,
            startIcon = Icons.Search,
            modifier = Modifier.testTag(InstanceAdminTags.COMMUNITIES_SEARCH),
        )
        when (val rows = page.rows) {
            Load.Loading -> SectionSkeleton(InstanceAdminText.LOADING_COMMUNITIES, 5)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                rows.message,
                title = InstanceAdminText.COMMUNITIES_FAILED,
                action = AlertAction(InstanceAdminText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> Column(
                Modifier.testTag(InstanceAdminTags.COMMUNITIES),
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
            ) {
                SettingsGroup(InstanceAdminText.communityCount(rows.value.size)) {
                    if (rows.value.isEmpty()) {
                        Card {
                            Text(
                                if (page.search.isBlank()) InstanceAdminText.NO_COMMUNITIES_FOUND else InstanceAdminText.NO_COMMUNITIES_MATCH,
                                variant = TextVariant.Name,
                            )
                        }
                    } else {
                        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                            rows.value.forEach { row -> CommunityListRow(row, onOpen = { actions.onOpen(row.id) }) }
                        }
                    }
                }
                page.moreError?.let { Alert(AlertSeverity.Danger, it, action = AlertAction(InstanceAdminText.TRY_AGAIN, actions.onMore)) }
                if (page.more) {
                    Button(
                        InstanceAdminText.LOAD_MORE,
                        onClick = actions.onMore,
                        loading = page.loadingMore,
                        fullWidth = true,
                        modifier = Modifier.testTag(InstanceAdminTags.COMMUNITIES_MORE),
                    )
                }
            }
        }
    }
}

/** What the communities list does. */
class CommunitiesActions(
    val onSearch: (String) -> Unit = {},
    val onMore: () -> Unit = {},
    val onOpen: (String) -> Unit = {},
    val onRetry: () -> Unit = {},
)

@Composable
private fun CommunityListRow(row: InstanceCommunityRow, onOpen: () -> Unit) {
    ListRow(
        row.name,
        secondary = row.meta,
        size = ListRowSize.Lg,
        leading = {
            Avatar(
                row.name,
                colour = personColour(row.id),
                size = AvatarSize.Md,
                shape = AvatarShape.Rounded,
                decorative = true,
                picture = row.avatarFileId,
            )
        },
        chevron = true,
        onClick = onOpen,
        modifier = Modifier.testTag(InstanceAdminTags.community(row.id)),
    )
}

/**
 * One community's page: who it is, its counts, and Force delete (typed, and only with
 * DELETE_COMMUNITY).
 */
@Composable
fun InstanceCommunityScreen(
    community: Load<InstanceCommunityDetail>,
    rights: InstanceRights,
    confirm: Boolean,
    deleting: Boolean,
    error: String?,
    phrase: String,
    actions: CommunityActions,
    onBack: () -> Unit,
) {
    val ready = (community as? Load.Ready)?.value
    SettingsFrame(ready?.community?.name ?: InstanceAdminText.COMMUNITY, onBack) {
        when (community) {
            Load.Loading -> SectionSkeleton(InstanceAdminText.LOADING_COMMUNITIES, 3)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                community.message,
                action = AlertAction(InstanceAdminText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> CommunityBody(community.value, rights, deleting, actions)
        }
    }
    val row = ready?.community
    if (row != null) {
        ConfirmDialog(
            open = confirm,
            title = InstanceAdminText.DELETE_COMMUNITY_TITLE,
            description = InstanceAdminText.deleteCommunityBody(row.name),
            confirmLabel = InstanceAdminText.DELETE_COMMUNITY,
            onConfirm = actions.onConfirm,
            onCancel = actions.onCancel,
            busy = deleting,
            error = error,
            tone = ConfirmTone.Destructive,
            phrase = ConfirmPhrase(row.name, phrase, actions.onPhrase, InstanceAdminText.COMMUNITY_NAME_FIELD),
        )
    }
}

/** What a community's page does. */
class CommunityActions(
    val onAskDelete: (String) -> Unit = {},
    val onPhrase: (String) -> Unit = {},
    val onConfirm: () -> Unit = {},
    val onCancel: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

@Composable
private fun CommunityBody(detail: InstanceCommunityDetail, rights: InstanceRights, deleting: Boolean, actions: CommunityActions) {
    val row = detail.community
    Card(Modifier.testTag(InstanceAdminTags.COMMUNITY)) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
            Avatar(
                row.name,
                colour = personColour(row.id),
                size = AvatarSize.Lg,
                shape = AvatarShape.Rounded,
                decorative = true,
                picture = row.avatarFileId,
            )
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Text(row.name, variant = TextVariant.Name, truncate = true)
                row.description?.takeIf { it.isNotBlank() }?.let {
                    Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary)
                }
            }
        }
    }
    SettingsGroup(InstanceAdminText.COMMUNITY_DETAILS) {
        Card {
            InfoRow(InfoLine(InstanceAdminText.MEMBERS, InstanceAdminText.grouped(row.memberCount)))
            InfoRow(InfoLine(InstanceAdminText.CHANNELS, InstanceAdminText.grouped(row.channelCount)))
            InfoRow(InfoLine(InstanceAdminText.MESSAGES, InstanceAdminText.grouped(detail.messageCount)))
            InfoRow(InfoLine(InstanceAdminText.CREATED, row.created))
        }
    }
    SettingsGroup(InstanceAdminText.COMMUNITY_ACTIONS) {
        ListRow(
            InstanceAdminText.DELETE_COMMUNITY,
            secondary = if (rights.communitiesDelete) null else InstanceAdminText.joinPermission(InstanceAdminText.PERM_DELETE_COMMUNITIES),
            leading = { Icon(Icons.Trash2, size = IconSize.Md, colour = Kit.palette.danger) },
            enabled = rights.communitiesDelete && !deleting,
            onClick = { actions.onAskDelete(row.id) },
            modifier = Modifier.testTag(InstanceAdminTags.COMMUNITY_DELETE),
        )
    }
    if (!rights.communitiesDelete) {
        Text(InstanceAdminText.joinPermission(InstanceAdminText.PERM_DELETE_COMMUNITIES), variant = TextVariant.Meta, tone = TextTone.Secondary)
    }
}

// ----- instance roles ---------------------------------------------------------------------------

/** Settings > Instance admin > Roles: New role, then the instance roles and their users. */
@Composable
fun InstanceRolesScreen(page: InstanceRolesPage, rights: InstanceRights, actions: RolesActions, onBack: () -> Unit) {
    SettingsFrame(InstanceAdminSection.Roles.title, onBack) {
        Button(
            InstanceAdminText.NEW_ROLE,
            onClick = actions.onCreate,
            variant = ButtonVariant.Primary,
            startIcon = Icons.UserPlus,
            fullWidth = true,
            enabled = rights.rolesWrite,
            modifier = Modifier.testTag(InstanceAdminTags.ROLE_NEW),
        )
        if (!rights.rolesWrite) {
            Text(InstanceAdminText.joinPermission(InstanceAdminText.PERM_UPDATE_SETTINGS), variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
        page.notice?.let { Alert(AlertSeverity.Success, it) }
        when (val rows = page.rows) {
            Load.Loading -> SectionSkeleton(InstanceAdminText.ROLE_LOADING, 4)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                rows.message,
                title = InstanceAdminText.ROLES_FAILED,
                action = AlertAction(InstanceAdminText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> SettingsGroup(InstanceAdminText.roleCount(rows.value.size)) {
                if (rows.value.isEmpty()) {
                    Card {
                        Text(InstanceAdminText.ROLE_NO_ROLES, variant = TextVariant.Name)
                        Text(InstanceAdminText.ROLE_NO_ROLES_HINT, variant = TextVariant.Meta, tone = TextTone.Secondary)
                    }
                } else {
                    Column(Modifier.testTag(InstanceAdminTags.ROLES), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                        rows.value.forEach { role ->
                            RoleListRow(role, actions)
                        }
                    }
                }
            }
        }
    }
    val target = page.confirmDelete?.let { id -> (page.rows as? Load.Ready)?.value?.firstOrNull { it.id == id } }
    ConfirmDialog(
        open = page.confirmDelete != null,
        title = InstanceAdminText.roleDeleteTitle(target?.name),
        description = InstanceAdminText.roleDeleteBody(target?.name),
        confirmLabel = InstanceAdminText.ROLE_DELETE,
        onConfirm = actions.onConfirmDelete,
        onCancel = actions.onCancelDelete,
        busy = target?.busy == true,
        error = target?.error,
    )
    RoleUsersDialog(page, actions.onCloseUsers, actions.onRetry)
}

/** What the roles list does. */
class RolesActions(
    val onCreate: () -> Unit = {},
    val onEdit: (String) -> Unit = {},
    val onAskDelete: (String) -> Unit = {},
    val onConfirmDelete: () -> Unit = {},
    val onCancelDelete: () -> Unit = {},
    val onCloseUsers: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

@Composable
private fun RoleListRow(role: InstanceRoleRow, actions: RolesActions) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        ListRow(
            role.name,
            secondary = if (role.isDefault) "${InstanceAdminText.ROLE_DEFAULT_TAG} · ${role.preview}" else role.preview,
            leading = { Icon(Icons.Shield, size = IconSize.Md) },
            size = ListRowSize.Lg,
            chevron = true,
            onClick = { actions.onEdit(role.id) },
            modifier = Modifier.testTag(InstanceAdminTags.roleRow(role.id)),
        )
        role.error?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Danger) }
    }
}

@Composable
private fun RoleUsersDialog(page: InstanceRolesPage, onClose: () -> Unit, onRetry: () -> Unit) {
    val roleId = page.usersRoleId
    val name = roleId?.let { id -> (page.rows as? Load.Ready)?.value?.firstOrNull { it.id == id }?.name } ?: InstanceAdminText.ROLES
    Dialog(
        open = roleId != null,
        onClose = onClose,
        title = InstanceAdminText.roleUsersTitle(name),
        content = {
            when (val users = page.users) {
                Load.Loading -> Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    Spinner()
                    Text(InstanceAdminText.LOADING_ROLE_USERS, tone = TextTone.Secondary)
                }
                is Load.Failed -> Alert(
                    AlertSeverity.Danger,
                    users.message,
                    title = InstanceAdminText.ROLE_USERS_FAILED,
                    action = AlertAction(InstanceAdminText.TRY_AGAIN, onRetry),
                )
                is Load.Ready -> {
                    if (users.value.isEmpty()) {
                        Text(InstanceAdminText.ROLE_NO_USERS, tone = TextTone.Secondary)
                    } else {
                        Text(InstanceAdminText.roleUsersCount(users.value.size), variant = TextVariant.Meta, tone = TextTone.Secondary)
                        Column(
                            Modifier
                                .heightIn(max = Tokens.Layout.DialogMd)
                                .verticalScroll(rememberScrollState())
                                .testTag(InstanceAdminTags.ROLE_USERS),
                            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
                        ) {
                            users.value.forEach { user ->
                                ListRow(
                                    user.name,
                                    leading = {
                                        Avatar(
                                            user.name,
                                            colour = personColour(user.id),
                                            size = AvatarSize.Sm,
                                            decorative = true,
                                            picture = user.avatarFileId,
                                        )
                                    },
                                )
                            }
                        }
                    }
                }
            }
        },
    ) {
        Button(InstanceAdminText.CLOSE, onClick = onClose, variant = ButtonVariant.Ghost, fullWidth = true)
    }
}

/** The role's editor: its name, the permission groups, Save, and Delete for a role that exists. */
@Composable
fun InstanceRoleEditorScreen(page: InstanceRolesPage, rights: InstanceRights, actions: RoleActions, onBack: () -> Unit) {
    val editor = page.editor
    val unsaved = editor?.takeIf { rights.rolesWrite && it.editable && it.hasUnsaved() }
    SettingsFrame(
        editor?.let { if (it.isNew) InstanceAdminText.NEW_ROLE else it.name } ?: InstanceAdminText.NEW_ROLE,
        onBack,
        // A save on its way doesn't hold Back: the store keeps it until it lands.
        dirty = unsaved != null && !unsaved.busy,
        onFlag = actions.onFlag,
        bar = unsaved?.let { current ->
            {
                UnsavedBar(
                    text = current.error ?: when {
                        current.touched && current.problem() != null -> current.problem().orEmpty()
                        current.flagged -> SettingsText.CAREFUL
                        else -> SettingsText.unsaved(current.changes())
                    },
                    danger = current.error != null || current.flagged || (current.touched && current.problem() != null),
                    saving = current.busy,
                    onReset = actions.onReset,
                    onSave = actions.onSave,
                    saveLabel = if (current.isNew) InstanceAdminText.CREATE_ROLE else SettingsText.SAVE,
                )
            }
        },
    ) {
        when {
            page.editorLoading -> SectionSkeleton(InstanceAdminText.ROLE_LOADING, 4)
            editor == null -> SectionSkeleton(InstanceAdminText.ROLE_LOADING, 4)
            else -> RoleEditorBody(editor, page, rights, actions)
        }
    }
    val target = editor?.roleId?.let { id -> (page.rows as? Load.Ready)?.value?.firstOrNull { it.id == id } }
    ConfirmDialog(
        open = page.confirmDelete != null,
        title = InstanceAdminText.roleDeleteTitle(target?.name),
        description = InstanceAdminText.roleDeleteBody(target?.name),
        confirmLabel = InstanceAdminText.ROLE_DELETE,
        onConfirm = actions.onConfirmDelete,
        onCancel = actions.onCancelDelete,
        busy = target?.busy == true,
        error = target?.error,
    )
    RoleUsersDialog(page, actions.onCloseUsers, actions.onRetry)
}

/** What the role editor does. */
class RoleActions(
    val onName: (String) -> Unit = {},
    val onAction: (String, Boolean) -> Unit = { _, _ -> },
    val onGroup: (String) -> Unit = {},
    val onSave: () -> Unit = {},
    val onReset: () -> Unit = {},
    val onFlag: () -> Unit = {},
    val onUsers: (String) -> Unit = {},
    val onCloseUsers: () -> Unit = {},
    val onAskDelete: (String) -> Unit = {},
    val onConfirmDelete: () -> Unit = {},
    val onCancelDelete: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

@Composable
private fun RoleEditorBody(editor: InstanceRoleEditor, page: InstanceRolesPage, rights: InstanceRights, actions: RoleActions) {
    val edit = rights.rolesWrite && editor.editable && !editor.busy
    Column(Modifier.testTag(InstanceAdminTags.ROLE_EDITOR), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg)) {
        if (!editor.editable) Alert(AlertSeverity.Info, InstanceAdminText.ROLE_NOT_EDITABLE)
        if (editor.isDefault) Alert(AlertSeverity.Info, InstanceAdminText.ROLE_DEFAULT_NOTE)
        editor.error?.let { Alert(AlertSeverity.Danger, it) }
        TextField(
            editor.name,
            actions.onName,
            label = InstanceAdminText.ROLE_NAME,
            required = true,
            helper = if (editor.isDefault) InstanceAdminText.ROLE_NAME_LOCKED else editor.nameError ?: InstanceAdminText.roleNameLength(editor.name),
            error = editor.nameError,
            enabled = edit && !editor.isDefault,
            modifier = Modifier.testTag(InstanceAdminTags.ROLE_NAME),
        )
        Text(InstanceAdminText.ROLE_PERMISSIONS, variant = TextVariant.Name, heading = true)
        if (editor.groups.any { group -> group.actions.any { it !in editor.grantable } }) {
            Text(InstanceAdminText.ROLE_UNGRANTABLE_NOTE, variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
        editor.groups.forEach { group ->
            SettingsGroup(group.label) {
                val mine = group.actions.filter { it in editor.grantable }
                val allOn = mine.isNotEmpty() && mine.all { it in editor.actions }
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    Text(InstanceAdminText.roleGroupCount(editor.groupOn(group), group.actions.size), variant = TextVariant.Meta, tone = TextTone.Secondary, modifier = Modifier.weight(1f))
                    Button(
                        if (allOn) InstanceAdminText.ROLE_NONE else InstanceAdminText.ROLE_ALL,
                        onClick = { actions.onGroup(group.label) },
                        variant = ButtonVariant.Text,
                        size = ButtonSize.Sm,
                        enabled = edit && mine.isNotEmpty(),
                        modifier = Modifier.testTag(InstanceAdminTags.roleGroup(group.label)),
                    )
                }
                Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    group.actions.forEach { action ->
                        val grantable = action in editor.grantable
                        Switch(
                            action in editor.actions,
                            { actions.onAction(action, it) },
                            label = RoleText.actionLabel(action),
                            description = if (!grantable) InstanceAdminText.ROLE_CANT_GRANT else null,
                            enabled = edit && grantable,
                            modifier = Modifier.testTag(InstanceAdminTags.roleAction(action)),
                        )
                    }
                }
            }
        }
        editor.problem()?.takeIf { editor.touched }?.let { Alert(AlertSeverity.Warning, it) }
        Text(InstanceAdminText.roleSelected(editor.actions.size), variant = TextVariant.Meta, tone = TextTone.Secondary)
        if (!rights.rolesWrite) {
            Text(InstanceAdminText.joinPermission(InstanceAdminText.PERM_UPDATE_SETTINGS), variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
        if (editor.roleId != null) {
            val role = (page.rows as? Load.Ready)?.value?.firstOrNull { it.id == editor.roleId }
            val reason = when {
                !rights.rolesWrite -> InstanceAdminText.joinPermission(InstanceAdminText.PERM_UPDATE_SETTINGS)
                role == null || !role.deletable -> if (role?.isDefault == true) InstanceAdminText.ROLE_DELETE_DEFAULT else InstanceAdminText.ROLE_DELETE_UNGATED
                else -> null
            }
            SettingsGroup(InstanceAdminText.COMMUNITY_ACTIONS) {
                ListRow(
                    InstanceAdminText.MEMBERS,
                    leading = { Icon(Icons.Users, size = IconSize.Md) },
                    onClick = { actions.onUsers(editor.roleId) },
                    modifier = Modifier.testTag(InstanceAdminTags.roleUsers(editor.roleId)),
                )
                ListRow(
                    InstanceAdminText.ROLE_DELETE,
                    secondary = reason,
                    leading = { Icon(Icons.Trash2, size = IconSize.Md, colour = Kit.palette.danger) },
                    enabled = reason == null && !editor.busy && role?.busy != true,
                    onClick = { actions.onAskDelete(editor.roleId) },
                    modifier = Modifier.testTag(InstanceAdminTags.ROLE_DELETE),
                )
            }
        }
    }
}

// ----- storage ----------------------------------------------------------------------------------

/** Settings > Instance admin > Storage: the usage filter and one row per user, with quota and recalculate. */
@Composable
fun InstanceStorageScreen(page: InstanceStoragePage, rights: InstanceRights, actions: StorageActions, onBack: () -> Unit) {
    SettingsFrame(InstanceAdminSection.Storage.title, onBack) {
        if (!rights.storage) {
            Alert(AlertSeverity.Info, InstanceAdminText.joinPermission(InstanceAdminText.PERM_STORAGE))
            return@SettingsFrame
        }
        Tabs(
            tabs = StorageFilter.entries.map { TabItem(it.name, it.label) },
            value = page.filter.name,
            onChange = { actions.onFilter(StorageFilter.valueOf(it)) },
            label = InstanceAdminText.STORAGE_USAGE,
            variant = TabsVariant.Segmented,
            fullWidth = true,
        )
        if (page.filter.minPercent > 0) {
            Text(InstanceAdminText.storageShowing(page.filter.minPercent), variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
        when (val rows = page.rows) {
            Load.Loading -> SectionSkeleton(InstanceAdminText.LOADING_STORAGE_ROWS, 6)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                rows.message,
                title = InstanceAdminText.STORAGE_FAILED,
                action = AlertAction(InstanceAdminText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> Column(
                Modifier.testTag(InstanceAdminTags.STORAGE_LIST),
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
            ) {
                SettingsGroup(InstanceAdminText.storageUsers(page.total)) {
                    if (rows.value.isEmpty()) {
                        Card {
                            Text(
                                if (page.filter.minPercent > 0) InstanceAdminText.STORAGE_NO_MATCH else InstanceAdminText.STORAGE_NO_USERS,
                                variant = TextVariant.Name,
                            )
                        }
                    } else {
                        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                            rows.value.forEach { row -> StorageUserRow(row, actions) }
                        }
                    }
                }
                page.moreError?.let { Alert(AlertSeverity.Danger, it, action = AlertAction(InstanceAdminText.TRY_AGAIN, actions.onMore)) }
                if (page.more) {
                    Button(
                        InstanceAdminText.LOAD_MORE,
                        onClick = actions.onMore,
                        loading = page.loadingMore,
                        fullWidth = true,
                        modifier = Modifier.testTag(InstanceAdminTags.STORAGE_MORE),
                    )
                }
            }
        }
    }
    if (rights.storage) {
        StorageActionsSheet(page, actions)
        StorageQuotaDialog(page, actions)
    }
}

/** What the storage page does. */
class StorageActions(
    val onFilter: (StorageFilter) -> Unit = {},
    val onMore: () -> Unit = {},
    val onActions: (String) -> Unit = {},
    val onCloseActions: () -> Unit = {},
    val onQuota: (String) -> Unit = {},
    val onQuotaText: (String) -> Unit = {},
    val onQuotaSave: () -> Unit = {},
    val onQuotaCancel: () -> Unit = {},
    val onRecalculate: (String) -> Unit = {},
    val onRetry: () -> Unit = {},
)

@Composable
private fun StorageUserRow(row: StorageRowModel, actions: StorageActions) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        ListRow(
            row.username,
            secondary = "${row.usage} · ${row.percentText}",
            leading = {
                Avatar(row.username, colour = personColour(row.userId), size = AvatarSize.Md, decorative = true)
            },
            size = ListRowSize.Lg,
            busy = row.busy,
            chevron = true,
            onClick = { actions.onActions(row.userId) },
            modifier = Modifier.testTag(InstanceAdminTags.storageRow(row.userId)),
        )
        row.error?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Danger) }
    }
}

/** The user's two choices, as a sheet over the list: set the quota, or recount their files. */
@Composable
private fun StorageActionsSheet(page: InstanceStoragePage, actions: StorageActions) {
    val userId = page.actionsFor ?: return
    val row = (page.rows as? Load.Ready)?.value?.firstOrNull { it.userId == userId } ?: return
    Sheet(
        open = true,
        onClose = actions.onCloseActions,
        title = row.username,
        modifier = Modifier.testTag(InstanceAdminTags.storageMenu(userId)),
    ) {
        ListRow(
            InstanceAdminText.STORAGE_SET_QUOTA,
            leading = { Icon(Icons.HardDrive, size = IconSize.Md) },
            enabled = !row.busy,
            onClick = {
                actions.onCloseActions()
                actions.onQuota(userId)
            },
            modifier = Modifier.testTag(InstanceAdminTags.action("quota")),
        )
        ListRow(
            InstanceAdminText.STORAGE_RECALCULATE,
            leading = { Icon(Icons.RefreshCw, size = IconSize.Md) },
            busy = row.busy,
            enabled = !row.busy,
            onClick = {
                actions.onCloseActions()
                actions.onRecalculate(userId)
            },
            modifier = Modifier.testTag(InstanceAdminTags.action("recalculate")),
        )
    }
}

@Composable
private fun StorageQuotaDialog(page: InstanceStoragePage, actions: StorageActions) {
    val userId = page.quotaFor
    val row = userId?.let { id -> (page.rows as? Load.Ready)?.value?.firstOrNull { it.userId == id } }
    val name = row?.username ?: InstanceAdminText.USER
    val problem = storageQuotaError(page.quotaText)
    val ready = page.quotaText.trim().isNotEmpty() && problem == null
    Dialog(
        open = userId != null,
        onClose = { if (!page.quotaBusy) actions.onQuotaCancel() },
        title = InstanceAdminText.storageQuotaFor(name),
        content = {
            page.quotaError?.let { Alert(AlertSeverity.Danger, it) }
            Text(InstanceAdminText.STORAGE_QUOTA_HELP, variant = TextVariant.Meta, tone = TextTone.Secondary)
            TextField(
                page.quotaText,
                actions.onQuotaText,
                label = InstanceAdminText.STORAGE_QUOTA_FIELD,
                error = problem,
                enabled = !page.quotaBusy,
                type = TextFieldType.Number,
                modifier = Modifier.testTag(InstanceAdminTags.STORAGE_QUOTA_FIELD),
            )
        },
    ) {
        Button(InstanceAdminText.CANCEL, onClick = { if (!page.quotaBusy) actions.onQuotaCancel() }, variant = ButtonVariant.Ghost, fullWidth = true, enabled = !page.quotaBusy)
        Button(
            InstanceAdminText.STORAGE_QUOTA_SAVE,
            onClick = actions.onQuotaSave,
            variant = ButtonVariant.Primary,
            fullWidth = true,
            loading = page.quotaBusy,
            enabled = ready,
            modifier = Modifier.testTag(InstanceAdminTags.STORAGE_QUOTA_SAVE),
        )
    }
}

// ----- invites ----------------------------------------------------------------------------------

/**
 * Settings > Instance admin > Invites: Create Invite, then every instance invite with its status,
 * uses, expiry, creator and the communities it joins. Copy link copies it; Delete asks first.
 */
@Composable
fun InstanceInvitesScreen(page: InstanceInvitesPage, rights: InstanceRights, actions: InvitesActions, onBack: () -> Unit) {
    SettingsFrame(InstanceAdminSection.Invites.title, onBack) {
        Button(
            InstanceAdminText.CREATE_INVITE,
            onClick = actions.onCreate,
            variant = ButtonVariant.Primary,
            startIcon = Icons.Plus,
            fullWidth = true,
            enabled = rights.invitesCreate,
            modifier = Modifier.testTag(InstanceAdminTags.INVITES_CREATE),
        )
        if (!rights.invitesCreate) {
            Text(InstanceAdminText.joinPermission(InstanceAdminText.PERM_CREATE_INVITES), variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
        when (val invites = page.invites) {
            Load.Loading -> Column(
                modifier = Modifier.semantics { contentDescription = InstanceAdminText.LOADING_INVITES },
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
            ) { repeat(3) { Skeleton(SkeletonShape.TextLines(2)) } }
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                invites.message,
                title = InstanceAdminText.INVITES_FAILED,
                action = AlertAction(InstanceAdminText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> SettingsGroup(InstanceAdminText.inviteCount(invites.value.size)) {
                if (invites.value.isEmpty()) {
                    Card { Text(InstanceAdminText.NO_INVITES, variant = TextVariant.Name) }
                } else {
                    Column(Modifier.testTag(InstanceAdminTags.INVITES), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                        invites.value.forEach { row -> InviteCard(row, copied = page.copied == row.code, actions) }
                    }
                }
            }
        }
    }
    page.create?.let { InviteCreateDialog(it, page, actions) }
    ConfirmDialog(
        open = page.confirmDelete != null,
        title = InstanceAdminText.DELETE_INVITE,
        description = InstanceAdminText.deleteInviteBody(page.confirmDelete.orEmpty()),
        confirmLabel = InstanceAdminText.DELETE_INVITE,
        onConfirm = actions.onConfirmDelete,
        onCancel = actions.onCancelDelete,
        busy = page.deleting,
        error = page.error,
    )
}

/** What the invites page does. */
class InvitesActions(
    val onCreate: () -> Unit = {},
    val onCloseCreate: () -> Unit = {},
    val onMaxUses: (String) -> Unit = {},
    val onExpiry: (InviteExpiryChoice) -> Unit = {},
    val onCommunity: (String, Boolean) -> Unit = { _, _ -> },
    val onSubmit: () -> Unit = {},
    val onCopy: (String, String) -> Unit = { _, _ -> },
    val onAskDelete: (String) -> Unit = {},
    val onConfirmDelete: () -> Unit = {},
    val onCancelDelete: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

@Composable
private fun InviteCard(row: InstanceInviteRow, copied: Boolean, actions: InvitesActions) {
    Card(Modifier.fillMaxWidth().testTag(InstanceAdminTags.invite(row.code))) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Icon(Icons.Link, size = IconSize.Md)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
                    Text(row.code, variant = TextVariant.Name, modifier = Modifier.weight(1f), truncate = true)
                    Pill(row.status.label, tone = row.status.tone, small = true)
                    if (copied) Pill(InstanceAdminText.COPIED, tone = PillTone.Accent, small = true)
                }
                Text(InstanceAdminText.inviteMeta(row.uses, row.expires), variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
                if (row.communities.isNotEmpty()) {
                    Text(InstanceAdminText.communities(row.communities), variant = TextVariant.Meta, tone = TextTone.Secondary, truncate = true)
                }
                row.error?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Danger) }
            }
            Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs), verticalAlignment = Alignment.CenterVertically) {
                row.link?.let { link ->
                    IconButton(
                        if (copied) Icons.Check else Icons.Copy,
                        label = InstanceAdminText.COPY_INVITE_LINK,
                        onClick = { actions.onCopy(row.code, link) },
                        variant = IconButtonVariant.Ghost,
                        size = ButtonSize.Sm,
                        modifier = Modifier.testTag(InstanceAdminTags.copy(row.code)),
                    )
                }
                if (row.deletable) {
                    IconButton(
                        Icons.Trash2,
                        label = InstanceAdminText.DELETE_INVITE,
                        onClick = { actions.onAskDelete(row.code) },
                        variant = IconButtonVariant.Ghost,
                        size = ButtonSize.Sm,
                        loading = row.deleting,
                        modifier = Modifier.testTag(InstanceAdminTags.deleteInvite(row.code)),
                    )
                }
            }
        }
    }
}

@Composable
private fun InviteCreateDialog(create: InviteCreateModel, page: InstanceInvitesPage, actions: InvitesActions) {
    val uses = parseMaxUses(create.maxUses)
    Dialog(
        open = true,
        onClose = { if (!create.busy) actions.onCloseCreate() },
        title = InstanceAdminText.CREATE_INVITE,
        content = {
            create.error?.let { Alert(AlertSeverity.Danger, it) }
            TextField(
                create.maxUses,
                actions.onMaxUses,
                label = InstanceAdminText.MAX_USES,
                placeholder = InstanceAdminText.UNLIMITED,
                helper = uses.exceptionOrNull()?.message ?: InstanceAdminText.MAX_USES_HELP,
                error = uses.exceptionOrNull()?.message,
                enabled = !create.busy,
            )
            Text(InstanceAdminText.EXPIRES_AFTER, variant = TextVariant.Meta, tone = TextTone.Secondary)
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                InviteExpiryChoice.entries.chunked(3).forEach { choices ->
                    Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs), modifier = Modifier.fillMaxWidth()) {
                        choices.forEach { choice ->
                            Button(
                                choice.label,
                                onClick = { actions.onExpiry(choice) },
                                variant = if (choice == create.expiry) ButtonVariant.Primary else ButtonVariant.Soft,
                                size = ButtonSize.Sm,
                                modifier = Modifier.weight(1f),
                                enabled = !create.busy,
                            )
                        }
                        if (choices.size < 3) Box(Modifier.weight(1f))
                    }
                }
            }
            Text(InstanceAdminText.AUTO_JOIN, variant = TextVariant.Name)
            Text(InstanceAdminText.AUTO_JOIN_HELP, variant = TextVariant.Meta, tone = TextTone.Secondary)
            if (create.communitiesLoading) {
                SectionSkeleton(InstanceAdminText.LOADING_YOUR_COMMUNITIES, 2)
            } else if (create.communities.isEmpty()) {
                val line = if (create.communitiesState == InviteCommunitiesState.Failed) {
                    InstanceAdminText.COMMUNITIES_FAILED_TO_LOAD
                } else {
                    InstanceAdminText.NO_COMMUNITIES
                }
                Text(line, variant = TextVariant.Meta, tone = TextTone.Secondary)
            } else {
                Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                    create.communities.forEach { community ->
                        Switch(
                            checked = community.id in create.picked,
                            onCheckedChange = { actions.onCommunity(community.id, it) },
                            label = community.name,
                            enabled = !create.busy,
                        )
                    }
                }
                if (create.picked.isEmpty()) {
                    Text(InstanceAdminText.NO_COMMUNITY_PICKED, variant = TextVariant.Meta, tone = TextTone.Secondary)
                }
            }
        },
    ) {
        Button(InstanceAdminText.CANCEL, onClick = actions.onCloseCreate, variant = ButtonVariant.Ghost, fullWidth = true, enabled = !create.busy)
        Button(
            InstanceAdminText.CREATE_INVITE,
            onClick = actions.onSubmit,
            variant = ButtonVariant.Primary,
            fullWidth = true,
            loading = create.busy,
            enabled = uses.isSuccess && !create.communitiesLoading,
        )
    }
}

// ----- sign-in ------------------------------------------------------------------------------------

/**
 * Settings > Instance admin > Sign-in: how people sign in to this instance, read only; it is
 * changed on the web page, which the button opens.
 */
@Composable
fun InstanceSignInScreen(
    model: InstanceSignInModel?,
    onOpen: (String) -> Unit,
    onRetry: () -> Unit,
    onBack: () -> Unit,
    onCodeSignIn: (Boolean) -> Unit = {},
) {
    SettingsFrame(InstanceAdminSection.SignIn.title, onBack) {
        if (model == null) {
            SectionSkeleton(InstanceAdminText.SIGN_IN, 5)
            return@SettingsFrame
        }
        model.codeSwitch?.let { switch ->
            Switch(
                checked = switch.on,
                onCheckedChange = onCodeSignIn,
                label = switch.label,
                description = switch.hint,
                enabled = !switch.busy,
            )
            switch.error?.let { Alert(AlertSeverity.Danger, it) }
        }
        Text(model.caption, tone = TextTone.Secondary)
        when (val rows = model.rows) {
            Load.Loading -> SectionSkeleton(InstanceAdminText.SIGN_IN, 5)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                rows.message,
                title = model.failed,
                action = AlertAction(InstanceAdminText.TRY_AGAIN, onRetry),
            )
            is Load.Ready -> Column(
                Modifier.testTag(InstanceAdminTags.SIGN_IN),
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
            ) {
                Button(model.changeLabel, onClick = { onOpen(model.changeUrl) }, variant = ButtonVariant.Primary, fullWidth = true)
                // The label over its value: an address is long, and has no spaces to wrap at.
                rows.value.forEach { row ->
                    Column(Modifier.semantics(mergeDescendants = true) {}) {
                        Text(row.label, variant = TextVariant.Meta, tone = TextTone.Secondary)
                        Text(row.value)
                    }
                }
            }
        }
    }
}

// ----- instance settings ------------------------------------------------------------------------

/** Settings > Instance admin > Instance settings: the server's name, description and registration. */
@Composable
fun InstanceSettingsScreen(settings: Load<InstanceSettingsForm>, rights: InstanceRights, actions: SettingsActions, onBack: () -> Unit) {
    val form = (settings as? Load.Ready)?.value
    val unsaved = form?.takeIf { rights.settingsWrite && it.canWrite && it.dirty }
    SettingsFrame(
        InstanceAdminSection.Settings.title,
        onBack,
        // A save on its way doesn't hold Back: the store keeps it until it lands.
        dirty = unsaved != null && !unsaved.saving,
        onFlag = actions.onFlag,
        bar = unsaved?.let { current ->
            {
                UnsavedBar(
                    text = current.saveError ?: when {
                        current.errors.isNotEmpty() -> SettingsText.FIX_FIELDS
                        current.flagged -> SettingsText.CAREFUL
                        else -> SettingsText.unsaved(current.changes())
                    },
                    danger = current.saveError != null || current.errors.isNotEmpty() || current.flagged,
                    saving = current.saving,
                    onReset = actions.onReset,
                    onSave = actions.onSave,
                )
            }
        },
    ) {
        when (settings) {
            Load.Loading -> SectionSkeleton(InstanceSettingsText.LOADING, 4)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                settings.message,
                title = InstanceSettingsText.LOAD_FAILED,
                action = AlertAction(InstanceAdminText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> SettingsFormBody(settings.value, rights, actions)
        }
    }
}

/** What the instance settings form does. */
class SettingsActions(
    val onChange: (SettingsField, String) -> Unit = { _, _ -> },
    val onRegistration: (RegistrationChoice) -> Unit = {},
    val onSave: () -> Unit = {},
    val onReset: () -> Unit = {},
    val onFlag: () -> Unit = {},
    val onRetry: () -> Unit = {},
)

@Composable
private fun SettingsFormBody(form: InstanceSettingsForm, rights: InstanceRights, actions: SettingsActions) {
    val edit = form.canWrite && !form.saving
    Column(Modifier.testTag(InstanceAdminTags.SETTINGS), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Lg)) {
        form.saveError?.let { Alert(AlertSeverity.Danger, it) }
        if (form.saved) Alert(AlertSeverity.Success, InstanceSettingsText.SAVED)
        TextField(
            form.name,
            { actions.onChange(SettingsField.Name, it.take(InstanceSettingsLimits.NAME_MAX + 1)) },
            label = InstanceSettingsText.NAME,
            helper = form.errors[SettingsField.Name] ?: InstanceSettingsText.NAME_HELP,
            error = form.errors[SettingsField.Name],
            required = true,
            enabled = edit,
            modifier = Modifier.testTag(InstanceAdminTags.SETTINGS_NAME),
        )
        TextField(
            form.description,
            { actions.onChange(SettingsField.Description, it.take(InstanceSettingsLimits.DESCRIPTION_MAX + 1)) },
            label = InstanceSettingsText.DESCRIPTION,
            placeholder = InstanceSettingsText.DESCRIPTION_PLACEHOLDER,
            helper = form.errors[SettingsField.Description] ?: InstanceSettingsText.DESCRIPTION_HELP,
            error = form.errors[SettingsField.Description],
            enabled = edit,
            lines = 3,
            modifier = Modifier.testTag(InstanceAdminTags.SETTINGS_DESCRIPTION),
        )
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            Text(InstanceSettingsText.REGISTRATION, variant = TextVariant.Meta, tone = TextTone.Secondary)
            SelectField(
                value = form.registration.name,
                onValueChange = { actions.onRegistration(RegistrationChoice.valueOf(it)) },
                options = RegistrationChoice.entries.map { SelectOption(it.name, it.label) },
                label = InstanceSettingsText.REGISTRATION,
                enabled = edit,
            )
            Text(form.registration.hint, variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
        Text(InstanceSettingsText.STORAGE_SETTINGS, variant = TextVariant.Name, heading = true)
        TextField(
            form.quotaGb,
            { actions.onChange(SettingsField.Quota, it) },
            label = InstanceSettingsText.QUOTA,
            helper = form.errors[SettingsField.Quota] ?: InstanceSettingsText.QUOTA_HELP,
            error = form.errors[SettingsField.Quota],
            enabled = edit,
            type = app.semaphorechat.android.kit.TextFieldType.Number,
            modifier = Modifier.testTag(InstanceAdminTags.SETTINGS_QUOTA),
        )
        TextField(
            form.maxFileMb,
            { actions.onChange(SettingsField.MaxFile, it) },
            label = InstanceSettingsText.MAX_FILE,
            helper = form.errors[SettingsField.MaxFile] ?: InstanceSettingsText.MAX_FILE_HELP,
            error = form.errors[SettingsField.MaxFile],
            enabled = edit,
            type = app.semaphorechat.android.kit.TextFieldType.Number,
            modifier = Modifier.testTag(InstanceAdminTags.SETTINGS_MAX_FILE),
        )
        if (!rights.settingsWrite) {
            Text(InstanceAdminText.joinPermission(InstanceAdminText.PERM_UPDATE_SETTINGS), variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
    }
}
