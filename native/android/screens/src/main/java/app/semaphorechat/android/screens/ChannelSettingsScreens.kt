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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.ImeAction
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.RadioGroup
import app.semaphorechat.android.kit.RadioOption
import app.semaphorechat.android.kit.SelectField
import app.semaphorechat.android.kit.SelectOption
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.Switch
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextField
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant

/** Test tags of the channel settings (the device test finds rows by them). */
object ChannelSettingsTags {
    const val CREATE_SHEET = "channel-create-sheet"
    const val CREATE_NAME = "channel-create-name"
    const val CREATE_SUBMIT = "channel-create-submit"
    const val CREATE_PRIVATE = "channel-create-private"
    const val CREATE = "channels-create"
    const val SHEET = "channel-row-sheet"
    const val MOVE_UP = "channel-move-up"
    const val MOVE_DOWN = "channel-move-down"
    const val EDIT = "channel-edit"
    const val DELETE = "channel-delete"
    const val POSITION = "channel-position"
    const val EDIT_NAME = "channel-edit-name"
    const val EDIT_SLOWMODE = "channel-edit-slowmode"
    const val EDIT_BITRATE = "channel-edit-bitrate"
    const val EDIT_DELETE = "channel-edit-delete"
    fun row(id: String) = "channel-row-$id"
    fun type(type: ChannelType) = "channel-type-${type.name}"
    const val MEMBERS = "channel-members"
    const val WEBHOOKS = "channel-webhooks"
    const val PERMISSIONS = "channel-permissions"
}

/** A channel's other pages, where the user may open them: its Permissions, Members (private) and Webhooks (text). */
@Composable
private fun ChannelPageRows(
    members: Boolean,
    webhooks: Boolean,
    onMembers: () -> Unit,
    onWebhooks: () -> Unit,
    described: Boolean = false,
    permissions: Boolean = false,
    onPermissions: () -> Unit = {},
) {
    if (permissions) {
        ListRow(
            ChannelPermissionsText.TITLE,
            secondary = if (described) ChannelPermissionsText.ROW else null,
            leading = { Icon(Icons.Shield, size = IconSize.Md) },
            chevron = true,
            onClick = onPermissions,
            modifier = Modifier.testTag(ChannelSettingsTags.PERMISSIONS),
        )
    }
    if (members) {
        ListRow(
            ChannelText.MEMBERS,
            secondary = if (described) ChannelText.MEMBERS_ROW else null,
            leading = { Icon(Icons.Users, size = IconSize.Md) },
            chevron = true,
            onClick = onMembers,
            modifier = Modifier.testTag(ChannelSettingsTags.MEMBERS),
        )
    }
    if (webhooks) {
        ListRow(
            ChannelText.WEBHOOKS,
            secondary = if (described) ChannelText.WEBHOOKS_ROW else null,
            leading = { Icon(Icons.Link, size = IconSize.Md) },
            chevron = true,
            onClick = onWebhooks,
            modifier = Modifier.testTag(ChannelSettingsTags.WEBHOOKS),
        )
    }
}

private fun ChannelType.icon() = when (this) {
    ChannelType.Text -> Icons.Hash
    ChannelType.Voice -> Icons.Volume2
}

// ----- Create channel ------------------------------------------------------------------------------

/**
 * Create channel (the web's `CreateChannelDialog`): the type, the name and Private. Opened from
 * Settings > Channels, the home's "+" on "Channels" and the community menu.
 */
@Composable
fun CreateChannelSheet(model: CreateChannelModel?, actions: CreateChannelActions) {
    Sheet(
        open = model != null,
        onClose = { if (model?.busy != true) actions.onClose() },
        title = ChannelText.CREATE,
        modifier = Modifier.testTag(ChannelSettingsTags.CREATE_SHEET),
    ) {
        if (model == null) return@Sheet
        RadioGroup(
            label = ChannelText.TYPE,
            value = model.type.name,
            onValueChange = { value -> actions.onType(ChannelType.valueOf(value)) },
            options = listOf(
                RadioOption(ChannelType.Text.name, ChannelType.Text.label, ChannelText.TEXT_DESCRIPTION),
                RadioOption(ChannelType.Voice.name, ChannelType.Voice.label, ChannelText.VOICE_DESCRIPTION),
            ),
            enabled = !model.busy,
        )
        TextField(
            model.name,
            { actions.onName(it.take(ChannelLimits.NAME + 20)) },
            label = ChannelText.NAME,
            placeholder = if (model.type == ChannelType.Text) ChannelText.TEXT_PLACEHOLDER else ChannelText.VOICE_PLACEHOLDER,
            required = true,
            error = model.nameError,
            enabled = !model.busy,
            imeAction = ImeAction.Done,
            onImeAction = actions.onCreate,
            modifier = Modifier.testTag(ChannelSettingsTags.CREATE_NAME),
        )
        Switch(
            model.isPrivate,
            actions.onPrivate,
            label = ChannelText.PRIVATE,
            description = ChannelText.PRIVATE_DESCRIPTION,
            enabled = !model.busy,
            modifier = Modifier.testTag(ChannelSettingsTags.CREATE_PRIVATE),
        )
        model.error?.let { Alert(AlertSeverity.Danger, it) }
        Button(
            ChannelText.CREATE,
            onClick = actions.onCreate,
            variant = ButtonVariant.Primary,
            loading = model.busy,
            fullWidth = true,
            modifier = Modifier.testTag(ChannelSettingsTags.CREATE_SUBMIT),
        )
    }
}

// ----- the Channels page -----------------------------------------------------------------------------

/**
 * Settings > Channels (the web's `ChannelsSection`): Create channel, then the text channels and
 * the voice rooms in the order members see them. A row's tap opens Move up, Move down, Edit
 * channel and Delete channel, by the user's rights. Everything acts at once.
 */
@Composable
fun ChannelsScreen(model: ChannelsPageModel, actions: ChannelsPageActions, onBack: () -> Unit) {
    SettingsFrame(CommunitySection.Channels.title, onBack) {
        Text(ChannelText.DESCRIPTION, tone = TextTone.Secondary)
        if (model.rights.create) {
            Button(
                ChannelText.CREATE,
                onClick = actions.onCreate,
                variant = ButtonVariant.Primary,
                startIcon = Icons.Plus,
                fullWidth = true,
                modifier = Modifier.testTag(ChannelSettingsTags.CREATE),
            )
        }
        when (val channels = model.channels) {
            Load.Loading -> SectionSkeleton(ChannelText.LOADING)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                channels.message,
                title = ChannelText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> ChannelGroups(channels.value, model, actions)
        }
    }
    val all = (model.channels as? Load.Ready)?.value.orEmpty()
    ChannelRowSheet(all.firstOrNull { it.id == model.open }, all, model, actions)
    val target = model.confirmDelete
    ConfirmDialog(
        open = target != null,
        title = ChannelText.deleteTitle(target?.let(::channelLabel).orEmpty()),
        description = ChannelText.DELETE_BODY,
        confirmLabel = ChannelText.DELETE,
        onConfirm = actions.onConfirmDelete,
        onCancel = actions.onCancelDelete,
        busy = model.deleting,
        error = model.deleteError,
    )
}

@Composable
private fun ChannelGroups(channels: List<ChannelAdminItem>, model: ChannelsPageModel, actions: ChannelsPageActions) {
    if (channels.isEmpty()) {
        Card {
            Text(ChannelText.EMPTY, variant = TextVariant.Name)
            Text(ChannelText.EMPTY_BODY, tone = TextTone.Secondary)
        }
        return
    }
    ChannelType.entries.forEach { type ->
        val group = channels.filter { it.type == type }
        if (group.isEmpty()) return@forEach
        SettingsGroup(if (type == ChannelType.Text) ChannelText.TEXT_GROUP else ChannelText.VOICE_GROUP) {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                group.forEach { channel ->
                    val actionable = model.actionable(channel)
                    ListRow(
                        channel.name,
                        secondary = channel.slowmodeLabel?.let(ChannelText::slowmodeOn),
                        leading = { Icon(if (channel.isPrivate) Icons.Lock else channel.type.icon(), size = IconSize.Md) },
                        trailingLabel = if (channel.isPrivate) ChannelText.PRIVATE_TAG else null,
                        trailing = if (actionable) ({ Icon(Icons.EllipsisVertical, size = IconSize.Md) }) else null,
                        busy = model.moving == channel.id,
                        onClick = if (actionable) ({ actions.onOpen(channel.id) }) else null,
                        modifier = Modifier.testTag(ChannelSettingsTags.row(channel.id)),
                    )
                }
            }
        }
    }
}

/**
 * A row's actions. It stays open after a move, so the channel can go several places in a row;
 * its place ("Position 3 of 7") follows the list.
 */
@Composable
private fun ChannelRowSheet(channel: ChannelAdminItem?, all: List<ChannelAdminItem>, model: ChannelsPageModel, actions: ChannelsPageActions) {
    Sheet(
        open = channel != null,
        onClose = { actions.onOpen(null) },
        title = channel?.let(::channelLabel).orEmpty(),
        modifier = Modifier.testTag(ChannelSettingsTags.SHEET),
    ) {
        if (channel == null) return@Sheet
        val place = channelPlace(all, channel.id)
        val moving = model.moving != null
        if (model.rights.update) {
            place?.let {
                Text(ChannelText.position(it), tone = TextTone.Secondary, modifier = Modifier.testTag(ChannelSettingsTags.POSITION))
            }
            model.moveError?.let { Alert(AlertSeverity.Danger, it) }
            ListRow(
                ChannelText.MOVE_UP,
                leading = { Icon(Icons.ArrowUp, size = IconSize.Md) },
                enabled = place?.first == false && !moving,
                busy = model.moving == channel.id,
                onClick = { actions.onMove(channel.id, true) },
                modifier = Modifier.testTag(ChannelSettingsTags.MOVE_UP),
            )
            ListRow(
                ChannelText.MOVE_DOWN,
                leading = { Icon(Icons.ArrowDown, size = IconSize.Md) },
                enabled = place?.last == false && !moving,
                onClick = { actions.onMove(channel.id, false) },
                modifier = Modifier.testTag(ChannelSettingsTags.MOVE_DOWN),
            )
            ListRow(
                ChannelText.EDIT,
                leading = { Icon(Icons.Pencil, size = IconSize.Md) },
                chevron = true,
                onClick = {
                    actions.onOpen(null)
                    actions.onEdit(channel.id)
                },
                modifier = Modifier.testTag(ChannelSettingsTags.EDIT),
            )
        }
        ChannelPageRows(
            members = canManageMembers(channel, model.rights),
            webhooks = canManageWebhooks(channel, model.rights),
            onMembers = {
                actions.onOpen(null)
                actions.onMembers(channel.id)
            },
            onWebhooks = {
                actions.onOpen(null)
                actions.onWebhooks(channel.id)
            },
            permissions = canManagePermissions(channel),
            onPermissions = {
                actions.onOpen(null)
                actions.onPermissions(channel.id)
            },
        )
        if (canDeleteChannel(channel, model.rights)) {
            Button(
                ChannelText.DELETE,
                onClick = {
                    actions.onOpen(null)
                    actions.onAskDelete(channel.id)
                },
                variant = ButtonVariant.QuietDanger,
                startIcon = Icons.Trash2,
                fullWidth = true,
                modifier = Modifier.testTag(ChannelSettingsTags.DELETE),
            )
        }
    }
}

// ----- Edit channel ----------------------------------------------------------------------------------

/**
 * Edit channel (the web's `EditChannelDialog`, General): the name, slowmode (text channels) and
 * Private as a draft over the saved channel with the unsaved-changes bar, then Delete channel.
 * Private also needs the channel's MANAGE_CHANNEL_PERMISSIONS; without it the switch shows why.
 */
@Composable
fun ChannelEditScreen(form: Load<ChannelEditForm>, actions: ChannelEditActions, onBack: () -> Unit) {
    val ready = (form as? Load.Ready)?.value
    SettingsFrame(
        title = ready?.channel?.let(::channelLabel) ?: ChannelText.EDIT,
        onBack = onBack,
        dirty = ready?.dirty == true,
        onFlag = actions.onFlag,
        bar = ready?.takeIf { it.dirty }?.let { current ->
            {
                UnsavedBar(
                    text = current.saveError ?: when {
                        current.nameError != null -> SettingsText.FIX_FIELDS
                        current.flagged -> SettingsText.CAREFUL
                        else -> SettingsText.unsaved(current.changes)
                    },
                    danger = current.saveError != null || current.nameError != null || current.flagged,
                    saving = current.saving,
                    onReset = actions.onReset,
                    onSave = actions.onSave,
                )
            }
        },
    ) {
        when (form) {
            Load.Loading -> SectionSkeleton(ChannelText.LOADING, rows = 3)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                form.message,
                title = ChannelText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> {
                form.value.notice?.let { Alert(AlertSeverity.Success, it) }
                ChannelEditFields(form.value, actions)
            }
        }
    }
    ConfirmDialog(
        open = ready?.confirmDelete == true,
        title = ChannelText.deleteTitle(ready?.channel?.let(::channelLabel).orEmpty()),
        description = ChannelText.DELETE_BODY,
        confirmLabel = ChannelText.DELETE,
        onConfirm = actions.onConfirmDelete,
        onCancel = actions.onCancelDelete,
        busy = ready?.deleting == true,
        error = ready?.deleteError,
    )
}

/** The select's value for a room with no bitrate of its own. */
private const val DEFAULT_BITRATE = "default"

@Composable
private fun ChannelEditFields(form: ChannelEditForm, actions: ChannelEditActions) {
    val editable = form.canEdit && !form.saving
    val channel = form.channel
    Text("${channel.type.label}. ${ChannelText.TYPE_FIXED}", tone = TextTone.Secondary)
    if (!form.canEdit) Alert(AlertSeverity.Info, ChannelText.NO_EDIT)
    TextField(
        form.draft.name,
        { actions.onName(it.take(ChannelLimits.NAME + 20)) },
        label = ChannelText.NAME,
        required = true,
        error = form.nameError,
        enabled = editable,
        modifier = Modifier.testTag(ChannelSettingsTags.EDIT_NAME),
    )
    if (channel.type == ChannelType.Text) {
        // Laid out as a switch's row: the name and what it does, the picker at the end.
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
            Column(Modifier.weight(1f)) {
                Text(ChannelText.SLOWMODE, tone = if (editable) TextTone.Default else TextTone.Dim)
                Text(form.slowmodeHelper, variant = TextVariant.Meta, tone = TextTone.Secondary)
            }
            SelectField(
                form.draft.slowmodeSeconds.toString(),
                { actions.onSlowmode(it.toInt()) },
                options = form.slowmodeOptions.map { (seconds, label) -> SelectOption(seconds.toString(), label) },
                label = ChannelText.SLOWMODE,
                enabled = editable,
                modifier = Modifier.testTag(ChannelSettingsTags.EDIT_SLOWMODE),
            )
        }
    }
    if (form.bitrateOptions.isNotEmpty()) {
        // Its words are long: the picker goes under them, not beside.
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            Text(form.bitrateLabel, tone = if (editable) TextTone.Default else TextTone.Dim)
            SelectField(
                form.draft.bitrateKbps?.toString() ?: DEFAULT_BITRATE,
                { actions.onBitrate(it.toIntOrNull()) },
                options = form.bitrateOptions.map { (kbps, label) -> SelectOption(kbps?.toString() ?: DEFAULT_BITRATE, label) },
                label = form.bitrateLabel,
                enabled = editable,
                modifier = Modifier.testTag(ChannelSettingsTags.EDIT_BITRATE),
            )
            Text(form.bitrateHelper, variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
    }
    if (form.canMembers || form.canWebhooks || form.canPermissions) {
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            ChannelPageRows(
                form.canMembers,
                form.canWebhooks,
                actions.onMembers,
                actions.onWebhooks,
                described = true,
                permissions = form.canPermissions,
                onPermissions = actions.onPermissions,
            )
        }
    }
    if (form.canDelete) {
        SettingsGroup(ChannelText.DELETE) {
            Card {
                Text(ChannelText.DANGER_BODY, tone = TextTone.Secondary)
                Button(
                    ChannelText.DELETE,
                    onClick = actions.onAskDelete,
                    variant = ButtonVariant.Danger,
                    startIcon = Icons.Trash2,
                    enabled = !form.saving,
                    modifier = Modifier.testTag(ChannelSettingsTags.EDIT_DELETE),
                )
            }
        }
    }
}
