// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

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

    /** How many connects to refuse before one succeeds. */
    var failConnects = 0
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

    private class FakeParticipant(val identity: String, var name: String) {
        var muted = false
        var quality = ConnectionQuality.UNKNOWN
        val tracks = mutableListOf<FakeTrack>()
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

    fun setSpeaking(identities: Set<String>) {
        speaking.clear()
        speaking += identities
        emit(RoomGateway.Event.ActiveSpeakersChanged(speaking.toSet()))
    }

    fun emit(event: RoomGateway.Event) {
        channel.trySend(event)
    }

    override suspend fun connect(url: String, token: String) {
        connects += url to token
        if (failConnects > 0) {
            failConnects--
            throw IllegalStateException("the room refused")
        }
    }

    override fun disconnect() {
        disconnects++
    }

    override suspend fun setMicrophoneEnabled(on: Boolean) {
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
            )
        },
    )
}

/** [MediaEngineCore] that keeps the reports and hands out a new token per rejoin attempt. */
class FakeCore : MediaEngineCore {
    val reports = mutableListOf<Pair<ULong, MediaReport>>()
    val tokens = mutableListOf<String>()

    override fun ingestMediaReport(call: ULong, report: MediaReport) {
        reports += call to report
    }

    override suspend fun voiceToken(): String {
        val token = "token-${tokens.size + 1}"
        tokens += token
        return token
    }
}
