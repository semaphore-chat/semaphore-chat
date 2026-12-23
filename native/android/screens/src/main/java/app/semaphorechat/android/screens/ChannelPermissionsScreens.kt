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
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.RadioGroup
import app.semaphorechat.android.kit.RadioOption
import app.semaphorechat.android.kit.Switch
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant

/** Test tags of a channel's Permissions page (the device test finds controls by them). */
object ChannelPermissionsTags {
    const val PRESETS = "channel-permissions-presets"
    const val ATTACH = "channel-permissions-attach"
    const val CUSTOM = "channel-permissions-custom"
    fun poster(roleId: String) = "channel-permissions-poster-$roleId"
}

/**
 * A channel's Permissions (the web's `ChannelPermissionsPanel`, Discord's channel > Permissions in
 * presets): the preset, then who may post (Read-only, Announcement) or whether members may attach
 * files (Normal); a stored set no preset makes shows as Custom, in plain words. Roles at or above
 * the user show locked: core keeps what they have. The choice goes with the unsaved-changes bar;
 * the server replaces the whole set. Without MANAGE_CHANNEL_PERMISSIONS it is read-only, with why.
 */
@Composable
fun ChannelPermissionsScreen(model: ChannelPermissionsModel, actions: ChannelPermissionsActions, onBack: () -> Unit) {
    val dirty = model.dirty
    SettingsFrame(
        title = if (model.channel.name.isEmpty()) ChannelPermissionsText.TITLE else channelLabel(model.channel),
        onBack = onBack,
        // A save on its way doesn't hold Back: the server has it.
        dirty = dirty && !model.saving,
        onFlag = actions.onFlag,
        bar = if (dirty) {
            {
                UnsavedBar(
                    text = model.saveError ?: if (model.flagged) SettingsText.CAREFUL else SettingsText.unsaved(1),
                    danger = model.saveError != null || model.flagged,
                    saving = model.saving,
                    canSave = !model.readingAgain,
                    onReset = actions.onReset,
                    onSave = actions.onSave,
                )
            }
        } else {
            null
        },
    ) {
        Text(ChannelPermissionsText.description(model.channel), tone = TextTone.Secondary)
        when (val info = model.info) {
            Load.Loading -> SectionSkeleton(ChannelPermissionsText.LOADING, rows = 4)
            is Load.Failed -> Alert(
                AlertSeverity.Danger,
                info.message,
                title = ChannelPermissionsText.LOAD_FAILED,
                action = AlertAction(InviteText.TRY_AGAIN, actions.onRetry),
            )
            is Load.Ready -> PermissionsFields(model, info.value, actions)
        }
    }
}

@Composable
private fun PermissionsFields(model: ChannelPermissionsModel, info: ChannelPermissionsInfo, actions: ChannelPermissionsActions) {
    val choice = model.choice ?: info.stored
    val editable = model.editable
    model.notice?.let { Alert(AlertSeverity.Success, it) }
    if (!info.editable) Alert(AlertSeverity.Info, ChannelPermissionsText.READ_ONLY)
    fun withStored(message: String) = (listOf(message, ChannelPermissionsText.NOW_SAVED) + storedSetLines(info)).joinToString("\n")
    val useTheirs = AlertAction(ChannelPermissionsText.USE_THEIRS, actions.onReset)
    model.conflict?.let { message ->
        if (model.readingAgain) {
            Alert(AlertSeverity.Danger, message)
        } else {
            Alert(AlertSeverity.Danger, withStored(message), action = useTheirs)
        }
    }
    if (model.changedElsewhere) Alert(AlertSeverity.Warning, withStored(ChannelPermissionsText.CHANGED_ELSEWHERE), action = useTheirs)
    RadioGroup(
        label = ChannelPermissionsText.PRESET,
        value = choice.card.name,
        onValueChange = { actions.onChoose(PresetCard.valueOf(it)) },
        options = presetCards(info.stored.card, choice.card).map { card ->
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
        choice.card.hasPosters -> Posters(model, info, choice, actions)
        choice.card == PresetCard.Custom -> CustomSummary(info)
    }
}

@Composable
private fun Posters(model: ChannelPermissionsModel, info: ChannelPermissionsInfo, choice: PresetChoice, actions: ChannelPermissionsActions) {
    val kept = keptRoles(info, choice, model.autoAllowed).toSet()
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
private fun CustomSummary(info: ChannelPermissionsInfo) {
    Card(modifier = Modifier.testTag(ChannelPermissionsTags.CUSTOM)) {
        Text(ChannelPermissionsText.CUSTOM_TITLE, variant = TextVariant.Name)
        val lines = summarizeOverrides(info.overrides)
        if (lines.isEmpty()) Text(ChannelPermissionsText.CUSTOM_NONE, tone = TextTone.Secondary)
        lines.forEach { Text(it) }
        if (info.editable) Text(ChannelPermissionsText.CUSTOM_REPLACE, variant = TextVariant.Meta, tone = TextTone.Secondary)
    }
}
