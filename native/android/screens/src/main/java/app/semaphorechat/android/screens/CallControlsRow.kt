// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.kit.voice.CallControlButton
import app.semaphorechat.android.kit.voice.CallControlStyle

/** Resume, where Mute is, while the phone holds the call; before push to talk, listen-only and a moderator's mute. */
@Composable
internal fun ResumeButton(onResume: () -> Unit) {
    CallControlButton(
        icon = Icons.Play,
        label = VoiceCallText.RESUME,
        caption = VoiceCallText.RESUME,
        onClick = onResume,
    )
}

@Composable
internal fun CallControls(
    model: VoiceCallModel,
    onMute: () -> Unit,
    onDeafen: () -> Unit,
    onCamera: () -> Unit,
    onLeave: () -> Unit,
    onPushToTalk: (Boolean) -> Unit,
    onResume: () -> Unit,
) {
    val ready = model.status != CallStatus.Connecting
    // Core's ParticipantView reports you muted only for your own mute: deafening leaves the mic on.
    val off = micOff(model)
    Row(
        modifier = Modifier.fillMaxWidth().semantics { },
        horizontalArrangement = Arrangement.SpaceEvenly,
        verticalAlignment = Alignment.Top,
    ) {
        if (model.onHold) {
            // Held by the phone: Resume takes Mute's place (the deafen button resumes too).
            ResumeButton(onResume)
        } else if (model.pushToTalk) {
            if (pushToTalkCanHold(model)) {
                // Hold to talk, as Discord's mobile call bar has it: a release or a cancel closes it.
                CallControlButton(
                    icon = Icons.Mic,
                    label = pushToTalkButtonLabel(model),
                    caption = pushToTalkCaption(model),
                    style = if (model.pushToTalkHeld) CallControlStyle.Active else CallControlStyle.Normal,
                    stateDescription = pushToTalkButtonState(model),
                    enabled = pushToTalkButtonEnabled(model),
                    held = model.pushToTalkHeld,
                    onHold = onPushToTalk,
                    // TalkBack's click toggles the hold through onHold; a plain tap does nothing else.
                    onClick = {},
                )
            } else {
                // The mic is muted or not allowed: the talk button is a tap that unmutes or asks
                // for the permission, as Mute is. A moderator's mute leaves it disabled.
                CallControlButton(
                    icon = Icons.MicOff,
                    label = micButtonLabel(model),
                    caption = VoiceCallText.MUTED,
                    style = if (off) CallControlStyle.Active else CallControlStyle.Normal,
                    stateDescription = pushToTalkButtonState(model),
                    enabled = pushToTalkButtonEnabled(model),
                    dimWhenDisabled = !model.serverMuted,
                    onClick = onMute,
                )
            }
        } else {
            CallControlButton(
                icon = if (off) Icons.MicOff else Icons.Mic,
                label = micButtonLabel(model),
                caption = if (off) VoiceCallText.MUTED else VoiceCallText.MUTE,
                style = if (off) CallControlStyle.Active else CallControlStyle.Normal,
                stateDescription = if (off) VoiceCallText.MUTED else VoiceCallText.LIVE,
                enabled = ready && !model.serverMuted,
                dimWhenDisabled = !model.serverMuted,
                onClick = onMute,
            )
        }
        CallControlButton(
            icon = if (model.deafened) Icons.HeadphoneOff else Icons.Headphones,
            label = if (model.deafened) VoiceCallText.UNDEAFEN else VoiceCallText.DEAFEN,
            caption = if (model.deafened) VoiceCallText.DEAFENED else VoiceCallText.DEAFEN,
            style = if (model.deafened) CallControlStyle.Active else CallControlStyle.Normal,
            stateDescription = if (model.deafened) VoiceCallText.DEAFENED else VoiceCallText.HEARING,
            enabled = ready,
            onClick = onDeafen,
        )
        CallControlButton(
            icon = if (model.cameraOn) Icons.Video else Icons.VideoOff,
            label = cameraButtonLabel(model),
            caption = VoiceCallText.CAMERA,
            style = if (model.cameraOn) CallControlStyle.Active else CallControlStyle.Normal,
            stateDescription = cameraButtonState(model),
            enabled = ready,
            onClick = onCamera,
        )
        CallControlButton(
            icon = Icons.PhoneOff,
            label = VoiceCallText.LEAVE_CALL,
            caption = VoiceCallText.LEAVE,
            style = CallControlStyle.Danger,
            onClick = onLeave,
        )
    }
}
