// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.voice.AudioOutputKind
import app.semaphorechat.android.kit.voice.TileSound
import app.semaphorechat.android.kit.voice.VideoSurface
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.screens.CallControlsModel
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.ControlAction
import app.semaphorechat.android.screens.ControlModel
import app.semaphorechat.android.screens.ControlState
import app.semaphorechat.android.screens.VoiceCallModel
import uniffi.semaphore.CallControl
import uniffi.semaphore.CallHost
import uniffi.semaphore.ControlAction as CoreAction
import uniffi.semaphore.ControlState as CoreState
import uniffi.semaphore.LocalShare
import uniffi.semaphore.PushToTalk
import uniffi.semaphore.callControls
import uniffi.semaphore.VoiceRoom
import uniffi.semaphore.VoiceStatus
import uniffi.semaphore.ConnectionQuality
import app.semaphorechat.android.kit.voice.CallQuality
import uniffi.semaphore.VoiceView
import uniffi.semaphore.WatchKind
import uniffi.semaphore.WatchedStream
import uniffi.semaphore.replayNoticeLine
import app.semaphorechat.android.screens.ReplayNoticeItem

/** Core's connection quality, as the tiles and the header draw it. */
fun callQuality(quality: ConnectionQuality): CallQuality = when (quality) {
    ConnectionQuality.EXCELLENT -> CallQuality.Excellent
    ConnectionQuality.GOOD -> CallQuality.Good
    ConnectionQuality.POOR -> CallQuality.Poor
    ConnectionQuality.LOST -> CallQuality.Lost
    ConnectionQuality.UNKNOWN -> CallQuality.Unknown
}

fun callStatus(status: VoiceStatus): CallStatus = when (status) {
    VoiceStatus.DISCONNECTED -> CallStatus.Disconnected
    VoiceStatus.CONNECTING -> CallStatus.Connecting
    VoiceStatus.CONNECTED -> CallStatus.Connected
    VoiceStatus.RECONNECTING -> CallStatus.Reconnecting
}

internal fun personName(displayName: String?, username: String): String =
    displayName?.takeIf { it.isNotBlank() } ?: username

/** [CallHost] for Android, which has a button to hold and no key. */
fun callHost(
    micAllowed: Boolean = true,
    cameraAllowed: Boolean = true,
    micFailed: Boolean = false,
    /** Set in push to talk: whether the button is down. */
    talkHeld: Boolean? = null,
    timedOutUntil: String? = null,
    onHold: Boolean = false,
    onlyLeave: Boolean = false,
): CallHost = CallHost(
    pushToTalk = talkHeld?.let { PushToTalk(key = null, held = it) },
    micAllowed = micAllowed,
    cameraAllowed = cameraAllowed,
    micFailed = micFailed,
    timedOutUntil = timedOutUntil,
    onHold = onHold,
    onlyLeave = onlyLeave,
)

/** Core's buttons for [view] as the screens draw them; null without a call. */
fun callControlsModel(view: VoiceView, host: CallHost): CallControlsModel? {
    val controls = callControls(view, host) ?: return null
    fun model(control: CallControl) = ControlModel(
        state = when (control.state) {
            CoreState.OFF -> ControlState.Off
            CoreState.ON -> ControlState.On
            CoreState.BUSY -> ControlState.Busy
            CoreState.FAILED -> ControlState.Failed
            CoreState.BLOCKED -> ControlState.Blocked
        },
        action = when (control.action) {
            CoreAction.NONE -> ControlAction.None
            CoreAction.TURN_ON -> ControlAction.TurnOn
            CoreAction.TURN_OFF -> ControlAction.TurnOff
            CoreAction.HOLD -> ControlAction.Hold
            CoreAction.ASK_PERMISSION -> ControlAction.AskPermission
            CoreAction.RESUME -> ControlAction.Resume
        },
        label = control.label,
        reason = control.reasonText,
    )
    return CallControlsModel(model(controls.mic), model(controls.deafen), model(controls.camera), controls.failure)
}

/**
 * Core's call as the in-call screen draws it (the adapter PR 4a's models were waiting for). Null
 * when no call is up: a disconnected view, or one with no room yet. Self comes first, as the
 * grid and the "speaking" line expect.
 */
fun voiceCallModel(
    view: VoiceView,
    roomName: String,
    output: AudioOutputKind? = null,
    /** What only the app knows about the buttons ([callHost]). */
    host: CallHost = callHost(),
    videoSurface: (trackSid: String) -> VideoSurface? = { null },
    /** A DM call's other person (or group), for "Calling …" while nobody else is in it. */
    waitingFor: String? = null,
    /** The streams we watch: someone else's camera or share is drawn (and downloaded) only then. */
    watched: Set<WatchedStream> = emptySet(),
    /** Whose soundboard sounds are muted here, by user id. */
    soundboardMuted: Set<String> = emptySet(),
): VoiceCallModel? {
    if (view.status == VoiceStatus.DISCONNECTED || view.room == null) return null
    val participants = view.participants
        .map { participant ->
            val cameraWatched = WatchedStream(participant.identity, WatchKind.CAMERA) in watched
            val screenWatched = WatchedStream(participant.identity, WatchKind.SCREEN) in watched
            VoiceParticipant(
                id = participant.user.id,
                // Someone only the media engine knows may come with no name: their identity, then.
                name = personName(participant.user.displayName, participant.user.username).ifBlank { participant.identity },
                self = participant.isSelf,
                speaking = participant.speaking,
                muted = participant.muted,
                deafened = participant.deafened,
                serverMuted = participant.serverMuted,
                replay = participant.replayLabel,
                mayModerate = participant.canModerate != false,
                cameraTrack = participant.camera?.trackSid,
                video = participant.camera
                    ?.takeIf { participant.isSelf || cameraWatched }
                    ?.let { videoSurface(it.trackSid) },
                // The phone does not share: a share under our own name (another device, or state left
                // over from an update) is not ours to show or control.
                screenTrack = participant.screenShare?.takeIf { !participant.isSelf }?.trackSid,
                screenVideo = participant.screenShare
                    ?.takeIf { !participant.isSelf && screenWatched }
                    ?.let { videoSurface(it.trackSid) },
                cameraWatched = cameraWatched,
                screenWatched = screenWatched,
                picture = participant.user.avatarFileId,
                volumePercent = participant.volumePercent.toInt(),
                streamVolumePercent = participant.screenShareVolumePercent.toInt(),
                shareAudio = !participant.isSelf && participant.screenShare != null && participant.screenShareAudio,
                quality = callQuality(participant.quality),
                // The first, as desktop's tile: a newer play replaces a person's older one.
                sound = view.soundsPlaying.firstOrNull { it.userId == participant.user.id }
                    ?.let { TileSound(it.emoji, it.name) },
                soundboardMuted = participant.user.id in soundboardMuted,
            )
        }
        .sortedBy { if (it.self) 0 else 1 }
    return VoiceCallModel(
        roomName = roomName,
        status = callStatus(view.status),
        participants = participants,
        muted = view.muted,
        deafened = view.deafened,
        serverMuted = view.serverMuted,
        reconnectAttempt = view.reconnectAttempt?.toInt(),
        error = view.error,
        output = output,
        cameraOn = view.local.camera == LocalShare.On,
        controls = callControlsModel(view, host) ?: return null,
        waitingFor = waitingFor.takeIf { view.room is VoiceRoom.Dm },
        onHold = host.onHold && view.room is VoiceRoom.Dm,
        hasSoundboard = view.room is VoiceRoom.Channel,
        micAllowed = host.micAllowed,
        replayNotices = view.replayNotices.map { ReplayNoticeItem(it.userId, it.text) },
        replayLine = if (view.replayNotices.isEmpty()) "" else replayNoticeLine(view.replayNotices),
    )
}
