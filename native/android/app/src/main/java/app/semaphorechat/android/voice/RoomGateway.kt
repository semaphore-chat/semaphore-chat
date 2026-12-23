// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import app.semaphorechat.android.kit.voice.VideoSurface
import kotlinx.coroutines.flow.Flow
import uniffi.semaphore.ConnectionQuality

/** Which camera the local track captures from. */
enum class CameraFacing {
    Front,
    Back,
    ;

    fun other(): CameraFacing = if (this == Front) Back else Front
}

/**
 * The engine's controls the app's screens use beside core's commands: the push-to-talk hold and
 * the camera flip. The engine is the app's, not core's: core has no push to talk (it runs the
 * gate on the phone), and a flip is a capturer choice the engine keeps for the call.
 */
interface VoiceEngineControls {
    /** The push-to-talk button went down (true) or came up, was cancelled, or left the screen (false). */
    fun setPushToTalkHeld(held: Boolean) {}

    /** Switches to the other camera; the choice lasts for the call. */
    fun switchCamera() {}

    /** The mic could not be published, so it shows off; false again at the next mute or unmute. */
    val micUnpublished: StateFlow<Boolean> get() = NEVER

    companion object {
        private val NEVER: StateFlow<Boolean> = MutableStateFlow(false)
        val None = object : VoiceEngineControls {}
    }
}

/**
 * The LiveKit room, behind an interface of our own.
 *
 * [LiveKitMediaEngine] has the rules core needs: the mute and deafen that outlive a connection, the
 * volumes per participant, the rejoin. They are worth testing without the SDK, so the engine talks
 * to this and the JVM test hands it a fake; [LiveKitRoomGateway] is the one over `io.livekit`.
 */
interface RoomGateway {
    /** What happened in the room, as the engine needs it. */
    sealed interface Event {
        object Connected : Event
        object Reconnecting : Event
        object Reconnected : Event
        /**
         * The room is gone. [rejoinable] is false when it was us who left ([reason]
         * `CLIENT_INITIATED`), when the join never took (`JOIN_FAILURE`), or when the server ended
         * the call (`DUPLICATE_IDENTITY`, `PARTICIPANT_REMOVED`, `ROOM_DELETED`, `ROOM_CLOSED`).
         * [serverEnded] marks the last group: the reasons the engine must not rejoin and must
         * report as the end of the call.
         */
        data class Disconnected(
            val reason: String?,
            val rejoinable: Boolean,
            val serverEnded: Boolean,
        ) : Event
        data class ParticipantJoined(val identity: String) : Event
        data class ParticipantLeft(val identity: String) : Event
        data class TrackSubscribed(val identity: String, val track: AudioTrack) : Event
        data class TrackUnsubscribed(val identity: String, val sid: String) : Event
        /** A remote video track was published (or its subscription arrived): a tile may want it. */
        data class VideoPublished(val identity: String, val sid: String) : Event
        /** An audio track was published, ours included: a mic, the soundboard or a share's audio. */
        data class AudioPublished(val identity: String, val sid: String) : Event
        data class VideoUnpublished(val identity: String, val sid: String) : Event
        data class ActiveSpeakersChanged(val identities: Set<String>) : Event
        data class ConnectionQualityChanged(val identity: String, val quality: ConnectionQuality) : Event
        /** A track was muted or unmuted: a mic, or a camera or screen share turned off or on. */
        data class MutedChanged(val identity: String, val muted: Boolean) : Event
        /** Our own permissions changed; other people's are not reported. */
        data class LocalPermissionsChanged(val permissions: Permissions) : Event
        /** The phone's network turned metered (mobile data, a hotspot) or unmetered. */
        data class MeteredChanged(val metered: Boolean) : Event
    }

    /**
     * One remote audio track. Mic audio and the audio that travels with a screen share are kept
     * apart, since the user sets a different volume on each.
     */
    interface AudioTrack {
        /** True for the audio of the publisher's screen share, false for their mic. */
        val screenShareAudio: Boolean

        /** True for a `soundboard` track: the soundboard's volume applies to it too. */
        val soundboard: Boolean get() = false

        /** Whether it plays here. Deafening turns every remote track off. */
        fun setEnabled(on: Boolean)

        /** 0 to 2: a percentage over 100 boosts, as [LiveKitMediaEngine.setParticipantVolume] says. */
        fun setVolume(volume: Double)
    }

    /**
     * How remote audio plays: the deafen, the output volume and each person's volumes. The gateway
     * puts it on a track the moment the track is subscribed, so a newly watched share does not
     * play at full volume (or while deafened) until the engine gets to it.
     */
    data class Playback(
        val enabled: Boolean = true,
        val micVolumes: Map<String, Double> = emptyMap(),
        val shareVolumes: Map<String, Double> = emptyMap(),
        val defaultVolume: Double = 1.0,
        /** Our own soundboard sound as we hear it: output times soundboard volume, 0 to 2. */
        val soundboardVolume: Double = 1.0,
        /** Other people's `soundboard` tracks: the soundboard volume, 0 to 1. */
        val soundboardTracks: Double = 1.0,
        /** "Mute soundboard", by identity. */
        val soundboardMuted: Set<String> = emptySet(),
    ) {
        fun volume(identity: String, screenShareAudio: Boolean, soundboard: Boolean = false): Double {
            val own = (if (screenShareAudio) shareVolumes else micVolumes)[identity] ?: defaultVolume
            return when {
                !soundboard -> own
                identity in soundboardMuted -> 0.0
                else -> own * soundboardTracks
            }
        }
    }

    /**
     * What the room lets us publish. A server mute keeps [canPublish] for a member who may still
     * share video, and takes only the microphone out of the allowed sources: [canPublishMicrophone]
     * says whether the mic (and with it the soundboard, mixed into it) may go out. In the same way
     * [canPublishCamera] and [canPublishScreen] can go while the mic stays.
     */
    data class Permissions(
        val canPublish: Boolean,
        val canPublishMicrophone: Boolean = canPublish,
        val canPublishCamera: Boolean = canPublish,
        val canPublishScreen: Boolean = canPublish,
    ) {
        companion object {
            /**
             * From LiveKit's grant, its sources by name (`Track.Source.name`): no listed sources
             * means every source.
             */
            fun of(canPublish: Boolean, sources: Collection<String>?): Permissions {
                fun may(source: String) = canPublish && (sources.isNullOrEmpty() || source in sources)
                return Permissions(
                    canPublish = canPublish,
                    canPublishMicrophone = may("MICROPHONE"),
                    canPublishCamera = may("CAMERA"),
                    canPublishScreen = may("SCREEN_SHARE"),
                )
            }
        }
    }

    /**
     * One remote publication, audio or video, subscribed or not. The room connects with
     * auto-subscribe off, and the engine subscribes what [subscriptions] says.
     */
    interface RemotePublication {
        val sid: String
        val source: TrackSource

        /** The publication's name: the soundboard is told apart by it. */
        val name: String

        /** A video track (a mic or soundboard label on a video track does not make it audio). */
        val video: Boolean

        /** Whether we have asked for it (the SDK's `isDesired`). */
        val desired: Boolean

        /** Subscribes or unsubscribes it. Every call sends the server an update: call it on a change. */
        fun setSubscribed(on: Boolean)
    }

    /**
     * One published video track, camera or screen. It exists before it is subscribed: a tile on
     * screen makes the engine subscribe it (through [RemotePublication]), and the tile draws it
     * through [surface] once it is.
     */
    interface VideoPublication {
        val sid: String

        /** True for a camera, false for a screen share. */
        val camera: Boolean
        val width: Int
        val height: Int

        /** Whether its frames are subscribed and could be drawn. */
        val subscribed: Boolean

        /**
         * Whether the publisher muted it. Turning a camera off mutes its publication rather than
         * unpublishing it, and the last frame stays on the renderer: a muted track must not be drawn.
         */
        val muted: Boolean

        /** A surface for a tile to draw, or null until the track is subscribed. */
        fun surface(): VideoSurface?
    }

    /** One remote participant, as the room shows them now. */
    data class Participant(
        val identity: String,
        val name: String,
        val speaking: Boolean,
        val muted: Boolean,
        val quality: ConnectionQuality,
        val audioTracks: List<AudioTrack>,
        val videoTracks: List<VideoPublication> = emptyList(),
        /** Every publication of theirs, subscribed or not, for the subscription policy. */
        val publications: List<RemotePublication> = emptyList(),
    )

    /** The call as the room sees it: who is in it, what we may send, who is talking. */
    data class Snapshot(
        val localIdentity: String,
        val localName: String,
        val localSpeaking: Boolean,
        val localQuality: ConnectionQuality,
        val permissions: Permissions,
        val participants: List<Participant>,
        /**
         * The room is up and not reconnecting. Otherwise [localCamera] and [localScreen] say
         * nothing: a reconnect takes our publications down and puts them back later.
         */
        val connected: Boolean,
        /** Our own published camera, if it is on. */
        val localCamera: VideoPublication? = null,
        /** Our own published screen share, while one runs. */
        val localScreen: VideoPublication? = null,
    )

    /** Every change to the room. The engine listens for the life of the engine. */
    val events: Flow<Event>

    /** Joins the room. Returns once connected; throws when it couldn't. */
    suspend fun connect(url: String, token: String)

    /** Leaves the room. */
    fun disconnect()

    /**
     * Whether the connection can carry a request now. False during a quick reconnect too, which
     * the room's state and events say nothing about.
     */
    fun connectionUp(): Boolean = true

    /** Publishes or stops the mic. */
    suspend fun setMicrophoneEnabled(on: Boolean)

    /**
     * Whether what the mic captures may go out. Closed, only silence does, from the next frame on:
     * this is our own audio path, apart from [setMicrophoneEnabled]. From any thread.
     */
    fun setMicOpen(open: Boolean)

    /** The push-to-talk button's gate, on the audio thread's side of the processor. */
    fun setPushToTalk(held: Boolean)

    /**
     * Publishes or stops the camera. Throws when it could not be turned on. An on that a later off
     * overtook returns, with the camera off.
     */
    suspend fun setCameraEnabled(on: Boolean)

    /**
     * Captures from [facing] from now on (and after a camera off/on, if its track was replaced).
     * Returns false when there is no camera track to switch, or the switch failed.
     */
    suspend fun switchCamera(facing: CameraFacing): Boolean

    /**
     * Settings > Voice & video, for this call and the next: the mic's processing (live, on the
     * track there is), its volume and gate (live), its encoding (the next publish), and the
     * camera's size (the next time it turns on). The output volume is the engine's.
     *
     * Returns true when the mic's processing could not change live and its track was unpublished
     * for it: the engine publishes it again through its own mute rules.
     */
    suspend fun applySettings(settings: MediaSettings): Boolean

    /**
     * Why the camera cannot be used on this device, or null: no CAMERA permission, or no camera
     * at all. The engine turns this into `MediaError.Unavailable`.
     */
    fun cameraUnavailable(): String?

    /**
     * Why a screen share cannot start now, or null: no consent from the system's dialog is
     * waiting. The engine turns this into `MediaError.Unavailable`.
     */
    fun screenShareUnavailable(): String?

    /**
     * Takes the waiting consent and publishes the screen, video only, at [capture]'s size and
     * rate. Returns once it is published; throws when it could not be. [onStop] runs once when
     * this share ends for any reason after it was asked for: our own [stopScreenShare], the system
     * stopping the projection, the room going away, or a start that failed.
     */
    suspend fun startScreenShare(capture: ShareCapture, onStop: () -> Unit)

    /** Unpublishes the screen share (a share is unpublished, never muted). */
    suspend fun stopScreenShare()

    /** The room as it is now. */
    fun snapshot(): Snapshot

    /**
     * The mic's level (0..100) and gate state now, or null when no audio is being captured; the
     * engine's own speaking ring under push to talk follows its local level.
     */
    fun micState(): MicState? = null

    /** Both peer connections' WebRTC stats now, for the call details sheet. */
    data class Stats(val publisher: List<RtcStat>, val subscriber: List<RtcStat>)

    /** The room's stats now, or null outside a room. */
    suspend fun stats(): Stats?

    /** How a remote audio track plays from the moment it is subscribed (see [Playback]). */
    fun setPlayback(playback: Playback)

    /**
     * Plays [clip] into the call, mixed into the mic after its gate, and into what we hear,
     * replacing any sound playing ([SoundboardMixer]). [onEnd] runs once, on an audio thread, when
     * it has played out; a stop or a newer sound means it never does.
     */
    fun playSoundboard(clip: SoundboardClip, onEnd: () -> Unit)

    /** Stops the soundboard sound, if one plays. True if one was playing. */
    fun stopSoundboard(): Boolean

    /** The sounds the server's events play on this phone alone (#1309). */
    val eventSounds: EventSounds
}
