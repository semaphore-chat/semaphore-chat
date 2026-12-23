// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.voice.CallQuality
import app.semaphorechat.android.kit.voice.AudioOutputKind
import app.semaphorechat.android.kit.voice.PUSH_TO_TALK_BUTTON
import app.semaphorechat.android.kit.voice.VoiceParticipant

/**
 * What the voice screens draw, as plain Kotlin. The app's CoreStore builds these from core's
 * `VoiceView` and `VoicePreJoinView` (PR 4b); the stories build them by hand. The words are
 * the native app's own (`semaphore-ui` voice bar, pre-join and notice).
 */

/** `VoiceStatus`. */
enum class CallStatus { Disconnected, Connecting, Connected, Reconnecting }

/** `VoiceJoinMode`: which join controls the channel offers. */
enum class JoinMode { None, ListenOnly, Full }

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
    /**
     * The device lets the call use the microphone. False for a call joined listening only
     * because the permission was refused: the mic button then asks for it.
     */
    val micAllowed: Boolean = true,
    /** Our camera is published (`VoiceView.local.camera`). */
    val cameraOn: Boolean = false,
    /** The device gives the app the CAMERA permission: the camera button can turn it on. */
    val cameraAllowed: Boolean = true,
    /** Settings > Voice & video's input mode is push to talk: the mic sends only while held. */
    val pushToTalk: Boolean = false,
    /** The push-to-talk button is down now. */
    val pushToTalkHeld: Boolean = false,
    /** Telecom holds this DM call on hold: the screen says so and offers Resume where Mute is (deafen resumes too). */
    val onHold: Boolean = false,
    /** Our screen is shared (`VoiceView.local.screen` is `On`). */
    val sharing: Boolean = false,
    /** A share is starting: the button waits. */
    val shareStarting: Boolean = false,
    /** The room lets us publish a share. */
    val mayShare: Boolean = true,
    /** Why the last share failed, in words fit to show (`LocalShare.Failed`). */
    val shareError: String? = null,
    /** A DM call's other person or group: "Calling …" shows while nobody else is in it. */
    val waitingFor: String? = null,
    /** What we may do to others here (core's `voice_moderation_caps`); nothing in a DM call. */
    val moderation: CallModeration = CallModeration(),
    /** A channel room has a soundboard; a DM call does not. */
    val hasSoundboard: Boolean = true,
    /** Someone's options sheet, while it is open ([ParticipantSheet]). */
    val sheet: ParticipantSheetState? = null,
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

/** `VoiceView.ended`: the call that is over, and whether it was lost while reconnecting. */
data class CallEndedModel(val roomName: String, val whileReconnecting: Boolean)

/** `VoicePreJoinView` plus what the device says about the microphone. */
data class PrejoinModel(
    val roomName: String,
    /** Who is in the call now; `null` until the presence read has come back. */
    val people: List<PersonItem>?,
    val mode: JoinMode,
    /** The user refused the microphone permission: the join can only listen. */
    val micDenied: Boolean = false,
    /** When the community timeout ends, already formatted ("6:12 PM"); `null` without one. */
    val timedOutUntil: String? = null,
    /** The room of the call you are in now, when it is another one. */
    val elsewhere: String? = null,
    /** The join from this sheet that is running, as its muted flag; `null` when none is. */
    val joiningMuted: Boolean? = null,
)

/** The mic is off: a moderator muted you, or you muted yourself. Deafening does not mute it. */
fun micOff(model: VoiceCallModel): Boolean = model.muted || model.serverMuted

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

/** The share button's accessible name. */
fun shareButtonLabel(model: VoiceCallModel): String = if (model.sharing) "Stop sharing your screen" else "Share your screen"

/** The share button's state, as TalkBack reads it. */
fun shareButtonState(model: VoiceCallModel): String = if (model.sharing) "On" else "Off"

/** The share button works once connected, while the room lets us publish (or to stop a share). */
fun shareButtonEnabled(model: VoiceCallModel): Boolean =
    model.status != CallStatus.Connecting && !model.shareStarting && (model.sharing || model.mayShare)

/** The call screen's line when Telecom would not resume a held call. */
const val RESUME_REFUSED_TEXT = "Couldn't resume. End the other call first."

/** The error line the call shows: the call's own first, then a share that failed. */
fun callErrorLine(model: VoiceCallModel): String? =
    model.error ?: model.shareError?.let { "Couldn't share your screen: $it" }

/** The camera button's state, as TalkBack reads it. */
fun cameraButtonState(model: VoiceCallModel): String = if (model.cameraOn) "On" else "Off"

/**
 * The line under the room's name: a mic that is still live while deafened gets the desktop bar's
 * warning, and "Joining…" wins while the call is still connecting.
 */
fun voiceStatusLine(model: VoiceCallModel): String = when {
    model.onHold -> "On hold"
    model.status == CallStatus.Connecting -> callStatusLine(model.status, model.reconnectAttempt)
    model.deafened && !model.muted && !model.serverMuted -> "Deafened · your mic is on"
    else -> callStatusLine(model.status, model.reconnectAttempt)
}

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

/** The count under the pre-join's name (the desktop's `count_label`); `null` while loading. */
fun prejoinCountLine(people: List<PersonItem>?): String? = when (people?.size) {
    null -> null
    0 -> "Nobody's here yet"
    1 -> "1 person here"
    else -> "${people.size} people here"
}

/** One button on the pre-join sheet. [muted] is how the join starts. */
data class JoinAction(val label: String, val muted: Boolean, val primary: Boolean)

/**
 * The join buttons: "Join voice" and "Join muted" when you may speak, "Join to listen" when the
 * mic is off for you (a text-only role, a timeout, or the permission refused), none without
 * permission to connect.
 */
fun joinActions(mode: JoinMode, micDenied: Boolean): List<JoinAction> = when {
    mode == JoinMode.None -> emptyList()
    mode == JoinMode.ListenOnly || micDenied -> listOf(JoinAction("Join to listen", muted = true, primary = true))
    else -> listOf(
        JoinAction("Join voice", muted = false, primary = true),
        JoinAction("Join muted", muted = true, primary = false),
    )
}

const val NO_JOIN_PERMISSION = "You don't have permission to join this voice channel."

/** What sits under the join buttons: why the join only listens. */
fun prejoinNote(model: PrejoinModel): String? = when {
    model.mode == JoinMode.None -> null
    model.mode == JoinMode.ListenOnly -> model.timedOutUntil
        ?.let { "You can listen, but you can't speak until $it" }
        ?: "You can listen but not speak here"
    else -> null
}

/** The pre-join shows the way to Settings: the mic is off for good and the room would let us speak. */
fun showMicSettingsAlert(model: PrejoinModel): Boolean = model.micDenied && model.mode == JoinMode.Full

const val MIC_OFF_ALERT = "Microphone access is off, so you'll join to listen."
const val MIC_SETTINGS_TITLE = "Microphone access is off"
const val MIC_SETTINGS_TEXT = "To speak in calls, allow the microphone for Semaphore in Settings."
const val CAMERA_SETTINGS_TITLE = "Camera access is off"
const val CAMERA_SETTINGS_TEXT = "To turn your camera on in calls, allow the camera for Semaphore in Settings."

/** "You're in “X”. Joining moves you here." */
fun elsewhereNote(room: String): String = "You're in “$room”. Joining moves you here."

/** The title and text of the call-ended notice (the desktop's `ended_notice`). */
fun callEndedTitle(model: CallEndedModel): String =
    if (model.whileReconnecting) "Lost connection to voice and could not reconnect" else "The call ended"

fun callEndedMessage(model: CallEndedModel): String =
    if (model.whileReconnecting) "Check your connection, then try again." else "You're no longer in the voice call."

/** Only a call lost while reconnecting offers Retry. */
fun CallEndedModel.retry(): Boolean = whileReconnecting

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
