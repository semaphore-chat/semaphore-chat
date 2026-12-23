// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.RadioGroup
import app.semaphorechat.android.kit.RadioOption
import app.semaphorechat.android.kit.SelectField
import app.semaphorechat.android.kit.SelectOption
import app.semaphorechat.android.kit.Switch
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.TriState

/** Test tags of a channel's Permissions page (the device test finds controls by them). */
object ChannelPermissionsTags {
    const val PRESETS = "channel-permissions-presets"
    const val ATTACH = "channel-permissions-attach"
    const val CUSTOM = "channel-permissions-custom"
    const val PRIVATE = "channel-permissions-private"
    const val ADVANCED = "channel-permissions-advanced"
    const val CLEAR = "channel-permissions-clear"
    fun poster(roleId: String) = "channel-permissions-poster-$roleId"
    fun viewRole(roleId: String) = "channel-permissions-view-$roleId"
    fun action(action: String) = "channel-permissions-action-$action"
}

/**
 * A channel's Permissions (the web's `ChannelPermissionsPanel`, desktop's `roles/overrides.rs`):
 * Private, the roles that can see a private channel, the preset, then who may post (Read-only,
 * Announcement) or whether members may attach files (Normal), a stored set no preset makes as
 * Custom in plain words, and the row to the advanced page. The draft goes with the unsaved-changes
 * bar. Without MANAGE_CHANNEL_PERMISSIONS it is read-only, with why.
 */
@Composable
fun ChannelPermissionsScreen(model: ChannelPermissionsModel, actions: ChannelPermissionsActions, onBack: () -> Unit) {
    val title = if (model.channel.name.isEmpty()) ChannelPermissionsText.TITLE else channelLabel(model.channel)
    PermissionsFrame(model, actions, title, holdBack = true, onBack = onBack) { info, access ->
        Text(ChannelPermissionsText.description(model.channel), tone = TextTone.Secondary)
        model.notice?.let { Alert(AlertSeverity.Success, it) }
        if (!info.editable) Alert(AlertSeverity.Info, ChannelPermissionsText.READ_ONLY)
        ConflictAlerts(model, info, access, actions)
        SimpleFields(model, info, access, actions)
    }
}

/**
 * The advanced page (desktop's `roles/matrix.rs`): deny, inherit or allow each action, for
 * @everyone or one role at a time. It edits the same draft as the page under it; Back returns there
 * with the draft as it is.
 */
@Composable
fun AdvancedPermissionsScreen(model: ChannelPermissionsModel, actions: ChannelPermissionsActions, onBack: () -> Unit) {
    PermissionsFrame(model, actions, ChannelPermissionsText.ADVANCED, holdBack = false, onBack = onBack) { info, access ->
        if (!info.editable) Alert(AlertSeverity.Info, ChannelPermissionsText.READ_ONLY)
        ConflictAlerts(model, info, access, actions)
        model.matrix?.let { AdvancedFields(model, info, access, it, actions) }
    }
}

@Composable
private fun PermissionsFrame(
    model: ChannelPermissionsModel,
    actions: ChannelPermissionsActions,
    title: String,
    holdBack: Boolean,
    onBack: () -> Unit,
    content: @Composable (ChannelPermissionsInfo, AccessModel) -> Unit,
) {
    // A save not yet answered holds Back too: a refusal has to be seen.
    val dirty = model.dirty || model.saving
    SettingsFrame(
        title = title,
        onBack = onBack,
        dirty = dirty,
        holdBack = holdBack,
        onFlag = actions.onFlag,
        bar = if (dirty) {
            {
                UnsavedBar(
                    text = model.saveError ?: if (model.flagged) SettingsText.CAREFUL else SettingsText.unsaved(1),
                    danger = model.saveError != null || model.flagged,
                    saving = model.saving,
                    canSave = model.canSave,
                    onReset = actions.onReset,
                    onSave = actions.onSave,
                )
            }
        } else {
            null
        },
    ) {
        val info = model.info
        val access = model.access
        when {
            info is Load.Failed -> Alert(
                AlertSeverity.Danger,
                info.message,
                title = ChannelPermissionsText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            model.roleLoading != null -> Alert(AlertSeverity.Info, model.roleLoading, action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry))
            info is Load.Ready && access != null -> content(info.value, access)
            else -> {
                if (model.dirty) {
                    Alert(AlertSeverity.Info, ChannelPermissionsText.DRAFT_KEPT, action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry))
                }
                SectionSkeleton(ChannelPermissionsText.LOADING, rows = 4)
            }
        }
    }
}

/** Another admin's save, and a draft that would hide the channel from its own author. */
@Composable
private fun ConflictAlerts(model: ChannelPermissionsModel, info: ChannelPermissionsInfo, access: AccessModel, actions: ChannelPermissionsActions) {
    fun withStored(message: String) =
        (listOf(message, ChannelPermissionsText.NOW_SAVED) + storedSetLines(info, access)).joinToString("\n")
    val useTheirs = AlertAction(ChannelPermissionsText.USE_THEIRS, actions.onUseTheirs)
    model.conflict?.let { message ->
        if (model.readingAgain) {
            Alert(AlertSeverity.Danger, message)
        } else {
            Alert(AlertSeverity.Danger, withStored(message), action = useTheirs)
        }
    }
    if (model.changedElsewhere) Alert(AlertSeverity.Warning, withStored(ChannelPermissionsText.CHANGED_ELSEWHERE), action = useTheirs)
    if (access.hidesMe) Alert(AlertSeverity.Danger, ChannelPermissionsText.HIDES_ME)
}

@Composable
private fun Audience(access: AccessModel) {
    val warning = audienceWarning(access)
    if (warning != null) {
        Alert(AlertSeverity.Warning, warning)
    } else {
        audienceNow(access)?.let { Text(it, tone = TextTone.Secondary) }
    }
}

@Composable
private fun SimpleFields(model: ChannelPermissionsModel, info: ChannelPermissionsInfo, access: AccessModel, actions: ChannelPermissionsActions) {
    val choice = access.choice
    val editable = model.editable
    Switch(
        access.isPrivate,
        actions.onPrivate,
        label = ChannelPermissionsText.PRIVATE,
        description = if (access.viewSupported) ChannelPermissionsText.PRIVATE_DESCRIPTION else ChannelPermissionsText.PRIVATE_DESCRIPTION_OLD,
        enabled = editable,
        modifier = Modifier.testTag(ChannelPermissionsTags.PRIVATE),
    )
    if (!access.viewSupported) Alert(AlertSeverity.Info, ChannelPermissionsText.OLD_SERVER)
    Audience(access)
    if (access.viewSupported && access.isPrivate) ViewRoles(model, access, actions)
    RadioGroup(
        label = ChannelPermissionsText.PRESET,
        value = choice.card.name,
        onValueChange = { actions.onChoose(PresetCard.valueOf(it)) },
        options = presetCards(access.storedCard, choice.card).map { card ->
            val block = presetBlock(card, choice.card, info.missing[card].orEmpty())
            RadioOption(
                value = card.name,
                label = card.title,
                description = listOfNotNull(card.description, block?.takeIf { card != PresetCard.ModsOnly && card != choice.card }).joinToString("\n"),
                enabled = block == null && (card.builds || card == choice.card),
            )
        },
        enabled = editable,
        modifier = Modifier.testTag(ChannelPermissionsTags.PRESETS),
    )
    when {
        choice.card == PresetCard.Normal -> {
            val lockedOff = choice.membersCanAttach && !canTurnOffAttach(info)
            Switch(
                choice.membersCanAttach,
                actions.onAttach,
                label = ChannelPermissionsText.ATTACH,
                description = if (lockedOff && info.editable) ChannelPermissionsText.ATTACH_LOCKED else ChannelPermissionsText.ATTACH_DESCRIPTION,
                enabled = editable && !lockedOff,
                modifier = Modifier.testTag(ChannelPermissionsTags.ATTACH),
            )
        }
        choice.card.hasPosters -> Posters(model, info, access, actions)
        choice.card == PresetCard.Custom -> CustomSummary(info, access)
    }
    ListRow(
        ChannelPermissionsText.ADVANCED,
        secondary = if (choice.card == PresetCard.Custom || access.viewDenied.isNotEmpty()) {
            ChannelPermissionsText.ADVANCED_CUSTOM
        } else {
            ChannelPermissionsText.ADVANCED_SAME
        },
        chevron = true,
        onClick = actions.onAdvanced,
        modifier = Modifier.testTag(ChannelPermissionsTags.ADVANCED),
    )
}

@Composable
private fun ViewRoles(model: ChannelPermissionsModel, access: AccessModel, actions: ChannelPermissionsActions) {
    SettingsGroup(ChannelPermissionsText.VIEW_ROLES) {
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            access.viewRoles.forEach { role ->
                Switch(
                    role.checked,
                    { actions.onViewRole(role.id, it) },
                    label = role.name,
                    description = role.reason,
                    enabled = model.editable && !role.locked,
                    modifier = Modifier.testTag(ChannelPermissionsTags.viewRole(role.id)),
                )
            }
            Text(ChannelPermissionsText.VIEW_ROLES_NOTE, variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
    }
}

@Composable
private fun Posters(model: ChannelPermissionsModel, info: ChannelPermissionsInfo, access: AccessModel, actions: ChannelPermissionsActions) {
    val choice = access.choice
    val kept = info.roles.filter { !it.belowMe && it.id in access.keptRoleIds }.mapTo(HashSet()) { it.id }
    // Without the right, only who posts shows.
    val shown = info.roles.filter { role ->
        if (info.editable) role.belowMe || role.id in kept else role.id in choice.postRoleIds || role.id in kept
    }
    SettingsGroup(ChannelPermissionsText.POSTERS) {
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            if (info.editable && shown.none { it.belowMe }) Text(ChannelPermissionsText.POSTERS_EMPTY, tone = TextTone.Secondary)
            shown.forEach { role ->
                val pickable = role.belowMe
                Switch(
                    if (pickable) role.id in choice.postRoleIds else true,
                    { actions.onPoster(role.id) },
                    label = role.name,
                    description = if (pickable) null else ChannelPermissionsText.KEPT,
                    enabled = model.editable && pickable,
                    modifier = Modifier.testTag(ChannelPermissionsTags.poster(role.id)),
                )
            }
            if (info.editable && kept.isNotEmpty()) Text(ChannelPermissionsText.KEPT_NOTE, variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
    }
}

@Composable
private fun CustomSummary(info: ChannelPermissionsInfo, access: AccessModel) {
    Card(modifier = Modifier.testTag(ChannelPermissionsTags.CUSTOM)) {
        Text(ChannelPermissionsText.CUSTOM_TITLE, variant = TextVariant.Name)
        val lines = summarizeOverrides(access.overrides)
        if (lines.isEmpty()) Text(ChannelPermissionsText.CUSTOM_NONE, tone = TextTone.Secondary)
        lines.forEach { Text(it) }
        if (info.editable) {
            Text(
                if (access.viewSupported) ChannelPermissionsText.CUSTOM_REPLACE_KEEPS_VIEW else ChannelPermissionsText.CUSTOM_REPLACE,
                variant = TextVariant.Meta,
                tone = TextTone.Secondary,
            )
        }
    }
}

@Composable
private fun AdvancedFields(
    model: ChannelPermissionsModel,
    info: ChannelPermissionsInfo,
    access: AccessModel,
    matrix: MatrixModel,
    actions: ChannelPermissionsActions,
) {
    val everyone = matrix.roleId == null
    val roleName = info.roles.firstOrNull { it.id == matrix.roleId }?.name.orEmpty()
    fun target(id: String?, name: String) =
        SelectOption(id.orEmpty(), if (id in matrix.customTargets) "$name (custom)" else name)
    SelectField(
        value = matrix.roleId.orEmpty(),
        onValueChange = { actions.onTarget(it.ifEmpty { null }) },
        options = listOf(target(null, ChannelPermissionsText.EVERYONE)) + info.roles.map { target(it.id, it.name) },
        label = ChannelPermissionsText.TARGET,
    )
    if (everyone) {
        Text(
            if (access.viewSupported) ChannelPermissionsText.INHERIT_EVERYONE_PRIVATE else ChannelPermissionsText.INHERIT_EVERYONE,
            tone = TextTone.Secondary,
        )
    }
    // Who sees it goes under General, where View is.
    if (matrix.groups.none { it.id == "general" }) Audience(access)
    matrix.groups.forEach { group ->
        SettingsGroup(matrixGroupLabel(group.id)) {
            Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                group.rows.forEach { row ->
                    // Per target, so a reason asked for on one role doesn't show on the next.
                    key(matrix.roleId, row.action) {
                        TriState(
                            label = channelActionLabel(row.action),
                            value = row.state,
                            onValueChange = { actions.onOverride(row.action, it) },
                            modifier = Modifier.testTag(ChannelPermissionsTags.action(row.action)),
                            description = channelActionDescription(row.action),
                            hint = row.inheritedAllowed?.let {
                                if (it) ChannelPermissionsText.INHERIT_ALLOWED else ChannelPermissionsText.INHERIT_DENIED
                            },
                            enabled = model.editable && !row.disabled,
                            blocked = row.blocked,
                            reason = row.reason,
                        )
                    }
                    if (row.needsAllowFor.isNotEmpty()) {
                        Alert(
                            AlertSeverity.Warning,
                            ChannelPermissionsText.allowAboveWarning(roleName, row.needsAllowFor),
                            action = AlertAction(ChannelPermissionsText.ALLOW_ABOVE) { actions.onAllowAbove(row.action) },
                        )
                    }
                }
            }
        }
        if (group.id == "general") Audience(access)
    }
    if (matrix.hiddenSettings) Text(ChannelPermissionsText.hiddenSettings(everyone), tone = TextTone.Secondary)
    val kept = info.roles.filter { it.id in access.keptRoleIds }.map { it.name }
    if (kept.isNotEmpty()) Text(ChannelPermissionsText.keptFor(kept), tone = TextTone.Secondary)
    Button(
        if (everyone) ChannelPermissionsText.CLEAR_EVERYONE else ChannelPermissionsText.CLEAR_ROLE,
        onClick = actions.onClear,
        variant = ButtonVariant.Soft,
        enabled = model.editable && matrix.clearable,
        modifier = Modifier.testTag(ChannelPermissionsTags.CLEAR),
    )
}
