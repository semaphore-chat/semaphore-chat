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
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.VoiceCallModel
import uniffi.semaphore.LocalShare
import uniffi.semaphore.VoiceRoom
import uniffi.semaphore.VoiceStatus
import uniffi.semaphore.ConnectionQuality
import app.semaphorechat.android.kit.voice.CallQuality
import uniffi.semaphore.VoiceView
import uniffi.semaphore.WatchKind
import uniffi.semaphore.WatchedStream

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

/**
 * Core's call as the in-call screen draws it (the adapter PR 4a's models were waiting for). Null
 * when no call is up: a disconnected view, or one with no room yet. Self comes first, as the
 * grid and the "speaking" line expect.
 */
fun voiceCallModel(
    view: VoiceView,
    roomName: String,
    output: AudioOutputKind? = null,
    micAllowed: Boolean = true,
    cameraAllowed: Boolean = true,
    videoSurface: (trackSid: String) -> VideoSurface? = { null },
    /** A DM call's other person (or group), for "Calling …" while nobody else is in it. */
    waitingFor: String? = null,
    /** Telecom holds this DM call on hold. */
    onHold: Boolean = false,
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
        micAllowed = micAllowed,
        cameraOn = view.local.camera == LocalShare.On,
        cameraAllowed = cameraAllowed,
        waitingFor = waitingFor.takeIf { view.room is VoiceRoom.Dm },
        onHold = onHold && view.room is VoiceRoom.Dm,
        hasSoundboard = view.room is VoiceRoom.Channel,
    )
}
