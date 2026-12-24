// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.JoinMode

/** The permissions a join asks for: the mic always, Bluetooth where the OS has it (API 31+). */
const val VOICE_RECORD_AUDIO = "android.permission.RECORD_AUDIO"

const val VOICE_CAMERA = "android.permission.CAMERA"

const val VOICE_BLUETOOTH_CONNECT = "android.permission.BLUETOOTH_CONNECT"

fun voicePermissions(sdk: Int): List<String> =
    listOf(VOICE_RECORD_AUDIO) + if (sdk >= 31) listOf(VOICE_BLUETOOTH_CONNECT) else emptyList()

/**
 * What the device says about the permissions a join asks for. [permanentlyDenied] is the
 * microphone's: it was asked before and the system will no longer show its dialog.
 */
data class VoicePermissionState(
    val micGranted: Boolean,
    val bluetoothGranted: Boolean,
    val permanentlyDenied: Boolean,
) {
    /** The sheet offers only "Join to listen": the mic is off and the system won't ask again. */
    val micDenied: Boolean get() = !micGranted && permanentlyDenied
}

/**
 * What the app remembers about refused microphone requests, kept in prefs. [asked]: a request was
 * made while the mic was not granted. [permanent]: the system showed its dialog (or would not)
 * and `shouldShowRequestPermissionRationale` was false right after the refusal, so it will not
 * ask again. Dismissing the dialog with Back is not that, so it does not set [permanent].
 */
data class MicDenial(val asked: Boolean = false, val permanent: Boolean = false)

/** The app is about to request the mic: only a request made while it is not granted counts as asked. */
fun micDenialOnRequest(state: MicDenial, micGranted: Boolean): MicDenial =
    if (micGranted) state else state.copy(asked = true)

/** The dialog answered. Granted clears everything; a refusal with no rationale left is permanent. */
fun micDenialOnAnswer(state: MicDenial, micGranted: Boolean, showRationale: Boolean): MicDenial = when {
    micGranted -> MicDenial()
    state.asked && !showRationale -> state.copy(permanent = true)
    else -> state
}

/** What the mic button of a call does. */
enum class MicButtonAction { Mute, Ask, OpenSettings }

/** A call with a mic mutes; one without asks, or points to Settings when the system will not ask. */
fun micButtonAction(micAllowed: Boolean, permanentlyDenied: Boolean): MicButtonAction = when {
    micAllowed -> MicButtonAction.Mute
    permanentlyDenied -> MicButtonAction.OpenSettings
    else -> MicButtonAction.Ask
}

/** What the device says about the camera: whether it is granted, and whether the system will ask. */
data class CameraPermissionState(val granted: Boolean, val permanentlyDenied: Boolean)

/**
 * What the camera button press does: off while published, on once allowed, asked for until the
 * system stops asking, then Settings. The mic button's rule, for the camera ([MicButtonAction]).
 */
enum class CameraButtonAction { TurnOff, TurnOn, Ask, OpenSettings }

fun cameraButtonAction(cameraOn: Boolean, permissions: CameraPermissionState): CameraButtonAction = when {
    cameraOn -> CameraButtonAction.TurnOff
    permissions.granted -> CameraButtonAction.TurnOn
    permissions.permanentlyDenied -> CameraButtonAction.OpenSettings
    else -> CameraButtonAction.Ask
}

/** What the app remembers about refused camera requests; the mic's [MicDenial] transitions. */
data class CameraDenial(val asked: Boolean = false, val permanent: Boolean = false)

fun cameraDenialOnRequest(state: CameraDenial, granted: Boolean): CameraDenial =
    if (granted) state else state.copy(asked = true)

fun cameraDenialOnAnswer(state: CameraDenial, granted: Boolean, showRationale: Boolean): CameraDenial = when {
    granted -> CameraDenial()
    state.asked && !showRationale -> state.copy(permanent = true)
    else -> state
}

/** What a join button press does. */
sealed interface VoiceJoinDecision {
    /** Join now; the permissions are as wanted. */
    data class Join(val muted: Boolean, val micAllowed: Boolean) : VoiceJoinDecision

    /** Ask for the permissions first; the answer comes back through [VoiceStore.permissionResult]. */
    data object RequestPermissions : VoiceJoinDecision

    /** Join listening only (muted, no microphone): the room only lets us listen, or the mic was refused for good. */
    data object ListenOnly : VoiceJoinDecision
}

/**
 * The one decision a pressed join button makes. A room that only lets you listen, or a microphone
 * the system will not ask about again, joins listening only. Otherwise the permissions are asked
 * for until the microphone and (on API 31+) Bluetooth are granted; a refused Bluetooth changes
 * nothing after the ask, since the system routes the audio as it would for a phone call, and the
 * answer comes back through [VoiceStore.permissionResult] rather than asking again.
 */
fun voiceJoinDecision(mode: JoinMode, permissions: VoicePermissionState, muted: Boolean): VoiceJoinDecision = when {
    mode == JoinMode.ListenOnly -> VoiceJoinDecision.ListenOnly
    permissions.micGranted && permissions.bluetoothGranted -> VoiceJoinDecision.Join(muted, micAllowed = true)
    permissions.micGranted || !permissions.permanentlyDenied -> VoiceJoinDecision.RequestPermissions
    else -> VoiceJoinDecision.ListenOnly
}
