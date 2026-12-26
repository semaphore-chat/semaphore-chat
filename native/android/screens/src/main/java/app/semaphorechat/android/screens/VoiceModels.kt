// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.voice.CallQuality
import app.semaphorechat.android.kit.voice.AudioOutputKind
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.voice.liveLine

/**
 * What the voice screens draw, as plain Kotlin. The app's CoreStore builds these from core's
 * `VoiceView` and `VoicePreJoinView` (PR 4b); the stories build them by hand. The words are
 * the native app's own (`semaphore-ui` voice bar, pre-join and notice).
 */

/** `VoiceStatus`. */
enum class CallStatus { Disconnected, Connecting, Connected, Reconnecting }

/** The call you are in, or joining. [reconnectAttempt] is `VoiceView.reconnect_attempt`. */
data class VoiceCallModel(
    val roomName: String,
    val status: CallStatus,
    val participants: List<VoiceParticipant>,
    val muted: Boolean = false,
    val deafened: Boolean = false,
    /** A moderator muted you: the mic can't be switched on from here. */
    val serverMuted: Boolean = false,
    val reconnectAttempt: Int? = null,
    /** `VoiceView.error`, already in words fit to show. */
    val error: String? = null,
    /** Where audio plays now; `null` hides nothing, it only picks the output button's name. */
    val output: AudioOutputKind? = null,
    /** Our camera is published (`VoiceView.local.camera`). */
    val cameraOn: Boolean = false,
    /** The call's buttons, as core has them. */
    val controls: CallControlsModel = CallControlsModel(),
    /** Settings > Voice & video's input mode is push to talk: the mic sends only while held. */
    val pushToTalk: Boolean = false,
    /** The push-to-talk button is down now. */
    val pushToTalkHeld: Boolean = false,
    /** Telecom holds this DM call on hold: the screen says so and offers Resume where Mute is (deafen resumes too). */
    val onHold: Boolean = false,
    /** A DM call's other person or group: "Calling …" shows while nobody else is in it. */
    val waitingFor: String? = null,
    /** What we may do to others here (core's `voice_moderation_caps`); nothing in a DM call. */
    val moderation: CallModeration = CallModeration(),
    /** A channel room has a soundboard; a DM call does not. */
    val hasSoundboard: Boolean = true,
    /** "Only show people sharing", remembered on this device. */
    val onlySharing: Boolean = false,
    /** Android lets the call use the microphone; false for a listen-only join. */
    val micAllowed: Boolean = true,
    /** Someone's options sheet, while it is open ([ParticipantSheet]). */
    val sheet: ParticipantSheetState? = null,
    /** The community of a channel call, from the same read as [participants]; null in a DM call. */
    val communityId: String? = null,
    /** The replay notices to show, not yet dismissed. */
    val replayNotices: List<ReplayNoticeItem> = emptyList(),
    /** Core's one line for those notices, for where height is little. */
    val replayLine: String = "",
)

/**
 * What a moderator may do to others in this channel call. Both come from the same right
 * (`MUTE_PARTICIPANT`); neither shows on someone presence says is out of reach
 * (`VoiceParticipant.mayModerate`), and the server checks rank too, so one shown can be refused.
 */
data class CallModeration(val canServerMute: Boolean = false, val canRemove: Boolean = false)

/** The options sheet open on participant [id]: a failed server mute, and the Remove confirm. */
data class ParticipantSheetState(
    val id: String,
    /** "Couldn't mute Sam": the last server mute or unmute was refused or failed. */
    val muteError: String? = null,
    /** The "Remove from call" confirm, while it is up. */
    val removal: RemovalState? = null,
)

/** The Remove confirm: running, or refused with [error]. */
data class RemovalState(val busy: Boolean = false, val error: String? = null)

/** The mic is off: a moderator muted you, or you muted yourself. Deafening does not mute it. */
fun micOff(model: VoiceCallModel): Boolean = model.muted || model.serverMuted

/** The call screen's line when Telecom would not resume a held call. */
const val RESUME_REFUSED_TEXT = "Couldn't resume. End the other call first."

/** The error line the call shows. */
fun callErrorLine(model: VoiceCallModel): String? =
    model.error

/**
 * The line under the room's name: a mic that is still live while deafened gets the desktop bar's
 * warning, and "Joining…" wins while the call is still connecting.
 */
fun voiceStatusLine(model: VoiceCallModel): String = when {
    model.onHold -> "On hold"
    model.status == CallStatus.Connecting -> callStatusLine(model.status, model.reconnectAttempt)
    model.deafened && !model.muted && !model.serverMuted -> "Deafened · your mic is on"
    else -> callBarStatus(model)
}

/**
 * The call bar's line (and, past its warnings, the call screen's): who is live while the call is
 * fine, so a share that starts is noticed from anywhere; else how the call is.
 */
fun callBarStatus(model: VoiceCallModel): String =
    liveLine(model.participants).takeIf { model.status == CallStatus.Connected }
        ?: callStatusLine(model.status, model.reconnectAttempt)

/** The line under the call's name: how the call is, as the web and desktop bars say it. */
fun callStatusLine(status: CallStatus, reconnectAttempt: Int?): String = when (status) {
    CallStatus.Disconnected -> "Disconnected"
    CallStatus.Connecting -> "Connecting…"
    CallStatus.Connected -> "Connected"
    CallStatus.Reconnecting -> "Reconnecting voice (${(reconnectAttempt ?: 1).coerceAtLeast(1)})…"
}

/** Connecting or reconnecting: the call is working on it. */
fun CallStatus.busy(): Boolean = this == CallStatus.Connecting || this == CallStatus.Reconnecting

/** Who is talking now, in the room's order. */
fun speakingNames(people: List<VoiceParticipant>): List<String> =
    people.filter { it.speaking }.map { if (it.self) "You" else it.name }

/** "3 here" in the call's header; the empty room says so. */
fun hereLine(count: Int): String = if (count == 0) "Nobody's here yet" else "$count here"

const val MIC_SETTINGS_TITLE = "Microphone access is off"
const val MIC_SETTINGS_TEXT = "To speak in calls, allow the microphone for Semaphore in Settings."
const val CAMERA_SETTINGS_TITLE = "Camera access is off"
const val CAMERA_SETTINGS_TEXT = "To turn your camera on in calls, allow the camera for Semaphore in Settings."

/**
 * Your own connection, as the call's header shows it: reconnecting while the call is, else what
 * core says of your participant (unknown until it has measured).
 */
fun VoiceCallModel.selfQuality(): CallQuality =
    if (status == CallStatus.Reconnecting) {
        CallQuality.Reconnecting
    } else {
        participants.firstOrNull { it.self }?.quality ?: CallQuality.Unknown
    }
