// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.voice.PUSH_TO_TALK_BUTTON

/** The mic button's name while the call has no microphone permission: pressing asks for it. */
const val MIC_PERMISSION_LABEL = "Allow the microphone to speak"

/** The mic button's accessible name: "Unmute" only where a press turns the mic back on. */
fun micButtonLabel(model: VoiceCallModel): String = when {
    model.serverMuted -> "Muted by a moderator"
    !model.micAllowed -> MIC_PERMISSION_LABEL
    model.muted -> "Unmute"
    else -> "Mute"
}

/** The talk button's accessible name: pressing it is holding it down, in words TalkBack reads. */
const val PUSH_TO_TALK_LABEL = PUSH_TO_TALK_BUTTON

const val PUSH_TO_TALK_HELD_LABEL = "Talking"

/**
 * Whether the talk button holds the mic open now. With the mic muted or not allowed the button
 * cannot hold anything: it is a tap that unmutes or asks for the permission instead (as Mute is),
 * and a moderator's mute leaves it disabled.
 */
fun pushToTalkCanHold(model: VoiceCallModel): Boolean = model.micAllowed && !micOff(model)

/** The talk button's name: "Talking" while held, or the mute button's when a tap unmutes. */
fun pushToTalkButtonLabel(model: VoiceCallModel): String = when {
    !pushToTalkCanHold(model) -> micButtonLabel(model)
    model.pushToTalkHeld -> PUSH_TO_TALK_HELD_LABEL
    else -> PUSH_TO_TALK_LABEL
}

/** What shows under the talk button. */
fun pushToTalkCaption(model: VoiceCallModel): String = when {
    !pushToTalkCanHold(model) -> "Muted"
    model.pushToTalkHeld -> "Talking"
    else -> "Hold"
}

/** The talk button's state, as TalkBack reads it. */
fun pushToTalkButtonState(model: VoiceCallModel): String = when {
    model.serverMuted -> "Muted by a moderator"
    !pushToTalkCanHold(model) -> "Muted"
    model.pushToTalkHeld -> "Talking"
    else -> "Not talking"
}

/**
 * The talk button works once connected: held when the mic can talk, or tapped to unmute or ask for
 * the permission. A moderator's mute cannot be lifted here, so the button stays disabled.
 */
fun pushToTalkButtonEnabled(model: VoiceCallModel): Boolean =
    model.status != CallStatus.Connecting && !model.serverMuted

/** The camera button's name while the device has not given the app the CAMERA permission. */
const val CAMERA_PERMISSION_LABEL = "Allow the camera to turn on"

/** The camera button's accessible name: "Turn off camera" only while it is published. */
fun cameraButtonLabel(model: VoiceCallModel): String = when {
    model.cameraOn -> "Turn off camera"
    !model.cameraAllowed -> CAMERA_PERMISSION_LABEL
    else -> "Turn on camera"
}

/** The camera button's state, as TalkBack reads it. */
fun cameraButtonState(model: VoiceCallModel): String = if (model.cameraOn) "On" else "Off"
