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
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.screens.CallEndedModel
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.JoinAction
import app.semaphorechat.android.screens.JoinMode
import app.semaphorechat.android.screens.PersonItem
import app.semaphorechat.android.screens.PrejoinModel
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.VoiceCallModel
import app.semaphorechat.android.voice.AudioOutput
import app.semaphorechat.android.voice.AudioOutputs
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.filterIsInstance
import kotlinx.coroutines.launch
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.LoadState
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.ViewKey
import uniffi.semaphore.VoiceEnded
import uniffi.semaphore.VoiceJoinMode
import uniffi.semaphore.VoiceJoinOptions
import uniffi.semaphore.VoicePreJoinView
import uniffi.semaphore.VoiceRoom
import uniffi.semaphore.VoiceStatus
import uniffi.semaphore.VoiceView

/**
 * The voice commands the store makes: core in the app, a fake in `VoiceStoreTest`. A tiny surface,
 * so the join, leave and retry rules are a JVM test without the FFI or a room.
 */
interface VoiceCore {
    fun view(): VoiceView

    fun prejoin(communityId: String, channelId: String): VoicePreJoinView

    suspend fun join(channelId: String, options: VoiceJoinOptions)

    suspend fun leave()

    suspend fun setMuted(muted: Boolean)

    suspend fun setDeafened(deafened: Boolean)

    suspend fun refreshPresence()
}

/** [VoiceCore] over the generated [SemaphoreCore]. */
class AndroidVoiceCore(private val core: SemaphoreCore) : VoiceCore {
    override fun view(): VoiceView = core.voice()

    override fun prejoin(communityId: String, channelId: String): VoicePreJoinView =
        core.voicePrejoin(communityId, channelId)

    override suspend fun join(channelId: String, options: VoiceJoinOptions) =
        core.joinVoiceWith(channelId, options)

    override suspend fun leave() = core.leaveVoice()

    override suspend fun setMuted(muted: Boolean) = core.setMuted(muted)

    override suspend fun setDeafened(deafened: Boolean) = core.setDeafened(deafened)

    override suspend fun refreshPresence() = core.refreshVoicePresence()
}

/**
 * What a call needs from Android: the foreground service that keeps it alive, and what the system
 * said about the microphone. The app's is [AndroidCallPlatform]; the tests' is a fake.
 */
interface CallPlatform {
    fun start(room: String, micAllowed: Boolean, muted: Boolean)

    fun stop()

    fun updateMuted(muted: Boolean)

    /** [CallService.micDowngraded]: the mic foreground type was refused after the start. */
    val micDowngraded: StateFlow<Boolean>

    companion object {
        /** A platform with no call service: the tests that do not start one. */
        val None = object : CallPlatform {
            override fun start(room: String, micAllowed: Boolean, muted: Boolean) = Unit
            override fun stop() = Unit
            override fun updateMuted(muted: Boolean) = Unit
            override val micDowngraded: StateFlow<Boolean> = MutableStateFlow(false)
        }
    }
}

/** [CallPlatform] over [CallService] and this process (the app's one). */
class AndroidCallPlatform(private val context: Context) : CallPlatform {
    override fun start(room: String, micAllowed: Boolean, muted: Boolean) =
        CallService.start(context, room, micAllowed, muted)

    override fun stop() = CallService.stop(context)

    override fun updateMuted(muted: Boolean) = CallService.update(context, muted)

    override val micDowngraded: StateFlow<Boolean> get() = CallService.micDowngraded
}

/**
 * Where a call's audio can play ([AudioOutputs] over the room's own audio handler), behind
 * functions so the store's tests need no SDK.
 */
class VoiceOutputs(
    private val availableDevices: () -> List<AudioOutput>,
    private val selectedDevice: () -> AudioOutput?,
    private val choose: (AudioOutput) -> Unit,
) {
    fun available(): List<AudioOutputOption> =
        availableDevices().map { AudioOutputOption(outputId(it.kind), it.kind.toKit(), it.label) }

    fun selectedId(): String? = selectedDevice()?.kind?.let(::outputId)

    fun select(id: String) {
        availableDevices().firstOrNull { outputId(it.kind) == id }?.let(choose)
    }

    companion object {
        val None = VoiceOutputs({ emptyList() }, { null }, {})

        fun of(outputs: AudioOutputs?): VoiceOutputs =
            if (outputs == null) None else VoiceOutputs(outputs::available, outputs::selected, outputs::select)
    }
}

private fun outputId(kind: app.semaphorechat.android.voice.AudioOutputKind): String = kind.name.lowercase()

private fun app.semaphorechat.android.voice.AudioOutputKind.toKit(): AudioOutputKind = when (this) {
    app.semaphorechat.android.voice.AudioOutputKind.BLUETOOTH -> AudioOutputKind.Bluetooth
    app.semaphorechat.android.voice.AudioOutputKind.WIRED -> AudioOutputKind.Wired
    app.semaphorechat.android.voice.AudioOutputKind.SPEAKER -> AudioOutputKind.Speaker
    app.semaphorechat.android.voice.AudioOutputKind.EARPIECE -> AudioOutputKind.Earpiece
}

/** A room the app knows by its two ids: a channel's community and the channel. */
data class VoiceRoomRef(val communityId: String?, val channelId: String)

/** The call that ended on its own, with what core needs to join it again. */
data class EndedCall(val model: CallEndedModel, val room: VoiceRoomRef, val options: VoiceJoinOptions)

/** The permissions a join asks for: the mic always, Bluetooth where the OS has it (API 31+). */
const val VOICE_RECORD_AUDIO = "android.permission.RECORD_AUDIO"
const val VOICE_BLUETOOTH_CONNECT = "android.permission.BLUETOOTH_CONNECT"

fun voicePermissions(sdk: Int): List<String> =
    listOf(VOICE_RECORD_AUDIO) + if (sdk >= 31) listOf(VOICE_BLUETOOTH_CONNECT) else emptyList()

/** What a pressed join button does with the permissions the device gave. */
data class VoiceJoinRequest(val muted: Boolean, val micAllowed: Boolean)

/**
 * The join a sheet button starts. A refused microphone turns the join into listening only; a
 * refused Bluetooth changes nothing (the system routes the audio as it would for a phone call).
 */
fun voiceJoinRequest(action: JoinAction, mode: JoinMode, micGranted: Boolean): VoiceJoinRequest =
    VoiceJoinRequest(
        muted = action.muted || !micGranted,
        micAllowed = micGranted && mode != JoinMode.ListenOnly,
    )

/** The call bar shows on every screen but the call's own, while a call is up. */
fun callBarVisible(route: Route, call: VoiceCallModel?): Boolean = call != null && route !is Route.Voice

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
fun voiceCallModel(view: VoiceView, roomName: String, output: AudioOutputKind? = null): VoiceCallModel? {
    if (view.status == VoiceStatus.DISCONNECTED || view.room == null) return null
    val participants = view.participants
        .map { participant ->
            VoiceParticipant(
                id = participant.user.id,
                name = personName(participant.user.displayName, participant.user.username),
                self = participant.isSelf,
                speaking = participant.speaking,
                muted = participant.muted,
                deafened = participant.deafened,
                serverMuted = participant.serverMuted,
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
    )
}

/** The call that ended, as the notice draws it; the room's name is the one the app last knew. */
fun voiceEndedModel(ended: VoiceEnded, roomName: String): CallEndedModel =
    CallEndedModel(roomName = roomName, whileReconnecting = ended.whileReconnecting)

/** The room ids core names for a call (a channel call; DM calls have no Android screen yet). */
fun voiceRoomRef(room: VoiceRoom, communityId: String?): VoiceRoomRef? = when (room) {
    is VoiceRoom.Channel -> VoiceRoomRef(room.communityId ?: communityId, room.channelId)
    is VoiceRoom.Dm -> null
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
    val people = if (loaded) view.users.map { PersonItem(it.id, personName(it.displayName, it.username)) } else null
    return PrejoinModel(
        roomName = view.channelName,
        people = people,
        mode = joinMode(view.mode),
        micDenied = micDenied,
        timedOutUntil = view.timedOutUntilMs?.let(time),
        elsewhere = view.connectedElsewhere,
    )
}

/**
 * The app's voice state over core: this call, the pre-join sheet, the call that ended, and the
 * controls that drive core. Core's `ViewChanged(Voice)` re-reads its view; every command re-reads
 * after it returns, so the screens and the notification agree with core at once.
 *
 * Core is the truth: mute, deafen, the join mode and the call's end are all read back from it
 * rather than guessed here.
 */
class VoiceStore(
    private val core: VoiceCore,
    events: Flow<CoreEvent>,
    private val scope: CoroutineScope,
    private val platform: CallPlatform = CallPlatform.None,
    private val outputs: VoiceOutputs = VoiceOutputs.None,
    private val voiceHost: VoiceHost = VoiceHost(scope) { },
) {
    private val callState = MutableStateFlow<VoiceCallModel?>(null)
    private val endedState = MutableStateFlow<EndedCall?>(null)
    private val prejoinState = MutableStateFlow<PrejoinModel?>(null)
    private val joinErrorState = MutableStateFlow<String?>(null)

    val call: StateFlow<VoiceCallModel?> = callState.asStateFlow()
    val ended: StateFlow<EndedCall?> = endedState.asStateFlow()

    /** The sheet's model, or null while it is closed (or the join it started is on its way). */
    val prejoin: StateFlow<PrejoinModel?> = prejoinState.asStateFlow()
    val joinError: StateFlow<String?> = joinErrorState.asStateFlow()
    val micDowngraded: StateFlow<Boolean> get() = platform.micDowngraded

    /** Where a joined (or retried) call opens: the app pushes `Route.Voice`. */
    var onJoined: (VoiceRoomRef) -> Unit = {}

    private var prejoinRoom: VoiceRoomRef? = null
    private var currentRoom: VoiceRoomRef? = null
    private var roomName = ""
    private var lastMicAllowed = true
    private var joining = false

    /** What the last read said the notification should show (so it is updated only on changes). */
    private var notifiedMuted: Boolean? = null

    /** Whether the last read saw a call up: only then does losing it stop the service. */
    private var inCall = false

    /** Whether [CallService] was started for the current call (stopped once, when it goes). */
    private var serviceUp = false

    init {
        voiceHost.follow(events, { core.view().status })
        scope.launch {
            events.filterIsInstance<CoreEvent.ViewChanged>()
                .filter { it.view == ViewKey.Voice }
                .collect { refresh() }
        }
        refresh()
    }

    /** The room the app is in, for the call bar to open and for a retry. */
    fun currentRoom(): VoiceRoomRef? = currentRoom

    /**
     * Opens the pre-join sheet for a voice channel, reading core's pre-join now. [micDenied] is
     * what the device says about `RECORD_AUDIO`, so a permission granted since last time offers
     * the full join again.
     */
    fun openPrejoin(communityId: String, channelId: String, micDenied: Boolean) {
        joinErrorState.value = null
        prejoinRoom = VoiceRoomRef(communityId, channelId)
        scope.launch {
            val view = runCatching { core.prejoin(communityId, channelId) }.getOrNull() ?: return@launch
            roomName = view.channelName
            prejoinState.value = prejoinModel(view, micDenied)
        }
    }

    /** The sheet closed. A join already on its way still finishes and opens the call. */
    fun dismissPrejoin() {
        if (joining) return
        prejoinState.value = null
        prejoinRoom = null
        joinErrorState.value = null
    }

    /** The microphone permission was refused: the sheet offers "Join to listen" from now on. */
    fun micDenied() {
        prejoinState.value = prejoinState.value?.copy(micDenied = true)
    }

    /** The join a sheet button starts; [muted] and [micAllowed] come from [voiceJoinRequest]. */
    fun joinPrejoin(muted: Boolean, micAllowed: Boolean) {
        val room = prejoinRoom ?: return
        if (joining) return
        joining = true
        joinErrorState.value = null
        endedState.value = null
        prejoinState.value = prejoinState.value?.copy(joiningMuted = muted)
        scope.launch {
            val result = runCatching { core.join(room.channelId, VoiceJoinOptions(muted = muted, deafened = false)) }
            joining = false
            val failure = result.exceptionOrNull()
            if (failure != null) {
                joinErrorState.value = failure.message ?: "Couldn't join the call."
                prejoinState.value = prejoinState.value?.copy(joiningMuted = null)
                refresh()
                return@launch
            }
            currentRoom = room
            lastMicAllowed = micAllowed
            prejoinState.value = null
            prejoinRoom = null
            notifiedMuted = null
            refresh()
            platform.start(roomName, micAllowed = micAllowed, muted = muted)
            serviceUp = true
            onJoined(room)
        }
    }

    /** Mute or unmute, as core decides: a moderator's mute refuses the unmute. */
    fun toggleMute() {
        scope.launch {
            val view = core.view()
            if (!view.muted && view.serverMuted) return@launch
            runCatching { core.setMuted(!view.muted) }
            refresh()
        }
    }

    /** Deafen or undeafen: core mutes the mic with it, and the server hears of it too. */
    fun toggleDeafen() {
        scope.launch {
            val deafened = core.view().deafened
            runCatching { core.setDeafened(!deafened) }
            refresh()
        }
    }

    /** Leave the call: core leaves the room, and the call service stops with it. */
    fun leave() {
        prejoinState.value = null
        prejoinRoom = null
        scope.launch {
            runCatching { core.leave() }
            refresh()
            stopService()
        }
    }

    /** Retry a call that ended on its own, as core said it was left (same mute, same deafen). */
    fun retry() {
        val ended = endedState.value ?: return
        endedState.value = null
        joinErrorState.value = null
        if (joining) return
        joining = true
        scope.launch {
            val result = runCatching { core.join(ended.room.channelId, ended.options) }
            joining = false
            val failure = result.exceptionOrNull()
            if (failure != null) {
                joinErrorState.value = failure.message ?: "Couldn't join the call."
                refresh()
                return@launch
            }
            currentRoom = ended.room
            notifiedMuted = null
            refresh()
            platform.start(ended.model.roomName, micAllowed = lastMicAllowed, muted = ended.options.muted)
            serviceUp = true
            onJoined(ended.room)
        }
    }

    fun dismissEnded() {
        endedState.value = null
    }

    fun dismissJoinError() {
        joinErrorState.value = null
    }

    /** The outputs the phone offers now (an empty list while the room's audio handler is idle). */
    fun audioOutputs(): List<AudioOutputOption> = outputs.available()

    fun selectedOutputId(): String? = outputs.selectedId()

    fun selectOutput(option: AudioOutputOption) {
        outputs.select(option.id)
        refresh()
    }

    /** The signed-in session ended: no call outlives it. */
    fun sessionEnded() {
        stopService()
        prejoinState.value = null
        prejoinRoom = null
        endedState.value = null
        joinErrorState.value = null
        currentRoom = null
        refresh()
    }

    /** Stops [CallService] once: a call ending sees several reads, and it stops once. */
    private fun stopService() {
        if (!serviceUp) return
        serviceUp = false
        platform.stop()
    }

    /**
     * Reads core's view, the call in it and the call that ended, and stops the service once no
     * call is up. The notification follows the mute core holds.
     */
    private fun refresh() {
        val view = core.view()
        val communityId = currentRoom?.communityId
        val room = view.room?.let { voiceRoomRef(it, communityId) }
        val output = outputs.selectedId()?.let { id ->
            when (id) {
                "bluetooth" -> AudioOutputKind.Bluetooth
                "wired" -> AudioOutputKind.Wired
                "earpiece" -> AudioOutputKind.Earpiece
                else -> AudioOutputKind.Speaker
            }
        }
        val call = voiceCallModel(view, roomName, output)
        callState.value = call
        if (view.status == VoiceStatus.DISCONNECTED) {
            if (inCall) stopService()
            inCall = false
            endedState.value = view.ended?.let { ended ->
                val ref = voiceRoomRef(ended.room, communityId) ?: return@let null
                EndedCall(voiceEndedModel(ended, roomName), ref, ended.options)
            }
            currentRoom = null
            notifiedMuted = null
        } else {
            inCall = true
            val muted = view.muted
            if (muted != notifiedMuted) {
                notifiedMuted = muted
                platform.updateMuted(muted)
            }
            if (room != null) currentRoom = room
        }
    }
}
