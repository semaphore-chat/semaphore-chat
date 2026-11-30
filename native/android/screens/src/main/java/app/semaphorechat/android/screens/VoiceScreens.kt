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
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertAction
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.ListRow
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.SpinnerSize
import app.semaphorechat.android.kit.SurfacePadding
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.voice.AudioOutputKind
import app.semaphorechat.android.kit.voice.CallControlButton
import app.semaphorechat.android.kit.voice.CallControlStyle
import app.semaphorechat.android.kit.voice.ParticipantGrid
import app.semaphorechat.android.kit.voice.SpeakingAvatar
import app.semaphorechat.android.kit.voice.icon

/**
 * The voice room while you are in it, or joining (the web's `RoomCall` and `RoomControls`): the
 * room's name and status on top, the people as a grid, then mute, deafen, output and leave, and
 * the error line when core has one. The controls come up as soon as the call exists; while it
 * connects only Leave works.
 */
@Composable
fun VoiceCallScreen(
    model: VoiceCallModel,
    onMute: () -> Unit,
    onDeafen: () -> Unit,
    onOutput: () -> Unit,
    onLeave: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Box(modifier.fillMaxSize().safeDrawingPadding().padding(Tokens.Space.Sm)) {
        Island(Modifier.fillMaxSize(), padding = SurfacePadding.Md) {
            CallHeader(model)
            model.error?.let {
                Box(Modifier.padding(top = Tokens.Space.Sm)) { Alert(AlertSeverity.Danger, message = it) }
            }
            Box(Modifier.weight(1f).fillMaxWidth().padding(vertical = Tokens.Space.Md)) {
                if (model.participants.isEmpty()) {
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        Text(
                            if (model.status == CallStatus.Connecting) "Joining…" else "The room is empty.",
                            tone = TextTone.Secondary,
                        )
                    }
                } else {
                    ParticipantGrid(model.participants)
                }
            }
            CallControls(model, onMute, onDeafen, onOutput, onLeave)
        }
    }
}

@Composable
private fun CallHeader(model: VoiceCallModel) {
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.TwoXs)) {
        Text(model.roomName, variant = TextVariant.Title, heading = true, truncate = true)
        Row(
            modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
        ) {
            if (model.status.busy()) Spinner(size = SpinnerSize.Sm)
            Box(Modifier.weight(1f, fill = false)) {
                Text(
                    callStatusLine(model.status, model.reconnectAttempt),
                    variant = TextVariant.Meta,
                    tone = TextTone.Secondary,
                    truncate = true,
                )
            }
            if (model.status == CallStatus.Connected) {
                Text(
                    "· " + hereLine(model.participants.size),
                    variant = TextVariant.Meta,
                    tone = TextTone.Secondary,
                    truncate = true,
                )
            }
        }
    }
}

@Composable
private fun CallControls(
    model: VoiceCallModel,
    onMute: () -> Unit,
    onDeafen: () -> Unit,
    onOutput: () -> Unit,
    onLeave: () -> Unit,
) {
    val ready = model.status != CallStatus.Connecting
    // Deafening mutes you too: the mic shows as off then.
    val micOff = model.muted || model.deafened || model.serverMuted
    Row(
        modifier = Modifier.fillMaxWidth().semantics { },
        horizontalArrangement = Arrangement.SpaceEvenly,
        verticalAlignment = Alignment.Top,
    ) {
        CallControlButton(
            icon = if (micOff) Icons.MicOff else Icons.Mic,
            label = when {
                model.serverMuted -> "Muted by a moderator"
                model.muted -> "Unmute"
                else -> "Mute"
            },
            caption = if (micOff) "Muted" else "Mute",
            style = if (micOff) CallControlStyle.Active else CallControlStyle.Normal,
            stateDescription = if (micOff) "Muted" else "Live",
            enabled = ready && !model.serverMuted,
            dimWhenDisabled = !model.serverMuted,
            onClick = onMute,
        )
        CallControlButton(
            icon = if (model.deafened) Icons.HeadphoneOff else Icons.Headphones,
            label = if (model.deafened) "Undeafen" else "Deafen",
            caption = if (model.deafened) "Deafened" else "Deafen",
            style = if (model.deafened) CallControlStyle.Active else CallControlStyle.Normal,
            stateDescription = if (model.deafened) "Deafened" else "Hearing",
            enabled = ready,
            onClick = onDeafen,
        )
        CallControlButton(
            icon = (model.output ?: AudioOutputKind.Speaker).icon(),
            label = "Audio output",
            caption = "Output",
            enabled = ready,
            onClick = onOutput,
        )
        CallControlButton(
            icon = Icons.PhoneOff,
            label = "Leave call",
            caption = "Leave",
            style = CallControlStyle.Danger,
            onClick = onLeave,
        )
    }
}

/**
 * The pre-join sheet's content (the web's `RoomPreJoin`, in the kit's [Sheet] with the room's
 * name as its title): who is in the room, then the join buttons for what you may do here, and
 * the note under them. Nothing joins by itself: the only join is a press.
 */
@Composable
fun ColumnScope.PrejoinContent(model: PrejoinModel, onJoin: (muted: Boolean) -> Unit) {
    prejoinCountLine(model.people)?.let { Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary) }
    model.people?.takeIf { it.isNotEmpty() }?.let { people ->
        Column(Modifier.fillMaxWidth().heightIn(max = 152.dp).verticalScroll(rememberScrollState())) {
            people.forEach { person ->
                ListRow(
                    person.name,
                    leading = { SpeakingAvatar(person.name, colourId = person.id, size = AvatarSize.Md, speaking = person.speaking) },
                )
            }
        }
    }
    val actions = joinActions(model.mode, model.micDenied)
    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm)) {
        if (model.mode == JoinMode.None) {
            Text(NO_JOIN_PERMISSION, tone = TextTone.Secondary, modifier = Modifier.fillMaxWidth())
        }
        actions.forEach { action ->
            Button(
                label = action.label,
                onClick = { onJoin(action.muted) },
                variant = if (action.primary) ButtonVariant.Primary else ButtonVariant.Soft,
                size = ButtonSize.Lg,
                startIcon = when {
                    action.label == "Join to listen" -> Icons.Headphones
                    action.muted -> Icons.MicOff
                    else -> Icons.Mic
                },
                fullWidth = true,
                loading = model.joining && action.primary,
                enabled = !model.joining || action.primary,
            )
        }
        prejoinNote(model)?.let {
            Text(it, variant = TextVariant.Meta, tone = TextTone.Secondary, modifier = Modifier.fillMaxWidth())
        }
        model.elsewhere?.takeIf { model.mode != JoinMode.None }?.let {
            Text(elsewhereNote(it), variant = TextVariant.Meta, tone = TextTone.Secondary, modifier = Modifier.fillMaxWidth())
        }
    }
}

/**
 * The "call ended" notice (the desktop's `ended_notice`): what happened, with Retry when the call
 * was lost while reconnecting, and Dismiss.
 */
@Composable
fun CallEndedNotice(
    model: CallEndedModel,
    onRetry: () -> Unit,
    onDismiss: () -> Unit,
    modifier: Modifier = Modifier,
) {
    Alert(
        severity = if (model.whileReconnecting) AlertSeverity.Danger else AlertSeverity.Info,
        title = callEndedTitle(model),
        message = callEndedMessage(model),
        action = if (model.retry()) AlertAction("Retry", onRetry) else null,
        onClose = onDismiss,
        modifier = modifier,
    )
}
