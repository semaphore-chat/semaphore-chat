// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import app.semaphorechat.android.kit.voice.AudioOutputKind
import app.semaphorechat.android.kit.voice.AudioOutputOption
import app.semaphorechat.android.kit.voice.StreamKind
import app.semaphorechat.android.kit.voice.TileSound
import app.semaphorechat.android.kit.voice.VideoSurface
import app.semaphorechat.android.kit.voice.VideoTileRequest
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.screens.CallEndedModel
import app.semaphorechat.android.screens.CallModeration
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.JoinAction
import app.semaphorechat.android.screens.JoinMode
import app.semaphorechat.android.screens.PersonItem
import app.semaphorechat.android.screens.ParticipantSheetState
import app.semaphorechat.android.screens.PrejoinModel
import app.semaphorechat.android.screens.RESUME_REFUSED_TEXT
import app.semaphorechat.android.screens.RemovalState
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.VoiceCallModel
import app.semaphorechat.android.screens.micOff
import app.semaphorechat.android.screens.removeError
import app.semaphorechat.android.screens.serverMuteError
import app.semaphorechat.android.screens.showsRemove
import app.semaphorechat.android.voice.CallAudioOwnership
import app.semaphorechat.android.voice.CallAudioRoutes
import app.semaphorechat.android.voice.CallWatches
import app.semaphorechat.android.voice.InputMode
import app.semaphorechat.android.voice.MediaSettings
import app.semaphorechat.android.voice.TelecomAudio
import app.semaphorechat.android.voice.VoiceEngineControls
import app.semaphorechat.android.telecom.TelecomAudioRoutes
import app.semaphorechat.android.telecom.MuteState
import app.semaphorechat.android.telecom.TelecomCallController
import app.semaphorechat.android.telecom.TelecomCallHandle
import java.text.DateFormat
import java.util.Date
import app.semaphorechat.android.kit.UiDispatcher
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancel
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.plus
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.LoadState
import uniffi.semaphore.LocalShare
import uniffi.semaphore.ScreenShareRequest
import uniffi.semaphore.SessionState
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.ShareResolution
import uniffi.semaphore.VideoDemand
import uniffi.semaphore.ViewKey
import uniffi.semaphore.VoiceEnded
import uniffi.semaphore.VoiceJoinMode
import uniffi.semaphore.VoiceJoinOptions
import uniffi.semaphore.VoicePreJoinView
import uniffi.semaphore.VoiceRoom
import uniffi.semaphore.VoiceStatus
import uniffi.semaphore.ConnectionQuality
import app.semaphorechat.android.kit.voice.CallQuality
import uniffi.semaphore.VoiceView
import uniffi.semaphore.WatchKind
import uniffi.semaphore.WatchedStream
import uniffi.semaphore.JoinFailure
import uniffi.semaphore.JoinFailureClass
import uniffi.semaphore.VoiceDiagnosticsView
import app.semaphorechat.android.screens.CallDetailsEvent
import app.semaphorechat.android.screens.CallDetailsModel
import app.semaphorechat.android.screens.CallMediaDetails
import app.semaphorechat.android.screens.FailedJoinDetails
import app.semaphorechat.android.screens.JoinFailureKind
import app.semaphorechat.android.screens.JoinFailureNotice
import app.semaphorechat.android.screens.serverHostShown
import kotlinx.coroutines.CancellationException

private const val TAG = "SemaphoreVoice"

/**
 * The voice commands the store makes: core in the app, a fake in `VoiceStoreTest`. A tiny surface,
 * so the join, leave and retry rules are a JVM test without the FFI or a room.
 */
interface VoiceCore {
    fun view(): VoiceView

    fun prejoin(communityId: String, channelId: String): VoicePreJoinView

    suspend fun join(channelId: String, options: VoiceJoinOptions)

    /** Joins a DM's call (core leaves any other call first, and stops that DM's ring). */
    suspend fun joinDm(dmGroupId: String, options: VoiceJoinOptions)

    /** Whether someone other than this user is in the DM's call now, asked of the server. */
    suspend fun dmCallHasOthers(dmGroupId: String): Boolean

    suspend fun leave()

    suspend fun setMuted(muted: Boolean)

    suspend fun setDeafened(deafened: Boolean)

    /** Subscribes the tiles on screen and pauses the rest. */
    fun setVideoDemands(demands: List<VideoDemand>)

    /** The streams the user watches (Watch / Stop watching): only those cameras and screens are received. */
    fun setWatchedStreams(watched: List<WatchedStream>) = Unit

    suspend fun setCamera(on: Boolean)

    /** Shares the screen with the consent the activity left for the engine. */
    suspend fun startScreenShare(request: ScreenShareRequest)

    suspend fun stopScreenShare()

    /** Asks the server again for the replay start it refused (`VoiceView.replay_retry_at_ms`). */
    fun retryReplay()

    suspend fun refreshPresence()

    /** How loud someone plays here, 0 to 200 percent: core hands it to the engine at once. */
    fun setParticipantVolume(identity: String, percent: Int) = Unit

    /** The same for their screen share's audio. */
    fun setScreenShareVolume(identity: String, percent: Int) = Unit

    /** "Mute soundboard" for one person, on this device. */
    fun setSoundboardMuted(userId: String, muted: Boolean) = Unit

    /** Whose soundboard sounds are muted, as core holds it. */
    fun soundboardMuted(): Set<String> = emptySet()

    /** What we may do to others in this channel's call (core's `voice_moderation_caps`). */
    fun moderation(channelId: String): CallModeration = CallModeration()

    /** Reads this channel's voice presence again, for who may be moderated. */
    fun rereadPresence(channelId: String) = Unit

    /** A moderator's mute or unmute of someone in this channel call. */
    suspend fun serverMute(identity: String, mute: Boolean) = Unit

    /** Takes someone out of this channel call only: they may join again. */
    suspend fun removeFromCall(identity: String) = Unit

    /** Our user id while signed in: whose kept volumes are used. */
    fun meId(): String? = null

    /** Core's voice debug view (`voice_diagnostics`), for the call details sheet. */
    fun diagnostics(): VoiceDiagnosticsView? = null

    /** Core's "Copy report" text: no token, URL path, address or room id (core redacts it). */
    fun diagnosticsReport(): String = ""

    /** Asks the media engine for its numbers now (`refresh_voice_diagnostics`). */
    suspend fun refreshDiagnostics() = Unit
}

/** [VoiceCore] over the generated [SemaphoreCore]. */
class AndroidVoiceCore(private val core: SemaphoreCore) : VoiceCore {
    override fun view(): VoiceView = core.voice()

    override fun prejoin(communityId: String, channelId: String): VoicePreJoinView =
        core.voicePrejoin(communityId, channelId)

    override suspend fun join(channelId: String, options: VoiceJoinOptions) =
        core.joinVoiceWith(channelId, options)

    override suspend fun joinDm(dmGroupId: String, options: VoiceJoinOptions) =
        core.joinDmCallWith(dmGroupId, options)

    override suspend fun dmCallHasOthers(dmGroupId: String) = core.dmCallHasOthers(dmGroupId)

    override suspend fun leave() = core.leaveVoice()

    override suspend fun setMuted(muted: Boolean) = core.setMuted(muted)

    override suspend fun setDeafened(deafened: Boolean) = core.setDeafened(deafened)

    override fun setVideoDemands(demands: List<VideoDemand>) = core.setVideoDemands(demands)

    override fun setWatchedStreams(watched: List<WatchedStream>) = core.setWatchedStreams(watched)

    override suspend fun setCamera(on: Boolean) = core.setCamera(on)

    override suspend fun startScreenShare(request: ScreenShareRequest) = core.startScreenShare(request)

    override suspend fun stopScreenShare() = core.stopScreenShare()

    override fun retryReplay() = core.retryReplay()

    override suspend fun refreshPresence() = core.refreshVoicePresence()

    override fun setParticipantVolume(identity: String, percent: Int) =
        core.setParticipantVolume(identity, clampVolume(percent).toUInt())

    override fun setScreenShareVolume(identity: String, percent: Int) =
        core.setScreenShareVolume(identity, clampVolume(percent).toUInt())

    // Removal needs the same right as a server mute (`MUTE_PARTICIPANT`), and the server checks
    // rank for both.
    override fun setSoundboardMuted(userId: String, muted: Boolean) = core.setSoundboardMuted(userId, muted)

    override fun soundboardMuted(): Set<String> = core.soundboardMuted().toSet()

    override fun moderation(channelId: String): CallModeration =
        core.voiceModerationCaps(channelId).let { CallModeration(canServerMute = it.canServerMute, canRemove = it.canServerMute) }

    override fun rereadPresence(channelId: String) = core.rereadVoicePresence(channelId)

    override suspend fun serverMute(identity: String, mute: Boolean) = core.serverMute(identity, mute)

    override suspend fun removeFromCall(identity: String) = core.removeFromCall(identity)

    override fun meId(): String? = (core.session() as? SessionState.SignedIn)?.me?.id

    override fun diagnostics(): VoiceDiagnosticsView = core.voiceDiagnostics()

    override fun diagnosticsReport(): String = core.voiceDiagnosticsReport()

    override suspend fun refreshDiagnostics() = core.refreshVoiceDiagnostics()
}

/**
 * What a call needs from Android: the foreground service that keeps it alive, and what the system
 * said about the microphone. The app's is [AndroidCallPlatform]; the tests' is a fake.
 */
interface CallPlatform {
    /** Starts the service and returns whether a start was issued (Android may refuse one). */
    suspend fun start(room: String, micAllowed: Boolean, muted: Boolean, cameraOn: Boolean, onHold: Boolean): Boolean

    suspend fun stop()

    suspend fun updateMuted(muted: Boolean)

    /** The camera went on or off: the service's foreground type follows it. */
    suspend fun updateCamera(cameraOn: Boolean)

    /** The call went on or off hold: the notification says "On hold" with Resume. */
    suspend fun updateOnHold(onHold: Boolean) = Unit

    /** [CallService.micDowngraded]: the mic foreground type was refused after the start. */
    val micDowngraded: StateFlow<Boolean>

    /** [CallService.startsRefused]: a start that was taken, and then refused the foreground. */
    val startsRefused: StateFlow<Int> get() = MutableStateFlow(0)

    /** Where this device keeps the volumes set per person; null keeps them in memory only. */
    val volumes: ParticipantVolumeStorage? get() = null

    companion object {
        /** A platform with no call service: the tests that do not start one. */
        val None = object : CallPlatform {
            override suspend fun start(room: String, micAllowed: Boolean, muted: Boolean, cameraOn: Boolean, onHold: Boolean) = false
            override suspend fun stop() = Unit
            override suspend fun updateMuted(muted: Boolean) = Unit
            override suspend fun updateCamera(cameraOn: Boolean) = Unit
            override val micDowngraded: StateFlow<Boolean> = MutableStateFlow(false)
        }
    }
}

/** [CallPlatform] over [CallService] and this process (the app's one). */
class AndroidCallPlatform(private val context: Context) : CallPlatform {
    override val volumes: ParticipantVolumeStorage = PrefsParticipantVolumes(context)

    /** On the main thread, while the activity is visible (the store calls it from the join press). */
    override suspend fun start(room: String, micAllowed: Boolean, muted: Boolean, cameraOn: Boolean, onHold: Boolean): Boolean =
        withContext(UiDispatcher) { CallService.start(context, room, micAllowed, muted, cameraOn, onHold) }

    // All three go through the main thread one at a time (the store awaits each), so a start, a
    // stop and a mute update cannot reorder.
    override suspend fun stop() = withContext(UiDispatcher) { CallService.stop(context) }

    override suspend fun updateMuted(muted: Boolean) = withContext(UiDispatcher) { CallService.update(context, muted) }

    override suspend fun updateCamera(cameraOn: Boolean) =
        withContext(UiDispatcher) { CallService.updateCamera(context, cameraOn) }

    override suspend fun updateOnHold(onHold: Boolean) =
        withContext(UiDispatcher) { CallService.updateOnHold(context, onHold) }

    override val micDowngraded: StateFlow<Boolean> get() = CallService.micDowngraded

    override val startsRefused: StateFlow<Int> get() = CallService.startsRefused
}

/**
 * Where a call's audio can play: Telecom's routes while Telecom owns the current call
 * ([CallAudioOwnership]), otherwise the room's own audio handler ([CallAudioRoutes]), behind
 * functions so the store's tests need no SDK.
 */
class VoiceOutputs(
    private val switch: CallAudioRoutes?,
    private val ownership: CallAudioOwnership = CallAudioOwnership(),
    private val scope: CoroutineScope? = null,
    private val makeTelecom: (TelecomCallHandle, CoroutineScope) -> CallAudioRoutes = ::TelecomAudioRoutes,
) {
    private val lock = Any()
    private var telecomHandle: TelecomCallHandle? = null
    private var telecomRoute: CallAudioRoutes? = null

    /** What the last Telecom call's routes run in; ended when another call's take over. */
    private var telecomScope: CoroutineScope? = null
    private val changeEvents = MutableSharedFlow<Unit>(extraBufferCapacity = 1)

    /** Changes to the current call's outputs or selection. */
    val changes: Flow<Unit> = changeEvents

    init {
        scope?.let { running ->
            switch?.let { route ->
                running.launch { route.changes.collect { changeEvents.tryEmit(Unit) } }
            }
            running.launch {
                ownership.owner.collect { owner ->
                    if (owner != null) routesFor(owner)
                    changeEvents.tryEmit(Unit)
                }
            }
        }
    }

    private fun routesFor(owner: TelecomAudio): CallAudioRoutes = synchronized(lock) {
        val existing = telecomRoute
        if (existing != null && telecomHandle === owner.handle) return existing
        telecomScope?.cancel()
        val running = requireNotNull(scope) { "Telecom audio routes need a scope" }
        val during = CoroutineScope(running.coroutineContext + SupervisorJob(running.coroutineContext[Job]))
        telecomScope = during
        val made = makeTelecom(owner.handle, during)
        telecomHandle = owner.handle
        telecomRoute = made
        during.launch { made.changes.collect { changeEvents.tryEmit(Unit) } }
        made
    }

    private fun routes(): CallAudioRoutes? {
        val owner = ownership.owner.value ?: return switch
        return routesFor(owner)
    }

    fun available(): List<AudioOutputOption> =
        routes()?.available()?.map { AudioOutputOption(it.id, it.kind.toKit(), it.label) }.orEmpty()

    fun selectedId(): String? = routes()?.selected()?.id

    fun selectedKind(): app.semaphorechat.android.voice.AudioOutputKind? = routes()?.selected()?.kind

    fun select(id: String) {
        val route = routes() ?: return
        route.available().firstOrNull { it.id == id }?.let(route::select)
    }

    companion object {
        val None = VoiceOutputs(null)

        fun of(
            outputs: CallAudioRoutes?,
            ownership: CallAudioOwnership = CallAudioOwnership(),
            scope: CoroutineScope? = null,
        ): VoiceOutputs = if (outputs == null) None else VoiceOutputs(outputs, ownership, scope)
    }
}

private fun app.semaphorechat.android.voice.AudioOutputKind.toKit(): AudioOutputKind = when (this) {
    app.semaphorechat.android.voice.AudioOutputKind.BLUETOOTH -> AudioOutputKind.Bluetooth
    app.semaphorechat.android.voice.AudioOutputKind.WIRED -> AudioOutputKind.Wired
    app.semaphorechat.android.voice.AudioOutputKind.SPEAKER -> AudioOutputKind.Speaker
    app.semaphorechat.android.voice.AudioOutputKind.EARPIECE -> AudioOutputKind.Earpiece
}

/** The room a call is in: a voice channel's, or a DM's. */
sealed interface CallRoomRef

/** A room the app knows by its two ids: a channel's community and the channel. */
data class VoiceRoomRef(val communityId: String?, val channelId: String) : CallRoomRef

/** A DM or group DM's call: its room is the DM group. */
data class DmCallRef(val dmGroupId: String) : CallRoomRef

/** The call that ended on its own, with what core needs to join it again. */
data class EndedCall(val model: CallEndedModel, val room: CallRoomRef, val options: VoiceJoinOptions)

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

/** How the join of a call answered by the system ended ([VoiceStore.joinAnsweredDm]). */
enum class AnsweredJoin {
    /** In the call. */
    Joined,

    /** Refused, ended at once, or given up ([VoiceStore.leaveDm]). */
    Failed,

    /** The app is not on screen, so the call service could not take the microphone: nothing was joined. */
    NotVisible,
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

/** The call bar shows on every screen but the call's own, while a call is up. */
fun callBarVisible(route: Route, call: VoiceCallModel?): Boolean =
    call != null && route !is Route.Voice && route !is Route.DmCall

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

private fun joinMode(mode: VoiceJoinMode): JoinMode = when (mode) {
    VoiceJoinMode.NONE -> JoinMode.None
    VoiceJoinMode.LISTEN_ONLY -> JoinMode.ListenOnly
    VoiceJoinMode.FULL -> JoinMode.Full
}

private fun personName(displayName: String?, username: String): String =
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
                screenTrack = participant.screenShare?.trackSid,
                // Our own share is never drawn: a preview of the screen would only mirror itself.
                screenVideo = participant.screenShare
                    ?.takeIf { !participant.isSelf && screenWatched }
                    ?.let { videoSurface(it.trackSid) },
                cameraWatched = cameraWatched,
                screenWatched = screenWatched,
                picture = participant.user.avatarFileId,
                volumePercent = participant.volumePercent.toInt(),
                streamVolumePercent = participant.screenShareVolumePercent.toInt(),
                shareAudio = participant.screenShare != null && participant.screenShareAudio,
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
        sharing = view.local.screen == LocalShare.On,
        shareStarting = view.local.screen == LocalShare.Starting,
        mayShare = view.local.mayShare,
        shareError = (view.local.screen as? LocalShare.Failed)?.message,
        waitingFor = waitingFor.takeIf { view.room is VoiceRoom.Dm },
        onHold = onHold && view.room is VoiceRoom.Dm,
        hasSoundboard = view.room is VoiceRoom.Channel,
    )
}

/**
 * What a share from Android asks core for: the desktop's default size and rate (1080p at 30 fps,
 * `ShareSettings::default` in `semaphore-app/src/settings.rs`), and never audio. The SDK can
 * only send share audio mixed into the mic, which would break replay clips and the share-volume
 * slider; a separate share-audio track follows later.
 */
val ANDROID_SHARE_REQUEST = ScreenShareRequest(
    sourceId = null,
    resolution = ShareResolution.P1080,
    fps = 30u,
    audio = false,
)

/**
 * How long a replay retry waits at least when core said its time had not come (the wall clock
 * stepped back): enough that a disagreement between the clocks is not a busy loop.
 */
const val REPLAY_RETRY_RECHECK_MS = 250L

/** The call that ended, as the notice draws it; the room's name is the one the app last knew. */
fun voiceEndedModel(ended: VoiceEnded, roomName: String): CallEndedModel =
    CallEndedModel(roomName = roomName, whileReconnecting = ended.whileReconnecting)

/** The room ids core names for a call: a channel's (with its community), or a DM's. */
fun voiceRoomRef(room: VoiceRoom, communityId: String?): CallRoomRef = when (room) {
    is VoiceRoom.Channel -> VoiceRoomRef(room.communityId ?: communityId, room.channelId)
    is VoiceRoom.Dm -> DmCallRef(room.dmGroupId)
}

/**
 * Core's pre-join as the sheet draws it. [people] is `null` until the presence read has come
 * back; `users` is what it holds meanwhile (the fake server and the server agree it is empty).
 */
fun prejoinModel(
    view: VoicePreJoinView,
    micDenied: Boolean,
    time: (Long) -> String = { DateFormat.getTimeInstance(DateFormat.SHORT).format(Date(it)) },
): PrejoinModel {
    val loaded = when (view.state) {
        LoadState.Ready, is LoadState.Failed -> true
        LoadState.Loading -> false
    }
    val people = if (loaded) view.users.map { PersonItem(it.id, personName(it.displayName, it.username), avatarFileId = it.avatarFileId) } else null
    return PrejoinModel(
        roomName = view.channelName,
        people = people,
        mode = joinMode(view.mode),
        micDenied = micDenied,
        timedOutUntil = view.timedOutUntilMs?.let(time),
        elsewhere = view.connectedElsewhere,
    )
}

/** Core's failure class as the screens name it. */
fun JoinFailureClass.toKind(): JoinFailureKind = when (this) {
    JoinFailureClass.MEDIA_UNREACHABLE -> JoinFailureKind.MediaUnreachable
    JoinFailureClass.SERVER_UNREACHABLE -> JoinFailureKind.ServerUnreachable
    JoinFailureClass.PERMISSION -> JoinFailureKind.Permission
    JoinFailureClass.NOT_FOUND -> JoinFailureKind.NotFound
    JoinFailureClass.SESSION -> JoinFailureKind.Session
    JoinFailureClass.SERVER_ERROR -> JoinFailureKind.ServerError
    JoinFailureClass.UNKNOWN -> JoinFailureKind.Unknown
}

/** Core's word for a join that was given up: nothing failed, so nothing is said. */
private fun leftWhileJoining(failure: Throwable): Boolean =
    failure.message?.contains("the call was left while joining") == true

/**
 * The alert for a join that threw [failure]. Core classifies a failed join and keeps it as
 * `last_failure`; one that changed since [before] (read just before the join) is this join's.
 * A join that failed before core got to it (or was superseded) keeps only its own words.
 */
fun joinFailureNotice(failure: Throwable, before: JoinFailure?, after: JoinFailure?): JoinFailureNotice =
    JoinFailureNotice(
        kind = after?.takeIf { it != before }?.`class`?.toKind(),
        fallback = failure.message ?: "Couldn't join the call.",
    )

/**
 * The call details sheet's model, from core's debug view and the call on screen. The last failed
 * join keeps only its class and timing: its message goes into the copied report, redacted.
 */
fun callDetailsModel(view: VoiceDiagnosticsView, call: VoiceCallModel?): CallDetailsModel = CallDetailsModel(
    call = call,
    status = callStatus(view.status),
    serverHost = serverHostShown(view.serverHost),
    media = view.media?.let { media ->
        CallMediaDetails(
            candidateTypes = media.candidateTypes,
            rttMs = media.rttMs?.toInt(),
            packetLossPct = media.packetLossPct,
            jitterMs = media.jitterMs?.toInt(),
            sending = media.sending?.let { Triple(it.width.toInt(), it.height.toInt(), it.fps.toInt()) },
            audioCodec = media.audioCodec,
            bitrateInKbps = media.bitrateInKbps?.toInt(),
            bitrateOutKbps = media.bitrateOutKbps?.toInt(),
        )
    },
    lastFailure = view.lastFailure?.let {
        FailedJoinDetails(it.`class`.toKind(), it.durationMs.toLong(), it.atMs.toLong())
    },
    events = view.events.map { CallDetailsEvent(it.atMs.toLong(), it.message) },
)

/** How often the open call details sheet asks the engine for fresh numbers (desktop's rate). */
const val DETAILS_REFRESH_MS = 1_000L

/** How long an answer waits to hear that its call is still on. */
const val ANSWER_CHECK_MS = 8_000L

const val SERVICE_REFUSED = "Android would not keep the call running, so it was left."

const val ANSWER_UNCHECKED = "Couldn't check that the call is still on."

/**
 * The app's voice state over core: this call, the pre-join sheet, the call that ended, and the
 * controls that drive core. Core's `ViewChanged(Voice)` re-reads its view; every command re-reads
 * after it returns, so the screens and the notification agree with core at once.
 *
 * Core is the truth: mute, deafen, the join mode and the call's end are all read back from it
 * rather than guessed here.
 *
 * Threads: the store's state is touched only on [dispatcher], one thread at a time. Public
 * methods launch onto it instead of mutating inline, so the UI (main), core's events and the
 * call service's callbacks never race on it. The flows it exposes are safe to read anywhere.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class VoiceStore(
    private val core: VoiceCore,
    events: Flow<CoreEvent>,
    scope: CoroutineScope,
    private val platform: CallPlatform = CallPlatform.None,
    private val outputs: VoiceOutputs = VoiceOutputs.None,
    private val audioOwnership: CallAudioOwnership = CallAudioOwnership(),
    private val voiceHost: VoiceHost = VoiceHost(scope) { },
    private val dispatcher: CoroutineDispatcher = Dispatchers.Default.limitedParallelism(1),
    /** The device gives the app the CAMERA permission (the camera button asks when it does not). */
    private val cameraAllowed: () -> Boolean = { true },
    /** A video track's frames by its sid; null when the track is not subscribed yet. */
    private val videoSurface: (String) -> VideoSurface? = { null },
    /** The wall clock core's `replay_retry_at_ms` is on (core's SystemClock in the app). */
    private val clockMs: () -> Long = System::currentTimeMillis,
    /** Whether the app is visible: a foreground service may be started only then. */
    private val inForeground: () -> Boolean = { true },
    /** Where changes to the watched streams are logged (`SemaphoreWatch` in the app). */
    private val watchLog: (String) -> Unit = {},
    /** Settings > Voice & video, for the input mode the call bar draws and holds. */
    private val mediaSettings: StateFlow<MediaSettings>? = null,
    /** The engine's own controls (the push-to-talk gate, the camera flip); [VoiceEngineControls.None] in a test. */
    private val engineControls: VoiceEngineControls = VoiceEngineControls.None,
) {
    private val work: CoroutineScope = scope + dispatcher

    private val callState = MutableStateFlow<VoiceCallModel?>(null)
    private val endedState = MutableStateFlow<EndedCall?>(null)
    private val prejoinState = MutableStateFlow<PrejoinModel?>(null)
    private val joinErrorState = MutableStateFlow<JoinFailureNotice?>(null)
    private val detailsState = MutableStateFlow<CallDetailsModel?>(null)

    val call: StateFlow<VoiceCallModel?> = callState.asStateFlow()
    val ended: StateFlow<EndedCall?> = endedState.asStateFlow()

    /** The sheet's model, or null while it is closed (or the join it started is on its way). */
    val prejoin: StateFlow<PrejoinModel?> = prejoinState.asStateFlow()
    val joinError: StateFlow<JoinFailureNotice?> = joinErrorState.asStateFlow()

    /** The call details sheet's model while it is open; null while it is closed. */
    val details: StateFlow<CallDetailsModel?> = detailsState.asStateFlow()
    val micDowngraded: StateFlow<Boolean> get() = platform.micDowngraded

    /** The engine gave up publishing the mic (#1481). */
    val micUnpublished: StateFlow<Boolean> get() = engineControls.micUnpublished

    /** Where a joined (or retried) call opens: the app pushes `Route.Voice` or `Route.DmCall`. */
    @Volatile
    var onJoined: (CallRoomRef) -> Unit = {}

    /** A call that was answered is over: nothing was joined, and the app says so. */
    @Volatile
    var onCallOver: () -> Unit = {}

    private var prejoinRoom: VoiceRoomRef? = null

    /**
     * A DM call the header (or a ring's Answer) asked to join: its room and name, and whether with
     * video. [answer]: to a ring, so it joins only a call that is still on ([answerIsLive]).
     */
    private data class DmJoin(val room: DmCallRef, val name: String, val video: Boolean, val answer: Boolean = false)

    private var dmJoin: DmJoin? = null

    /**
     * Whether that DM's call is joined or being joined. One that only waits for the permission
     * dialog doesn't count: its answer may never come (the activity closed), so a press replaces it.
     */
    fun holdsDm(dmGroupId: String): Boolean {
        val room = DmCallRef(dmGroupId)
        return this.room.value == room || attempt.value?.room == room
    }

    /** What the failed-join alert's Retry tries again: a join (with its DM, if any), or a retry. */
    private sealed interface RetryTarget {
        data class Join(val dm: DmJoin?, val muted: Boolean, val micAllowed: Boolean) : RetryTarget
        data class Ended(val ended: EndedCall) : RetryTarget
    }

    private var retryTarget: RetryTarget? = null

    /** The latest join or retry, for the alert of a call the service would not take. */
    private var lastTarget: RetryTarget? = null

    /** The open details sheet's refresh loop; null while it is closed. */
    private var detailsLoop: Job? = null

    @Volatile
    private var currentRoom: CallRoomRef? = null

    private val roomState = MutableStateFlow<CallRoomRef?>(null)

    /** The room the call is in or joining, for the DM header's call state; null with no call. */
    val room: StateFlow<CallRoomRef?> = roomState.asStateFlow()

    /** Telecom's controller, set by the session when Telecom is on; null keeps DM calls off Telecom. */
    @Volatile
    var telecom: TelecomCallController? = null
        set(value) {
            field = value
            holdJob?.cancel()
            holdJob = value?.let { controller ->
                work.launch { controller.onHold.collect { refresh() } }
            }
        }
    private var holdJob: Job? = null

    /** The name of the room the call is in (the sheet's own name is the sheet's, not the call's). */
    @Volatile
    private var callRoomName = ""
    @Volatile
    private var lastMicAllowed = true

    /** Whether the DM call in the room was started with video, for Telecom's call. */
    @Volatile
    private var callVideo = false

    /** What the held DM call's mute and deafen were before its hold, while that call is the one in the room. */
    private var heldBefore: Pair<String, MuteState>? = null

    /** The join on its way, from the press until core answered; null when none is. */
    private val attempt = MutableStateFlow<JoinAttempt?>(null)
    private val joining: Boolean get() = attempt.value != null

    /** The answered call's join while it waits for the one on its way. */
    private var waiting: JoinAttempt? = null

    /** One join. [left]: the call was hung up meanwhile, so the join must not go through. */
    private class JoinAttempt(val room: CallRoomRef) {
        val hungUp = CompletableDeferred<Unit>()
        val left: Boolean get() = hungUp.isCompleted

        /** An answer, shown as connecting while the server is asked whether its call is still on. */
        var answering = false

        fun leave() {
            hungUp.complete(Unit)
        }
    }

    /** The answer to show as connecting: core knows of no call until its join begins. */
    private val answering: JoinAttempt? get() = attempt.value?.takeIf { it.answering && !it.left }

    /** The join a sheet button asked for, waiting on the permission dialog (survives a rotation). */
    private var pendingJoinMuted: Boolean? = null

    /** The mic button asked for the permission in a listen-only call. */
    private var pendingMic = false

    /** The camera button asked for the CAMERA permission; the answer turns the camera on. */
    private var pendingCamera = false

    /** The ended notice the user dismissed: a re-read of the same view does not bring it back. */
    private var dismissed: EndedCall? = null

    /** A service start the app was not visible for: made at the next foreground, if the call is up. */
    private var deferredStart: ServiceStart? = null

    private data class ServiceStart(val room: String, val micAllowed: Boolean, val muted: Boolean)

    /** What the last read said the notification should show (so it is updated only on changes). */
    private var notifiedMuted: Boolean? = null

    /** What the last read said the camera was, for the service's foreground type. */
    private var notifiedCamera: Boolean? = null

    /** What the last read said about hold, for the notification. */
    private var notifiedOnHold: Boolean? = null

    /**
     * The streams the user watches. Held here, for the process, not in the call screen: an
     * activity recreation (a configuration change) keeps every watch.
     */
    private val watches = CallWatches(watchLog)

    /** The demands last handed to core, so a recomposition with the same tiles is not an FFI call. */
    private var lastDemands: List<VideoDemand> = emptyList()

    /**
     * Whether core must be handed [lastDemands] again: every (re)join's engine starts with none,
     * and the screen does not ask again for tiles it already showed.
     */
    private var demandsStale = false

    /** The status of the last read: a move into CONNECTING starts a (re)join, whose engine starts empty. */
    private var lastStatus: VoiceStatus? = null

    /** Settings > Voice & video's input mode, and whether the talk button is down now. */
    private var pushToTalkMode = mediaSettings?.value?.inputMode == InputMode.PushToTalk
    private var pushToTalkHeld = false

    /** The replay retry waiting, and the time core asked for it at. */
    private var replayRetry: Pair<ULong, Job>? = null

    /** Whether the last read saw a call up: only then does losing it stop the service. */
    private var inCall = false

    /** Telecom would not resume the held call; shown as the call's error until a Resume works. */
    private var resumeRefused = false

    /** Whether a [CallService] start was issued for the current call (stopped once, when it goes). */
    private var serviceUp = false

    /** The volumes kept per person on this device, pushed into core before every join. */
    private val volumes: ParticipantVolumeStorage = platform.volumes ?: MemoryParticipantVolumes()

    /**
     * The server signed in to (AppModel sets it, as it does the community-add store's): with our
     * user id, the account the kept volumes belong to.
     */
    @Volatile var server: String? = null

    /** The signed-in account's key for the kept volumes; null when not signed in. */
    private fun account(): String? {
        val server = server ?: return null
        val me = runCatching { core.meId() }.getOrNull() ?: return null
        return accountKey(server, me)
    }

    /** Someone's options sheet, while open; dropped when they leave the call. */
    private var sheet: ParticipantSheetState? = null

    /** The channel of the call we are in, for its moderation rights' change events. */
    @Volatile private var callChannelId: String? = null

    init {
        voiceHost.follow(events, { core.view().status })
        work.launch {
            events.filterIsInstance<CoreEvent.ViewChanged>()
                .filter { event ->
                    val view = event.view
                    view == ViewKey.Voice || (view is ViewKey.ChannelModeration && view.channelId == callChannelId)
                }
                .collectMerged { refresh() }
        }
        work.launch { refresh() }
        // Without its service the call dies, silently, once the app is off screen: say so instead.
        val refusedBefore = platform.startsRefused.value
        work.launch { platform.startsRefused.filter { it != refusedBefore }.collect { serviceRefused() } }
        // Route changes (a headset, Telecom's endpoint) update the bar's output and an open sheet.
        work.launch { outputs.changes.collect { if (callState.value != null) refresh() } }
        // The input mode is live: changing it in Settings updates the bar, and leaving push to
        // talk releases the talk button (the engine's gate follows too).
        mediaSettings?.let { settings ->
            work.launch {
                settings.collect { changed ->
                    val mode = changed.inputMode == InputMode.PushToTalk
                    if (mode == pushToTalkMode) return@collect
                    pushToTalkMode = mode
                    if (!mode) releasePushToTalk()
                    callState.value = callState.value?.copy(pushToTalk = mode, pushToTalkHeld = pushToTalkHeld)
                }
            }
        }
    }

    /**
     * The talk button went down, or came up (a pointer cancel or the bar leaving the screen comes
     * as a release). Only a call in push to talk with a usable mic holds the gate open.
     */
    fun setPushToTalkHeld(held: Boolean) {
        work.launch {
            val call = callState.value
            val wanted = held && pushToTalkMode && call != null &&
                call.status != CallStatus.Connecting && call.micAllowed && !micOff(call)
            if (wanted == pushToTalkHeld) return@launch
            pushToTalkHeld = wanted
            runCatching { AppLog.d(TAG, "push to talk ${if (wanted) "pressed" else "released"}") }
            engineControls.setPushToTalkHeld(wanted)
            callState.value = callState.value?.copy(pushToTalkHeld = wanted)
        }
    }

    /** Switches the camera the call captures from (a flip); the engine keeps it for the call. */
    fun switchCamera() {
        work.launch { engineControls.switchCamera() }
    }

    private fun releasePushToTalk() {
        if (!pushToTalkHeld) return
        pushToTalkHeld = false
        runCatching { AppLog.d(TAG, "push to talk released") }
        engineControls.setPushToTalkHeld(false)
        callState.value = callState.value?.copy(pushToTalkHeld = false)
    }

    /** The room the app is in, for the call bar to open and for a retry. */
    fun currentRoom(): CallRoomRef? = currentRoom

    /** The room's name, for Telecom's call when the room we joined is a DM's. */
    fun currentRoomName(): String = callRoomName

    /** Whether the DM call was started with video, for Telecom's call. */
    fun currentRoomVideo(): Boolean = callVideo

    /** The others in the published room; 0 while a join moves us to another room. */
    fun othersInPublishedRoom(): Int =
        if (currentRoom() == room.value) {
            ((callState.value?.participants?.size ?: 1) - 1).coerceAtLeast(0)
        } else {
            0
        }

    /** Keeps the room the audio owner sees in step with the store's, before any connect. */
    private fun publishRoom(room: CallRoomRef?) {
        roomState.value = room
        audioOwnership.room(room)
    }

    /**
     * Opens the pre-join sheet for a voice channel, reading core's pre-join now. [micDenied] is
     * [VoicePermissionState.micDenied]: false until the system says it won't ask again, so a
     * first call offers the full join and asks on the press.
     */
    fun openPrejoin(communityId: String, channelId: String, micDenied: Boolean) {
        work.launch {
            joinErrorState.value = null
            dmJoin = null
            prejoinRoom = VoiceRoomRef(communityId, channelId)
            val view = runCatching { core.prejoin(communityId, channelId) }.getOrNull() ?: return@launch
            prejoinState.value = prejoinModel(view, micDenied)
        }
    }

    /** The sheet closed. A join already on its way still finishes and opens the call. */
    fun dismissPrejoin() {
        work.launch {
            if (joining) return@launch
            prejoinState.value = null
            prejoinRoom = null
            joinErrorState.value = null
        }
    }

    /**
     * A join button was pressed: decides with [voiceJoinDecision] and, for a join, starts it.
     * Returns the decision; [VoiceJoinDecision.RequestPermissions] means the caller shows the
     * permission dialog (the choice is kept here until [permissionResult]).
     */
    fun pressJoin(muted: Boolean, permissions: VoicePermissionState): VoiceJoinDecision {
        val sheet = prejoinState.value
        val decision = voiceJoinDecision(sheet?.mode ?: JoinMode.None, permissions, muted)
        when (decision) {
            is VoiceJoinDecision.Join -> joinPrejoin(decision.muted, decision.micAllowed)
            VoiceJoinDecision.ListenOnly -> joinPrejoin(muted = true, micAllowed = false)
            VoiceJoinDecision.RequestPermissions -> requestJoin(muted)
        }
        return decision
    }

    /**
     * The DM header's call button, or a ring's Join or Answer: joins that DM's call (a DM has no
     * pre-join sheet, as on the web), asking for the microphone first as a sheet's join does.
     * [video] turns the camera on once joined, when the camera is allowed. Joining while in
     * another call moves you (core leaves it first).
     */
    fun pressDmJoin(
        dmGroupId: String,
        name: String,
        video: Boolean,
        permissions: VoicePermissionState,
        held: Boolean = false,
        answer: Boolean = false,
    ): VoiceJoinDecision {
        val decision = voiceJoinDecision(JoinMode.Full, permissions, muted = held)
        work.launch {
            if (joining) {
                runCatching { AppLog.i("SemaphoreVoice", "a DM call join is already on its way") }
                return@launch
            }
            // A press the dialog never answered gives way to this one.
            pendingJoinMuted = null
            prejoinState.value = null
            prejoinRoom = null
            dmJoin = DmJoin(DmCallRef(dmGroupId), name, video, answer)
            when (decision) {
                is VoiceJoinDecision.Join -> join(decision.muted, decision.micAllowed)
                VoiceJoinDecision.ListenOnly -> join(muted = true, micAllowed = false)
                VoiceJoinDecision.RequestPermissions -> pendingJoinMuted = held
            }
        }
        return decision
    }

    /**
     * Joins a DM's call the system answered (a headset, car or watch, through Telecom): the app is
     * on screen and the microphone is granted, so nothing is asked, whatever Bluetooth's permission
     * says, and no join is left waiting for a dialog. After a join already on its way, not instead
     * of it. Unlike a press, it joins only once the call service has started (with the microphone).
     * [held]: the system put the call on hold already, so it starts muted.
     */
    suspend fun joinAnsweredDm(
        dmGroupId: String,
        name: String,
        video: Boolean,
        micAllowed: Boolean,
        held: Boolean = false,
    ): AnsweredJoin = work.async {
        val room = DmCallRef(dmGroupId)
        val mine = JoinAttempt(room)
        waiting = mine
        attempt.first { it == null }
        if (waiting === mine) waiting = null
        when {
            mine.left -> return@async AnsweredJoin.Failed
            currentRoom == room && callState.value != null -> return@async AnsweredJoin.Joined
        }
        pendingJoinMuted = null
        prejoinState.value = null
        prejoinRoom = null
        dmJoin = DmJoin(room, name, video, answer = true)
        join(muted = !micAllowed || held, micAllowed = micAllowed, answered = mine)
    }.await()

    /**
     * Leaves [dmGroupId]'s call, or gives up its join: one on its way is not finished (nobody
     * enters an empty DM call, which would ring the caller back), and one waiting for the
     * permission dialog is forgotten. Any other call stays.
     */
    fun leaveDm(dmGroupId: String) {
        work.launch {
            val room = DmCallRef(dmGroupId)
            val left = attempt.value?.takeIf { it.room == room }
            listOfNotNull(attempt.value, waiting).filter { it.room == room }.forEach { it.leave() }
            if (!joining && pendingJoinMuted != null && dmJoin?.room == room) {
                pendingJoinMuted = null
                dmJoin = null
            }
            if ((core.view().room as? VoiceRoom.Dm)?.dmGroupId != dmGroupId) return@launch
            runCatching { core.leave() }
            refresh()
            stopServiceUnlessJoinedAgain(left)
        }
    }

    /**
     * A leave is over. Core frees the room at once and takes its time for the rest, so another
     * call may be joined or joining by now: the service is that call's then. [left] is the join
     * that was left, if it was still on its way.
     */
    private suspend fun stopServiceUnlessJoinedAgain(left: JoinAttempt?) {
        val next = attempt.value
        if (callState.value == null && (next == null || next === left)) stopService()
    }

    /** Keeps the join the pressed button asked for while the permission dialog is up. */
    fun requestJoin(muted: Boolean) {
        work.launch { pendingJoinMuted = muted }
    }

    /** The mic button of a listen-only call asked for the microphone permission. */
    fun requestMic() {
        work.launch { pendingMic = true }
    }

    /** The camera button asked for the CAMERA permission (see [cameraButtonAction]). */
    fun requestCamera() {
        work.launch { pendingCamera = true }
    }

    /** The CAMERA dialog answered: the pending camera request turns the camera on when granted. */
    fun cameraPermissionResult(granted: Boolean) {
        work.launch {
            val wanted = pendingCamera
            pendingCamera = false
            if (wanted && granted) setCamera(true)
        }
    }

    /** Turns the camera on or off, as core reports what it is now. */
    fun toggleCamera() {
        work.launch { setCamera(core.view().local.camera != LocalShare.On) }
    }

    private suspend fun setCamera(on: Boolean) {
        runCatching { core.setCamera(on) }
        refresh()
    }

    /**
     * The system's capture dialog said yes and left its consent for the engine
     * ([app.semaphorechat.android.voice.ScreenConsent]): share the screen. Core shows the share
     * starting, then on, or failed with why.
     */
    fun startScreenShare() {
        work.launch {
            runCatching { core.startScreenShare(ANDROID_SHARE_REQUEST) }
            refresh()
        }
    }

    fun stopScreenShare() {
        work.launch {
            runCatching { core.stopScreenShare() }
            refresh()
        }
    }

    /**
     * Keeps one timer for core's `replay_retry_at_ms`, as the desktop host does
     * (`semaphore-app/src/root/replay.rs`, `schedule_replay_retry`): at that time it calls
     * `retry_replay`; if core still holds the same time afterwards (it said "too early"), it
     * waits again. A new time replaces the timer; none cancels it.
     */
    private fun scheduleReplayRetry(at: ULong?, recheck: Boolean = false) {
        if (!recheck && at == replayRetry?.first) return
        replayRetry?.second?.cancel()
        replayRetry = null
        if (at == null) return
        val wait = (at.toLong() - clockMs()).coerceAtLeast(if (recheck) REPLAY_RETRY_RECHECK_MS else 0L)
        replayRetry = at to work.launch {
            delay(wait)
            runCatching { core.retryReplay() }
            val now = runCatching { core.view().replayRetryAtMs }.getOrNull()
            if (now == at) {
                replayRetry = null
                scheduleReplayRetry(at, recheck = true)
            } else {
                // Cleared first, so this refresh does not cancel the job it runs in.
                replayRetry = null
                refresh()
            }
        }
    }

    /**
     * The tiles on screen: core subscribes exactly these tracks, and pauses every other video
     * track. The grid calls this on layout and scroll; an unchanged set is not sent again.
     */
    fun setVideoDemands(tiles: List<VideoTileRequest>) {
        work.launch {
            val demands = tiles.map {
                VideoDemand(
                    trackSid = it.trackSid,
                    widthPx = it.widthPx.toUInt(),
                    heightPx = it.heightPx.toUInt(),
                    focused = it.focused,
                )
            }
            if (demands == lastDemands) return@launch
            lastDemands = demands
            runCatching { core.setVideoDemands(demands) }
        }
    }

    /**
     * Watch ([on]) or Stop watching someone's camera or screen share, by their user id: core then
     * receives it (and a screen's audio), or stops. Someone no longer in the call is ignored, and
     * so is a Watch of a stream they have not published: a watch is for a stream that is there,
     * not one that may start later (that would download it without its own Watch).
     */
    fun setWatching(personId: String, kind: StreamKind, on: Boolean) {
        work.launch {
            val person = core.view().participants.firstOrNull { it.user.id == personId && !it.isSelf }
                ?: return@launch
            if (on) {
                val published = when (kind) {
                    StreamKind.Camera -> person.camera != null
                    StreamKind.Screen -> person.screenShare != null
                }
                if (!published) return@launch
            }
            watches.set(person.identity, if (kind == StreamKind.Camera) WatchKind.CAMERA else WatchKind.SCREEN, on)
            refresh()
        }
    }

    /**
     * The permission dialog answered. A pending join starts: with the mic when [micGranted],
     * listening only otherwise. A pending mic request turns the mic on when granted. An answer
     * with nothing pending (a dialog the store did not ask for) does nothing.
     */
    fun permissionResult(micGranted: Boolean) {
        work.launch {
            val muted = pendingJoinMuted
            if (muted != null) {
                pendingJoinMuted = null
                if (micGranted) join(muted, micAllowed = true) else join(muted = true, micAllowed = false)
                return@launch
            }
            if (pendingMic) {
                pendingMic = false
                if (micGranted) enableMic()
            }
        }
    }

    /** The join a sheet button starts. */
    fun joinPrejoin(muted: Boolean, micAllowed: Boolean) {
        work.launch { join(muted, micAllowed) }
    }

    /** [answered]: the attempt of a call the system answered ([joinAnsweredDm]), which needs the call service first. */
    private suspend fun join(muted: Boolean, micAllowed: Boolean, answered: JoinAttempt? = null): AnsweredJoin {
        val dm = dmJoin
        val room: CallRoomRef = dm?.room ?: prejoinRoom ?: return AnsweredJoin.Failed
        if (joining) return AnsweredJoin.Failed
        val mine = answered ?: JoinAttempt(room)
        attempt.value = mine
        lastTarget = RetryTarget.Join(dm, muted, micAllowed)
        val answer = dm?.takeIf { it.answer }
        // In another call: that one goes on, under its own service, until this answer's is known to be on.
        val moving = callState.value != null
        if (answer != null && moving && !answerIsLive(answer, mine, muted, micAllowed)) {
            attempt.value = null
            dmJoin = null
            // The other call may have ended meanwhile, and left its service to this join.
            publishRoom(currentRoom)
            refresh()
            stopServiceUnlessJoinedAgain(mine)
            return AnsweredJoin.Failed
        }
        val name = dm?.name ?: prejoinState.value?.roomName.orEmpty()
        val video = dm?.video == true
        // Before anything shows a join: without the service there is none.
        if (answered != null && !startService(name, micAllowed, muted)) {
            attempt.value = null
            dmJoin = null
            deferredStart = null
            return if (inForeground()) AnsweredJoin.Failed else AnsweredJoin.NotVisible
        }
        val previous = Triple(callRoomName, lastMicAllowed, callVideo)
        // The room, its name and video are set before the feed sees the room: Telecom gets them
        // at once, while the join itself runs on.
        callRoomName = name
        lastMicAllowed = micAllowed
        callVideo = video
        publishRoom(room)
        joinErrorState.value = null
        val endedBefore = endedState.value ?: dismissed
        endedState.value = null
        dismissed = null
        prejoinState.value = prejoinState.value?.copy(joiningMuted = muted)
        // The service first, from the press (the app is visible), so the call is kept alive and
        // core stays connected for the whole connect.
        if (answered == null) startService(name, micAllowed, muted)
        var joinsMuted = muted
        var live = true
        if (answer != null && !moving) {
            // Core holds the mute from the press, so one made while the server is asked counts.
            runCatching { core.setMuted(muted) }
            mine.answering = true
            refresh()
            live = answerIsLive(answer, mine, muted, micAllowed)
            if (live && !serviceUp && !inForeground()) {
                // No service took the press and the app is off screen: a call joined now would freeze.
                live = false
                refuseAnswer(answer, muted, micAllowed, SERVICE_REFUSED)
            }
            joinsMuted = !micAllowed || core.view().muted
            if (!live) dismissed = endedBefore
        }
        val options = VoiceJoinOptions(muted = joinsMuted, deafened = false)
        val before = lastFailure()
        val result = runCatching {
            if (!live) throw AnswerNotJoined()
            check(!mine.left) { "the call was left before its join" }
            joinRoom(room, options)
        }
        // Left while core was joining, too early or too late for core to have stopped it.
        if (mine.left && result.isSuccess) runCatching { core.leave() }
        attempt.value = null
        dmJoin = null
        val failure = result.exceptionOrNull()
        if (failure != null || mine.left) {
            callRoomName = previous.first
            lastMicAllowed = previous.second
            callVideo = previous.third
            // A call that was hung up did not fail: nothing to say, nothing to retry. An answer that
            // was not joined has said why.
            if (failure != null && failure !is AnswerNotJoined && !mine.left && !leftWhileJoining(failure)) {
                retryTarget = RetryTarget.Join(dm, muted, micAllowed)
                joinErrorState.value = joinFailureNotice(failure, before, lastFailure())
            }
            prejoinState.value = prejoinState.value?.copy(joiningMuted = null)
            publishRoom(currentRoom)
            refresh()
            // Another call may still be up (the join failed before leaving it), or be joining by
            // now: keep its service.
            stopServiceUnlessJoinedAgain(mine)
            return AnsweredJoin.Failed
        }
        currentRoom = room
        runCatching { AppLog.d(TAG, "call connection created ${callRoomFields(room)}") }
        prejoinState.value = null
        prejoinRoom = null
        notifiedMuted = null
        notifiedOnHold = null
        refresh()
        // The call ended before this read: no service and no call screen for a call that is gone.
        if (callState.value == null) {
            stopService()
            return AnsweredJoin.Failed
        }
        // A video call: the camera once in, if it may be used (its button asks otherwise).
        if (dm?.video == true && cameraAllowed()) setCamera(true)
        onJoined(room)
        return AnsweredJoin.Joined
    }

    /**
     * An answer joins a call that is still on, and nothing else (joining an empty DM call rings the
     * other side back). The server is asked, since a ring held here can be older than the call's
     * end. When it can't say, nothing is joined and the failed-join alert offers Retry. A hang-up
     * doesn't wait for the answer.
     */
    private suspend fun answerIsLive(dm: DmJoin, mine: JoinAttempt, muted: Boolean, micAllowed: Boolean): Boolean {
        val asking = work.async { runCatching { core.dmCallHasOthers(dm.room.dmGroupId) }.getOrNull() }
        val asked = withTimeoutOrNull(ANSWER_CHECK_MS) {
            select<Boolean?> {
                mine.hungUp.onAwait { null }
                asking.onAwait { it }
            }
        }
        asking.cancel()
        if (mine.left) return false
        when (asked) {
            true -> return true
            false -> onCallOver()
            null -> refuseAnswer(dm, muted, micAllowed, ANSWER_UNCHECKED)
        }
        return false
    }

    /** An answer that joined nothing, for [why]: the failed-join alert, whose Retry asks again. */
    private fun refuseAnswer(dm: DmJoin, muted: Boolean, micAllowed: Boolean, why: String) {
        retryTarget = RetryTarget.Join(dm, muted, micAllowed)
        joinErrorState.value = JoinFailureNotice(kind = null, fallback = why)
    }

    /** The answer's call is over, or could not be checked: said already, and nothing was joined. */
    private class AnswerNotJoined : Exception()

    private suspend fun joinRoom(room: CallRoomRef, options: VoiceJoinOptions) {
        applyKeptVolumes()
        joinRoomNow(room, options)
    }

    /** Before any join: the volumes kept per person, as desktop's `prepare_join` does. */
    private fun applyKeptVolumes() {
        runCatching { volumes.soundboardMuted() }.getOrDefault(emptySet()).forEach { core.setSoundboardMuted(it, true) }
        val account = account() ?: return
        val kept = runCatching { volumes.load(account) }.getOrDefault(ParticipantVolumes())
        kept.user.forEach { (id, percent) -> core.setParticipantVolume(id, percent) }
        kept.stream.forEach { (id, percent) -> core.setScreenShareVolume(id, percent) }
    }

    private suspend fun joinRoomNow(room: CallRoomRef, options: VoiceJoinOptions) = when (room) {
        is VoiceRoomRef -> core.join(room.channelId, options)
        is DmCallRef -> core.joinDm(room.dmGroupId, options)
    }

    // ---- Someone's options in the call (ParticipantSheet). ----

    /** Opens the options sheet on [id]: a tap of their tile, or a long press of any of theirs. */
    fun openParticipant(id: String) {
        work.launch {
            sheet = ParticipantSheetState(id)
            // Who joined since presence was last read has no `canModerate` yet.
            callChannelId?.let { core.rereadPresence(it) }
            publishSheet()
        }
    }

    fun closeParticipant() {
        work.launch {
            if (sheet == null) return@launch
            sheet = null
            publishSheet()
        }
    }

    /** A volume while the slider moves: heard at once, kept by [saveVolume]. */
    fun setVolume(id: String, percent: Int) {
        work.launch { core.setParticipantVolume(id, clampVolume(percent)) }
    }

    /** Keeps the volume [id] now has (the slider let go). */
    fun saveVolume(id: String) {
        work.launch {
            val now = participant(id)?.volumePercent?.toInt() ?: return@launch
            val account = account() ?: return@launch
            runCatching { volumes.saveUser(account, id, now) }
        }
    }

    fun setStreamVolume(id: String, percent: Int) {
        work.launch { core.setScreenShareVolume(id, clampVolume(percent)) }
    }

    fun saveStreamVolume(id: String) {
        work.launch {
            val now = participant(id)?.screenShareVolumePercent?.toInt() ?: return@launch
            val account = account() ?: return@launch
            runCatching { volumes.saveStream(account, id, now) }
        }
    }

    /** "Mute for me": silence, or back to 100% (desktop's and the web's toggle), kept at once. */
    fun setMutedForMe(id: String, muted: Boolean) {
        val percent = if (muted) 0 else 100
        work.launch {
            core.setParticipantVolume(id, percent)
            val account = account() ?: return@launch
            runCatching { volumes.saveUser(account, id, percent) }
        }
    }

    /** "Mute soundboard": heard at once (a playing sound too), and kept on this device. */
    fun setSoundboardMuted(id: String, muted: Boolean) {
        work.launch {
            core.setSoundboardMuted(id, muted)
            runCatching { volumes.saveSoundboardMuted(id, muted) }
        }
    }

    /** A moderator's server mute or unmute: the sheet closes once it went through. */
    fun serverMute(id: String, mute: Boolean) {
        work.launch {
            val name = participantName(id)
            sheet = sheet?.takeIf { it.id == id }?.copy(muteError = null)
            publishSheet()
            val failure = runCatching { core.serverMute(id, mute) }.exceptionOrNull()
            if (sheet?.id != id) return@launch
            // The server's reason when it gave one ("You can only server mute someone you outrank").
            sheet = if (failure != null) sheet?.copy(muteError = coreErrorText(failure) ?: serverMuteError(name, mute)) else null
            publishSheet()
        }
    }

    /** "Remove from call" pressed: the confirm comes up. */
    fun askRemove(id: String) {
        work.launch {
            sheet = sheet?.takeIf { it.id == id }?.copy(removal = RemovalState()) ?: return@launch
            publishSheet()
        }
    }

    fun cancelRemove() {
        work.launch {
            val current = sheet ?: return@launch
            if (current.removal?.busy == true) return@launch
            sheet = current.copy(removal = null)
            publishSheet()
        }
    }

    /** The confirm's Remove: the sheet closes once the server took them out, or says why not. */
    fun confirmRemove() {
        work.launch {
            val current = sheet ?: return@launch
            val removal = current.removal
            if (removal == null || removal.busy) return@launch
            val id = current.id
            val name = participantName(id)
            sheet = current.copy(removal = RemovalState(busy = true))
            publishSheet()
            val failure = runCatching { core.removeFromCall(id) }.exceptionOrNull()
            if (sheet?.id != id) return@launch
            sheet = if (failure != null) {
                sheet?.copy(removal = RemovalState(error = coreErrorText(failure) ?: removeError(name)))
            } else {
                null
            }
            publishSheet()
        }
    }

    /** An unanswered Remove confirm goes once you may no longer remove them. */
    private fun dropStaleRemove(model: VoiceCallModel?, moderation: CallModeration) {
        val open = sheet ?: return
        val removal = open.removal ?: return
        if (removal.busy || removal.error != null) return
        val person = model?.participants?.firstOrNull { it.id == open.id } ?: return
        if (!showsRemove(person, moderation)) sheet = open.copy(removal = null)
    }

    private fun participant(id: String) = core.view().participants.firstOrNull { it.identity == id }

    private fun participantName(id: String): String =
        callState.value?.participants?.firstOrNull { it.id == id }?.name ?: "them"

    private fun publishSheet() {
        callState.value = callState.value?.copy(sheet = sheet)
    }

    /** Mute or unmute, as core decides: a moderator's mute refuses the unmute. While on hold, this resumes. */
    fun toggleMute() {
        work.launch {
            if (resumeIfHeld()) return@launch
            val view = core.view()
            if (!view.muted && view.serverMuted) return@launch
            runCatching { core.setMuted(!view.muted) }
            refresh()
        }
    }

    /** Deafen or undeafen: core mutes the mic with it, and the server hears of it too. While on hold, this resumes. */
    fun toggleDeafen() {
        work.launch {
            if (resumeIfHeld()) return@launch
            // No call to deafen yet, and the join starts undeafened.
            val view = core.view()
            if (answering != null && view.status == VoiceStatus.DISCONNECTED) return@launch
            val deafened = view.deafened
            runCatching { core.setDeafened(!deafened) }
            refresh()
        }
    }

    /** Resume the held DM call: Telecom makes it active, then core's mute and deafen come back. */
    fun resumeHeld() {
        work.launch {
            val dm = (currentRoom as? DmCallRef)?.dmGroupId ?: telecom?.onHold?.value?.dmGroupId ?: return@launch
            telecom?.resume(dm)
        }
    }

    /** Telecom would not resume [dm]'s call ([shown]): the call screen says so until a Resume works or the hold ends. */
    fun resumeNotice(dm: String, shown: Boolean) {
        work.launch {
            resumeRefused = shown && (currentRoom as? DmCallRef)?.dmGroupId == dm
            refresh()
        }
    }

    /** Pressing mute or deafen while held resumes; true when it did, so the toggle is skipped. */
    private fun resumeIfHeld(): Boolean {
        if (callState.value?.onHold != true) return false
        val dm = (currentRoom as? DmCallRef)?.dmGroupId ?: telecom?.onHold?.value?.dmGroupId ?: return false
        telecom?.resume(dm)
        return true
    }

    /** Leave the call: core leaves the room, and the call service stops with it. */
    fun leave() {
        work.launch { leaveCall() }
    }

    /** [leave], returning once it is done: the call notification's Leave waits for it. */
    suspend fun leaveAndWait() = work.async { leaveCall() }.await()

    private suspend fun leaveCall() {
        prejoinState.value = null
        prejoinRoom = null
        deferredStart = null
        val left = attempt.value
        // A join on its way is hung up, not failed.
        listOfNotNull(left, waiting).forEach { it.leave() }
        runCatching { core.leave() }
        refresh()
        stopServiceUnlessJoinedAgain(left)
    }

    private suspend fun serviceRefused() {
        if (attempt.value == null && callState.value == null) return
        serviceUp = false
        leaveCall()
        retryTarget = lastTarget
        joinErrorState.value = JoinFailureNotice(kind = null, fallback = SERVICE_REFUSED)
    }

    /** Retry a call that ended on its own, as core said it was left (same mute, same deafen). */
    fun retry() {
        work.launch {
            val ended = endedState.value ?: return@launch
            endedState.value = null
            dismissed = null
            joinErrorState.value = null
            if (joining) return@launch
            val mine = JoinAttempt(ended.room)
            attempt.value = mine
            lastTarget = RetryTarget.Ended(ended)
            val previous = Triple(callRoomName, lastMicAllowed, callVideo)
            callRoomName = ended.model.roomName
            callVideo = ended.room is DmCallRef && callVideo
            // Only while the app is visible; in the background it waits for the next foreground.
            // Deafened shuts the mic too, whatever the user's own mute says.
            startService(ended.model.roomName, lastMicAllowed, ended.options.muted || ended.options.deafened)
            publishRoom(ended.room)
            val before = lastFailure()
            val result = runCatching {
                check(!mine.left) { "the call was left before its join" }
                joinRoom(ended.room, ended.options)
            }
            // Left while core was joining, too early or too late for core to have stopped it.
            if (mine.left && result.isSuccess) runCatching { core.leave() }
            attempt.value = null
            val failure = result.exceptionOrNull()
            if (failure != null || mine.left) {
                callRoomName = previous.first
                lastMicAllowed = previous.second
                callVideo = previous.third
                // A call that was hung up did not fail: nothing to say, nothing to retry.
                if (failure != null && !mine.left && !leftWhileJoining(failure)) {
                    retryTarget = RetryTarget.Ended(ended)
                    joinErrorState.value = joinFailureNotice(failure, before, lastFailure())
                }
                publishRoom(currentRoom)
                refresh()
                if (callState.value == null) stopService()
                return@launch
            }
            currentRoom = ended.room
            runCatching { AppLog.d(TAG, "call connection created ${callRoomFields(ended.room)}") }
            notifiedMuted = null
            notifiedOnHold = null
            refresh()
            if (callState.value == null) {
                stopService()
                return@launch
            }
            onJoined(ended.room)
        }
    }

    /**
     * The app came to the foreground: a service start it had to put off is made now, and the call
     * is read again, so a permission changed in Settings shows at once (the camera button's label).
     */
    fun foregrounded() {
        work.launch {
            if (callState.value == null) return@launch
            runCatching { refresh() }
            val start = deferredStart ?: return@launch
            deferredStart = null
            if (callState.value != null) startService(start.room, start.micAllowed, start.muted)
        }
    }

    fun dismissEnded() {
        work.launch {
            dismissed = endedState.value ?: dismissed
            endedState.value = null
        }
    }

    /** The failed-join alert's Retry: the same join again, with the same mute and room. */
    fun retryJoin() {
        work.launch {
            val target = retryTarget ?: return@launch
            if (joining) return@launch
            retryTarget = null
            joinErrorState.value = null
            when (target) {
                is RetryTarget.Join -> {
                    if (target.dm != null) dmJoin = target.dm
                    join(target.muted, target.micAllowed)
                }
                is RetryTarget.Ended -> {
                    endedState.value = target.ended
                    retry()
                }
            }
        }
    }

    /**
     * Opens the call details sheet: core's debug view, refreshed with the engine's numbers every
     * [DETAILS_REFRESH_MS] while it is open (desktop's panel does the same).
     */
    fun openDetails() {
        work.launch {
            publishDetails()
            if (detailsLoop?.isActive == true) return@launch
            detailsLoop = work.launch {
                while (true) {
                    try {
                        core.refreshDiagnostics()
                    } catch (cancelled: CancellationException) {
                        throw cancelled
                    } catch (_: Exception) {
                        // A failed refresh keeps the last numbers; the loop tries again.
                    }
                    // The sheet was closed while the refresh was in flight: it stays closed.
                    if (!isActive || detailsLoop !== coroutineContext[Job]) return@launch
                    publishDetails()
                    delay(DETAILS_REFRESH_MS)
                }
            }
        }
    }

    fun closeDetails() {
        work.launch { closeDetailsNow() }
    }

    /**
     * The app went to the background: the open sheet stops asking for numbers, and a held talk
     * button is released (the same path as a mute), so no mic keeps sending under the service.
     */
    fun backgrounded() {
        work.launch {
            releasePushToTalk()
            closeDetailsNow()
        }
    }

    private fun closeDetailsNow() {
        detailsLoop?.cancel()
        detailsLoop = null
        detailsState.value = null
    }

    /**
     * Core's report for Copy report (core leaves out tokens, URLs, addresses and room ids), read
     * on the store's dispatcher; empty when core could not give one.
     */
    suspend fun detailsReport(): String = withContext(dispatcher) {
        try {
            core.diagnosticsReport()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            ""
        }
    }

    private fun publishDetails() {
        val view = runCatching { core.diagnostics() }.getOrNull() ?: return
        detailsState.value = callDetailsModel(view, callState.value)
    }

    private fun lastFailure(): JoinFailure? = runCatching { core.diagnostics()?.lastFailure }.getOrNull()

    fun dismissJoinError() {
        work.launch { joinErrorState.value = null }
    }

    /** The outputs the phone offers now (an empty list while the room's audio handler is idle). */
    fun audioOutputs(): List<AudioOutputOption> = outputs.available()

    fun selectedOutputId(): String? = outputs.selectedId()

    /** Emits when the call's output devices or its selection may have changed. */
    val outputChanges: Flow<Unit> get() = outputs.changes

    fun selectOutput(option: AudioOutputOption) {
        outputs.select(option.id)
        // The read of core's view is an FFI call: not on the caller's (main) thread.
        work.launch { refresh() }
    }

    /** The signed-in session ended: no call outlives it. */
    fun sessionEnded() {
        work.launch {
            // A join still on its way goes no further.
            listOfNotNull(attempt.value, waiting).forEach { it.leave() }
            stopService()
            prejoinState.value = null
            prejoinRoom = null
            endedState.value = null
            dismissed = null
            joinErrorState.value = null
            retryTarget = null
            detailsLoop?.cancel()
            detailsLoop = null
            detailsState.value = null
            pendingJoinMuted = null
            pendingMic = false
            pendingCamera = false
            lastDemands = emptyList()
            demandsStale = false
            currentRoom = null
            dmJoin = null
            callVideo = false
            heldBefore = null
            publishRoom(null)
            refresh()
        }
    }

    /**
     * Starts [CallService] for the call, while the app is visible; otherwise the start waits for
     * [foregrounded]. [serviceUp] is true only once a start was issued. Returns whether this one was.
     */
    private suspend fun startService(room: String, micAllowed: Boolean, muted: Boolean): Boolean {
        if (!inForeground()) {
            deferredStart = ServiceStart(room, micAllowed, muted)
            return false
        }
        deferredStart = null
        // The camera as it is now: a restart for the mic must not drop the camera type.
        val started = platform.start(
            room,
            micAllowed,
            muted,
            cameraOn = notifiedCamera == true,
            onHold = callOnHold(),
        )
        if (started) serviceUp = true
        return started
    }

    /** Whether the call [CallService] is starting for is on hold in Telecom now. */
    private fun callOnHold(): Boolean {
        val dm = (roomState.value as? DmCallRef)?.dmGroupId ?: return false
        return telecom?.onHold?.value?.dmGroupId == dm
    }

    /** The mic permission came in a listen-only call: the service takes the mic type and the mic goes on. */
    private suspend fun enableMic() {
        val call = callState.value ?: return
        lastMicAllowed = true
        if (call.onHold || callOnHold()) {
            startService(callRoomName, micAllowed = true, muted = call.muted)
        } else {
            startService(callRoomName, micAllowed = true, muted = false)
            runCatching { core.setMuted(false) }
        }
        refresh()
    }

    /** Stops [CallService] once: a call ending sees several reads, and it stops once. */
    private suspend fun stopService() {
        deferredStart = null
        if (!serviceUp) return
        serviceUp = false
        platform.stop()
    }

    /**
     * Reads core's view, the call in it and the call that ended, and stops the service once no
     * call is up. The notification follows the mute core holds.
     */
    private suspend fun refresh() {
        val view = core.view()
        // A call moving into CONNECTING is joining (again): the engine starts with no watches and
        // no demands, so the CONNECTED view hands both over again.
        if (view.status == VoiceStatus.CONNECTING && lastStatus != VoiceStatus.CONNECTING) demandsStale = true
        lastStatus = view.status
        val communityId = (currentRoom as? VoiceRoomRef)?.communityId
        val room = view.room?.let { voiceRoomRef(it, communityId) }
        val output = outputs.selectedKind()?.toKit()
        // A room that lets us only listen has no mic to ask the permission for.
        val micAllowed = lastMicAllowed || !view.local.maySpeak
        val channelId = (view.room as? VoiceRoom.Channel)?.channelId
        callChannelId = channelId
        val moderation = channelId?.let { runCatching { core.moderation(it) }.getOrNull() } ?: CallModeration()
        watches.onView(view)
        watches.toSend()?.let { runCatching { core.setWatchedStreams(it) } }
        if (view.status == VoiceStatus.CONNECTED && demandsStale) {
            demandsStale = false
            runCatching { core.setVideoDemands(lastDemands) }
        }
        val roomDm = (view.room as? VoiceRoom.Dm)?.dmGroupId
        val heldCall = telecom?.onHold?.value
        val heldDm = heldCall?.dmGroupId
        val onHold = heldDm != null && roomDm == heldDm
        if (view.status != VoiceStatus.DISCONNECTED) {
            heldBefore = when {
                heldCall == null || heldCall.dmGroupId != roomDm -> null
                heldCall.before != null -> heldCall.dmGroupId to heldCall.before
                else -> heldBefore?.takeIf { it.first == roomDm }
            }
        }
        // An answer shows as connecting from the press, though core has no call until it joins.
        val shown = answering?.takeIf { view.status == VoiceStatus.DISCONNECTED }?.let { mine ->
            (mine.room as? DmCallRef)?.let { view.answering(it.dmGroupId) }
        } ?: view
        val model = voiceCallModel(
            shown,
            callRoomName,
            output,
            micAllowed,
            cameraAllowed = cameraAllowed(),
            videoSurface = videoSurface,
            waitingFor = callRoomName,
            onHold = onHold,
            watched = watches.streams,
            soundboardMuted = runCatching { core.soundboardMuted() }.getOrDefault(emptySet()),
        )
        // Someone who left takes their open sheet with them.
        if (model == null || model.participants.none { it.id == sheet?.id }) sheet = null
        dropStaleRemove(model, moderation)
        // A mic that cannot talk now cannot hold the gate: no call, a mute (ours or a moderator's),
        // no permission, or a join still connecting.
        if (model == null || model.status == CallStatus.Connecting || !model.micAllowed || micOff(model)) {
            releasePushToTalk()
        }
        // A refused Resume only matters while the call is held.
        if (!onHold) resumeRefused = false
        callState.value = model?.copy(
            error = model.error ?: RESUME_REFUSED_TEXT.takeIf { resumeRefused },
            moderation = moderation,
            sheet = sheet,
            pushToTalk = pushToTalkMode,
            pushToTalkHeld = pushToTalkHeld,
        )
        if (detailsLoop != null) publishDetails()
        scheduleReplayRetry(view.replayRetryAtMs)
        if (view.status == VoiceStatus.DISCONNECTED) {
            if (inCall) {
                // A join on its way has started the service for itself, and stops it if it fails.
                if (!joining) stopService()
                runCatching { AppLog.d(TAG, "call connection disconnected ${currentRoom?.let(::callRoomFields) ?: "room=none"}") }
            }
            inCall = false
            val ended = view.ended?.let { ended ->
                val endedDm = (ended.room as? VoiceRoom.Dm)?.dmGroupId
                val before = heldBefore?.takeIf { it.first == endedDm }?.second
                    ?: heldCall?.takeIf { it.dmGroupId == endedDm }?.before
                val options = if (before != null) {
                    ended.options.copy(muted = before.muted, deafened = before.deafened)
                } else {
                    ended.options
                }
                EndedCall(voiceEndedModel(ended, callRoomName), voiceRoomRef(ended.room, communityId), options)
            }
            // A notice the user dismissed stays dismissed while core still holds the same ending.
            endedState.value = ended?.takeIf { it != dismissed && answering == null }
            currentRoom = null
            if (!joining) publishRoom(null)
            notifiedMuted = null
            notifiedCamera = null
            notifiedOnHold = null
            lastDemands = emptyList()
            demandsStale = false
        } else {
            inCall = true
            dismissed = null
            val muted = view.muted
            if (muted != notifiedMuted) {
                notifiedMuted = muted
                platform.updateMuted(muted)
            }
            val cameraOn = view.local.camera == LocalShare.On
            if (cameraOn != notifiedCamera) {
                // The service starts with the camera off; only a change after the first read is news.
                val changed = notifiedCamera != null
                notifiedCamera = cameraOn
                if (changed) platform.updateCamera(cameraOn)
            }
            if (onHold != notifiedOnHold) {
                notifiedOnHold = onHold
                platform.updateOnHold(onHold)
            }
            if (room != null) {
                currentRoom = room
                publishRoom(room)
            }
        }
    }
}

/** Core's view with no call, as that DM's call connecting. */
private fun VoiceView.answering(dmGroupId: String): VoiceView = copy(
    status = VoiceStatus.CONNECTING,
    channelId = null,
    room = VoiceRoom.Dm(dmGroupId),
    deafened = false,
    participants = emptyList(),
    reconnectAttempt = null,
    error = null,
    serverMuted = false,
    ended = null,
)

private fun callRoomFields(room: CallRoomRef): String = when (room) {
    is VoiceRoomRef -> "channel=${room.channelId} community=${room.communityId ?: "none"}"
    is DmCallRef -> "dm=${room.dmGroupId}"
}
