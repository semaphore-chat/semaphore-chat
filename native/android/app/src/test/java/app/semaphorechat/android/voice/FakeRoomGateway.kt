// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import app.semaphorechat.android.kit.voice.VideoSurface
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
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
    /** Every [switchCamera] call, in order. */
    val cameraSwitches = mutableListOf<CameraFacing>()
    /** Whether [switchCamera] succeeds, as the SDK does when a camera track exists to switch. */
    var switchCameraSucceeds = true
    /** What [micState] answers: the processor's level and gate, or null with no frames. */
    var micStateNow: MicState? = null
    /** The push-to-talk gate's state, as the engine pushed it down. */
    var pushToTalkHeld = false
        private set

    /** Whether what the mic captures may go out, as the engine last said. */
    @Volatile var micOpen = true
        private set

    /** Every [setMicOpen] call, in order. */
    val micOpens = mutableListOf<Boolean>()

    /** False while the SDK reconnects quickly, which the room says nothing about. */
    var up = true

    override fun connectionUp() = up

    /** Every [applySettings] call, in order. */
    val settings = mutableListOf<MediaSettings>()

    /** [applySettings] and [setMicrophoneEnabled] calls in one order: "settings", "mic on", "mic off". */
    val calls = mutableListOf<String>()

    /** The next [applySettings] reports the mic unpublished for a republish, as the gateway's fallback. */
    var republishOnApply = false

    /** Why the camera cannot be used, as [cameraUnavailable] answers; null when it can. */
    var cameraUnavailable: String? = null

    /**
     * Our camera publication. Like the SDK, turning the camera off keeps it, muted, rather than
     * unpublishing it.
     */
    var localCamera: FakeVideo? = null
        private set

    /** What a reconnect took down and puts back, live, before the first camera call after it. */
    private var savedCamera: FakeVideo? = null

    /** The SDK's room state: up, and not reconnecting. */
    private var connected = false

    /** The SDK's republish of the camera after the next reconnect fails. */
    var failCameraRepublish = false

    /** Whether a consent from the system's dialog is waiting, as [screenShareUnavailable] reads it. */
    var shareConsent = true

    /** Every [startScreenShare]'s capture, in order. */
    val shareStarts = mutableListOf<ShareCapture>()
    var shareStops = 0
        private set

    /** The next [startScreenShare] throws, after calling its onStop as the SDK does. */
    var failShare = false

    /** When set, [startScreenShare] waits on it once recorded, as a slow SDK publish. */
    var shareStartGate: CompletableDeferred<Unit>? = null

    /**
     * The SDK's per-source lock, which a share's publish and unpublish share (`LocalParticipant`
     * v2.31.0): a stop waits for a start in flight, then unpublishes what it published.
     */
    private val shareLock = Mutex()

    /** Our share's publication while one runs, and the onStop the engine gave it. */
    var localScreen: FakeVideo? = null
        private set
    private var shareOnStop: (() -> Unit)? = null
    private var shareCount = 0

    /** How many connects to refuse before one succeeds. */
    var failConnects = 0
    /** How many [setMicrophoneEnabled] calls to refuse. */
    var failMic = 0
    /** How many [setCameraEnabled] calls to refuse. */
    var failCamera = 0
    /** Runs inside [connect] once it is recorded, for a test that cancels a connect mid-flight. */
    var duringConnect: (suspend () -> Unit)? = null
    var canPublish = true

    /**
     * While set, a mic or camera call waits on it, as the SDK holds them until a reconnect has
     * republished our tracks. Each source's calls go one at a time, as under the SDK's lock: a
     * call is recorded when its turn comes.
     */
    var micHold: CompletableDeferred<Unit>? = null
    var cameraHold: CompletableDeferred<Unit>? = null
    private val micLock = Mutex()
    private val cameraLock = Mutex()

    /** Null: follows [canPublish]. False: a server mute that keeps video (no MICROPHONE source). */
    var canPublishMicrophone: Boolean? = null

    /** Null: follow [canPublish]. False: only that source is taken out of the allowed ones. */
    var canPublishCamera: Boolean? = null
    var canPublishScreen: Boolean? = null

    private val permissions
        get() = RoomGateway.Permissions(
            canPublish,
            canPublishMicrophone ?: canPublish,
            canPublishCamera ?: canPublish,
            canPublishScreen ?: canPublish,
        )
    var localIdentity = "me"
    var localName = "Me"

    private val speaking = mutableSetOf<String>()
    private val participants = LinkedHashMap<String, FakeParticipant>()

    class FakeTrack(
        override val screenShareAudio: Boolean,
        override val soundboard: Boolean = false,
    ) : RoomGateway.AudioTrack {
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

    /**
     * A remote publication. [desired] is false until subscribed, as with auto-subscribe off;
     * [subscribes] and [unsubscribes] count the calls, since each one is a message to the server
     * in the SDK.
     */
    open class FakePublication(
        override val sid: String,
        override val source: TrackSource,
        override val name: String = "",
        desired: Boolean = false,
        override val video: Boolean = false,
    ) : RoomGateway.RemotePublication {
        final override var desired = desired
            private set
        var subscribes = 0
            private set
        var unsubscribes = 0
            private set

        override fun setSubscribed(on: Boolean) {
            if (on) subscribes++ else unsubscribes++
            desired = on
        }

        /** A new server session: nothing is asked for any more. */
        fun forget() {
            desired = false
        }
    }

    /** A video publication: a [FakePublication] (for a remote one) a tile can draw. */
    class FakeVideo(
        sid: String,
        override val camera: Boolean = true,
        override val width: Int = 640,
        override val height: Int = 360,
        desired: Boolean = false,
    ) : FakePublication(sid, if (camera) TrackSource.Camera else TrackSource.ScreenShare, desired = desired, video = true),
        RoomGateway.VideoPublication {
        override var muted = false

        override val subscribed: Boolean get() = desired

        override fun surface(): VideoSurface? = null
    }

    private class FakeParticipant(val identity: String, var name: String) {
        var muted = false
        var quality = ConnectionQuality.UNKNOWN
        val tracks = mutableListOf<FakeTrack>()
        val video = mutableListOf<FakeVideo>()
        val audio = mutableListOf<FakePublication>()
    }

    /** Puts someone in the room, as presence would. Emits nothing: tests choose their events. */
    fun addParticipant(identity: String, name: String = identity, muted: Boolean = false) {
        participants.getOrPut(identity) { FakeParticipant(identity, name) }.apply {
            this.name = name
            this.muted = muted
        }
    }

    fun removeParticipant(identity: String) {
        participants.remove(identity)
    }

    /** The room is up again after [beginReconnect], with no event of its own. */
    fun finishReconnect() {
        connected = true
    }

    /** Publishes a track from [identity] and tells the engine about it. */
    fun subscribe(identity: String, screenShareAudio: Boolean = false, soundboard: Boolean = false): FakeTrack {
        val participant = participants.getOrPut(identity) { FakeParticipant(identity, identity) }
        val track = FakeTrack(screenShareAudio, soundboard)
        // As the gateway does, before the engine hears of it.
        track.setEnabled(playback.enabled)
        track.setVolume(playback.volume(identity, screenShareAudio, soundboard))
        participant.tracks += track
        emit(RoomGateway.Event.TrackSubscribed(identity, track))
        return track
    }

    /**
     * Publishes an audio track from [identity] (not yet subscribed) and tells the engine about it:
     * a mic by default, or share audio, or the soundboard by its [name].
     */
    fun publishAudio(
        identity: String,
        sid: String = "mic-$identity",
        source: TrackSource = TrackSource.Microphone,
        name: String = "",
    ): FakePublication {
        val participant = participants.getOrPut(identity) { FakeParticipant(identity, identity) }
        val publication = FakePublication(sid, source, name)
        participant.audio += publication
        emit(RoomGateway.Event.AudioPublished(identity, sid))
        return publication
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

    /**
     * A full reconnect as the SDK does it: every remote publication is a new object with the same
     * sid and nothing asked for. Returns the new audio publications, by sid.
     */
    fun replacePublications(): Map<String, FakePublication> {
        val fresh = mutableMapOf<String, FakePublication>()
        participants.values.forEach { p ->
            val audio = p.audio.map { FakePublication(it.sid, it.source, it.name) }
            p.audio.clear()
            p.audio += audio
            audio.forEach { fresh[it.sid] = it }
            val video = p.video.map { FakeVideo(it.sid, it.camera, it.width, it.height) }
            p.video.clear()
            p.video += video
        }
        return fresh
    }

    /** What the engine last said about playback, put on every track [subscribe] hands over. */
    var playback = RoomGateway.Playback()
        private set

    override fun setPlayback(playback: RoomGateway.Playback) {
        this.playback = playback
    }

    /** Every clip [playSoundboard] got, in order, and the end callback of the one playing. */
    val soundboardPlays = mutableListOf<SoundboardClip>()
    var soundboardStops = 0
        private set
    private var soundboardEnd: (() -> Unit)? = null

    override fun playSoundboard(clip: SoundboardClip, onEnd: () -> Unit) {
        soundboardPlays += clip
        soundboardEnd = onEnd
    }

    /** The clips that played on a track of their own, the playout not having taken them. */
    class Spoken(val clip: SoundboardClip, var heard: Float) : ClipVoice {
        var stopped = false

        override fun setGain(gain: Float) {
            heard = gain
        }

        override fun stop() {
            stopped = true
        }
    }

    val spoken = mutableListOf<Spoken>()

    /** The clock the event sounds follow, in ms. */
    var soundClock = 0L
    override val eventSounds = EventSounds({ soundClock }) { clip, gain -> Spoken(clip, gain).also { spoken += it } }

    /** One frame of the playout, as WebRTC would ask for: what the event sounds put in it. */
    fun playout(): FloatArray = FloatArray(4).also { eventSounds.mix(it, it.size, 48_000) }

    override fun stopSoundboard(): Boolean {
        soundboardStops++
        val was = soundboardEnd != null
        soundboardEnd = null
        return was
    }

    /** The sound playing plays out, as the mixer's capture side reaching its end. */
    fun endSoundboard() {
        soundboardEnd?.also { soundboardEnd = null }?.invoke()
    }

    /** What [stats] returns; a test sets it. Null outside a room. */
    var nextStats: RoomGateway.Stats? = null
    var statsFailure: Exception? = null

    /** When set, [stats] waits on it once entered, as a slow platform read. */
    var statsGate: CompletableDeferred<Unit>? = null

    override suspend fun stats(): RoomGateway.Stats? {
        statsFailure?.let { throw it }
        statsGate?.await()
        return nextStats
    }

    /** Every remote publication forgets its subscription, as a new room session would. */
    fun forgetSubscriptions() {
        participants.values.forEach { p -> (p.audio + p.video).forEach { it.forget() } }
    }

    /** Mutes or unmutes [identity]'s video track [sid], and tells the engine as the SDK does. */
    fun muteVideo(identity: String, sid: String, muted: Boolean) {
        participants.getValue(identity).video.first { it.sid == sid }.muted = muted
        emit(RoomGateway.Event.MutedChanged(identity, muted))
    }

    fun setSpeaking(identities: Set<String>) {
        speaking.clear()
        speaking += identities
        emit(RoomGateway.Event.ActiveSpeakersChanged(speaking.toSet()))
    }

    /**
     * Tells the engine [event]. A reconnect does to our camera what the SDK's does: it is not
     * published from [RoomGateway.Event.Reconnecting] on, and comes back, as it was saved, some
     * time after [RoomGateway.Event.Reconnected] ([republishCamera]).
     */
    fun emit(event: RoomGateway.Event) {
        when (event) {
            is RoomGateway.Event.Reconnecting -> beginReconnect()
            is RoomGateway.Event.Reconnected -> connected = true
            else -> {}
        }
        channel.trySend(event)
    }

    /** The SDK starts a full reconnect, which the engine has not heard of yet. */
    fun beginReconnect() {
        connected = false
        if (savedCamera == null) savedCamera = localCamera
        localCamera = null
    }

    /** The SDK puts back the camera it saved; a camera call after the reconnect waits for this. */
    fun republishCamera() {
        val saved = savedCamera ?: return
        savedCamera = null
        if (failCameraRepublish) {
            failCameraRepublish = false
        } else if (!saved.muted && permissions.canPublishCamera) {
            localCamera = FakeVideo("local-camera-again", desired = true)
        }
    }

    /** The server takes our camera down, without a word about why. */
    fun serverUnpublishesCamera() {
        val sid = localCamera?.sid ?: return
        localCamera = null
        emit(RoomGateway.Event.VideoUnpublished(localIdentity, sid))
    }

    /** Our rights change, as the server does it: what we may no longer publish is taken down. */
    fun changeRights(change: FakeRoomGateway.() -> Unit) {
        change()
        if (!permissions.canPublishCamera) serverUnpublishesCamera()
        emit(RoomGateway.Event.LocalPermissionsChanged(permissions))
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

    /** In a room: [snapshot] answers no permissions otherwise, as [LiveKitRoomGateway] does. */
    private var inRoom = false

    /** What the room said about who is in it does not outlive the room. */
    private fun forgetRoom() {
        inRoom = false
        connected = false
        localCamera = null
        savedCamera = null
        speaking.clear()
        // The room's cleanup stops our tracks, which ends the share's projection.
        endShare()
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
        inRoom = true
        connected = true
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

    override fun setMicOpen(open: Boolean) {
        micOpen = open
        micOpens += open
    }

    override fun setPushToTalk(held: Boolean) {
        pushToTalkHeld = held
    }

    override suspend fun switchCamera(facing: CameraFacing): Boolean {
        cameraSwitches += facing
        return switchCameraSucceeds
    }

    override suspend fun setCameraEnabled(on: Boolean) = cameraLock.withLock {
        cameras += on
        if (!on) savedCamera?.muted = true
        cameraHold?.await()
        if (failCamera > 0) {
            failCamera--
            throw IllegalStateException("the camera refused")
        }
        if (connected) republishCamera()
        if (on && (!connected || !permissions.canPublishCamera)) throw IllegalStateException("the camera was not published")
        val camera = localCamera ?: if (on) FakeVideo("local-camera", desired = true).also { localCamera = it } else return@withLock
        camera.muted = !on
        emit(RoomGateway.Event.MutedChanged(localIdentity, !on))
    }

    override suspend fun applySettings(settings: MediaSettings): Boolean {
        this.settings += settings
        calls += "settings"
        return republishOnApply.also { republishOnApply = false }
    }

    override fun cameraUnavailable(): String? = cameraUnavailable

    override fun screenShareUnavailable(): String? = if (shareConsent) null else "screen share (no consent)"

    override suspend fun startScreenShare(capture: ShareCapture, onStop: () -> Unit) {
        shareLock.withLock {
            shareStarts += capture
            // The consent is used once.
            shareConsent = false
            shareStartGate?.await()
            if (failShare) {
                failShare = false
                onStop()
                throw IllegalStateException("the projection refused")
            }
            shareCount++
            localScreen = FakeVideo("local-screen-$shareCount", camera = false, width = 1080, height = 2400, desired = true)
            shareOnStop = onStop
            emit(RoomGateway.Event.VideoPublished(localIdentity, localScreen!!.sid))
        }
    }

    override suspend fun stopScreenShare() {
        shareStops++
        // Waits out a start in flight, as the SDK's lock does, then unpublishes.
        shareLock.withLock { endShare() }
    }

    /** The system stopped the projection (its "Stop sharing", or a revoked consent). */
    fun systemStopsShare() = endShare()

    /** The SDK republished our share after a full reconnect: the same share, a new sid. */
    fun republishShare() {
        val old = localScreen ?: return
        shareCount++
        localScreen = FakeVideo("local-screen-$shareCount", camera = false, width = old.width, height = old.height, desired = true)
        emit(RoomGateway.Event.VideoPublished(localIdentity, localScreen!!.sid))
    }

    /** Like the SDK: the share is unpublished, then its onStop runs (once more for our own stop). */
    private fun endShare() {
        val sid = localScreen?.sid ?: return
        localScreen = null
        val onStop = shareOnStop
        shareOnStop = null
        emit(RoomGateway.Event.VideoUnpublished(localIdentity, sid))
        onStop?.invoke()
    }

    override suspend fun setMicrophoneEnabled(on: Boolean) = micLock.withLock {
        if (failMic > 0) {
            failMic--
            throw IllegalStateException("the mic refused")
        }
        mic += on
        calls += if (on) "mic on" else "mic off"
        micHold?.await()
        Unit
    }

    override fun micState(): MicState? = micStateNow

    override fun snapshot() = RoomGateway.Snapshot(
        localIdentity = localIdentity,
        localName = localName,
        localSpeaking = localIdentity in speaking,
        localQuality = ConnectionQuality.GOOD,
        permissions = if (inRoom) {
            permissions
        } else {
            RoomGateway.Permissions(false)
        },
        participants = participants.values.map { participant ->
            RoomGateway.Participant(
                identity = participant.identity,
                name = participant.name,
                speaking = participant.identity in speaking,
                muted = participant.muted,
                quality = participant.quality,
                audioTracks = participant.tracks.toList(),
                videoTracks = participant.video.toList(),
                publications = participant.audio + participant.video,
            )
        },
        connected = connected,
        localCamera = localCamera?.takeIf { !it.muted },
        localScreen = localScreen,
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
