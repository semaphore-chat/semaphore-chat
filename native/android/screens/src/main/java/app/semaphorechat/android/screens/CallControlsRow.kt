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
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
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

/** Whether the mic button is drawn struck through. */
internal fun micLooksOff(model: VoiceCallModel): Boolean {
    val mic = model.controls.mic
    // While joining every button is blocked but Leave: only a real mute counts.
    val refused = mic.state == ControlState.Blocked && model.status != CallStatus.Connecting
    return mic.action != ControlAction.Hold && (micOff(model) || refused || mic.state == ControlState.Failed)
}

/**
 * The mic button, as core says it is: held to talk, or tapped. One place for the call view and a
 * fullscreen share. A change from held to tapped takes the hold's gesture away, which releases.
 * [say] gets what a press has to say ([ControlModel.says]).
 */
@Composable
internal fun MicControlButton(
    model: VoiceCallModel,
    onMute: () -> Unit,
    onPushToTalk: (Boolean) -> Unit,
    say: (String?) -> Unit,
) {
    val mic = model.controls.mic
    val holds = mic.action == ControlAction.Hold
    val talking = holds && mic.state == ControlState.On
    val off = micOff(model)
    val silent = micLooksOff(model)
    CallControlButton(
        icon = if (silent) Icons.MicOff else Icons.Mic,
        label = mic.label,
        caption = when {
            talking -> VoiceCallText.TALKING
            holds -> VoiceCallText.HOLD
            model.pushToTalk || silent -> VoiceCallText.MUTED
            else -> VoiceCallText.MUTE
        },
        style = if (talking || (!holds && off)) CallControlStyle.Active else CallControlStyle.Normal,
        // TalkBack reads the reason as the state, where it says more than the name does.
        stateDescription = mic.reason?.takeIf { it != mic.label } ?: when {
            talking -> VoiceCallText.TALKING
            holds -> VoiceCallText.NOT_TALKING
            off -> VoiceCallText.MUTED
            else -> VoiceCallText.LIVE
        },
        enabled = mic.enabled,
        // A moderator's mute is final, not unavailable: it keeps its look.
        dimWhenDisabled = !model.serverMuted,
        held = model.pushToTalkHeld,
        onHold = if (holds) onPushToTalk else null,
        // TalkBack's click toggles a hold through onHold; a plain tap on it does nothing else.
        onClick = {
            if (!holds) {
                say(mic.says)
                onMute()
            }
        },
        onUnavailable = { say(mic.says) },
    )
}

@Composable
internal fun DeafenControlButton(model: VoiceCallModel, onDeafen: () -> Unit, say: (String?) -> Unit) {
    val deafen = model.controls.deafen
    CallControlButton(
        icon = if (model.deafened) Icons.HeadphoneOff else Icons.Headphones,
        label = deafen.label,
        caption = if (model.deafened) VoiceCallText.DEAFENED else VoiceCallText.DEAFEN,
        style = if (model.deafened) CallControlStyle.Active else CallControlStyle.Normal,
        stateDescription = deafen.reason ?: if (model.deafened) VoiceCallText.DEAFENED else VoiceCallText.HEARING,
        enabled = deafen.enabled,
        onClick = onDeafen,
        onUnavailable = { say(deafen.says) },
    )
}

/**
 * The line under the buttons: what a press just said, else why the camera failed, else why the mic
 * can't be used. Nothing that the line under the room's name says already.
 */
fun callControlLine(model: VoiceCallModel, said: String?): String? {
    val mic = model.controls.mic
    val refused = mic.state == ControlState.Blocked || mic.state == ControlState.Failed
    return said
        ?: model.controls.failure
        ?: mic.reason?.takeIf { refused && it != voiceStatusLine(model) && !bodySays(model, it) }
}

/** An empty room's body says the call is joining: the line under the buttons would say it again. */
private fun bodySays(model: VoiceCallModel, reason: String): Boolean =
    model.status == CallStatus.Connecting && model.participants.isEmpty() && reason == VoiceCallText.JOINING

@Composable
internal fun CallControlLine(model: VoiceCallModel, said: String?) {
    val line = callControlLine(model, said) ?: return
    Box(
        Modifier.fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite },
        contentAlignment = Alignment.Center,
    ) {
        Text(line, variant = TextVariant.Meta, tone = TextTone.Secondary, centred = true)
    }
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
    val camera = model.controls.camera
    // What a press said stays until the buttons change.
    var said by remember(model.controls) { mutableStateOf<String?>(null) }
    Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
        Row(
            modifier = Modifier.fillMaxWidth().semantics { },
            horizontalArrangement = Arrangement.SpaceEvenly,
            verticalAlignment = Alignment.Top,
        ) {
            if (model.onHold) {
                // Held by the phone: Resume takes Mute's place (the deafen button resumes too).
                ResumeButton(onResume)
            } else {
                MicControlButton(model, onMute, onPushToTalk) { said = it }
            }
            DeafenControlButton(model, onDeafen) { said = it }
            CallControlButton(
                icon = if (model.cameraOn) Icons.Video else Icons.VideoOff,
                label = camera.label,
                caption = VoiceCallText.CAMERA,
                style = if (model.cameraOn) CallControlStyle.Active else CallControlStyle.Normal,
                stateDescription = camera.reason ?: when (camera.state) {
                    ControlState.On -> VoiceCallText.ON
                    ControlState.Busy -> null
                    else -> VoiceCallText.OFF
                },
                enabled = camera.enabled,
                onClick = onCamera,
                onUnavailable = { said = camera.says },
            )
            CallControlButton(
                icon = Icons.PhoneOff,
                label = VoiceCallText.LEAVE_CALL,
                caption = VoiceCallText.LEAVE,
                style = CallControlStyle.Danger,
                onClick = onLeave,
            )
        }
        CallControlLine(model, said)
    }
}
