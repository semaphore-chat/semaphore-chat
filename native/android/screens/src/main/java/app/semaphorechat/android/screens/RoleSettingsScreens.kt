// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.ColourDot
import app.semaphorechat.android.kit.ColourField
import app.semaphorechat.android.kit.ColourSwatch
import app.semaphorechat.android.kit.NameColourPreview
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.ConfirmTone
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Switch
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextTone

// ----- the Roles page ------------------------------------------------------------------------------

/**
 * Settings > Roles (the web's `RoleManagement`, Discord's role list): Create role, then the roles
 * from highest to lowest with how many permissions each has, Member last. A row's tap opens Move
 * up, Move down, Edit role (View role when the user can't change it) and Delete role; what the
 * user can't do shows off with core's reason. Reset default roles at the foot, behind a question.
 */
@Composable
fun RolesScreen(model: RolesPageModel, actions: RolesPageActions, onBack: () -> Unit) {
    val info = (model.roles as? Load.Ready)?.value
    SettingsFrame(CommunitySection.Roles.title, onBack) {
        Text(RoleText.DESCRIPTION, tone = TextTone.Secondary)
        if (info?.canCreate == true) {
            Button(
                RoleText.CREATE,
                onClick = actions.onCreate,
                variant = ButtonVariant.Primary,
                startIcon = Icons.Plus,
                fullWidth = true,
                modifier = Modifier.testTag(RoleSettingsTags.CREATE),
            )
        }
        when (val roles = model.roles) {
            Load.Loading -> SectionSkeleton(RoleText.LOADING)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                roles.message,
                title = RoleText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> RoleRows(roles.value, model, actions)
        }
    }
    RoleRowSheet(info?.role(model.open), info, model, actions)
    val target = model.confirmDelete
    ConfirmDialog(
        open = target != null,
        title = RoleText.deleteTitle(target?.name.orEmpty()),
        description = RoleText.DELETE_BODY,
        confirmLabel = RoleText.DELETE,
        onConfirm = actions.onConfirmDelete,
        onCancel = actions.onCancelDelete,
        busy = model.deleting,
        error = model.deleteError,
    )
    ConfirmDialog(
        open = model.confirmReset,
        title = RoleText.RESET_TITLE,
        description = RoleText.RESET_BODY,
        confirmLabel = RoleText.RESET_CONFIRM,
        onConfirm = actions.onConfirmReset,
        onCancel = actions.onCancelReset,
        busy = model.resetting,
        error = model.resetError,
        tone = ConfirmTone.Neutral,
    )
}

@Composable
private fun RoleRows(info: RolesInfo, model: RolesPageModel, actions: RolesPageActions) {
    SettingsGroup(RoleText.count(info.roles.size)) {
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            info.roles.forEach { role ->
                ListRow(
                    role.name,
                    secondary = RoleText.permissions(role.actions.size),
                    // A coloured role's dot takes the icon's place, so its lock moves to the end; the
                    // row still opens View or Edit.
                    leading = {
                        val colour = role.colour
                        when {
                            colour != null -> ColourDot(colour)
                            role.editable -> Icon(Icons.ShieldUser, size = IconSize.Md)
                            else -> Icon(Icons.Lock, size = IconSize.Md, label = RoleText.LOCKED)
                        }
                    },
                    trailingLabel = if (role.isDefault) RoleText.DEFAULT_TAG else null,
                    trailing = {
                        Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm), verticalAlignment = Alignment.CenterVertically) {
                            if (role.colour != null && !role.editable) Icon(Icons.Lock, size = IconSize.Sm, label = RoleText.LOCKED)
                            Icon(Icons.EllipsisVertical, size = IconSize.Md)
                        }
                    },
                    busy = model.moving == role.id,
                    onClick = { actions.onOpen(role.id) },
                    modifier = Modifier.testTag(RoleSettingsTags.row(role.id)),
                )
            }
        }
    }
    if (info.canResetDefaults) {
        Button(
            RoleText.RESET,
            onClick = actions.onAskReset,
            variant = ButtonVariant.Ghost,
            startIcon = Icons.RotateCcw,
            fullWidth = true,
            modifier = Modifier.testTag(RoleSettingsTags.RESET),
        )
    }
}

/**
 * A row's actions. It stays open after a move, so a role can go several places in a row; its place
 * ("Position 3 of 7", among the roles that move) follows the list.
 */
@Composable
private fun RoleRowSheet(role: RoleItem?, info: RolesInfo?, model: RolesPageModel, actions: RolesPageActions) {
    Sheet(
        open = role != null && info != null,
        onClose = { actions.onOpen(null) },
        title = role?.name.orEmpty(),
        modifier = Modifier.testTag(RoleSettingsTags.SHEET),
    ) {
        if (role == null || info == null) return@Sheet
        val moving = model.moving != null
        if (info.canReorder && !role.fixed) {
            rolePlace(info.roles, role.id)?.let {
                Text(RoleText.position(it), tone = TextTone.Secondary, modifier = Modifier.testTag(RoleSettingsTags.POSITION))
            }
            model.moveError?.let { Alert(AlertSeverity.Danger, it) }
            ListRow(
                RoleText.MOVE_UP,
                secondary = RoleText.MOVE_LIMIT.takeIf { !role.canMoveUp && rolePlace(info.roles, role.id)?.first == false },
                leading = { Icon(Icons.ArrowUp, size = IconSize.Md) },
                enabled = role.canMoveUp && !moving,
                busy = model.moving == role.id,
                onClick = { actions.onMove(role.id, true) },
                modifier = Modifier.testTag(RoleSettingsTags.MOVE_UP),
            )
            ListRow(
                RoleText.MOVE_DOWN,
                secondary = RoleText.MOVE_LIMIT.takeIf { !role.canMoveDown && rolePlace(info.roles, role.id)?.last == false },
                leading = { Icon(Icons.ArrowDown, size = IconSize.Md) },
                enabled = role.canMoveDown && !moving,
                onClick = { actions.onMove(role.id, false) },
                modifier = Modifier.testTag(RoleSettingsTags.MOVE_DOWN),
            )
        }
        ListRow(
            if (role.editable) RoleText.EDIT else RoleText.VIEW,
            secondary = if (role.editable) null else roleBlockReason(role.editBlocked, RoleChange.Edit),
            leading = { Icon(if (role.editable) Icons.Pencil else Icons.Eye, size = IconSize.Md) },
            chevron = true,
            onClick = {
                actions.onOpen(null)
                actions.onEdit(role.id)
            },
            modifier = Modifier.testTag(RoleSettingsTags.EDIT),
        )
        ListRow(
            RoleText.MEMBERS,
            leading = { Icon(Icons.Users, size = IconSize.Md) },
            chevron = true,
            onClick = {
                actions.onOpen(null)
                actions.onMembers(role.id)
            },
            modifier = Modifier.testTag(RoleSettingsTags.MEMBERS),
        )
        // Delete shows to whoever holds DELETE_ROLE: off, with why, on a role they can't delete.
        if (role.deletable || role.deleteBlocked != RoleBlock.Missing && role.deleteBlocked != null) {
            Button(
                RoleText.DELETE,
                onClick = {
                    actions.onOpen(null)
                    actions.onAskDelete(role.id)
                },
                variant = ButtonVariant.QuietDanger,
                startIcon = Icons.Trash2,
                fullWidth = true,
                enabled = role.deletable,
                modifier = Modifier.testTag(RoleSettingsTags.DELETE),
            )
            if (!role.deletable) Text(roleBlockReason(role.deleteBlocked, RoleChange.Delete), tone = TextTone.Secondary)
        }
    }
}

// ----- the role editor -----------------------------------------------------------------------------

/**
 * The role editor (the web's `RoleEditor`, Discord's role page): the name (locked on a default
 * role), then a switch per permission in the web's groups. Permissions the user doesn't hold are
 * off with why; ones this app doesn't know show under "Other", read-only, and are kept. A role
 * the user can't change opens read-only, with why. Changes go with the unsaved-changes bar
 * ("Create role" on a new one); Delete role at the foot.
 */
@Composable
fun RoleEditScreen(form: Load<RoleEditForm>, actions: RoleEditActions, onBack: () -> Unit) {
    val ready = (form as? Load.Ready)?.value
    SettingsFrame(
        title = ready?.let { it.role?.name ?: RoleText.NEW } ?: RoleText.EDIT,
        onBack = onBack,
        // A save on its way doesn't hold Back: the store keeps it until it lands.
        dirty = ready?.dirty == true && !ready.saving,
        onFlag = actions.onFlag,
        bar = ready?.takeIf { it.dirty }?.let { current ->
            {
                UnsavedBar(
                    text = current.saveError ?: when {
                        current.nameError != null || current.actionsError != null || current.colourInvalid -> SettingsText.FIX_FIELDS
                        current.flagged -> SettingsText.CAREFUL
                        current.stale != null -> RoleText.CHANGED_BAR
                        current.creating -> RoleText.CREATE_HINT
                        else -> SettingsText.unsaved(current.changes)
                    },
                    danger = current.saveError != null || current.nameError != null || current.actionsError != null ||
                        current.colourInvalid || current.flagged || current.stale != null,
                    saving = current.saving,
                    onReset = actions.onReset,
                    onSave = actions.onSave,
                    saveLabel = if (current.creating) RoleText.CREATE else SettingsText.SAVE,
                )
            }
        },
    ) {
        when (form) {
            Load.Loading -> SectionSkeleton(RoleText.LOADING, rows = 4)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                form.message,
                title = RoleText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> {
                form.value.notice?.let { Alert(AlertSeverity.Success, it) }
                RoleEditFields(form.value, actions)
            }
        }
    }
    ConfirmDialog(
        open = ready?.confirmDelete == true,
        title = RoleText.deleteTitle(ready?.role?.name.orEmpty()),
        description = RoleText.DELETE_BODY,
        confirmLabel = RoleText.DELETE,
        onConfirm = actions.onConfirmDelete,
        onCancel = actions.onCancelDelete,
        busy = ready?.deleting == true,
        error = ready?.deleteError,
    )
}

/** The name colour, how it will look on both themes, and whether the role's members show separately. */
@Composable
private fun RoleAppearance(form: RoleEditForm, actions: RoleEditActions, editable: Boolean) {
    val swatches = remember { ROLE_COLOUR_NAMES.zip(Tokens.People.Colours) { name, colour -> ColourSwatch(hexOf(colour), name) } }
    SettingsGroup(RoleText.APPEARANCE) {
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            form.stale?.let {
                Alert(
                    AlertSeverity.Danger,
                    "${RoleText.CHANGED_ELSEWHERE}\n${RoleText.nowSaved(it)}",
                    action = AlertAction(RoleText.USE_THEIRS, actions.onUseTheirs),
                )
            }
            key(form.resets) {
                ColourField(
                    RoleText.NAME_COLOUR,
                    form.draft.colour,
                    actions.onColour,
                    swatches,
                    noneLabel = RoleText.NO_COLOUR,
                    helper = RoleText.COLOUR_HELP,
                    enabled = editable,
                    formDraft = true,
                    onInvalidChange = actions.onColourInvalid,
                    modifier = Modifier.testTag(RoleSettingsTags.COLOUR),
                )
            }
            NameColourPreview(form.draft.name.trim().ifEmpty { RoleText.NEW }, form.draft.colour)
            Switch(
                form.draft.hoist,
                actions.onHoist,
                label = RoleText.HOIST,
                enabled = editable,
                modifier = Modifier.testTag(RoleSettingsTags.HOIST),
            )
        }
    }
}

/** `#rrggbb` of a ready-made colour. */
private fun hexOf(colour: Color): String = "#%06x".format(colour.toArgb() and 0xFFFFFF)

@Composable
private fun RoleEditFields(form: RoleEditForm, actions: RoleEditActions) {
    val editable = form.readOnly == null && !form.saving
    form.readOnly?.let { Alert(AlertSeverity.Info, it) }
    // Who holds it (Discord's Manage Members), for a role that exists.
    if (form.role != null) {
        ListRow(
            RoleText.MEMBERS,
            leading = { Icon(Icons.Users, size = IconSize.Md) },
            chevron = true,
            onClick = actions.onMembers,
            modifier = Modifier.testTag(RoleSettingsTags.EDIT_MEMBERS),
        )
    }
    TextField(
        form.draft.name,
        { actions.onName(it.take(RoleLimits.NAME + 20)) },
        label = RoleText.NAME,
        placeholder = RoleText.NAME_PLACEHOLDER,
        required = true,
        helper = RoleText.NAME_LOCKED.takeIf { form.nameLocked },
        error = form.nameError,
        enabled = editable && !form.nameLocked,
        modifier = Modifier.testTag(RoleSettingsTags.EDIT_NAME),
    )
    if (form.showDisplay) RoleAppearance(form, actions, editable)
    form.actionsError?.let { Alert(AlertSeverity.Danger, it) }
    form.groups.forEach { group ->
        SettingsGroup(RoleText.groupLabel(group.id)) {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                group.actions.forEach { action ->
                    val other = group.id == RoleText.OTHER_GROUP
                    val grantable = !other && action in form.grantable
                    Switch(
                        action in form.draft.actions,
                        { actions.onAction(action, it) },
                        label = RoleText.actionLabel(action),
                        description = when {
                            other -> RoleText.UNKNOWN
                            !grantable && form.readOnly == null -> RoleText.CANT_GRANT
                            else -> null
                        },
                        enabled = editable && grantable,
                        modifier = Modifier.testTag(RoleSettingsTags.action(action)),
                    )
                }
            }
        }
    }
    if (form.role != null && (form.canDelete || form.deleteBlocked != null)) {
        SettingsGroup(RoleText.DELETE) {
            Card {
                Text(form.deleteBlocked ?: RoleText.DANGER_BODY, tone = TextTone.Secondary)
                Button(
                    RoleText.DELETE,
                    onClick = actions.onAskDelete,
                    variant = ButtonVariant.Danger,
                    startIcon = Icons.Trash2,
                    enabled = form.canDelete && !form.saving,
                    modifier = Modifier.testTag(RoleSettingsTags.EDIT_DELETE),
                )
            }
        }
    }
}
