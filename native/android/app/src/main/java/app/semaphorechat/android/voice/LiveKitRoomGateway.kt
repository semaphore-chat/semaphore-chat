// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import android.Manifest
import android.app.Notification
import android.content.Context
import android.content.pm.PackageManager
import android.hardware.camera2.CameraManager
import android.hardware.display.DisplayManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.util.DisplayMetrics
import android.view.Display
import app.semaphorechat.android.AppLog
import app.semaphorechat.android.kit.voice.VideoSurface
import io.livekit.android.AudioOptions
import io.livekit.android.ConnectOptions
import io.livekit.android.AudioType
import io.livekit.android.LiveKit
import io.livekit.android.LiveKitOverrides
import io.livekit.android.audio.AudioHandler
import io.livekit.android.audio.AudioProcessorInterface
import io.livekit.android.audio.AudioProcessorOptions
import io.livekit.android.audio.AudioSwitchHandler
import io.livekit.android.events.DisconnectReason
import io.livekit.android.events.RoomEvent
import io.livekit.android.events.collect
import io.livekit.android.room.Room
import io.livekit.android.room.participant.LocalParticipant
import io.livekit.android.room.participant.ConnectionQuality as LiveKitQuality
import io.livekit.android.room.track.RemoteAudioTrack
import io.livekit.android.room.track.RemoteTrackPublication
import io.livekit.android.room.track.Track
import io.livekit.android.room.participant.AudioTrackPublishDefaults
import io.livekit.android.room.participant.VideoTrackPublishDefaults
import io.livekit.android.room.track.CameraPosition
import io.livekit.android.room.track.LocalAudioTrack
import io.livekit.android.room.track.LocalAudioTrackOptions
import io.livekit.android.room.track.LocalVideoTrack
import io.livekit.android.room.track.LocalScreencastVideoTrack
import io.livekit.android.room.track.LocalVideoTrackOptions
import io.livekit.android.room.track.TrackException
import io.livekit.android.room.track.TrackPublication
import io.livekit.android.room.track.VideoCaptureParameter
import io.livekit.android.room.track.VideoEncoding
import io.livekit.android.room.track.VideoTrack
import io.livekit.android.room.track.screencapture.ScreenCaptureParams
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import java.util.concurrent.locks.ReentrantReadWriteLock
import kotlin.concurrent.read
import kotlin.concurrent.write
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import livekit.org.webrtc.RTCStatsReport
import uniffi.semaphore.ConnectionQuality

/**
 * [RoomGateway] over the LiveKit Android SDK: one room for the engine's life, its events turned
 * into ours, and the audio settings a call wants.
 *
 * Audio is created for calls ([AudioType.CallAudioType]: `MODE_IN_COMMUNICATION`, voice
 * communication usage and speech content), so the OS routes it the way a phone call is routed.
 */
class LiveKitRoomGateway(
    context: Context,
    /** Which side owns the call's audio now: Telecom for its DM call, else LiveKit's handler. */
    private val ownership: CallAudioOwnership = CallAudioOwnership(),
    /**
     * The notification the screen share's foreground service shows (the SDK's
     * `ScreenCaptureService`, type `mediaProjection`), with its id; null for the SDK's default.
     */
    private val shareNotification: () -> Pair<Int, Notification>? = { null },
) : RoomGateway {
    private val appContext = context.applicationContext

    /** The soundboard sound playing, mixed into the mic's frames and into what we hear (#1182). */
    private val soundboard = SoundboardMixer()

    override val eventSounds = EventSounds()

    /** The mic's input volume and voice-activity gate, after WebRTC's own processing. */
    private val mic = MicProcessor(soundboard = soundboard)

    /** Settings > Voice & video, as last applied. */
    @Volatile private var settings = MediaSettings()

    // The SDK's own handler is built here, because passing a handler in AudioOptions keeps
    // LiveKit from building and configuring one itself.
    private val callAudioType = AudioType.CallAudioType()
    private val audioSwitch = AudioSwitchHandler(appContext).apply { configureFor(callAudioType) }
    private val audioHandler = SwitchableAudioHandler(audioSwitch)

    private val room = LiveKit.create(
        appContext,
        overrides = LiveKitOverrides(audioOptions = liveKitAudioOptions(mic, soundRenderProcessor(soundboard, eventSounds), audioHandler)),
    ).also {
        // A tile's frames arrive at the layer its size asks for: a small tile costs less downlink
        // and decode, and a tile that leaves the grid stops asking.
        it.adaptiveStream = true
    }

    /** The SDK's audio device handling, for [AudioOutputs]; a direct reference: the wrapper hides it. */
    val audioOutputs: AudioOutputs = AudioOutputs(audioSwitch)

    /** True while Room.connect runs, for a fallback during the connect. */
    @Volatile private var connecting = false

    private val channel = Channel<RoomGateway.Event>(Channel.UNLIMITED)
    override val events: Flow<RoomGateway.Event> = channel.receiveAsFlow()

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    /** Follows the audio owner while a room may be up: Telecom's mode or LiveKit's switch handler. */
    private val audioFollower = AudioOwnerFollower(
        handler = audioHandler,
        owner = ownership.owner,
        scope = scope,
        connecting = { connecting },
        roomLive = { room.state != Room.State.DISCONNECTED },
    )

    /** The connectivity callback [watchMetered] registered, to unregister on [release]. */
    @Volatile private var networkCallback: ConnectivityManager.NetworkCallback? = null

    /**
     * Ends the gateway's life: [release] runs once, and every use of the room goes through it, so
     * nothing reaches the room once it is released.
     */
    private val lifetime = GatewayLifetime(
        disconnect = { if (room.state != Room.State.DISCONNECTED) room.disconnect() },
        cancelScope = { scope.cancel() },
        unregisterNetwork = {
            val callback = networkCallback
            networkCallback = null
            if (callback != null) {
                runCatching { appContext.getSystemService(ConnectivityManager::class.java)?.unregisterNetworkCallback(callback) }
            }
        },
        releaseRoom = { room.release() },
    )

    /** The room, or a [CancellationException] once released (a call racing the sign-out ends quietly). */
    private fun liveRoom(): Room {
        lifetime.check()
        return room
    }

    /**
     * Releases the room (its PeerConnectionFactory and audio device module), the scope and the
     * network callback, after a disconnect. Once only: later calls, and any call into the gateway
     * after it, do nothing and never touch the room.
     */
    fun release() = lifetime.release()

    /**
     * Has the server forget us as if its node had died, which ends in a full reconnect (for the
     * device tests). The SDK's `SERVER_LEAVE_FULL_RECONNECT` would ask for one directly, but
     * open-source servers up to at least v1.13.7 have no case for it in `Room.onSimulateScenario`
     * and ignore it, so this asks in a way every server we support understands.
     */
    internal fun forceFullReconnectForTest() {
        liveRoom().sendSimulateScenario(Room.SimulateScenario.NODE_FAILURE)
    }

    /** Whether [release] has run (for the device tests). */
    internal val released: Boolean get() = lifetime.isReleased

    /** Subscribed audio, by publication sid: the participant it belongs to and how to drive it. */
    private val tracks = ConcurrentHashMap<String, Pair<String, RoomGateway.AudioTrack>>()

    /** One surface per video track, so a report does not hand the UI a new one every time. */
    private val surfaces = SurfaceCache<VideoTrack, VideoSurface>()

    private val speakers = ConcurrentHashMap.newKeySet<String>()
    private val qualities = ConcurrentHashMap<String, ConnectionQuality>()
    private val permissions = AtomicReference(RoomGateway.Permissions(false))
    private val playback = AtomicReference(RoomGateway.Playback())

    /**
     * The track of the share running now, held so it can be disposed; null between shares. The
     * SDK's unpublish only stops a track, and [LocalScreencastVideoTrack.dispose] is what releases
     * its capturer, `VideoSource` and capture thread, so this side has to do it.
     */
    private val shareTrack = AtomicReference<ShareTrackDisposal<LocalScreencastVideoTrack>>(null)

    init {
        scope.launch {
            room.events.collect { onEvent(it) }
        }
        watchMetered()
    }

    override suspend fun connect(url: String, token: String) {
        mic.newCall()
        val live = liveRoom()
        connecting = true
        audioFollower.beforeConnect()
        // Streams are opt-in: nothing downloads until the engine subscribes it (see
        // [subscriptions]), so a camera or a share nobody watches costs nothing.
        var connected = false
        try {
            live.connect(url, token, ConnectOptions(autoSubscribe = false))
            connected = true
        } finally {
            // From here the room's state says whether there is a call.
            connecting = false
            if (!connected) audioFollower.connectFailed()
        }
        // The permission event may have arrived during the connect handshake; read it again.
        readPermissions(live)
    }

    /**
     * Our permissions as [live] holds them. The SDK sends no permission event while the room is
     * not connected, so a change during a reconnect is only seen by reading it.
     */
    private fun readPermissions(live: Room) {
        val granted = live.localParticipant.permissions
        permissions.set(RoomGateway.Permissions.of(granted?.canPublish == true, granted?.canPublishSources?.map { it.name }))
    }

    override fun disconnect() {
        lifetime.whileLive { room.disconnect() }
    }

    override fun connectionUp(): Boolean =
        lifetime.whileLive { LiveKitConnection.isUp(room.localParticipant) } == true

    override suspend fun setMicrophoneEnabled(on: Boolean) {
        liveRoom().localParticipant.enableMicrophone(on)
    }

    override fun setMicOpen(open: Boolean) = mic.setOpen(open)

    override fun setPushToTalk(held: Boolean) {
        mic.setPushToTalkHeld(held)
    }

    /** The camera's capturer takes the position now; the engine keeps it for the next publish. */
    override suspend fun switchCamera(facing: CameraFacing): Boolean {
        val local = runCatching { liveRoom().localParticipant }.getOrNull() ?: return false
        val track = local.getTrackPublication(Track.Source.CAMERA)?.track as? LocalVideoTrack ?: return false
        val switched = runCatching { track.switchCamera(position = facing.toCameraPosition()) }.isSuccess
        if (switched) AppLog.d(TAG, "camera flipped facing=${if (facing == CameraFacing.Front) "front" else "back"}")
        return switched
    }

    private fun CameraFacing.toCameraPosition(): CameraPosition = when (this) {
        CameraFacing.Front -> CameraPosition.FRONT
        CameraFacing.Back -> CameraPosition.BACK
    }

    /**
     * With data saver on and the phone on mobile data, the camera goes out at 360p and 15 fps in
     * one layer; otherwise at the SDK's default (see [enableCamera]).
     */
    override suspend fun setCameraEnabled(on: Boolean) {
        val local = liveRoom().localParticipant
        if (on) {
            val profile = CameraProfile.of(settings, metered())
            local.enableCamera(
                capture = profile?.let { VideoCaptureParameter(it.width, it.height, it.fps) }
                    ?: LocalVideoTrackOptions().captureParams,
                publish = profile
                    ?.let { VideoTrackPublishDefaults(videoEncoding = VideoEncoding(it.bitrate, it.fps), simulcast = false) }
                    ?: VideoTrackPublishDefaults(),
            )
        } else {
            local.setCameraEnabled(false)
        }
        AppLog.d(TAG, if (on) "camera opened" else "camera closed")
    }

    private fun metered(): Boolean =
        appContext.getSystemService(ConnectivityManager::class.java)?.isActiveNetworkMetered ?: false

    /**
     * The mic's processing switches go on the track there is through the SDK's `applyOptions`
     * (WebRTC's `setAudioProcessingOptions`), live; if that fails, the mic is published again
     * with them. Its encoding is the next publish's, as on the web and desktop.
     */
    override suspend fun applySettings(settings: MediaSettings): Boolean {
        val wanted = settings.clamped()
        this.settings = wanted
        mic.update(wanted.inputVolume, wanted.sensitivity, wanted.inputMode == InputMode.PushToTalk)
        val local = liveRoom().localParticipant
        val options = audioOptions(wanted)
        local.audioTrackCaptureDefaults = options
        local.audioTrackPublishDefaults = AudioTrackPublishDefaults(
            audioBitrate = wanted.micPreset.bitrate,
            dtx = wanted.micPreset.dtx,
        )
        val publication = local.getTrackPublication(Track.Source.MICROPHONE) ?: return false
        val track = publication.track as? LocalAudioTrack ?: return false
        if (track.options == options) return false
        val failure = track.applyOptions(options).exceptionOrNull() ?: return false
        if (!republishFor(failure)) {
            AppLog.w(TAG, "the mic's processing did not apply live; it applies at the next join", failure)
            return false
        }
        AppLog.w(TAG, "the mic's processing did not apply live; unpublishing it to publish it again", failure)
        local.unpublishTrack(track)
        return true
    }

    /** The mic's level and whether its gate is sending, or null when no audio is being captured. */
    override fun micState(): MicState? = mic.state()

    /**
     * Tells the engine when the network turns metered or unmetered (Wi-Fi to mobile data, a
     * hotspot), so a camera under data saver can change its size mid-call. Registered for the
     * gateway's life, until [release].
     */
    private fun watchMetered() {
        val connectivity = appContext.getSystemService(ConnectivityManager::class.java) ?: return
        val last = AtomicReference<Boolean?>(null)
        runCatching {
            val callback = object : ConnectivityManager.NetworkCallback() {
                override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
                    val metered = !capabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED)
                    val before = last.getAndSet(metered)
                    if (before != null && before != metered) {
                        AppLog.d(TAG, "network metered=$metered")
                        send(RoomGateway.Event.MeteredChanged(metered))
                    }
                }
            }
            networkCallback = callback
            connectivity.registerDefaultNetworkCallback(callback)
        }.onFailure { AppLog.w(TAG, "network changes are not watched; data saver applies when the camera turns on", it) }
    }

    override fun cameraUnavailable(): String? {
        if (appContext.checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            return "camera (CAMERA permission is not granted)"
        }
        val cameras = runCatching {
            appContext.getSystemService(CameraManager::class.java)?.cameraIdList.orEmpty()
        }.getOrDefault(emptyArray())
        if (cameras.isEmpty()) return "camera (this device has no camera)"
        return null
    }

    override fun screenShareUnavailable(): String? =
        if (ScreenConsent.waiting()) null else "screen share (the system's screen-capture consent was not given)"

    /**
     * Through the SDK's `setScreenShareEnabled` (`LocalParticipant.kt`, v2.31.0): it binds its
     * `ScreenCaptureService` and enters the foreground with the `mediaProjection` type before the
     * capture starts, which Android 14 requires, and on any failure stops the capture and calls
     * `onStop`. The size and rate go in as the participant's screen-share defaults, which that
     * call reads. No `ScreenAudioCapturer`: the share is video only.
     */
    override suspend fun startScreenShare(capture: ShareCapture, onStop: () -> Unit) {
        val consent = ScreenConsent.take() ?: throw IllegalStateException("no screen-capture consent")
        val (screenWidth, screenHeight) = screenSize()
        val (width, height) = capture.frame(screenWidth, screenHeight)
        val local = liveRoom().localParticipant
        // The SDK reads width as the long side and height as the short one, for either orientation.
        local.screenShareTrackCaptureDefaults = LocalVideoTrackOptions(
            isScreencast = true,
            captureParams = VideoCaptureParameter(maxOf(width, height), minOf(width, height), capture.fps),
        )
        local.screenShareTrackPublishDefaults = screenSharePublishDefaults(width, height, capture.fps)
        val notification = shareNotification()
        // This share's track, held before the publish so a stop that races it can release it.
        val disposal = ShareTrackDisposal<LocalScreencastVideoTrack> { it.dispose() }
        shareTrack.set(disposal)
        val published = local.setScreenShareEnabled(
            true,
            ScreenCaptureParams(
                mediaProjectionPermissionResultData = consent,
                notificationId = notification?.first,
                notification = notification?.second,
                onStop = {
                    // The SDK has unpublished it: release the capturer, source and capture thread.
                    disposal.dispose()
                    onStop()
                },
            ),
        )
        if (!published) {
            shareTrack.compareAndSet(disposal, null)
            throw IllegalStateException("the screen share was not published")
        }
        (local.getTrackPublication(Track.Source.SCREEN_SHARE)?.track as? LocalScreencastVideoTrack)
            ?.let(disposal::keep)
    }

    override suspend fun stopScreenShare() {
        // The SDK takes the same per-source lock as a start in flight: this waits for it, then
        // unpublishes. It does not call the share's `onStop`, so the track is released here.
        val disposal = shareTrack.get()
        liveRoom().localParticipant.setScreenShareEnabled(false)
        if (disposal != null && shareTrack.compareAndSet(disposal, null)) disposal.dispose()
    }

    /** The screen's full size in pixels, as the SDK's capture measures it. */
    @Suppress("DEPRECATION")
    private fun screenSize(): Pair<Int, Int> {
        val display = appContext.getSystemService(DisplayManager::class.java)?.getDisplay(Display.DEFAULT_DISPLAY)
        val metrics = DisplayMetrics()
        if (display != null) display.getRealMetrics(metrics) else metrics.setTo(appContext.resources.displayMetrics)
        return metrics.widthPixels to metrics.heightPixels
    }

    override fun snapshot(): RoomGateway.Snapshot = lifetime.whileLive { snapshotOf(room) } ?: RoomGateway.Snapshot(
        localIdentity = "",
        localName = "",
        localSpeaking = false,
        localQuality = ConnectionQuality.UNKNOWN,
        permissions = RoomGateway.Permissions(false),
        participants = emptyList(),
        connected = false,
    )

    override suspend fun stats(): RoomGateway.Stats? {
        // Each callback fires once; one that never comes (no transport yet) is given up on.
        val publisher = CompletableDeferred<List<RtcStat>>()
        val subscriber = CompletableDeferred<List<RtcStat>>()
        lifetime.whileLive {
            room.getPublisherRTCStats { report -> publisher.complete(statsOf(report)) }
            room.getSubscriberRTCStats { report -> subscriber.complete(statsOf(report)) }
        } ?: return null
        return bothSidesStats(publisher, subscriber, STATS_TIMEOUT_MS)
    }

    private fun statsOf(report: RTCStatsReport): List<RtcStat> =
        report.statsMap.values.map { RtcStat(id = it.id, type = it.type, members = it.members) }

    private fun snapshotOf(room: Room): RoomGateway.Snapshot {
        val local = room.localParticipant
        val self = local.identity?.value ?: ""
        // A camera turned off is still published, but muted: it is not our camera any more.
        val camera = local.getTrackPublication(Track.Source.CAMERA)?.takeIf { !it.muted }?.let(::videoPublication)
        // A share is unpublished when it stops, never muted.
        val screen = local.getTrackPublication(Track.Source.SCREEN_SHARE)?.let(::videoPublication)
        return RoomGateway.Snapshot(
            localIdentity = self,
            localName = local.name ?: "",
            localSpeaking = self in speakers,
            localQuality = qualities[self] ?: ConnectionQuality.UNKNOWN,
            permissions = permissions.get(),
            participants = room.remoteParticipants.values.mapNotNull { participant ->
                val identity = participant.identity?.value ?: return@mapNotNull null
                RoomGateway.Participant(
                    identity = identity,
                    name = participant.name ?: "",
                    speaking = identity in speakers,
                    muted = participant.getTrackPublication(Track.Source.MICROPHONE)?.muted == true,
                    quality = qualities[identity] ?: ConnectionQuality.UNKNOWN,
                    audioTracks = tracks.values.filter { it.first == identity }.map { it.second },
                    videoTracks = participant.trackPublications.values
                        .filter { it.kind == Track.Kind.VIDEO }
                        .mapNotNull(::videoPublication),
                    publications = participant.trackPublications.values
                        .filterIsInstance<RemoteTrackPublication>()
                        .map(::remotePublication),
                )
            },
            // Read after them: the SDK leaves CONNECTED before it takes them down.
            connected = room.state == Room.State.CONNECTED,
            localCamera = camera,
            localScreen = screen,
        )
    }

    /** One published video track, whichever SDK kind it is; null for a publication that is not video. */
    private fun videoPublication(publication: TrackPublication): RoomGateway.VideoPublication? {
        if (publication.kind != Track.Kind.VIDEO) return null
        return object : RoomGateway.VideoPublication {
            override val sid: String = publication.sid
            override val camera: Boolean = publication.source == Track.Source.CAMERA
            override val width: Int = publication.dimensions?.width ?: 0
            override val height: Int = publication.dimensions?.height ?: 0
            override val subscribed: Boolean get() = publication.track is VideoTrack
            override val muted: Boolean get() = publication.muted

            override fun surface(): VideoSurface? =
                (publication.track as? VideoTrack)?.let { surfaces.getOrPut(it) { guarded(LiveKitVideoSurface(room, it)) } }
        }
    }

    /** A tile's surface that does nothing once the room is released. */
    private fun guarded(inner: VideoSurface) = object : VideoSurface {
        override fun attach(renderer: io.livekit.android.renderer.TextureViewRenderer) {
            lifetime.whileLive { inner.attach(renderer) } ?: renderer.release()
        }

        override fun detach(renderer: io.livekit.android.renderer.TextureViewRenderer) {
            // Detaching only touches the track and the renderer, never the room.
            inner.detach(renderer)
        }
    }

    /** A remote participant's publication, for the engine's subscription policy. */
    private fun remotePublication(publication: RemoteTrackPublication): RoomGateway.RemotePublication =
        object : RoomGateway.RemotePublication {
            override val sid: String = publication.sid
            override val source: TrackSource = when (publication.source) {
                Track.Source.MICROPHONE -> TrackSource.Microphone
                Track.Source.CAMERA -> TrackSource.Camera
                Track.Source.SCREEN_SHARE -> TrackSource.ScreenShare
                Track.Source.SCREEN_SHARE_AUDIO -> TrackSource.ScreenShareAudio
                else -> TrackSource.Unknown
            }
            override val name: String = publication.name
            override val video: Boolean = publication.kind == Track.Kind.VIDEO
            override val desired: Boolean get() = publication.isDesired

            override fun setSubscribed(on: Boolean) {
                lifetime.whileLive { publication.setSubscribed(on) }
            }
        }

    private fun onEvent(event: RoomEvent) {
        when (event) {
            // An ICE flicker can end a reconnect with Connected rather than Reconnected.
            is RoomEvent.Connected -> {
                lifetime.whileLive { readPermissions(room) }
                send(RoomGateway.Event.Connected)
            }
            is RoomEvent.Reconnecting -> send(RoomGateway.Event.Reconnecting)
            is RoomEvent.Reconnected -> {
                lifetime.whileLive { readPermissions(room) }
                send(RoomGateway.Event.Reconnected)
            }
            is RoomEvent.Disconnected -> {
                // Nothing the room said about who is in it or who is talking outlives the room.
                speakers.clear()
                qualities.clear()
                tracks.clear()
                surfaces.clear()
                permissions.set(RoomGateway.Permissions(false))
                send(
                    RoomGateway.Event.Disconnected(
                        event.reason.name,
                        rejoinable = rejoinable(event.reason),
                        serverEnded = serverMeantIt(event.reason),
                    ),
                )
            }
            is RoomEvent.ParticipantConnected ->
                send(RoomGateway.Event.ParticipantJoined(event.participant.identity?.value ?: ""))
            is RoomEvent.ParticipantDisconnected ->
                send(RoomGateway.Event.ParticipantLeft(event.participant.identity?.value ?: ""))
            is RoomEvent.TrackSubscribed -> {
                val identity = event.participant.identity?.value ?: return
                when (val track = event.track) {
                    is RemoteAudioTrack -> {
                        val handle = audioTrack(
                            track,
                            event.publication.source == Track.Source.SCREEN_SHARE_AUDIO,
                            soundboard = event.publication.name == SOUNDBOARD_TRACK_NAME,
                        )
                        // Deafen and volume before the engine hears of it: it may already be playing.
                        val now = playback.get()
                        handle.setEnabled(now.enabled)
                        handle.setVolume(now.volume(identity, handle.screenShareAudio, handle.soundboard))
                        tracks[event.publication.sid] = identity to handle
                        send(RoomGateway.Event.TrackSubscribed(identity, handle))
                    }
                    // The publication is already in the room; its frames are now here to draw.
                    is VideoTrack -> send(RoomGateway.Event.VideoPublished(identity, event.publication.sid))
                }
            }
            is RoomEvent.TrackUnsubscribed -> {
                tracks.remove(event.publications.sid)
                (event.track as? VideoTrack)?.let(surfaces::remove)
                if (event.track is VideoTrack) {
                    send(
                        RoomGateway.Event.VideoUnpublished(
                            event.participant.identity?.value ?: "",
                            event.publications.sid,
                        ),
                    )
                } else {
                    send(
                        RoomGateway.Event.TrackUnsubscribed(
                            event.participant.identity?.value ?: "",
                            event.publications.sid,
                        ),
                    )
                }
            }
            is RoomEvent.TrackPublished -> {
                val identity = event.participant.identity?.value ?: ""
                if (event.publication.kind == Track.Kind.VIDEO) {
                    send(RoomGateway.Event.VideoPublished(identity, event.publication.sid))
                } else {
                    send(RoomGateway.Event.AudioPublished(identity, event.publication.sid))
                }
            }
            is RoomEvent.TrackUnpublished -> {
                if (event.publication.kind == Track.Kind.VIDEO) {
                    (event.publication.track as? VideoTrack)?.let(surfaces::remove)
                    send(
                        RoomGateway.Event.VideoUnpublished(
                            event.participant.identity?.value ?: "",
                            event.publication.sid,
                        ),
                    )
                }
            }
            is RoomEvent.ActiveSpeakersChanged -> {
                speakers.clear()
                speakers.addAll(event.speakers.mapNotNull { it.identity?.value })
                send(RoomGateway.Event.ActiveSpeakersChanged(speakers.toSet()))
            }
            is RoomEvent.ConnectionQualityChanged -> {
                val identity = event.participant.identity?.value ?: return
                val quality = event.quality.toCore()
                qualities[identity] = quality
                send(RoomGateway.Event.ConnectionQualityChanged(identity, quality))
            }
            is RoomEvent.TrackMuted ->
                send(RoomGateway.Event.MutedChanged(event.participant.identity?.value ?: "", true))
            is RoomEvent.TrackUnmuted ->
                send(RoomGateway.Event.MutedChanged(event.participant.identity?.value ?: "", false))
            is RoomEvent.ParticipantPermissionsChanged -> {
                val granted = ownPermissions(event) ?: return
                permissions.set(granted)
                send(RoomGateway.Event.LocalPermissionsChanged(granted))
            }
            else -> {}
        }
    }

    /**
     * Whether a disconnect is worth rejoining: not our own leave
     * ([DisconnectReason.CLIENT_INITIATED]), not a join that never took
     * ([DisconnectReason.JOIN_FAILURE]), and not one of the reasons the server ends a call for
     * good (see [serverMeantIt]).
     */
    private fun rejoinable(reason: DisconnectReason): Boolean = when (reason) {
        DisconnectReason.CLIENT_INITIATED,
        DisconnectReason.JOIN_FAILURE,
        DisconnectReason.DUPLICATE_IDENTITY,
        DisconnectReason.PARTICIPANT_REMOVED,
        DisconnectReason.ROOM_DELETED,
        DisconnectReason.ROOM_CLOSED -> false
        else -> true
    }

    /**
     * Whether the room decided this, not us and not the network. A kick has to stick, a deleted
     * room is gone, and with the same user on two devices, rejoining would make them throw each
     * other out forever. The desktop engine's `server_meant_it`
     * (`native/crates/semaphore-media-livekit/src/engine.rs`), minus
     * [DisconnectReason.CLIENT_INITIATED]: on Android that is our own [disconnect], which the
     * engine tracks itself.
     */
    private fun serverMeantIt(reason: DisconnectReason): Boolean = when (reason) {
        DisconnectReason.DUPLICATE_IDENTITY,
        DisconnectReason.PARTICIPANT_REMOVED,
        DisconnectReason.ROOM_DELETED,
        DisconnectReason.ROOM_CLOSED -> true
        else -> false
    }

    override fun playSoundboard(clip: SoundboardClip, onEnd: () -> Unit) = soundboard.play(clip, onEnd)

    override fun stopSoundboard(): Boolean = soundboard.stop()

    override fun setPlayback(playback: RoomGateway.Playback) {
        this.playback.set(playback)
        soundboard.renderGain = playback.soundboardVolume.toFloat()
    }

    private fun send(event: RoomGateway.Event) {
        channel.trySend(event)
    }

    private fun audioTrack(audio: RemoteAudioTrack, screenShareAudio: Boolean, soundboard: Boolean) =
        object : RoomGateway.AudioTrack {
            override val screenShareAudio = screenShareAudio
            override val soundboard = soundboard

            override fun setEnabled(on: Boolean) {
                audio.enabled = on
            }

            override fun setVolume(volume: Double) {
                audio.setVolume(volume)
            }
        }
}

/**
 * The track of one screen share, disposed exactly once, from any thread. A stop can land before
 * the publish returns and [keep] the track afterwards; whichever comes second disposes it.
 */
internal class ShareTrackDisposal<T : Any>(private val disposeTrack: (T) -> Unit) {
    private val track = AtomicReference<T?>(null)
    private val stopped = AtomicBoolean(false)

    /** Takes the published track; a [dispose] that came first disposes it now. */
    fun keep(published: T) {
        track.set(published)
        if (stopped.get() && track.compareAndSet(published, null)) disposeTrack(published)
    }

    /** Disposes the kept track, at most once, before or after [keep]. */
    fun dispose() {
        stopped.set(true)
        track.getAndSet(null)?.let(disposeTrack)
    }
}

/**
 * The room's audio: call routing ([AudioType.CallAudioType]), [mic] after WebRTC's own
 * processing, [render] before what plays (the soundboard's sound, [SoundboardMixer]), and no mic
 * prewarm.
 *
 * Prewarm (LiveKit's default) starts WebRTC's `AudioRecordJavaThread` when the mic is enabled,
 * before WebRTC's native `InitRecording`. In webrtc-sdk 150.7871.x the thread starts handing
 * buffers to native code once the Java `initRecording` has begun, but the native side only stores
 * `frames_per_buffer_` after that call returns. A buffer delivered in between, on a new audio
 * device module (`frames_per_buffer_` still 0), is empty, and WebRTC aborts the app on its
 * `AudioRecordJava` thread (`span:521 ... index out of range`, #1044, #1262). Without prewarm the
 * thread only starts in native `StartRecording`, after `InitRecording` has finished.
 */
internal fun liveKitAudioOptions(
    mic: AudioProcessorInterface,
    render: AudioProcessorInterface? = null,
    audioHandler: AudioHandler? = null,
) = AudioOptions(
    audioOutputType = AudioType.CallAudioType(),
    audioHandler = audioHandler,
    audioProcessorOptions = AudioProcessorOptions(capturePostProcessor = mic, renderPreProcessor = render),
    disableAudioPrewarming = true,
)

/** LiveKit's own defaults for the handler it would have built, copied onto ours. */
private fun AudioSwitchHandler.configureFor(type: AudioType) {
    audioMode = type.audioMode
    audioAttributeContentType = type.audioAttributes.contentType
    audioAttributeUsageType = type.audioAttributes.usage
    audioStreamType = type.audioStreamType
}

/**
 * Whether a failed live change of the mic's processing is worth a republish: only a native
 * failure (`MediaException`) that WebRTC did not reject as such. A `REJECTED_*` result (the
 * platform can't switch it, or an invalid combination) would come back the same on a new track
 * from the same audio device, and a disposed track (`InvalidTrackStateException`) belongs to a
 * room that is gone.
 */
internal fun republishFor(failure: Throwable): Boolean =
    failure is TrackException.MediaException && failure.message?.contains("REJECTED_") != true

/** The SDK's capture options for these settings; the high-pass filter and typing detection stay on. */
internal fun audioOptions(settings: MediaSettings) = LocalAudioTrackOptions(
    noiseSuppression = settings.noiseSuppression,
    echoCancellation = settings.echoCancellation,
    autoGainControl = settings.autoGain,
)

private const val TAG = "LiveKitRoomGateway"

/** How long the call details sheet waits for a peer connection's stats. */
private const val STATS_TIMEOUT_MS = 2_000L

/**
 * Both peer connections' stats, each given [timeoutMs] on its own: a side that never answers is
 * an empty list, not the whole read. Both waits start together, so the read takes one timeout.
 */
internal suspend fun bothSidesStats(
    publisher: Deferred<List<RtcStat>>,
    subscriber: Deferred<List<RtcStat>>,
    timeoutMs: Long,
): RoomGateway.Stats = coroutineScope {
    val publisherSide = async { withTimeoutOrNull(timeoutMs) { publisher.await() } ?: emptyList() }
    val subscriberSide = async { withTimeoutOrNull(timeoutMs) { subscriber.await() } ?: emptyList() }
    RoomGateway.Stats(publisher = publisherSide.await(), subscriber = subscriberSide.await())
}

private fun LiveKitQuality.toCore(): ConnectionQuality = when (this) {
    LiveKitQuality.EXCELLENT -> ConnectionQuality.EXCELLENT
    LiveKitQuality.GOOD -> ConnectionQuality.GOOD
    LiveKitQuality.POOR -> ConnectionQuality.POOR
    LiveKitQuality.LOST -> ConnectionQuality.LOST
    LiveKitQuality.UNKNOWN -> ConnectionQuality.UNKNOWN
}

/**
 * The life of a gateway's room: live until [release], which runs once. A use of the room goes
 * through [whileLive] (a read lock), and [release] takes the write lock before it releases the
 * room, so a call on another thread either finishes first or finds the gateway released; it never
 * runs on a released room. A suspending use calls [check] at its start: it cannot hold the lock
 * across a suspension. [release] disconnects first, which ends a connect in flight (the room's
 * disconnect cancels the scope that owns it). A mic, camera or screen-share enable is not
 * cancelled: it runs in its caller's coroutine and carries on after the release; what makes it
 * harmless is LiveKit's own guard, which turns work on the RTC thread into a no-op once the
 * factory is disposed, so it ends with an exception that the engine logs.
 */
internal class GatewayLifetime(
    private val disconnect: () -> Unit,
    private val cancelScope: () -> Unit,
    private val unregisterNetwork: () -> Unit,
    private val releaseRoom: () -> Unit,
) {
    private val lock = ReentrantReadWriteLock()
    private val released = AtomicBoolean(false)

    val isReleased: Boolean get() = released.get()

    /** Throws [CancellationException] once released. */
    fun check() {
        if (released.get()) throw CancellationException("the room gateway is released")
    }

    /** Runs [block] unless released, holding off [release] meanwhile; null when released. */
    fun <T> whileLive(block: () -> T): T? = lock.read { if (released.get()) null else block() }

    fun release() {
        if (!released.compareAndSet(false, true)) return
        // Disconnect first, outside the lock: it ends a connect in flight, whose callbacks may
        // hold the read lock.
        runCatching(disconnect)
        cancelScope()
        runCatching(unregisterNetwork)
        lock.write { runCatching(releaseRoom) }
    }
}

/**
 * Turns the camera on, captured at [capture] and sent as [publish] says. Turning it off keeps its
 * track (muted), so a track of another size is unpublished and restarted first. It is never
 * disposed: the SDK keeps it as the track of every later enable. Throws when the camera was not
 * published.
 */
internal suspend fun LocalParticipant.enableCamera(capture: VideoCaptureParameter, publish: VideoTrackPublishDefaults) {
    videoTrackCaptureDefaults = LocalVideoTrackOptions().copy(captureParams = capture)
    videoTrackPublishDefaults = publish
    val existing = getTrackPublication(Track.Source.CAMERA)?.track as? LocalVideoTrack
    if (existing != null && existing.options.captureParams != capture) {
        unpublishTrack(existing)
        // With its own options but the size: the same camera, front or back.
        existing.restartTrack(existing.options.copy(captureParams = capture))
        // The restart opens the camera; the enable does so again, if it goes ahead.
        existing.stopCapture()
    }
    check(setCameraEnabled(true)) { "the camera was not published" }
}

/** Turns the mic on or off. Throws when it was not published: the SDK only answers false. */
internal suspend fun LocalParticipant.enableMicrophone(on: Boolean) {
    check(setMicrophoneEnabled(on)) { "the mic was not published" }
}

/**
 * What [event] grants us, or null when it is about someone else: the server tells the whole room
 * when anyone's permissions change, and a moderator muting Bob must not mute us.
 */
internal fun ownPermissions(event: RoomEvent.ParticipantPermissionsChanged): RoomGateway.Permissions? {
    if (event.participant !is LocalParticipant) return null
    return RoomGateway.Permissions.of(
        event.newPermissions?.canPublish == true,
        event.newPermissions?.canPublishSources?.map { it.name },
    )
}
