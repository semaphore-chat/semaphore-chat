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
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.ConfirmTone
import app.semaphorechat.android.kit.Dialog
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconButtonVariant
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.ListRowSize
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.PillTone
import app.semaphorechat.android.kit.SelectField
import app.semaphorechat.android.kit.SelectOption
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.Switch
import app.semaphorechat.android.kit.Tabs
import app.semaphorechat.android.kit.TabsVariant
import app.semaphorechat.android.kit.TabItem
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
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
    const val INVITES = "instance-admin-invites"
    const val INVITES_CREATE = "instance-admin-invites-create"
    const val INVITES_DELETE = "instance-admin-invites-delete"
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
) {
    SettingsFrame(InstanceAdminText.TITLE, onBack) {
        if (rights == null) {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) { repeat(4) { Skeleton(SkeletonShape.TextLines(1)) } }
            return@SettingsFrame
        }
        Column(Modifier.testTag(InstanceAdminTags.LIST), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            InstanceAdminSection.entries.forEach { section ->
                val locked = sectionLockedReason(section, rights)
                ListRow(
                    section.title,
                    secondary = locked,
                    size = ListRowSize.Lg,
                    leading = { Icon(section.icon(), size = IconSize.Md) },
                    chevron = locked == null,
                    enabled = locked == null,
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
    InstanceAdminSection.Invites -> Icons.Link
    InstanceAdminSection.Settings -> Icons.Settings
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
                is AttentionTarget.Page -> target.section?.let(actions.onOpen)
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
                                onClick = tile.section?.let { section -> { actions.onOpen(section) } },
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
    val secondary = listOfNotNull(handle, row.email?.takeIf { it.isNotBlank() }).joinToString(" · ").ifEmpty { null }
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
            description = InstanceAdminText.deleteBody(user.username),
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
        ResetPasswordDialog(open = page.panel == UserPanel.ResetPassword, page = page, username = user.username, actions = actions)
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
private fun ResetPasswordDialog(open: Boolean, page: UserPageModel, username: String, actions: UserActions) {
    val problem = passwordError(page.password)
    Dialog(
        open = open,
        onClose = { if (!page.busy) actions.onCancel() },
        title = InstanceAdminText.resetPasswordTitle(username),
        description = InstanceAdminText.THEIR_SESSIONS_END,
        content = {
            page.error?.let { Alert(AlertSeverity.Danger, it) }
            TextField(
                page.password,
                actions.onPassword,
                label = InstanceAdminText.NEW_PASSWORD,
                error = problem,
                enabled = !page.busy,
                type = TextFieldType.Password,
                modifier = Modifier.testTag(InstanceAdminTags.RESET_PASSWORD),
            )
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
            if (create.communities.isEmpty()) {
                Text(InstanceAdminText.NO_COMMUNITIES, variant = TextVariant.Meta, tone = TextTone.Secondary)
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
            }
            if (create.tried && create.picked.isEmpty()) {
                Text(InstanceAdminText.PICK_COMMUNITY, variant = TextVariant.Meta, tone = TextTone.Danger)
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
            enabled = uses.isSuccess && create.picked.isNotEmpty(),
        )
    }
}

// ----- instance settings ------------------------------------------------------------------------

/** Settings > Instance admin > Instance settings: the server's name, description and registration. */
@Composable
fun InstanceSettingsScreen(settings: Load<InstanceSettingsForm>, rights: InstanceRights, actions: SettingsActions, onBack: () -> Unit) {
    SettingsFrame(InstanceAdminSection.Settings.title, onBack) {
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
        Button(
            InstanceSettingsText.SAVE,
            onClick = actions.onSave,
            variant = ButtonVariant.Primary,
            fullWidth = true,
            loading = form.saving,
            enabled = rights.settingsWrite && form.dirty && form.errors.isEmpty() && !form.saving,
            modifier = Modifier.testTag(InstanceAdminTags.SETTINGS_SAVE),
        )
        if (!rights.settingsWrite) {
            Text(InstanceAdminText.joinPermission(InstanceAdminText.PERM_UPDATE_SETTINGS), variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
    }
}
