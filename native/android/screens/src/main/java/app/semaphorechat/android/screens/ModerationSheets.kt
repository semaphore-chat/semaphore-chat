// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.testTag
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Dialog
import app.semaphorechat.android.kit.Divider
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.RadioGroup
import app.semaphorechat.android.kit.RadioOption
import app.semaphorechat.android.kit.SelectField
import app.semaphorechat.android.kit.SelectOption
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Skeleton
import app.semaphorechat.android.kit.SkeletonShape
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant

private fun ModAction.icon(): ImageVector = when (this) {
    ModAction.Kick -> Icons.UserMinus
    ModAction.Timeout -> Icons.Timer
    ModAction.RemoveTimeout -> Icons.TimerOff
    ModAction.Ban -> Icons.Ban
}

/** Kick and Ban are drawn in the danger colour; Timeout and Remove timeout are not. */
private fun ModAction.danger() = this == ModAction.Kick || this == ModAction.Ban

/**
 * A member's moderation actions, as rows (Discord's dense list): the "Timed out until" line
 * while they are, then Kick, Timeout or Remove timeout, and Ban. A row their rank stops is
 * disabled, with why under it. Nothing while [model]'s rows are unknown or empty.
 */
@Composable
private fun ModerationRows(model: MemberModerationModel, onAction: (ModAction) -> Unit) {
    val rows = model.rows ?: return
    model.timedOut?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary) }
    rows.forEach { row ->
        val enabled = row.blocked == null
        ListRow(
            ModerationText.label(row.action),
            modifier = Modifier.testTag(ModerationText.rowTag(row.action)),
            secondary = row.blocked?.let(ModerationText::why),
            leading = {
                Icon(
                    row.action.icon(),
                    size = IconSize.Md,
                    colour = if (enabled && row.action.danger()) Kit.palette.danger else LocalContentColor.current,
                )
            },
            enabled = enabled,
            onClick = { onAction(row.action) },
        )
    }
}

/** Manage roles (#1188): opens the member's roles; off with why when their rank stops it. */
@Composable
private fun ManageRolesRow(entry: ManageRolesEntry, onClick: () -> Unit) {
    ListRow(
        ModerationText.MANAGE_ROLES,
        modifier = Modifier.testTag(ModerationText.MANAGE_ROLES_TAG),
        secondary = entry.blocked?.let(ModerationText::why),
        leading = { Icon(Icons.ShieldUser, size = IconSize.Md) },
        chevron = entry.blocked == null,
        enabled = entry.blocked == null,
        onClick = onClick,
    )
}

/**
 * The profile sheet's moderation group (its action slot, after Message and the friend buttons):
 * a "Moderation" heading and the rows. Nothing at all for someone who may do none of them.
 */
@Composable
fun ColumnScope.ProfileModeration(model: MemberModerationModel, onManageRoles: () -> Unit = {}, onAction: (ModAction) -> Unit) {
    model.manageRoles?.let { ManageRolesRow(it, onManageRoles) }
    if (model.rows.isNullOrEmpty()) return
    Column(Modifier.fillMaxWidth().testTag(ModerationText.GROUP_TAG), verticalArrangement = Arrangement.spacedBy(Tokens.Space.TwoXs)) {
        Text(ModerationText.SECTION, variant = TextVariant.Section, tone = TextTone.Secondary, heading = true)
        ModerationRows(model, onAction)
    }
}

/** "Couldn't check what you can do", with Try again. */
@Composable
private fun CheckFailed(message: String, onRetry: () -> Unit) {
    Alert(
        AlertSeverity.Danger,
        title = ModerationText.CHECK_FAILED,
        message = message,
        action = AlertAction(ModerationText.TRY_AGAIN, onRetry),
    )
}

/**
 * The community's group at the end of someone's sheet in a call: under a divider, the
 * "Moderation" heading with Manage roles and the rows; or why the check failed. Nothing while
 * it runs, or for someone who may do none of it.
 */
@Composable
fun ColumnScope.CallModerationGroup(
    model: MemberModerationModel,
    onRetry: () -> Unit = {},
    onManageRoles: () -> Unit = {},
    onAction: (ModAction) -> Unit,
) {
    if (model.failed == null && model.manageRoles == null && model.rows.isNullOrEmpty()) return
    Column(Modifier.fillMaxWidth().testTag(ModerationText.GROUP_TAG), verticalArrangement = Arrangement.spacedBy(Tokens.Space.TwoXs)) {
        Divider()
        Text(ModerationText.SECTION, variant = TextVariant.Section, tone = TextTone.Secondary, heading = true)
        model.failed?.let { CheckFailed(it, onRetry) }
        model.manageRoles?.let { ManageRolesRow(it, onManageRoles) }
        ModerationRows(model, onAction)
    }
}

/**
 * A member's actions from a long press on their row in the members sheet (the desktop's
 * moderation menu, as a phone sheet): View profile, then the moderation rows. While core checks
 * what the user may do, a skeleton row stands in for them; if that check failed, the error with
 * Try again ([onRetry]).
 */
@Composable
fun MemberActionsSheet(
    open: Boolean,
    name: String,
    model: MemberModerationModel,
    onProfile: () -> Unit,
    onAction: (ModAction) -> Unit,
    onClose: () -> Unit,
    onRetry: () -> Unit = {},
    onManageRoles: () -> Unit = {},
) {
    Sheet(open = open, onClose = onClose, title = name) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState())) {
            ListRow(ModerationText.VIEW_PROFILE, leading = { Icon(Icons.User, size = IconSize.Md) }, onClick = onProfile)
            model.manageRoles?.let { ManageRolesRow(it, onManageRoles) }
            if (model.failed != null) {
                CheckFailed(model.failed, onRetry)
            } else if (model.rows == null) {
                Skeleton(SkeletonShape.TextLines(2), Modifier.fillMaxWidth())
            } else {
                ModerationRows(model, onAction)
            }
        }
    }
}

/**
 * The kick, timeout, remove-timeout and ban dialogs (the desktop's `ModerationDialog`, the web's
 * `BanDialog`, `KickConfirmDialog`, `TimeoutDialog`): what happens, the length where there is
 * one, and an optional reason with its counter. Cancel first, then the action. While busy
 * nothing closes it; a failure shows inside, and the same button tries again.
 */
@Composable
fun ModerationDialog(model: ModerationDialogModel?, actions: ModerationDialogActions) {
    val open = model != null
    val busy = model?.busy == true
    Dialog(
        open = open,
        onClose = { if (!busy) actions.onCancel() },
        title = model?.let { ModerationText.title(it.kind, it.name) }.orEmpty(),
        modifier = Modifier.testTag(ModerationText.DIALOG_TAG),
        description = model?.let { ModerationText.sentence(it.kind, it.permanent) },
        content = { if (model != null) DialogFields(model, actions) },
    ) {
        if (model == null) return@Dialog
        Button(ModerationText.CANCEL, onClick = { if (!busy) actions.onCancel() }, variant = ButtonVariant.Ghost, fullWidth = true, enabled = !busy)
        // Lifting a timeout or a ban undoes one: not a danger.
        val danger = model.kind != ModerationDialogKind.RemoveTimeout && model.kind != ModerationDialogKind.Unban
        Button(
            ModerationText.confirm(model.kind),
            onClick = { if (!busy && model.canConfirm) actions.onConfirm() },
            variant = if (danger) ButtonVariant.Danger else ButtonVariant.Primary,
            fullWidth = true,
            loading = busy,
            enabled = model.canConfirm || busy,
        )
    }
}

@Composable
private fun ColumnScope.DialogFields(model: ModerationDialogModel, actions: ModerationDialogActions) {
    val busy = model.busy
    model.error?.let { Alert(AlertSeverity.Danger, it) }
    val lengths = model.presets.map { SelectOption(it.toString(), durationLabel(it)) }
    when (model.kind) {
        ModerationDialogKind.Ban -> {
            RadioGroup(
                ModerationText.BAN_LENGTH,
                value = if (model.permanent) "permanent" else "temporary",
                onValueChange = { actions.onPermanent(it == "permanent") },
                options = listOf(
                    RadioOption("permanent", ModerationText.PERMANENT),
                    RadioOption("temporary", ModerationText.TEMPORARY),
                ),
                horizontal = true,
                enabled = !busy,
            )
            if (!model.permanent) {
                SelectField(model.seconds.toString(), { it.toIntOrNull()?.let(actions.onSeconds) }, lengths, ModerationText.LENGTH, enabled = !busy)
            }
        }
        ModerationDialogKind.Timeout ->
            SelectField(model.seconds.toString(), { it.toIntOrNull()?.let(actions.onSeconds) }, lengths, ModerationText.LENGTH, enabled = !busy)
        else -> Unit
    }
    ReasonField(model.reason, actions.onReason, enabled = !busy)
}

/** The optional reason: three lines, its count under it, and the cap's error once over it. */
@Composable
fun ReasonField(reason: String, onReason: (String) -> Unit, enabled: Boolean = true, modifier: Modifier = Modifier) {
    val error = reasonError(reason)
    TextField(
        reason,
        onReason,
        label = ModerationText.REASON,
        modifier = modifier.testTag(ModerationText.REASON_TAG),
        placeholder = ModerationText.REASON_PLACEHOLDER,
        helper = reasonCounter(reason),
        error = error?.let { "$it · ${reasonCounter(reason)}" },
        enabled = enabled,
        lines = 3,
    )
}
