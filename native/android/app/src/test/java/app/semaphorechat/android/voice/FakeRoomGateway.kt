// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import app.semaphorechat.android.kit.voice.VideoSurface
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.receiveAsFlow
import uniffi.semaphore.ConnectionQuality
import uniffi.semaphore.MediaReport

/** [RoomGateway] with no SDK: what the room did, and every audio track it handed over. */
class FakeRoomGateway : RoomGateway {
    private val channel = Channel<RoomGateway.Event>(Channel.UNLIMITED)
    override val events: Flow<RoomGateway.Event> = channel.receiveAsFlow()

    /** Every connect's url and token, in order. */
    val connects = mutableListOf<Pair<String, String>>()
    var disconnects = 0
        private set
    /** Every [setMicrophoneEnabled] call, in order. */
    val mic = mutableListOf<Boolean>()
    /** Every [setCameraEnabled] call, in order. */
    val cameras = mutableListOf<Boolean>()

    /** Why the camera cannot be used, as [cameraUnavailable] answers; null when it can. */
    var cameraUnavailable: String? = null

    /** Our published camera, while [setCameraEnabled] has it on. */
    var localCamera: FakeVideo? = null
        private set

    /** How many connects to refuse before one succeeds. */
    var failConnects = 0
    /** How many [setMicrophoneEnabled] calls to refuse. */
    var failMic = 0
    /** Runs inside [connect] once it is recorded, for a test that cancels a connect mid-flight. */
    var duringConnect: (suspend () -> Unit)? = null
    var canPublish = true
    var localIdentity = "me"
    var localName = "Me"

    private val speaking = mutableSetOf<String>()
    private val participants = LinkedHashMap<String, FakeParticipant>()

    class FakeTrack(override val screenShareAudio: Boolean) : RoomGateway.AudioTrack {
        var enabled = true
            private set
        var volume = 1.0
            private set

        override fun setEnabled(on: Boolean) {
            enabled = on
        }

        override fun setVolume(volume: Double) {
            this.volume = volume
        }
    }

    /** A video publication: whether a tile wants it, whether it is subscribed and enabled. */
    class FakeVideo(
        override val sid: String,
        override val camera: Boolean = true,
        override val width: Int = 640,
        override val height: Int = 360,
    ) : RoomGateway.VideoPublication {
        var wanted = false
            private set
        var enabled = true
            private set
        var hasSurface = false
            private set

        override val subscribed: Boolean get() = wanted

        override fun setWanted(on: Boolean) {
            wanted = on
            if (on) hasSurface = true
        }

        override fun setEnabled(on: Boolean) {
            enabled = on
        }

        override fun surface(): VideoSurface? = null
    }

    private class FakeParticipant(val identity: String, var name: String) {
        var muted = false
        var quality = ConnectionQuality.UNKNOWN
        val tracks = mutableListOf<FakeTrack>()
        val video = mutableListOf<FakeVideo>()
    }

    /** Puts someone in the room, as presence would. Emits nothing: tests choose their events. */
    fun addParticipant(identity: String, name: String = identity, muted: Boolean = false) {
        participants.getOrPut(identity) { FakeParticipant(identity, name) }.apply {
            this.name = name
            this.muted = muted
        }
    }

    /** Publishes a track from [identity] and tells the engine about it. */
    fun subscribe(identity: String, screenShareAudio: Boolean = false): FakeTrack {
        val participant = participants.getOrPut(identity) { FakeParticipant(identity, identity) }
        val track = FakeTrack(screenShareAudio)
        participant.tracks += track
        emit(RoomGateway.Event.TrackSubscribed(identity, track))
        return track
    }

    /** Publishes a video track from [identity] and tells the engine about it. */
    fun publishVideo(
        identity: String,
        sid: String = "video-$identity",
        camera: Boolean = true,
        width: Int = 640,
        height: Int = 360,
    ): FakeVideo {
        val participant = participants.getOrPut(identity) { FakeParticipant(identity, identity) }
        val video = FakeVideo(sid, camera, width, height)
        participant.video += video
        emit(RoomGateway.Event.VideoPublished(identity, sid))
        return video
    }

    fun setSpeaking(identities: Set<String>) {
        speaking.clear()
        speaking += identities
        emit(RoomGateway.Event.ActiveSpeakersChanged(speaking.toSet()))
    }

    fun emit(event: RoomGateway.Event) {
        channel.trySend(event)
    }

    /**
     * The room dropped, as the SDK reports a network loss: the gateway forgets the room before it
     * tells anyone, exactly as [LiveKitRoomGateway] does.
     */
    fun drop(
        reason: String = "network gone",
        rejoinable: Boolean = true,
        serverEnded: Boolean = false,
    ) {
        forgetRoom()
        emit(RoomGateway.Event.Disconnected(reason, rejoinable, serverEnded))
    }

    /** What the room said about who is in it does not outlive the room. */
    private fun forgetRoom() {
        speaking.clear()
    }

    override suspend fun connect(url: String, token: String) {
        connects += url to token
        duringConnect?.invoke()
        if (failConnects > 0) {
            failConnects--
            forgetRoom()
            // The SDK reports a failed join before connect throws (Room.kt, v2.31.0).
            emit(
                RoomGateway.Event.Disconnected(
                    "JOIN_FAILURE",
                    rejoinable = false,
                    serverEnded = false,
                ),
            )
            throw IllegalStateException("the room refused")
        }
    }

    override fun disconnect() {
        disconnects++
        forgetRoom()
        emit(
            RoomGateway.Event.Disconnected(
                "CLIENT_INITIATED",
                rejoinable = false,
                serverEnded = false,
            ),
        )
    }

    override suspend fun setCameraEnabled(on: Boolean) {
        cameras += on
        localCamera = if (on) FakeVideo("local-camera") else null
    }

    override fun cameraUnavailable(): String? = cameraUnavailable

    override suspend fun setMicrophoneEnabled(on: Boolean) {
        if (failMic > 0) {
            failMic--
            throw IllegalStateException("the mic refused")
        }
        mic += on
    }

    override fun snapshot() = RoomGateway.Snapshot(
        localIdentity = localIdentity,
        localName = localName,
        localSpeaking = localIdentity in speaking,
        localQuality = ConnectionQuality.GOOD,
        permissions = RoomGateway.Permissions(canPublish),
        participants = participants.values.map { participant ->
            RoomGateway.Participant(
                identity = participant.identity,
                name = participant.name,
                speaking = participant.identity in speaking,
                muted = participant.muted,
                quality = participant.quality,
                audioTracks = participant.tracks.toList(),
                videoTracks = participant.video.toList(),
            )
        },
        localCamera = localCamera,
    )
}

/** [MediaEngineCore] that keeps the reports and hands out a new token per rejoin attempt. */
class FakeCore : MediaEngineCore {
    val reports = mutableListOf<Pair<ULong, MediaReport>>()
    val tokens = mutableListOf<String>()

    /** How many [voiceToken] calls to refuse, as core does when the backend is unreachable. */
    var failTokens = 0

    override fun ingestMediaReport(call: ULong, report: MediaReport) {
        reports += call to report
    }

    override suspend fun voiceToken(): String {
        val token = "token-${tokens.size + 1}"
        tokens += token
        if (failTokens > 0) {
            failTokens--
            throw IllegalStateException("no token")
        }
        return token
    }
}
