// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/*
 * The buttons of a hand-built call, for stories and tests. The app's come from core's
 * `call_controls`, which this module can't see; these are the names it gives the same cases.
 */

private const val MODERATOR = "Muted by a moderator"

val MicHold = ControlModel(ControlState.Off, ControlAction.Hold, "Hold to talk", "Hold to talk")
val MicTalking = ControlModel(ControlState.On, ControlAction.Hold, "Talking")
val MicUnmute = ControlModel(ControlState.Off, ControlAction.TurnOn, "Unmute")
val MicAsk = ControlModel(ControlState.Blocked, ControlAction.AskPermission, "Allow the microphone to speak", "Microphone access is off")

fun refused(text: String) = ControlModel(ControlState.Blocked, ControlAction.None, text, text)

/** [VoiceCallModel.controls] by the model's flags, unless it was given its own. */
fun VoiceCallModel.drawn(): VoiceCallModel {
    if (controls != CallControlsModel()) return this
    val joining = status == CallStatus.Connecting
    val mic = when {
        joining -> ControlModel(ControlState.Blocked, ControlAction.None, "Mute", "Joining…")
        serverMuted -> refused(MODERATOR)
        muted -> MicUnmute
        pushToTalk -> if (pushToTalkHeld) MicTalking else MicHold
        else -> ControlModel(ControlState.On, ControlAction.TurnOff, "Mute")
    }
    val deafen = ControlModel(
        if (deafened) ControlState.On else ControlState.Off,
        if (joining) ControlAction.None else ControlAction.TurnOn,
        if (deafened) "Undeafen" else "Deafen",
    )
    val camera = when {
        joining -> ControlModel(ControlState.Blocked, ControlAction.None, "Turn on camera", "Joining…")
        cameraOn -> ControlModel(ControlState.On, ControlAction.TurnOff, "Turn off camera")
        else -> CallControlsModel().camera
    }
    return copy(controls = CallControlsModel(mic, deafen, camera))
}
