// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CallModeration
import app.semaphorechat.android.screens.LargeStream
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.voice.TileSound
import app.semaphorechat.android.screens.ParticipantSheetState
import app.semaphorechat.android.screens.RESUME_REFUSED_TEXT
import app.semaphorechat.android.screens.RemovalState
import app.semaphorechat.android.screens.JoinMode
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.kit.voice.VideoTileRequest
import app.semaphorechat.android.screens.ControlAction
import app.semaphorechat.android.screens.ControlState
import app.semaphorechat.android.screens.joinActions
import app.semaphorechat.android.voice.InputMode
import app.semaphorechat.android.voice.MediaSettings
import app.semaphorechat.android.voice.VoiceEngineControls
import app.semaphorechat.android.telecom.Answer
import app.semaphorechat.android.telecom.AnswerActions
import app.semaphorechat.android.telecom.AnswerEvent
import app.semaphorechat.android.telecom.Answering
import app.semaphorechat.android.telecom.CoreActions
import app.semaphorechat.android.telecom.EndCause
import app.semaphorechat.android.telecom.FakeTelecomPlatform
import app.semaphorechat.android.telecom.MuteState
import app.semaphorechat.android.telecom.TelecomCallController
import app.semaphorechat.android.telecom.TelecomInputs
import kotlinx.coroutines.async
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.ChannelPreset
import uniffi.semaphore.ChannelRow
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.LoadState
import uniffi.semaphore.LocalMediaView
import uniffi.semaphore.LocalShare
import uniffi.semaphore.ParticipantView
import uniffi.semaphore.PlayingSoundView
import uniffi.semaphore.ReplayState
import uniffi.semaphore.ShareVideoCodec
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey
import uniffi.semaphore.VoiceEndReason
import uniffi.semaphore.VoiceEnded
import uniffi.semaphore.VoiceJoinMode
import uniffi.semaphore.VoiceJoinOptions
import uniffi.semaphore.VoicePreJoinView
import uniffi.semaphore.VoiceRoom
import uniffi.semaphore.VoiceStatus
import uniffi.semaphore.VideoDemand
import uniffi.semaphore.WatchKind
import uniffi.semaphore.WatchedStream
import app.semaphorechat.android.kit.voice.StreamKind
import uniffi.semaphore.VideoTrackView
import uniffi.semaphore.VoiceView

/**
 * The FFI → screen-model adapter, the pre-join's permission branches, leaving, retrying a call
 * that ended, and when the call bar shows: all over a fake core and a fake call service, so the
 * rules run without the FFI, a LiveKit room or Android.
 */
class VoiceStoreTest {
    private val events = MutableSharedFlow<CoreEvent>(extraBufferCapacity = 16)

    internal class FakeVoiceCore(
        var view: VoiceView = connected(),
        var prejoin: VoicePreJoinView = prejoinView(),
        val log: MutableList<String> = mutableListOf(),
    ) : VoiceCore {
        /** Set to make the next join throw, or to end the call as it returns. */
        var joinFails: String? = null
        var endsDuringJoin: VoiceView? = null
        val joins = mutableListOf<Pair<String, VoiceJoinOptions>>()
        var leaves = 0

        /** What the server says of a DM call: others in it, nobody (false), or no answer (null). */
        var others: Boolean? = true
        var presenceReads = 0

        /** When set, the answer waits for it, as on a slow network. */
        var presenceGate: kotlinx.coroutines.CompletableDeferred<Unit>? = null

        override suspend fun dmCallHasOthers(dmGroupId: String): Boolean {
            presenceReads++
            presenceGate?.await()
            return others ?: throw IllegalStateException("no network")
        }
        val mutes = mutableListOf<Boolean>()
        val deafens = mutableListOf<Boolean>()
        val cameras = mutableListOf<Boolean>()
        val demands = mutableListOf<List<VideoDemand>>()

        override fun view(): VoiceView = view

        override fun prejoin(communityId: String, channelId: String): PrejoinRead =
            PrejoinRead(prejoin, deafened, serverMuted)

        var deafened = emptyList<String>()
        var serverMuted = emptyList<String>()

        /** Core's debug view; a failing join with [failureOnJoin] records it as core does. */
        var diag = uniffi.semaphore.VoiceDiagnosticsView(VoiceStatus.DISCONNECTED, "lk.example.org", null, null, emptyList())
        var failureOnJoin: uniffi.semaphore.JoinFailure? = null
        var refreshes = 0

        private fun failJoin(message: String): Nothing {
            failureOnJoin?.let { diag = diag.copy(lastFailure = it) }
            throw IllegalStateException(message)
        }

        override fun diagnostics() = diag

        override fun diagnosticsReport(): String {
            reportReads++
            if (reportFails) throw IllegalStateException("no diagnostics")
            return "Semaphore voice diagnostics\nStatus: ${diag.status}"
        }

        /** How many times [diagnosticsReport] was read (and on which of the store's calls). */
        var reportReads = 0

        /** Set to make [diagnosticsReport] fail, as core does when it has none. */
        var reportFails = false

        /** When set, [refreshDiagnostics] waits this long, as a slow engine read. */
        var refreshDelayMs: Long? = null

        override suspend fun refreshDiagnostics() {
            refreshes++
            refreshDelayMs?.let { delay(it) }
        }

        override suspend fun join(channelId: String, options: VoiceJoinOptions) {
            log += "join"
            joins += channelId to options
            joinGate?.await()
            joinFails?.let { failJoin(it) }
            view = endsDuringJoin ?: connected(muted = options.muted, deafened = options.deafened)
        }

        val dmJoins = mutableListOf<Pair<String, VoiceJoinOptions>>()

        /** When set, a join waits for it, as a slow connect does. */
        var joinGate: kotlinx.coroutines.CompletableDeferred<Unit>? = null

        override suspend fun joinDm(dmGroupId: String, options: VoiceJoinOptions) {
            log += "joinDm"
            dmJoins += dmGroupId to options
            joinGate?.await()
            joinFails?.let { failJoin(it) }
            view = endsDuringJoin ?: connected(muted = options.muted, deafened = options.deafened)
                .copy(channelId = null, room = VoiceRoom.Dm(dmGroupId))
        }

        /** The rest of a leave, after the room is free: the media's goodbye and the server's. */
        var leaveGate: kotlinx.coroutines.CompletableDeferred<Unit>? = null

        override suspend fun leave() {
            leaves++
            view = disconnected()
            leaveGate?.await()
        }

        /** A mute that suspends, as the real one does: what was posted meanwhile runs first. */
        var muteSuspends = false

        override suspend fun setMuted(muted: Boolean) {
            if (muteSuspends) kotlinx.coroutines.yield()
            mutes += muted
            view = view.copy(muted = muted, micOff = muted)
        }

        /** The person's own presses (`pressMute`), apart from the restores in [mutes]. */
        val presses = mutableListOf<Boolean>()

        override suspend fun pressMute(muted: Boolean) {
            presses += muted
            setMuted(muted)
            if (!muted) view = view.copy(deafened = false, muted = false)
        }

        override suspend fun setDeafened(deafened: Boolean) {
            deafens += deafened
            view = view.copy(deafened = deafened, muted = deafened || view.muted)
        }

        override fun setVideoDemands(demands: List<VideoDemand>) {
            this.demands += demands
        }

        /** Each watched set core got. */
        val watched = mutableListOf<List<WatchedStream>>()

        override fun setWatchedStreams(watched: List<WatchedStream>) {
            this.watched += watched
        }

        /** Set to make the next camera start fail, as core records it. */
        var cameraFails: String? = null

        override suspend fun setCamera(on: Boolean) {
            cameras += on
            val failed = cameraFails.takeIf { on }
            cameraFails = null
            view = view.copy(
                local = view.local.copy(
                    camera = failed?.let { LocalShare.Failed(it) } ?: if (on) LocalShare.On else LocalShare.Off,
                ),
            )
        }

        var timedOutUntil: Long? = null

        override fun timedOutUntilMs(): Long? = timedOutUntil

        val replayRetries = mutableListOf<Long>()

        /** What [retryReplay] does to the view: by default core clears the retry. */
        var onRetryReplay: (FakeVoiceCore) -> Unit = { it.view = it.view.copy(replayRetryAtMs = null) }

        /** The clock the store's timer reads, for [replayRetries]. */
        var now: () -> Long = { 0L }

        override fun retryReplay() {
            replayRetries += now()
            onRetryReplay(this)
        }

        override suspend fun refreshPresence() = Unit

        val volumes = mutableListOf<String>()
        var caps = CallModeration()
        val capsReads = mutableListOf<String>()
        val serverMutes = mutableListOf<Pair<String, Boolean>>()
        val removals = mutableListOf<String>()
        var moderationFails = false

        /** Set to make the next mute or removal a refusal the server explained. */
        var refusal: String? = null

        /** The phone's one media engine, when a test wants the volumes to reach it as they do in the app. */
        var engine: app.semaphorechat.android.voice.LiveKitMediaEngine? = null

        override fun setParticipantVolume(identity: String, percent: Int) {
            log += "volume"
            engine?.setParticipantVolume(identity, percent.toUInt())
            volumes += "user $identity $percent"
            view = view.copy(
                participants = view.participants.map { if (it.identity == identity) it.copy(volumePercent = percent.toUInt()) else it },
            )
        }

        override fun setScreenShareVolume(identity: String, percent: Int) {
            log += "volume"
            engine?.setScreenShareVolume(identity, percent.toUInt())
            volumes += "stream $identity $percent"
            view = view.copy(
                participants = view.participants.map {
                    if (it.identity == identity) it.copy(screenShareVolumePercent = percent.toUInt()) else it
                },
            )
        }

        val presenceRereads = mutableListOf<String>()

        override fun rereadPresence(channelId: String) {
            presenceRereads += channelId
        }

        override fun moderation(channelId: String): CallModeration {
            capsReads += channelId
            return caps
        }

        override suspend fun serverMute(identity: String, mute: Boolean) {
            serverMutes += identity to mute
            refusal?.let { throw uniffi.semaphore.CoreException.Refused("FORBIDDEN", it) }
            if (moderationFails) throw IllegalStateException("refused")
        }

        override suspend fun removeFromCall(identity: String) {
            removals += identity
            refusal?.let { throw uniffi.semaphore.CoreException.Refused("FORBIDDEN", it) }
            if (moderationFails) throw IllegalStateException("refused")
        }

        val soundboardMutes = mutableSetOf<String>()

        override fun setSoundboardMuted(userId: String, muted: Boolean) {
            log += "soundboard $userId $muted"
            if (muted) soundboardMutes += userId else soundboardMutes -= userId
        }

        override fun soundboardMuted(): Set<String> = soundboardMutes.toSet()

        /** Who is signed in: the kept volumes are theirs. */
        var me: String? = "u-me"

        override fun meId(): String? = me
    }

    internal class FakePlatform(val log: MutableList<String> = mutableListOf()) : CallPlatform {
        val starts = mutableListOf<Triple<String, Boolean, Boolean>>()
        var stops = 0
        val updates = mutableListOf<Boolean>()
        val cameraUpdates = mutableListOf<Boolean>()
        val holdUpdates = mutableListOf<Boolean>()

        /** The camera state each start was told about. */
        val startCameras = mutableListOf<Boolean>()

        /** The hold state each start was told about. */
        val startHolds = mutableListOf<Boolean>()

        /** False: Android refused the start. */
        var accepts = true

        override suspend fun start(
            room: String,
            micAllowed: Boolean,
            muted: Boolean,
            cameraOn: Boolean,
            onHold: Boolean,
        ): Boolean {
            log += "start"
            startCameras += cameraOn
            startHolds += onHold
            starts += Triple(room, micAllowed, muted)
            return accepts
        }

        override suspend fun stop() {
            log += "stop"
            stops++
        }

        /** When set, [updateMuted] waits for it, so the refresh reporting it stays mid-report. */
        var muteGate: kotlinx.coroutines.CompletableDeferred<Unit>? = null

        override suspend fun updateMuted(muted: Boolean) {
            updates += muted
            muteGate?.await()
        }

        override suspend fun updateCamera(cameraOn: Boolean) {
            cameraUpdates += cameraOn
        }

        override suspend fun updateOnHold(onHold: Boolean) {
            holdUpdates += onHold
        }

        override val micDowngraded = kotlinx.coroutines.flow.MutableStateFlow(false)

        /** Whether Android gives a restarted service the microphone, and how often it was asked. */
        var grantsMic = true
        var micStarts = 0

        override suspend fun startWithMic(room: String, muted: Boolean, cameraOn: Boolean, onHold: Boolean): Boolean {
            micStarts++
            start(room, true, muted, cameraOn, onHold)
            micDowngraded.value = !grantsMic
            return grantsMic
        }

        override val startsRefused = kotlinx.coroutines.flow.MutableStateFlow(0)

        override val volumes: ParticipantVolumeStorage = MemoryParticipantVolumes()
        override val callView: CallViewStorage = MemoryCallView()
    }

    private fun TestScope.voice(
        core: FakeVoiceCore = FakeVoiceCore(),
        platform: FakePlatform = FakePlatform(),
        cameraAllowed: () -> Boolean = { true },
        clock: () -> Long = { testScheduler.currentTime },
        server: String? = SERVER,
        inForeground: () -> Boolean = { true },
        settings: kotlinx.coroutines.flow.MutableStateFlow<MediaSettings>? = null,
        engineControls: VoiceEngineControls = VoiceEngineControls.None,
    ): VoiceStore = VoiceStore(
        core = core,
        events = events,
        scope = backgroundScope,
        platform = platform,
        voiceHost = VoiceHost(backgroundScope) { },
        dispatcher = StandardTestDispatcher(testScheduler),
        inForeground = inForeground,
        cameraAllowed = cameraAllowed,
        clockMs = clock,
        mediaSettings = settings,
        engineControls = engineControls,
    ).also { it.server = server }

    private class FakeCoreActions(private val core: FakeVoiceCore) : CoreActions {
        var holds = 0
        var resumes = 0

        override suspend fun answer(dm: String, video: Boolean, held: Boolean) = Unit
        override suspend fun decline(dm: String, token: String?) = Unit
        override suspend fun leave(dm: String) = Unit
        override suspend fun setMuted(muted: Boolean) = core.setMuted(muted)
        /** The store the notice goes to, as the app's TelecomCoreActions does. */
        var voice: VoiceStore? = null

        override fun resumeNotice(dm: String, shown: Boolean) {
            voice?.resumeNotice(dm, shown)
        }
        override suspend fun systemAnswered(ring: Ring, video: Boolean) = Unit
        override fun keepAlive(ring: Ring, refused: () -> Unit) = Unit
        override fun release(dm: String) = Unit

        override suspend fun hold(): MuteState {
            holds++
            val before = core.view()
            core.setMuted(true)
            core.setDeafened(true)
            return MuteState(before.muted, before.deafened)
        }

        override suspend fun resume(before: MuteState) {
            resumes++
            core.setDeafened(before.deafened)
            core.setMuted(before.muted)
        }
    }

    private class HeldDm(
        val core: FakeVoiceCore,
        val voice: VoiceStore,
        val platform: FakePlatform,
        val telecom: FakeTelecomPlatform,
        val actions: FakeCoreActions,
        val controller: TelecomCallController,
    )

    /** A DM call joined and held by Telecom, with core's mute and deafen as they were before. */
    private suspend fun TestScope.heldDm(mutedBefore: Boolean, deafenedBefore: Boolean): HeldDm {
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()
        core.view = core.view.copy(muted = mutedBefore, deafened = deafenedBefore)
        val telecom = FakeTelecomPlatform()
        val actions = FakeCoreActions(core).also { it.voice = voice }
        val controller = TelecomCallController(
            platform = telecom,
            core = actions,
            scope = backgroundScope,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        voice.telecom = controller
        controller.update(
            TelecomInputs(room = DmCallRef("dm-priya"), dmName = "Priya", connected = true, othersInRoom = 1),
        )
        runCurrent()
        assertTrue(telecom.fireSetInactive("dm-priya") == true)
        runCurrent()
        return HeldDm(core, voice, platform, telecom, actions, controller)
    }

    /** The engine's own controls, recorded: the push-to-talk gate and the camera flip. */
    private class FakeEngineControls : VoiceEngineControls {
        val holds = mutableListOf<Boolean>()
        var flips = 0
        override val micUnpublished = kotlinx.coroutines.flow.MutableStateFlow(false)

        override fun setPushToTalkHeld(held: Boolean) {
            holds += held
        }

        override fun switchCamera() {
            flips++
        }
    }

    /** Opens the sheet for Squad Up and presses Join voice (mic granted), as the app does. */
    private fun TestScope.joinSquad(voice: VoiceStore, muted: Boolean = false, micAllowed: Boolean = true) {
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        voice.joinPrejoin(muted, micAllowed)
        runCurrent()
    }

    private val allGranted = VoicePermissionState(micGranted = true, bluetoothGranted = true, permanentlyDenied = false)
    private val firstTime = VoicePermissionState(micGranted = false, bluetoothGranted = false, permanentlyDenied = false)
    private val neverAsk = VoicePermissionState(micGranted = false, bluetoothGranted = false, permanentlyDenied = true)

    // ----- an answer joins only a call that is still on ----------------------------------------

    @Test
    fun anAnswerToACallThatEndedJoinsNothing() = runTest {
        val core = FakeVoiceCore(view = disconnected()).apply { others = false }
        val platform = FakePlatform()
        val voice = voice(core, platform)
        var over = 0
        voice.onCallOver = { over++ }
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        assertEquals(0, core.dmJoins.size)
        assertEquals("the service that took the press is stopped", 1, platform.stops)
        assertEquals(1, over)
        assertNull(voice.joinError.value)
        assertNull(voice.call.value)
        assertNull(voice.room.value)
        assertFalse(voice.holdsDm("dm-priya"))
    }

    @Test
    fun anAnswerHasItsServiceAndShowsConnectingWhileTheServerIsAsked() = runTest {
        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        val core = FakeVoiceCore(view = disconnected()).apply { presenceGate = gate }
        val platform = FakePlatform(core.log)
        var visible = true
        val voice = voice(core, platform, inForeground = { visible })
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        assertEquals("the service starts from the press", listOf(Triple("Priya", true, false)), platform.starts)
        assertEquals(CallStatus.Connecting, voice.call.value?.status)
        assertEquals("Priya", voice.call.value?.roomName)
        assertEquals(DmCallRef("dm-priya"), voice.room.value)
        assertTrue("a second Answer is this one", voice.holdsDm("dm-priya"))
        assertEquals(0, core.dmJoins.size)

        // The phone is locked before the server answers: the service is up, so the join goes on.
        visible = false
        voice.backgrounded()
        events.tryEmit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertEquals(CallStatus.Connecting, voice.call.value?.status)
        gate.complete(Unit)
        runCurrent()
        assertEquals(1, core.dmJoins.size)
        assertEquals(CallStatus.Connected, voice.call.value?.status)
        assertEquals(0, platform.stops)
    }

    @Test
    fun theAppCountingAsOnScreenJustAfterTheAnswerStillStartsTheService() = runTest {
        val core = FakeVoiceCore(view = disconnected()).apply { muteSuspends = true }
        val platform = FakePlatform(core.log)
        var visible = false
        lateinit var voice: VoiceStore
        voice = voice(core, platform, inForeground = {
            // onStart comes right after the join has read "not on screen", before it shows a call.
            visible.also { if (!it) { visible = true; voice.foregrounded() } }
        })
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        assertEquals(1, core.dmJoins.size)
        assertEquals("its service started", listOf(Triple("Priya", true, false)), platform.starts)
        assertTrue("before the connect", core.log.indexOf("start") < core.log.indexOf("joinDm"))
    }

    @Test
    fun aServicePutOffTakesTheMuteMadeWhileTheServerIsAsked() = runTest {
        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        val core = FakeVoiceCore(view = disconnected()).apply { presenceGate = gate }
        val platform = FakePlatform()
        var visible = false
        val voice = voice(core, platform, inForeground = { visible })
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        visible = true
        voice.toggleMute()
        runCurrent()
        assertTrue(platform.starts.isEmpty())
        gate.complete(Unit)
        runCurrent()
        assertEquals(listOf(Triple("Priya", true, true)), platform.starts)
    }

    @Test
    fun anAppOffScreenAgainWhenTheServerConfirmsIsStillRefused() = runTest {
        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        val core = FakeVoiceCore(view = disconnected()).apply { presenceGate = gate }
        val platform = FakePlatform()
        var visible = false
        val voice = voice(core, platform, inForeground = { visible })
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        visible = true
        visible = false
        gate.complete(Unit)
        runCurrent()
        assertTrue(platform.starts.isEmpty())
        assertTrue(core.dmJoins.isEmpty())
        assertEquals(SERVICE_REFUSED, voice.joinError.value?.notice?.message)
    }

    @Test
    fun anAnswerLeftWhileTheServerIsAskedStartsNoServicePutOff() = runTest {
        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        val core = FakeVoiceCore(view = disconnected()).apply { presenceGate = gate }
        val platform = FakePlatform()
        var visible = false
        val voice = voice(core, platform, inForeground = { visible })
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        visible = true
        voice.leave()
        gate.complete(Unit)
        runCurrent()
        voice.foregrounded()
        runCurrent()
        assertTrue(platform.starts.isEmpty())
        assertTrue(core.dmJoins.isEmpty())
    }

    @Test
    fun aChannelJoinWhoseServiceWasPutOffStartsItOnce() = runTest {
        val platform = FakePlatform()
        var looks = 0
        // Off screen at the join's look, on screen ever after.
        val voice = voice(platform = platform, inForeground = { looks++ > 0 })
        joinSquad(voice)
        assertEquals(listOf(Triple("Squad Up", true, false)), platform.starts)
        voice.foregrounded()
        runCurrent()
        assertEquals(1, platform.starts.size)
    }

    @Test
    fun aJoinWithItsServiceUpStartsNoOther() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        voice.foregrounded()
        runCurrent()
        assertEquals(1, core.dmJoins.size)
        assertEquals(1, platform.starts.size)
    }

    @Test
    fun anAnswerWithNoServiceAndTheAppOffScreenOffersRetryInsteadOfJoining() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform()
        var visible = false
        val voice = voice(core, platform, inForeground = { visible })
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        assertEquals(0, platform.starts.size)
        assertEquals(0, core.dmJoins.size)
        assertNull(voice.call.value)
        assertEquals(SERVICE_REFUSED, voice.joinError.value?.notice?.message)
        visible = true
        voice.foregrounded()
        runCurrent()
        assertEquals("no service for a call that is not there", 0, platform.starts.size)
        voice.retryJoin()
        runCurrent()
        assertEquals(1, platform.starts.size)
        assertEquals(1, core.dmJoins.size)
    }

    @Test
    fun hangingUpAnAnswerDoesNotWaitForTheServer() = runTest {
        val core = FakeVoiceCore(view = disconnected()).apply { presenceGate = kotlinx.coroutines.CompletableDeferred() }
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        voice.leave()
        runCurrent()
        assertNull(voice.call.value)
        assertNull(voice.room.value)
        assertEquals(1, platform.stops)
        assertNull(voice.joinError.value)
        assertFalse(voice.holdsDm("dm-priya"))
        core.presenceGate = null
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        assertEquals("the next press joins", 1, core.dmJoins.size)
        assertEquals(CallStatus.Connected, voice.call.value?.status)
    }

    @Test
    fun aServiceRefusedWhileTheServerIsAskedEndsTheAnswer() = runTest {
        val core = FakeVoiceCore(view = disconnected()).apply { presenceGate = kotlinx.coroutines.CompletableDeferred() }
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        platform.startsRefused.value++
        runCurrent()
        assertNull(voice.call.value)
        assertEquals(SERVICE_REFUSED, voice.joinError.value?.notice?.message)
        core.presenceGate = null
        voice.retryJoin()
        runCurrent()
        assertEquals(1, core.dmJoins.size)
    }

    @Test
    fun aMuteMadeWhileTheServerIsAskedCounts() = runTest {
        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        // Muted in the last call: the answer starts unmuted all the same.
        val core = FakeVoiceCore(view = disconnected().copy(muted = true)).apply { presenceGate = gate }
        val voice = voice(core)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        assertFalse(voice.call.value!!.muted)
        voice.toggleMute()
        runCurrent()
        assertTrue(voice.call.value!!.muted)
        gate.complete(Unit)
        runCurrent()
        assertEquals(listOf(VoiceJoinOptions(muted = true, deafened = false)), core.dmJoins.map { it.second })
    }

    @Test
    fun anAnswerInAnotherCallLeavesThatCallUntilItsOwnIsKnownToBeOn() = runTest {
        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        val core = FakeVoiceCore(view = disconnected()).apply { others = false; presenceGate = gate }
        val platform = FakePlatform()
        val voice = voice(core, platform)
        joinSquad(voice)
        val before = voice.call.value
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        assertEquals(before, voice.call.value)
        assertEquals("that call's service keeps its name", 1, platform.starts.size)
        gate.complete(Unit)
        runCurrent()
        assertEquals(before, voice.call.value)
        assertEquals(0, platform.stops)
        assertEquals(0, core.dmJoins.size)

        // The other call ends while the server is asked again: nothing is left running.
        core.presenceGate = kotlinx.coroutines.CompletableDeferred()
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        core.view = disconnected()
        events.tryEmit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        core.presenceGate!!.complete(Unit)
        runCurrent()
        assertNull(voice.call.value)
        assertNull(voice.room.value)
        assertEquals(1, platform.stops)
    }

    @Test
    fun signingOutWhileTheServerIsAskedJoinsNothing() = runTest {
        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        val core = FakeVoiceCore(view = disconnected()).apply { presenceGate = gate }
        val voice = voice(core)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        voice.sessionEnded()
        gate.complete(Unit)
        runCurrent()
        assertEquals(0, core.dmJoins.size)
        assertNull(voice.call.value)
        assertNull(voice.joinError.value)
    }

    @Test
    fun aPressWhosePermissionDialogNeverAnsweredGivesWayToANewOne() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = firstTime)
        runCurrent()
        // The activity went away with the dialog up; the DM rings.
        assertFalse("an Answer is not taken for the forgotten press", voice.holdsDm("dm-priya"))
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        assertEquals(1, core.dmJoins.size)
        voice.leave()
        runCurrent()
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        voice.permissionResult(micGranted = true)
        runCurrent()
        assertEquals("the old dialog's answer joins nothing", 0, core.joins.size)
        assertEquals(1, core.dmJoins.size)
    }

    @Test
    fun anAnswerThatCannotBeCheckedJoinsNothingAndRetryChecksAgain() = runTest {
        val core = FakeVoiceCore(view = disconnected()).apply { others = null }
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        assertEquals(0, core.dmJoins.size)
        assertEquals("its service goes with it", platform.starts.size, platform.stops)
        assertEquals(ANSWER_UNCHECKED, voice.joinError.value?.notice?.message)
        assertTrue(voice.joinError.value!!.notice.retry)

        voice.retryJoin()
        runCurrent()
        assertEquals("still not heard: still nothing", 0, core.dmJoins.size)
        core.others = true
        voice.retryJoin()
        runCurrent()
        assertEquals(3, core.presenceReads)
        assertEquals(1, core.dmJoins.size)
    }

    @Test
    fun anAnswerToACallStillOnJoinsItAndAPressAsksNothing() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, answer = true)
        runCurrent()
        assertEquals(1, core.dmJoins.size)
        voice.leave()
        runCurrent()
        core.others = false
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()
        assertEquals("calling someone needs nobody there", 2, core.dmJoins.size)
        assertEquals(1, core.presenceReads)
    }

    @Test
    fun aSystemAnswerToACallThatEndedJoinsNothing() = runTest {
        val core = FakeVoiceCore(view = disconnected()).apply { others = false }
        val voice = voice(core)
        val result = backgroundScope.async { voice.joinAnsweredDm("dm-priya", "Priya", video = false, micAllowed = true) }
        runCurrent()
        assertEquals(AnsweredJoin.Failed, result.await())
        assertEquals(0, core.dmJoins.size)
    }

    @Test
    fun aCallItsServiceWouldNotTakeIsLeftAndSaysSo() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()
        platform.startsRefused.value++
        runCurrent()
        assertEquals(1, core.leaves)
        assertNull(voice.call.value)
        assertEquals(SERVICE_REFUSED, voice.joinError.value?.notice?.message)
        voice.retryJoin()
        runCurrent()
        assertEquals(2, core.dmJoins.size)
    }

    // ----- push to talk and the camera flip ---------------------------------------------------

    @Test
    fun theTalkButtonHoldsTheGateUntilReleased() = runTest {
        val settings = kotlinx.coroutines.flow.MutableStateFlow(MediaSettings(inputMode = InputMode.PushToTalk))
        val engine = FakeEngineControls()
        val voice = voice(FakeVoiceCore(view = samCall()), settings = settings, engineControls = engine)
        runCurrent()

        assertEquals("push to talk is on", true, voice.call.value?.pushToTalk)
        voice.setPushToTalkHeld(true)
        runCurrent()
        assertEquals(listOf(true), engine.holds)
        assertEquals(true, voice.call.value?.pushToTalkHeld)

        voice.setPushToTalkHeld(false)
        runCurrent()
        assertEquals(listOf(true, false), engine.holds)
        assertEquals(false, voice.call.value?.pushToTalkHeld)
    }

    @Test
    fun shrinkingIntoTheCallWindowReleasesAHeldTalkButton() = runTest {
        val settings = kotlinx.coroutines.flow.MutableStateFlow(MediaSettings(inputMode = InputMode.PushToTalk))
        val engine = FakeEngineControls()
        val voice = voice(FakeVoiceCore(view = samCall()), settings = settings, engineControls = engine)
        runCurrent()
        voice.setPushToTalkHeld(true)
        runCurrent()

        val before = SemaphoreHost.windowVoice
        SemaphoreHost.windowVoice = { voice }
        try {
            SemaphoreHost.smallWindow(true)
            runCurrent()
            assertEquals(listOf(true, false), engine.holds)
        } finally {
            SemaphoreHost.windowVoice = before
            SemaphoreHost.smallWindow(false)
        }
    }

    @Test
    fun leavingPushToTalkReleasesTheTalkButton() = runTest {
        val settings = kotlinx.coroutines.flow.MutableStateFlow(MediaSettings(inputMode = InputMode.PushToTalk))
        val engine = FakeEngineControls()
        val voice = voice(FakeVoiceCore(view = samCall()), settings = settings, engineControls = engine)
        runCurrent()
        voice.setPushToTalkHeld(true)
        runCurrent()

        settings.value = settings.value.copy(inputMode = InputMode.VoiceActivity)
        runCurrent()

        assertEquals("the gate closes with the mode", listOf(true, false), engine.holds)
        assertEquals(false, voice.call.value?.pushToTalk)
        assertEquals(false, voice.call.value?.pushToTalkHeld)
    }

    @Test
    fun aMutedMicCannotHoldTheTalkButton() = runTest {
        val settings = kotlinx.coroutines.flow.MutableStateFlow(MediaSettings(inputMode = InputMode.PushToTalk))
        val engine = FakeEngineControls()
        val voice = voice(FakeVoiceCore(view = samCall().copy(muted = true, micOff = true)), settings = settings, engineControls = engine)
        runCurrent()
        voice.setPushToTalkHeld(true)
        runCurrent()
        assertEquals("a muted mic stays muted", emptyList<Boolean>(), engine.holds)
        assertEquals(false, voice.call.value?.pushToTalkHeld)

        // A moderator's mute ends a hold already down.
        val live = FakeEngineControls()
        val otherCore = FakeVoiceCore(view = samCall())
        val other = voice(otherCore, settings = settings, engineControls = live)
        runCurrent()
        other.setPushToTalkHeld(true)
        runCurrent()
        assertEquals(listOf(true), live.holds)

        otherCore.view = samCall().copy(serverMuted = true)
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertEquals("a moderator's mute closes the gate", listOf(true, false), live.holds)
        assertEquals(false, other.call.value?.pushToTalkHeld)
    }

    @Test
    fun goingToTheBackgroundReleasesTheTalkButton() = runTest {
        val settings = kotlinx.coroutines.flow.MutableStateFlow(MediaSettings(inputMode = InputMode.PushToTalk))
        val engine = FakeEngineControls()
        val voice = voice(FakeVoiceCore(view = samCall()), settings = settings, engineControls = engine)
        runCurrent()
        voice.setPushToTalkHeld(true)
        runCurrent()
        assertEquals(listOf(true), engine.holds)

        voice.backgrounded()
        runCurrent()

        assertEquals("the mic must not stay open behind the app", listOf(true, false), engine.holds)
        assertEquals(false, voice.call.value?.pushToTalkHeld)
    }

    // ----- the buttons are core's --------------------------------------------------------------

    private class Buttons(val core: FakeVoiceCore, val voice: VoiceStore, val engine: FakeEngineControls, val platform: FakePlatform) {
        val mic get() = voice.call.value!!.controls.mic
        val camera get() = voice.call.value!!.controls.camera
    }

    private fun TestScope.buttons(
        view: VoiceView = samCall(),
        pushToTalk: Boolean = false,
    ): Buttons {
        val core = FakeVoiceCore(view = view)
        val engine = FakeEngineControls()
        val platform = FakePlatform()
        val settings = kotlinx.coroutines.flow.MutableStateFlow(
            MediaSettings(inputMode = if (pushToTalk) InputMode.PushToTalk else InputMode.VoiceActivity),
        )
        val voice = voice(core, platform, settings = settings, engineControls = engine)
        runCurrent()
        return Buttons(core, voice, engine, platform)
    }

    private fun TestScope.change(b: Buttons, change: (VoiceView) -> VoiceView) {
        b.core.view = change(b.core.view)
        events.tryEmit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
    }

    private fun rejoining(view: VoiceView) =
        view.copy(status = VoiceStatus.RECONNECTING, rightsKnown = false, reconnectAttempt = 1u)

    @Test
    fun aModeratorsMuteAndARoomThatRefusesDisableTheMicAndSayWhy() = runTest {
        val b = buttons()
        assertEquals(ControlAction.TurnOff, b.mic.action)

        change(b) { it.copy(serverMuted = true, muted = true) }
        assertEquals("Muted by a moderator", b.mic.label)
        assertEquals(ControlAction.None, b.mic.action)
        b.voice.toggleMute()
        runCurrent()
        assertEquals("nothing is asked of core", emptyList<Boolean>(), b.core.mutes)

        change(b) { samCall().copy(local = it.local.copy(maySpeak = false)) }
        assertEquals("You can't speak in this channel", b.mic.label)
        assertEquals(ControlAction.None, b.mic.action)
    }

    @Test
    fun aTimeoutSaysWhenItEnds() = runTest {
        val b = buttons()
        b.core.timedOutUntil = 1_800_000_000_000
        change(b) { it.copy(local = it.local.copy(maySpeak = false, mayCamera = false)) }
        val text = "Timed out: you can listen until ${shortTime(1_800_000_000_000)}"
        assertEquals(text, b.mic.label)
        assertEquals(text, b.mic.reason)
        assertEquals(text, b.camera.reason)
    }

    @Test
    fun aMicThatFailsIsSaidAndAHoldOnItEnds() = runTest {
        val b = buttons(pushToTalk = true)
        b.voice.setPushToTalkHeld(true)
        runCurrent()
        assertEquals("Talking", b.mic.label)

        b.engine.micUnpublished.value = true
        runCurrent()

        assertEquals(ControlState.Failed, b.mic.state)
        assertEquals("The microphone isn't available, so you're listening only.", b.mic.reason)
        assertEquals("the gate closes with the mic", listOf(true, false), b.engine.holds)
        assertEquals(false, b.voice.call.value?.pushToTalkHeld)

        b.engine.micUnpublished.value = false
        runCurrent()
        assertEquals("back again", ControlAction.Hold, b.mic.action)
        b.platform.micDowngraded.value = true
        runCurrent()
        assertEquals("the service lost the mic type", ControlState.Failed, b.mic.state)
    }

    /** The service took the call without the microphone type. */
    private fun TestScope.refuseMic(b: Buttons) {
        b.platform.micDowngraded.value = true
        runCurrent()
    }

    @Test
    fun aRefusedServiceMicClosesTheMicThroughCore() = runTest {
        val b = buttons()
        refuseMic(b)

        assertEquals("closed through core, not only drawn closed", listOf(true), b.core.mutes)
        assertEquals(true, b.voice.call.value?.muted)
        assertEquals("Unmute", b.mic.label)
        assertEquals(ControlAction.TurnOn, b.mic.action)
        assertEquals("the notification follows", listOf(true), b.platform.updates.takeLast(1))
    }

    @Test
    fun aMuteLiftedByAnythingElseIsClosedAgain() = runTest {
        val b = buttons()
        refuseMic(b)
        // A rejoin, a hold's end or a headset put the mic back.
        change(b) { it.copy(muted = false, micOff = false, status = VoiceStatus.CONNECTED) }
        assertEquals(listOf(true, true), b.core.mutes)
        change(b) { rejoining(it.copy(muted = false, micOff = false)) }
        assertEquals(listOf(true, true, true), b.core.mutes)
        assertEquals("no press was made", emptyList<Boolean>(), b.core.presses)
    }

    @Test
    fun aModeratorsMuteDoesNotLeaveTheRefusedMicOpenForLater() = runTest {
        val b = buttons()
        change(b) { it.copy(serverMuted = true, muted = true) }
        refuseMic(b)
        assertEquals(listOf(true), b.core.mutes)
        assertEquals(ControlAction.None, b.mic.action)
    }

    @Test
    fun aMuteOfMyOwnIsLeftAlone() = runTest {
        val b = buttons(samCall().copy(muted = true, micOff = true))
        refuseMic(b)
        assertEquals(emptyList<Boolean>(), b.core.mutes)
    }

    @Test
    fun unmuteAsksAndroidAgainAndOpensTheMicOnlyIfItWorked() = runTest {
        val b = buttons()
        refuseMic(b)
        b.platform.grantsMic = false

        b.voice.toggleMute()
        runCurrent()
        assertEquals(1, b.platform.micStarts)
        assertEquals("still refused: nothing opened", emptyList<Boolean>(), b.core.presses)
        assertEquals(true, b.voice.call.value?.muted)

        b.platform.grantsMic = true
        b.voice.toggleMute()
        runCurrent()
        assertEquals(2, b.platform.micStarts)
        assertEquals(listOf(false), b.core.presses)
        assertEquals("Mute", b.mic.label)
    }

    @Test
    fun offScreenNothingIsRestartedAndTheMicStaysClosed() = runTest {
        var visible = true
        val core = FakeVoiceCore(view = samCall())
        val platform = FakePlatform()
        val voice = voice(core, platform, inForeground = { visible })
        runCurrent()
        platform.micDowngraded.value = true
        runCurrent()
        visible = false

        voice.toggleMute()
        runCurrent()

        assertEquals(0, platform.micStarts)
        assertEquals(emptyList<Boolean>(), core.presses)
    }

    @Test
    fun onPushToTalkARefusedMicEndsTheHoldAndUnmuteBringsTheTalkButtonBack() = runTest {
        val b = buttons(pushToTalk = true)
        b.voice.setPushToTalkHeld(true)
        runCurrent()

        refuseMic(b)
        assertEquals(listOf(true, false), b.engine.holds)
        assertEquals(listOf(true), b.core.mutes)
        assertEquals("Unmute", b.mic.label)
        b.voice.setPushToTalkHeld(true)
        runCurrent()
        assertEquals("a press opens nothing", listOf(true, false), b.engine.holds)

        b.voice.toggleMute()
        runCurrent()
        assertEquals(ControlAction.Hold, b.mic.action)
    }

    @Test
    fun aMicTheEngineGaveUpOnIsRetriedWithOneTap() = runTest {
        val b = buttons()
        // The give-up mutes the engine, and no mute of my own.
        change(b) { it.copy(muted = true, micOff = false) }
        b.engine.micUnpublished.value = true
        runCurrent()
        assertEquals("Unmute", b.mic.label)

        b.voice.toggleMute()
        runCurrent()

        assertEquals(listOf(false), b.core.presses)
    }

    @Test
    fun unmuteWhileDeafenedIsAPressAndNeedsNoWords() = runTest {
        for (pushToTalk in listOf(false, true)) {
            val b = buttons(samCall().copy(deafened = true, muted = true), pushToTalk = pushToTalk)
            assertEquals("Unmute", b.mic.label)
            assertEquals(null, b.mic.reason)
            assertEquals(null, b.mic.says)
            b.voice.toggleMute()
            runCurrent()
            assertEquals(listOf(false), b.core.presses)
            assertEquals(false, b.voice.call.value?.deafened)
        }
    }

    @Test
    fun aListenOnlyCallIsKnownWhileItConnects() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        joinSquad(voice, muted = true, micAllowed = false)
        change(Buttons(core, voice, FakeEngineControls(), FakePlatform())) { it.copy(status = VoiceStatus.CONNECTING) }
        assertEquals(false, voice.call.value?.micAllowed)
    }

    @Test
    fun aHoldEndingIsNoPressAndKeepsARefusedMicClosed() = runTest {
        val held = heldDm(mutedBefore = false, deafenedBefore = false)
        held.platform.micDowngraded.value = true
        runCurrent()
        assertTrue(held.telecom.fireSetActive("dm-priya") == true)
        runCurrent()
        events.tryEmit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertEquals(emptyList<Boolean>(), held.core.presses)
        assertEquals(true, held.core.view().micOff)
    }

    @Test
    fun theTalkButtonSaysTalkingOnlyWhileItHolds() = runTest {
        val b = buttons(pushToTalk = true)
        assertEquals("Hold to talk", b.mic.label)
        b.voice.setPushToTalkHeld(true)
        runCurrent()
        assertEquals("Talking", b.mic.label)
        assertEquals(ControlState.On, b.mic.state)
        b.voice.setPushToTalkHeld(false)
        runCurrent()
        assertEquals("Hold to talk", b.mic.label)
    }

    @Test
    fun aPressWhileRejoiningNeitherOpensTheMicNorMutes() = runTest {
        val b = buttons(pushToTalk = true)
        change(b, ::rejoining)
        assertEquals("still a button to hold", ControlAction.Hold, b.mic.action)
        assertEquals("Reconnecting voice\u2026", b.mic.reason)

        b.voice.setPushToTalkHeld(true)
        runCurrent()
        b.voice.toggleMute()
        runCurrent()

        assertEquals(emptyList<Boolean>(), b.engine.holds)
        assertEquals(emptyList<Boolean>(), b.core.mutes)
        assertEquals(false, b.voice.call.value?.pushToTalkHeld)
    }

    @Test
    fun aHoldThatRunsIntoARejoinStillClosesOnRelease() = runTest {
        val b = buttons(pushToTalk = true)
        b.voice.setPushToTalkHeld(true)
        runCurrent()
        change(b, ::rejoining)
        assertEquals("Hold to talk", b.mic.label)

        b.voice.setPushToTalkHeld(false)
        runCurrent()

        assertEquals(listOf(true, false), b.engine.holds)
        assertEquals(false, b.voice.call.value?.pushToTalkHeld)
    }

    @Test
    fun aDeafenDuringAHoldClosesTheMicAndAPressUndeafens() = runTest {
        val b = buttons(pushToTalk = true)
        b.voice.setPushToTalkHeld(true)
        runCurrent()

        change(b) { it.copy(deafened = true, muted = true) }

        assertEquals(listOf(true, false), b.engine.holds)
        assertEquals("Unmute", b.mic.label)
        b.voice.toggleMute()
        runCurrent()
        assertEquals("the press lifts both, as desktop's", listOf(false), b.core.presses)
        assertEquals(false, b.voice.call.value?.deafened)
        assertEquals("push to talk waits for a new press", listOf(true, false), b.engine.holds)
    }

    @Test
    fun mutedWithPushToTalkATapUnmutes() = runTest {
        val b = buttons(samCall().copy(muted = true, micOff = true), pushToTalk = true)
        assertEquals("Unmute", b.mic.label)
        assertEquals(ControlAction.TurnOn, b.mic.action)
        assertNull("nothing to say: the press shows", b.mic.says)
        b.voice.toggleMute()
        runCurrent()
        assertEquals(listOf(false), b.core.mutes)
        assertEquals("Hold to talk", b.mic.label)
    }

    @Test
    fun whileRejoiningTheCameraCanOnlyBeTurnedOff() = runTest {
        val b = buttons()
        change(b, ::rejoining)
        assertEquals(ControlAction.None, b.camera.action)
        assertEquals("Reconnecting voice\u2026", b.camera.reason)

        change(b) { it.copy(local = it.local.copy(camera = LocalShare.Failed("it couldn't be started"))) }
        assertEquals("a failed one too", ControlAction.None, b.camera.action)

        change(b) { it.copy(local = it.local.copy(camera = LocalShare.On)) }
        assertEquals("Turn off camera", b.camera.label)
        assertEquals(ControlAction.TurnOff, b.camera.action)
    }

    @Test
    fun aRoomThatRefusesTheCameraDisablesIt() = runTest {
        val b = buttons(samCall().copy(local = media().copy(mayCamera = false)))
        assertEquals("You can't use video in this channel", b.camera.label)
        assertEquals(ControlAction.None, b.camera.action)
    }

    @Test
    fun aCameraThatFailsSaysSoAndRetries() = runTest {
        val b = buttons()
        b.core.cameraFails = "this device has no camera"
        b.voice.toggleCamera()
        runCurrent()

        assertEquals("Retry camera", b.camera.label)
        assertEquals("Camera failed: this device has no camera", b.voice.call.value!!.controls.failure)

        b.voice.toggleCamera()
        runCurrent()
        assertEquals(listOf(true, true), b.core.cameras)
        assertEquals("Turn off camera", b.camera.label)
        assertNull(b.voice.call.value!!.controls.failure)
    }

    @Test
    fun aHeldCallsMicIsResume() = runTest {
        val held = heldDm(mutedBefore = false, deafenedBefore = false)
        assertEquals("Resume", held.voice.call.value!!.controls.mic.label)
        assertEquals(ControlAction.Resume, held.voice.call.value!!.controls.mic.action)
    }

    @Test
    fun theFlipGoesToTheEngine() = runTest {
        val engine = FakeEngineControls()
        val voice = voice(FakeVoiceCore(view = samCall()), engineControls = engine)
        runCurrent()
        voice.switchCamera()
        runCurrent()
        assertEquals(1, engine.flips)
    }

    // ----- someone's options in the call (ParticipantSheet) ----------------------------------

    private fun samCall() = connected(
        participants = listOf(participant("u-me", "Me", self = true), participant("u-sam", "Sam")),
    )

    @Test
    fun theCallCarriesItsOwnCommunityForTheSheet() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core, FakePlatform())
        joinSquad(voice)
        voiceChanged(core, samCall())
        assertEquals("c-couch", voice.call.value!!.communityId)
    }

    @Test
    fun keptVolumesArePushedIntoCoreBeforeEveryJoin() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform()
        platform.volumes.saveUser(ACCOUNT, "u-sam", 150)
        platform.volumes.saveStream(ACCOUNT, "u-sam", 40)
        val voice = voice(core, platform)
        joinSquad(voice)
        assertEquals(listOf("user u-sam 150", "stream u-sam 40"), core.volumes)
        assertEquals(1, core.joins.size)
        assertEquals("before the join", listOf("volume", "volume", "join"), core.log.take(3))
    }

    @Test
    fun anotherAccountOnThePhoneDoesNotGetTheFirstOnesVolumes() = runTest {
        val platform = FakePlatform()
        // Account A mutes Sam for themselves.
        val first = FakeVoiceCore(view = samCall())
        val a = voice(first, platform)
        a.setMutedForMe("u-sam", true)
        runCurrent()
        assertEquals(mapOf("u-sam" to 0), platform.volumes.load(ACCOUNT).user)
        // Account B (another user on the same server) signs in on the same phone and joins.
        val second = FakeVoiceCore(view = disconnected()).apply { me = "u-other" }
        val b = voice(second, platform)
        joinSquad(b)
        assertTrue("B's join pushes none of A's volumes", second.volumes.isEmpty())
        // The same user on another server is another account too.
        val third = FakeVoiceCore(view = disconnected())
        joinSquad(voice(third, platform, server = "https://elsewhere.example"))
        assertTrue(third.volumes.isEmpty())
        // A again: theirs come back.
        val again = FakeVoiceCore(view = disconnected())
        joinSquad(voice(again, platform))
        assertEquals(listOf("user u-sam 0"), again.volumes)
    }

    @Test
    fun twoAccountsSharingOneEngineDoNotShareVolumes() = runTest {
        val gateway = app.semaphorechat.android.voice.FakeRoomGateway()
        val engine = app.semaphorechat.android.voice.LiveKitMediaEngine(
            gateway,
            object : app.semaphorechat.android.voice.MediaEngineCore {
                override fun ingestMediaReport(call: ULong, report: uniffi.semaphore.MediaReport) = Unit
                override suspend fun voiceToken(): String = "token"
                override fun roomCloseEndsCall(): Boolean = false
            },
            backgroundScope,
            app.semaphorechat.android.voice.VoiceLog { _, _ -> },
        )
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        val platform = FakePlatform()

        // Account A silences Sam and his share, and lets go of both sliders (kept for A).
        val a = voice(FakeVoiceCore(view = samCall()).apply { this.engine = engine }, platform)
        runCurrent()
        a.setVolume("u-sam", 0)
        a.saveVolume("u-sam")
        a.setStreamVolume("u-sam", 0)
        a.saveStreamVolume("u-sam")
        runCurrent()
        val heard = gateway.subscribe("u-sam")
        val heardShare = gateway.subscribe("u-sam", screenShareAudio = true)
        runCurrent()
        assertEquals(0.0, heard.volume, 0.0001)
        assertEquals(0.0, heardShare.volume, 0.0001)

        // Sign-out, as SemaphoreHost wires it: the voice store, then the engine that outlives the account.
        a.sessionEnded()
        engine.sessionEnded()
        runCurrent()

        // Account B signs in on the same engine and joins a call with Sam: the default, not A's.
        val b = voice(FakeVoiceCore(view = disconnected()).apply { me = "u-other"; this.engine = engine }, platform)
        joinSquad(b)
        val bMic = gateway.subscribe("u-sam")
        val bShare = gateway.subscribe("u-sam", screenShareAudio = true)
        runCurrent()
        assertEquals("B hears Sam at 100%", 1.0, bMic.volume, 0.0001)
        assertEquals("B hears the share at 100%", 1.0, bShare.volume, 0.0001)

        // B signs out; A signs in again and their saved volumes come back.
        b.sessionEnded()
        engine.sessionEnded()
        runCurrent()
        val again = voice(FakeVoiceCore(view = disconnected()).apply { this.engine = engine }, platform)
        joinSquad(again)
        val aMic = gateway.subscribe("u-sam")
        val aShare = gateway.subscribe("u-sam", screenShareAudio = true)
        runCurrent()
        assertEquals("A's kept volume is back", 0.0, aMic.volume, 0.0001)
        assertEquals("A's kept stream volume is back", 0.0, aShare.volume, 0.0001)
    }

    @Test
    fun nothingIsKeptOrPushedWhileSignedOut() = runTest {
        val platform = FakePlatform()
        platform.volumes.saveUser(ACCOUNT, "u-sam", 150)
        val core = FakeVoiceCore(view = samCall()).apply { me = null }
        val voice = voice(core, platform)
        voice.setMutedForMe("u-sam", true)
        runCurrent()
        assertEquals("heard, not kept", listOf("user u-sam 0"), core.volumes)
        assertEquals(mapOf("u-sam" to 150), platform.volumes.load(ACCOUNT).user)
    }

    @Test
    fun aVolumeIsHeardWhileDraggingAndKeptOnlyWhenLetGo() = runTest {
        val core = FakeVoiceCore(view = samCall())
        val platform = FakePlatform()
        val voice = voice(core, platform)
        runCurrent()
        voice.setVolume("u-sam", 120)
        voice.setVolume("u-sam", 180)
        runCurrent()
        assertEquals(listOf("user u-sam 120", "user u-sam 180"), core.volumes)
        assertTrue("nothing kept while dragging", platform.volumes.load(ACCOUNT).user.isEmpty())
        voice.saveVolume("u-sam")
        runCurrent()
        assertEquals(mapOf("u-sam" to 180), platform.volumes.load(ACCOUNT).user)
        voice.setVolume("u-sam", 999)
        runCurrent()
        assertEquals("clamped", "user u-sam 200", core.volumes.last())
        // Back to 100% forgets it.
        voice.setVolume("u-sam", 100)
        voice.saveVolume("u-sam")
        runCurrent()
        assertTrue(platform.volumes.load(ACCOUNT).user.isEmpty())
        voice.setStreamVolume("u-sam", 30)
        voice.saveStreamVolume("u-sam")
        runCurrent()
        assertEquals(mapOf("u-sam" to 30), platform.volumes.load(ACCOUNT).stream)
    }

    @Test
    fun muteForMeSilencesAndUnmutingGoesBackToFullAndBothAreKept() = runTest {
        val core = FakeVoiceCore(view = samCall())
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.setMutedForMe("u-sam", true)
        runCurrent()
        assertEquals(mapOf("u-sam" to 0), platform.volumes.load(ACCOUNT).user)
        voice.setMutedForMe("u-sam", false)
        runCurrent()
        assertEquals(listOf("user u-sam 0", "user u-sam 100"), core.volumes)
        assertTrue(platform.volumes.load(ACCOUNT).user.isEmpty())
    }

    @Test
    fun mutingAStreamSilencesItAndUnmutingGoesBackToFullAndBothAreKept() = runTest {
        val core = FakeVoiceCore(view = samCall())
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.setStreamMuted("u-sam", true)
        runCurrent()
        assertEquals(mapOf("u-sam" to 0), platform.volumes.load(ACCOUNT).stream)
        assertTrue("their voice is left alone", platform.volumes.load(ACCOUNT).user.isEmpty())
        voice.setStreamMuted("u-sam", false)
        runCurrent()
        assertEquals(listOf("stream u-sam 0", "stream u-sam 100"), core.volumes)
        assertTrue(platform.volumes.load(ACCOUNT).stream.isEmpty())
    }

    /** Sam with their voice and their share at these volumes, as core reports them. */
    private fun samAt(user: Int = 100, stream: Int = 100) = connected(
        participants = listOf(
            participant("u-me", "Me", self = true),
            participant("u-sam", "Sam").copy(volumePercent = user.toUInt(), screenShareVolumePercent = stream.toUInt()),
        ),
    )

    @Test
    fun unmutingAStreamGoesBackToTheVolumeFromBeforeTheMute() = runTest {
        val core = FakeVoiceCore(view = samAt(stream = 40))
        val platform = FakePlatform()
        platform.volumes.saveStream(ACCOUNT, "u-sam", 40)
        val voice = voice(core, platform)
        voice.setStreamMuted("u-sam", true)
        runCurrent()
        core.view = samAt(stream = 0)
        // A second mute of a muted stream forgets nothing.
        voice.setStreamMuted("u-sam", true)
        voice.setStreamMuted("u-sam", false)
        runCurrent()
        assertEquals("stream u-sam 40", core.volumes.last())
        assertEquals(mapOf("u-sam" to 40), platform.volumes.load(ACCOUNT).stream)
    }

    @Test
    fun unmutingSomeoneMutedForYouGoesBackToTheVolumeFromBefore() = runTest {
        val core = FakeVoiceCore(view = samAt(user = 140))
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.setMutedForMe("u-sam", true)
        runCurrent()
        core.view = samAt(user = 0)
        voice.setMutedForMe("u-sam", false)
        runCurrent()
        assertEquals("user u-sam 140", core.volumes.last())
        assertEquals(mapOf("u-sam" to 140), platform.volumes.load(ACCOUNT).user)
    }

    @Test
    fun aSliderDraggedToZeroIsUnmutedToWhereTheDragStarted() = runTest {
        val core = FakeVoiceCore(view = samAt(user = 0, stream = 0))
        val platform = FakePlatform()
        platform.volumes.saveUser(ACCOUNT, "u-sam", 60)
        platform.volumes.saveStream(ACCOUNT, "u-sam", 40)
        val voice = voice(core, platform)
        voice.saveVolume("u-sam")
        voice.saveStreamVolume("u-sam")
        voice.setMutedForMe("u-sam", false)
        voice.setStreamMuted("u-sam", false)
        runCurrent()
        assertEquals(mapOf("u-sam" to 60), platform.volumes.load(ACCOUNT).user)
        assertEquals(mapOf("u-sam" to 40), platform.volumes.load(ACCOUNT).stream)
    }

    @Test
    fun theLargeStreamIsKeptForItsCallAndDroppedWithItsStreamOrTheCall() = runTest {
        val core = FakeVoiceCore(view = samStreaming())
        val voice = voice(core)
        runCurrent()
        val sam = LargeStream("u-sam", StreamKind.Screen)
        voice.focus.show(sam)
        voiceChanged(core, samStreaming(camera = false))
        assertEquals(sam, voice.focus.large)
        voiceChanged(core, samStreaming(screen = false))
        assertNull("the share ended", voice.focus.large)

        voiceChanged(core, samStreaming())
        voice.focus.show(sam)
        voiceChanged(core, disconnected())
        assertNull("the call ended", voice.focus.large)
    }

    @Test
    fun onlyShowPeopleSharingReachesTheCallAndIsRememberedOnTheDevice() = runTest {
        val platform = FakePlatform()
        val voice = voice(FakeVoiceCore(view = samCall()), platform)
        runCurrent()
        assertFalse(voice.call.value!!.onlySharing)
        voice.setOnlySharing(true)
        runCurrent()
        assertTrue(voice.call.value!!.onlySharing)
        // A later call, and another account's, on the same device.
        val next = voice(FakeVoiceCore(view = samCall()).apply { me = "u-other" }, platform)
        runCurrent()
        assertTrue(next.call.value!!.onlySharing)
    }

    @Test
    fun moderationIsReadForAChannelCallAndAgainWhenItsRightsChange() = runTest {
        val core = FakeVoiceCore(view = samCall())
        core.caps = CallModeration(canServerMute = true, canRemove = true)
        val voice = voice(core)
        runCurrent()
        assertEquals(CallModeration(canServerMute = true, canRemove = true), voice.call.value!!.moderation)
        core.caps = CallModeration()
        events.emit(CoreEvent.ViewChanged(ViewKey.ChannelModeration("vc-squad")))
        runCurrent()
        assertEquals(CallModeration(), voice.call.value!!.moderation)
        val reads = core.capsReads.size
        events.emit(CoreEvent.ViewChanged(ViewKey.ChannelModeration("another")))
        runCurrent()
        assertEquals("another channel's rights are not ours", reads, core.capsReads.size)
    }

    @Test
    fun presenceSaysWhoMayBeModeratedAndUnknownCountsAsYes() = runTest {
        fun call(sam: Boolean?) = connected(
            participants = listOf(participant("u-me", "Me", self = true), participant("u-sam", "Sam", canModerate = sam)),
        )
        val core = FakeVoiceCore(view = call(null))
        core.caps = CallModeration(canServerMute = true, canRemove = true)
        val voice = voice(core)
        runCurrent()
        fun sam() = voice.call.value!!.participants.single { it.id == "u-sam" }
        assertTrue(sam().mayModerate)
        voice.openParticipant("u-sam")
        voice.askRemove("u-sam")
        runCurrent()
        assertEquals("opening asks presence again", listOf("vc-squad"), core.presenceRereads)
        // The answer arrives, or changes, with the confirm up: it goes, the sheet stays.
        core.view = call(false)
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertFalse(sam().mayModerate)
        assertEquals(ParticipantSheetState("u-sam"), voice.call.value!!.sheet)
        core.view = call(true)
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertTrue(sam().mayModerate)
        assertNull(voice.call.value!!.sheet!!.removal)
    }

    @Test
    fun aDmCallHasNoModeration() = runTest {
        val core = FakeVoiceCore(view = samCall().copy(channelId = null, room = VoiceRoom.Dm("dm-1")))
        core.caps = CallModeration(canServerMute = true, canRemove = true)
        val voice = voice(core)
        runCurrent()
        assertEquals(CallModeration(), voice.call.value!!.moderation)
        assertTrue(core.capsReads.isEmpty())
    }

    @Test
    fun theSheetOpensClosesAndGoesWhenTheyLeave() = runTest {
        val core = FakeVoiceCore(view = samCall())
        val voice = voice(core)
        runCurrent()
        voice.openParticipant("u-sam")
        runCurrent()
        assertEquals(ParticipantSheetState("u-sam"), voice.call.value!!.sheet)
        voice.closeParticipant()
        runCurrent()
        assertNull(voice.call.value!!.sheet)
        voice.openParticipant("u-sam")
        runCurrent()
        core.view = connected(participants = listOf(participant("u-me", "Me", self = true)))
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertNull("Sam left", voice.call.value!!.sheet)
        // Back in the call: the sheet does not come back by itself.
        core.view = samCall()
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertNull(voice.call.value!!.sheet)
    }

    @Test
    fun aServerMuteClosesTheSheetAndARefusalSaysSo() = runTest {
        val core = FakeVoiceCore(view = samCall())
        val voice = voice(core)
        runCurrent()
        voice.openParticipant("u-sam")
        voice.serverMute("u-sam", true)
        runCurrent()
        assertEquals(listOf("u-sam" to true), core.serverMutes)
        assertNull(voice.call.value!!.sheet)
        core.moderationFails = true
        voice.openParticipant("u-sam")
        voice.serverMute("u-sam", false)
        runCurrent()
        assertEquals("Couldn't unmute Sam", voice.call.value!!.sheet?.muteError)
    }

    @Test
    fun aRefusalTheServerExplainedShowsItsReason() = runTest {
        val core = FakeVoiceCore(view = samCall())
        core.refusal = "You can only server mute someone you outrank"
        val voice = voice(core)
        runCurrent()
        voice.openParticipant("u-sam")
        voice.serverMute("u-sam", true)
        runCurrent()
        assertEquals("You can only server mute someone you outrank", voice.call.value!!.sheet?.muteError)
        core.refusal = "You can only remove someone you outrank"
        voice.askRemove("u-sam")
        voice.confirmRemove()
        runCurrent()
        assertEquals(RemovalState(error = "You can only remove someone you outrank"), voice.call.value!!.sheet?.removal)
    }

    @Test
    fun removeAsksFirstThenClosesTheSheetOrShowsTheRefusal() = runTest {
        val core = FakeVoiceCore(view = samCall())
        val voice = voice(core)
        runCurrent()
        voice.openParticipant("u-sam")
        voice.confirmRemove()
        runCurrent()
        assertTrue("nothing without the confirm", core.removals.isEmpty())
        voice.askRemove("u-sam")
        runCurrent()
        assertEquals(RemovalState(), voice.call.value!!.sheet?.removal)
        voice.cancelRemove()
        runCurrent()
        assertNull(voice.call.value!!.sheet?.removal)
        core.moderationFails = true
        voice.askRemove("u-sam")
        voice.confirmRemove()
        runCurrent()
        assertEquals(listOf("u-sam"), core.removals)
        assertEquals(RemovalState(error = "Couldn't remove Sam from the call."), voice.call.value!!.sheet?.removal)
        core.moderationFails = false
        voice.confirmRemove()
        runCurrent()
        assertEquals(listOf("u-sam", "u-sam"), core.removals)
        assertNull(voice.call.value!!.sheet)
    }

    @Test
    fun aPlayingSoundIsOnItsPlayersTileUntilItEndsOrTheyLeave() {
        val sam = participant("u-sam", "Sam")
        val ann = participant("u-ann", "Ann")
        fun sounds(view: VoiceView) = voiceCallModel(view, "Squad")!!.participants.associate { it.id to it.sound }
        val horn = PlayingSoundView(playId = "p1", userId = "u-sam", name = "Airhorn", emoji = "!")
        val drum = PlayingSoundView(playId = "p2", userId = "u-ann", name = "Rimshot", emoji = null)
        val view = connected(participants = listOf(sam, ann))
        assertEquals(mapOf("u-sam" to null, "u-ann" to null), sounds(view))
        assertEquals(
            mapOf("u-sam" to TileSound("!", "Airhorn"), "u-ann" to TileSound(null, "Rimshot")),
            sounds(view.copy(soundsPlaying = listOf(horn, drum))),
        )
        assertEquals(mapOf("u-sam" to null, "u-ann" to TileSound(null, "Rimshot")), sounds(view.copy(soundsPlaying = listOf(drum))))
        // Sam left while the list still has their sound: it is on nobody's tile.
        assertEquals(mapOf("u-ann" to null), sounds(view.copy(participants = listOf(ann), soundsPlaying = listOf(horn))))
    }

    @Test
    fun muteSoundboardReachesCoreAtOnceAndAgainAfterARestart() = runTest {
        val platform = FakePlatform()
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core, platform)
        voice.setSoundboardMuted("u-sam", true)
        voice.setSoundboardMuted("u-ann", true)
        voice.setSoundboardMuted("u-ann", false)
        runCurrent()
        assertEquals(setOf("u-sam"), core.soundboardMutes)
        assertEquals(setOf("u-sam"), platform.volumes.soundboardMuted())

        // A new process: a new core and store over what the device kept.
        val again = FakeVoiceCore(view = disconnected())
        val restarted = voice(again, platform)
        restarted.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()
        assertEquals(setOf("u-sam"), again.soundboardMutes)
    }

    @Test
    fun theVolumesAndShareAudioReachTheModel() {
        val sam = participant("u-sam", "Sam", screenShare = VideoTrackView("s-sam", 1920u, 1080u))
            .copy(volumePercent = 150u, screenShareVolumePercent = 40u, screenShareAudio = true)
        val model = voiceCallModel(connected(participants = listOf(sam)), "Squad Up")!!
        val person = model.participants.single()
        assertEquals(150, person.volumePercent)
        assertEquals(40, person.streamVolumePercent)
        assertTrue(person.shareAudio)
        val stopped = voiceCallModel(connected(participants = listOf(sam.copy(screenShare = null))), "Squad Up")!!
        assertFalse("no share, no stream slider", stopped.participants.single().shareAudio)
    }

    @Test
    fun someoneWithNoNameIsShownByTheirIdentity() {
        val nameless = participant("demo", "").copy(user = UserView(id = "demo", username = "", displayName = null, avatarFileId = null))
        val model = voiceCallModel(connected(participants = listOf(nameless)), "Squad Up")!!
        assertEquals("demo", model.participants.single().name)
    }

    // ----- the adapter ---------------------------------------------------------------------

    @Test
    fun someoneElsesScreenShareBecomesItsOwnTileAndOursNever() {
        val surfaces = mutableListOf<String>()
        val view = connected(
            participants = listOf(
                participant("u-me", "Me", self = true, screenShare = VideoTrackView("s-mine", 1080u, 2400u)),
                participant("u-sam", "Sam", screenShare = VideoTrackView("s-sam", 1920u, 1080u)),
            ),
        ).copy(local = media().copy(screen = LocalShare.On, mayShare = true))
        // Core may still say we share (another device, state left over from an update): no tile.
        val model = voiceCallModel(
            view,
            "Squad Up",
            videoSurface = { surfaces += it; null },
            watched = setOf(WatchedStream("u-sam", WatchKind.SCREEN), WatchedStream("u-me", WatchKind.SCREEN)),
        )!!
        val me = model.participants.first { it.self }
        val sam = model.participants.first { !it.self }
        assertNull("no share tile under our own name", me.screenTrack)
        assertFalse(me.shareAudio)
        assertEquals("s-sam", sam.screenTrack)
        assertEquals("only Sam's share is looked up for frames", listOf("s-sam"), surfaces)
    }

    @Test
    fun theReplayRetryRunsAtTheTimeCoreAsks() = runTest {
        val core = FakeVoiceCore()
        core.now = { testScheduler.currentTime }
        voice(core)
        runCurrent()
        core.view = core.view.copy(replayRetryAtMs = 5_000uL)
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()

        testScheduler.advanceTimeBy(4_999)
        runCurrent()
        assertTrue("not before its time", core.replayRetries.isEmpty())
        testScheduler.advanceTimeBy(1)
        runCurrent()
        assertEquals(listOf(5_000L), core.replayRetries)

        // Core cleared it: no second retry, however long the call goes on.
        testScheduler.advanceTimeBy(60_000)
        runCurrent()
        assertEquals(1, core.replayRetries.size)
    }

    @Test
    fun aReplayRetryCoreCallsTooEarlyIsAskedAgain() = runTest {
        val core = FakeVoiceCore()
        core.now = { testScheduler.currentTime }
        // The first call is "too early": core keeps the same time.
        var calls = 0
        core.onRetryReplay = { if (++calls > 1) it.view = it.view.copy(replayRetryAtMs = null) }
        voice(core)
        runCurrent()
        core.view = core.view.copy(replayRetryAtMs = 1_000uL)
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        testScheduler.advanceTimeBy(1_000)
        runCurrent()
        assertEquals(1, core.replayRetries.size)
        testScheduler.advanceTimeBy(REPLAY_RETRY_RECHECK_MS)
        runCurrent()
        assertEquals("asked again, not busy-looping", listOf(1_000L, 1_000L + REPLAY_RETRY_RECHECK_MS), core.replayRetries)
    }

    @Test
    fun aReplayRetryThatGoesAwayIsNotRun() = runTest {
        val core = FakeVoiceCore()
        voice(core)
        runCurrent()
        core.view = core.view.copy(replayRetryAtMs = 2_000uL)
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        // The share ended: core drops the retry.
        core.view = core.view.copy(replayRetryAtMs = null)
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        testScheduler.advanceTimeBy(10_000)
        runCurrent()
        assertTrue(core.replayRetries.isEmpty())

        // A new time replaces an old one rather than adding a second timer.
        core.view = core.view.copy(replayRetryAtMs = (testScheduler.currentTime + 20_000).toULong())
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        core.view = core.view.copy(replayRetryAtMs = (testScheduler.currentTime + 30_000).toULong())
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        testScheduler.advanceTimeBy(25_000)
        runCurrent()
        assertTrue("the 20 s timer was replaced", core.replayRetries.isEmpty())
        testScheduler.advanceTimeBy(10_000)
        runCurrent()
        assertEquals(1, core.replayRetries.size)
    }

    @Test
    fun theCameraButtonFollowsCoreAndThePermission() {
        val on = voiceCallModel(connected().copy(local = media(camera = LocalShare.On)), "Squad Up")!!
        assertEquals(true, on.cameraOn)
        assertEquals("Turn off camera", on.controls.camera.label)
        assertEquals(ControlState.On, on.controls.camera.state)

        val off = voiceCallModel(connected(), "Squad Up", host = callHost(cameraAllowed = false))!!
        assertEquals(false, off.cameraOn)
        assertEquals("Allow the camera to turn on", off.controls.camera.label)
        assertEquals(ControlAction.AskPermission, off.controls.camera.action)
    }

    @Test
    fun eachCoreStatusBecomesTheScreensStatus() {
        assertEquals(CallStatus.Disconnected, callStatus(VoiceStatus.DISCONNECTED))
        assertEquals(CallStatus.Connecting, callStatus(VoiceStatus.CONNECTING))
        assertEquals(CallStatus.Connected, callStatus(VoiceStatus.CONNECTED))
        assertEquals(CallStatus.Reconnecting, callStatus(VoiceStatus.RECONNECTING))
        assertNull("no call to draw", voiceCallModel(disconnected(), "Squad Up"))
        assertNull("no room yet", voiceCallModel(connected().copy(room = null), "Squad Up"))
    }

    @Test
    fun theCallCarriesItsStatusReconnectAttemptAndError() {
        val model = voiceCallModel(connected(reconnectAttempt = 3u, error = "Lost the network"), "Squad Up")
        assertNotNull(model)
        assertEquals(CallStatus.Connected, model!!.status)
        assertEquals(3, model.reconnectAttempt)
        assertEquals("Lost the network", model.error)
        assertEquals("Squad Up", model.roomName)
    }

    @Test
    fun selfComesFirstInTheParticipants() {
        val model = voiceCallModel(
            connected(
                participants = listOf(
                    participant("u-2", "Sam", self = false),
                    participant("u-1", "Ada", self = true, speaking = true),
                    participant("u-3", "Kit", self = false, muted = true, serverMuted = true),
                ),
            ),
            "Squad Up",
        )
        assertEquals(listOf("Ada", "Sam", "Kit"), model!!.participants.map { it.name })
        assertTrue(model.participants.first().self)
        assertTrue(model.participants.first().speaking)
        assertTrue(model.participants.last().serverMuted)
    }

    @Test
    fun everyEndingSaysWhyAndOnlyALostConnectionOffersRetry() {
        val expected = mapOf(
            VoiceEndReason.DUPLICATE_IDENTITY to Triple(AlertSeverity.Info, "You joined from another device", false),
            VoiceEndReason.PARTICIPANT_REMOVED to Triple(AlertSeverity.Warning, "You were removed from the voice channel", false),
            VoiceEndReason.ROOM_DELETED to Triple(AlertSeverity.Info, "The voice channel was closed", false),
            VoiceEndReason.RECONNECT_FAILED to Triple(AlertSeverity.Danger, "Lost connection to voice and could not reconnect", true),
            VoiceEndReason.ACCESS_LOST to Triple(AlertSeverity.Warning, "You no longer have access to this voice channel", false),
            VoiceEndReason.CHANNEL_NOT_FOUND to Triple(AlertSeverity.Warning, "This voice channel no longer exists", false),
            VoiceEndReason.SESSION_EXPIRED to Triple(AlertSeverity.Warning, "Your session has ended. Sign in again to rejoin voice", false),
            VoiceEndReason.CALL_DECLINED to Triple(AlertSeverity.Info, "Call declined", false),
            VoiceEndReason.OTHER to Triple(AlertSeverity.Info, "The call ended", false),
        )
        assertEquals(VoiceEndReason.entries.toSet(), expected.keys)
        expected.forEach { (reason, words) ->
            val ended = VoiceEnded(
                room = VoiceRoom.Channel("vc-squad", "c-couch"),
                reason = reason, whileReconnecting = reason == VoiceEndReason.RECONNECT_FAILED,
                error = "gone",
                options = VoiceJoinOptions(muted = true, deafened = false),
            )
            val notice = voiceEndedModel(ended, "Squad Up").notice
            assertEquals(reason.name, words, Triple(notice.severity, notice.title, notice.retry))
            assertTrue(reason.name, notice.message.isNotBlank())
        }
    }

    /** A join the engine drops for a reason it names: an ending of the room being joined, by name. */
    @Test
    fun anEndingWhileJoiningNamesTheRoomThatWasJoined() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        core.view = disconnected(
            ended = VoiceEnded(
                VoiceRoom.Channel("vc-squad", "c-couch"), reason = VoiceEndReason.PARTICIPANT_REMOVED,
                whileReconnecting = false, error = "PARTICIPANT_REMOVED", options = VoiceJoinOptions(muted = false, deafened = false),
            ),
        )
        core.joinFails = "the call was left while joining"
        voice.joinPrejoin(muted = false, micAllowed = true)
        runCurrent()

        assertNull("nothing failed", voice.joinError.value)
        assertEquals("Squad Up", voice.ended.value!!.model.roomName)
        assertFalse(voice.ended.value!!.model.notice.retry)
        // And it stays so at a later read of the same view.
        voiceChanged(core, core.view)
        assertEquals("Squad Up", voice.ended.value!!.model.roomName)
    }

    /** The dismissed ending is still core's when another room is asked for and nothing is joined. */
    @Test
    fun aDismissedEndingStaysDismissedThroughAnAnswerThatJoinsNothing() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        core.view = disconnected(
            ended = VoiceEnded(
                VoiceRoom.Channel("vc-squad", "c-couch"), reason = VoiceEndReason.PARTICIPANT_REMOVED,
                whileReconnecting = false, error = "PARTICIPANT_REMOVED", options = VoiceJoinOptions(muted = false, deafened = false),
            ),
        )
        core.joinFails = "the call was left while joining"
        voice.joinPrejoin(muted = false, micAllowed = true)
        runCurrent()
        assertEquals("Squad Up", voice.ended.value!!.model.roomName)
        voice.dismissEnded()
        runCurrent()

        core.others = false
        backgroundScope.launch { voice.joinAnsweredDm("dm-1", "Priya", video = false, micAllowed = true) }
        runCurrent()
        assertTrue("nothing was joined", core.dmJoins.isEmpty())
        assertNull(voice.ended.value)
        voiceChanged(core, core.view)
        assertNull(voice.ended.value)
    }

    @Test
    fun thePrejoinMapsTheUsersModeAndNotes() {
        val model = prejoinModel(PrejoinRead(prejoinView()), micDenied = false, time = { "6:12 PM" })
        assertEquals("Squad Up", model.roomName)
        assertEquals(listOf("Priya", "sam"), model.people!!.map { it.name })
        assertEquals(JoinMode.Full, model.mode)
        val timedOut = prejoinModel(PrejoinRead(prejoinView(mode = VoiceJoinMode.LISTEN_ONLY, timedOutUntilMs = 1L)), micDenied = false, time = { "6:12 PM" })
        assertEquals(JoinMode.ListenOnly, timedOut.mode)
        assertEquals("6:12 PM", timedOut.timedOutUntil)
        val loading = prejoinModel(PrejoinRead(prejoinView(state = LoadState.Loading)), micDenied = false)
        assertNull(loading.people)
    }

    @Test
    fun peopleWhoArriveAfterTheSheetOpenedShow() = runTest {
        val core = FakeVoiceCore(view = disconnected(), prejoin = prejoinView(state = LoadState.Loading).copy(users = emptyList()))
        val voice = voice(core)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = true)
        runCurrent()
        assertNull(voice.prejoin.value!!.people)

        core.prejoin = prejoinView()
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()

        assertEquals(listOf("Priya", "sam"), voice.prejoin.value!!.people!!.map { it.name })
        assertTrue("the refused microphone is still known", voice.prejoin.value!!.micDenied)
    }

    @Test
    fun marksChangeUnderARunningJoinWhichStaysShownAsRunning() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        core.joinGate = kotlinx.coroutines.CompletableDeferred()
        val voice = voice(core)
        joinSquad(voice, muted = true)
        assertEquals(true, voice.prejoin.value?.joiningMuted)

        core.deafened = listOf("u-priya")
        core.serverMuted = listOf("u-sam")
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()

        val sheet = voice.prejoin.value!!
        assertEquals(listOf(true, false), sheet.people!!.map { it.deafened })
        assertEquals(listOf(false, true), sheet.people!!.map { it.serverMuted })
        assertEquals("the join is still on its way", true, sheet.joiningMuted)
    }

    @Test
    fun aDismissedSheetStaysClosedWhenTheRoomChanges() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        voice.dismissPrejoin()
        runCurrent()

        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()

        assertNull(voice.prejoin.value)
    }

    @Test
    fun theMarksComeFromTheRoomsOwnRow() {
        fun row(id: String, deafened: String, muted: String) = ChannelRow(
            id = id, communityId = "c-couch", name = id, kind = ChannelKind.VOICE, isPrivate = false,
            position = 0, unreadCount = 0u, mentionCount = 0u, voiceUsers = emptyList(), voiceDeafened = listOf(deafened), voiceServerMuted = listOf(muted),
            slowmodeSeconds = 0u, permissions = null, preset = ChannelPreset.NORMAL,
        )
        val read = prejoinRead(prejoinView(), listOf(row("vc-afk", "u-x", "u-y"), row("vc-squad", "u-priya", "u-sam")))
        assertEquals(listOf("u-priya"), read.deafened)
        assertEquals(listOf("u-sam"), read.serverMuted)
        assertEquals(PrejoinRead(prejoinView()), prejoinRead(prejoinView(), emptyList()))

        val people = prejoinModel(read, micDenied = false).people!!
        assertEquals(listOf(true, false), people.map { it.deafened })
        assertEquals(listOf(false, true), people.map { it.serverMuted })
    }

    @Test
    fun thePrejoinMarksTheReadersOwnRow() {
        val read = PrejoinRead(prejoinView())
        val ids = prejoinModel(read, micDenied = false).people!!.map { it.id }
        val people = prejoinModel(read, micDenied = false, me = ids.last()).people!!
        assertEquals(ids.map { it == ids.last() }, people.map { it.you })
    }

    @Test
    fun voicePeopleCarryTheirAvatars() {
        val view = prejoinView().let { it.copy(users = listOf(it.users[0].copy(avatarFileId = "f-priya"), it.users[1])) }
        assertEquals(listOf("f-priya", null), prejoinModel(PrejoinRead(view), micDenied = false).people!!.map { it.avatarFileId })
        // A tile's picture comes from core's participant, which carries the presence user's avatar.
        val pictured = participant("u-sam", "Sam").let { it.copy(user = it.user.copy(avatarFileId = "f-sam")) }
        val model = voiceCallModel(connected(participants = listOf(pictured, participant("u-ana", "Ana"))), "Squad Up")!!
        assertEquals(mapOf("u-sam" to "f-sam", "u-ana" to null), model.participants.associate { it.id to it.picture })
    }

    // ----- the join's permission branches --------------------------------------------------

    @Test
    fun thePermissionsAreTheMicAlwaysAndBluetoothFrom31() {
        assertEquals(listOf(VOICE_RECORD_AUDIO), voicePermissions(30))
        assertEquals(listOf(VOICE_RECORD_AUDIO, VOICE_BLUETOOTH_CONNECT), voicePermissions(31))
        assertEquals(listOf(VOICE_RECORD_AUDIO, VOICE_BLUETOOTH_CONNECT), voicePermissions(34))
    }

    @Test
    fun theDecisionJoinsWhenGrantedAsksWhenNotAndListensWhenRefusedForGood() {
        val full = JoinMode.Full
        assertEquals(VoiceJoinDecision.Join(muted = false, micAllowed = true), voiceJoinDecision(full, allGranted, muted = false))
        assertEquals(VoiceJoinDecision.Join(muted = true, micAllowed = true), voiceJoinDecision(full, allGranted, muted = true))
        assertEquals(VoiceJoinDecision.RequestPermissions, voiceJoinDecision(full, firstTime, muted = false))
        assertEquals(VoiceJoinDecision.RequestPermissions, voiceJoinDecision(full, firstTime, muted = true))
        // Mic granted, Bluetooth not (API 31+): asked for it once more; the answer joins.
        assertEquals(
            VoiceJoinDecision.RequestPermissions,
            voiceJoinDecision(full, allGranted.copy(bluetoothGranted = false), muted = false),
        )
        // Refused before and the system will not show the dialog again: listen only, no dialog.
        assertEquals(VoiceJoinDecision.ListenOnly, voiceJoinDecision(full, neverAsk, muted = false))
        // A room that only lets us listen never asks, whatever the permissions say.
        assertEquals(VoiceJoinDecision.ListenOnly, voiceJoinDecision(JoinMode.ListenOnly, allGranted, muted = false))
        assertEquals(VoiceJoinDecision.ListenOnly, voiceJoinDecision(JoinMode.ListenOnly, firstTime, muted = false))
    }

    @Test
    fun theSheetOffersListeningOnlyWhenTheSystemWillNotAskAgain() {
        assertFalse("first time", firstTime.micDenied)
        assertTrue(neverAsk.micDenied)
        assertFalse("granted", allGranted.micDenied)
    }

    @Test
    fun theDenialStateMovesOnRequestAndAnswer() {
        val fresh = MicDenial()
        assertEquals("a request while granted is not an ask", fresh, micDenialOnRequest(fresh, micGranted = true))
        val asked = micDenialOnRequest(fresh, micGranted = false)
        assertEquals(MicDenial(asked = true), asked)
        // First refusal: the system can show the dialog again (rationale true), or the user
        // dismissed it with Back on Android 11+ (rationale still true): not permanent.
        assertEquals(asked, micDenialOnAnswer(asked, micGranted = false, showRationale = true))
        // Refused with no rationale left: permanent.
        assertEquals(MicDenial(asked = true, permanent = true), micDenialOnAnswer(asked, micGranted = false, showRationale = false))
        // An answer with no request of ours (never asked) cannot make it permanent.
        assertEquals(fresh, micDenialOnAnswer(fresh, micGranted = false, showRationale = false))
        // Granted clears it, even from permanent (the user allowed it in Settings).
        assertEquals(fresh, micDenialOnAnswer(MicDenial(asked = true, permanent = true), micGranted = true, showRationale = false))
    }

    @Test
    fun theCameraButtonTurnsOnAsksOrOpensSettings() {
        assertEquals(
            CameraButtonAction.TurnOff,
            cameraButtonAction(cameraOn = true, CameraPermissionState(granted = false, permanentlyDenied = true)),
        )
        assertEquals(
            CameraButtonAction.TurnOn,
            cameraButtonAction(cameraOn = false, CameraPermissionState(granted = true, permanentlyDenied = false)),
        )
        assertEquals(
            CameraButtonAction.Ask,
            cameraButtonAction(cameraOn = false, CameraPermissionState(granted = false, permanentlyDenied = false)),
        )
        assertEquals(
            "never a dead button: Settings",
            CameraButtonAction.OpenSettings,
            cameraButtonAction(cameraOn = false, CameraPermissionState(granted = false, permanentlyDenied = true)),
        )
    }

    @Test
    fun theCameraDenialStateMovesLikeTheMics() {
        val fresh = CameraDenial()
        assertEquals(fresh, cameraDenialOnRequest(fresh, granted = true))
        val asked = cameraDenialOnRequest(fresh, granted = false)
        assertEquals(CameraDenial(asked = true), asked)
        assertEquals(asked, cameraDenialOnAnswer(asked, granted = false, showRationale = true))
        assertEquals(
            CameraDenial(asked = true, permanent = true),
            cameraDenialOnAnswer(asked, granted = false, showRationale = false),
        )
        assertEquals(fresh, cameraDenialOnAnswer(CameraDenial(asked = true, permanent = true), granted = true, showRationale = false))
    }

    @Test
    fun theMicButtonMutesAsksOrOpensSettings() {
        assertEquals(MicButtonAction.Mute, micButtonAction(micAllowed = true, permanentlyDenied = false))
        assertEquals(MicButtonAction.Mute, micButtonAction(micAllowed = true, permanentlyDenied = true))
        assertEquals(MicButtonAction.Ask, micButtonAction(micAllowed = false, permanentlyDenied = false))
        assertEquals("never a dead button: Settings", MicButtonAction.OpenSettings, micButtonAction(micAllowed = false, permanentlyDenied = true))
    }

    @Test
    fun firstTimeTheSheetOffersJoinVoiceAndJoinMutedAndPressingOneRequestsThePermission() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        val voice = voice(core, platform)
        // What MainActivity opens the sheet with on a first run: not denied.
        voice.openPrejoin("c-couch", "vc-squad", micDenied = firstTime.micDenied)
        runCurrent()
        val sheet = voice.prejoin.value!!
        assertEquals(listOf("Join voice", "Join muted"), joinActions(sheet.mode, sheet.micDenied).map { it.label })

        val decision = voice.pressJoin(muted = true, permissions = firstTime)
        runCurrent()
        assertEquals(VoiceJoinDecision.RequestPermissions, decision)
        assertTrue("nothing joined before the answer", core.joins.isEmpty())
        assertTrue(platform.starts.isEmpty())

        voice.permissionResult(micGranted = true)
        runCurrent()
        assertEquals(listOf("vc-squad" to VoiceJoinOptions(muted = true, deafened = false)), core.joins)
        assertEquals(listOf(Triple("Squad Up", true, true)), platform.starts)
    }

    @Test
    fun pressingJoinWithTheMicGrantedJoinsAtOnceAsPressed() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        assertEquals(VoiceJoinDecision.Join(false, true), voice.pressJoin(muted = false, permissions = allGranted))
        runCurrent()
        assertEquals(listOf("vc-squad" to VoiceJoinOptions(muted = false, deafened = false)), core.joins)
        assertEquals(listOf(Triple("Squad Up", true, false)), platform.starts)
        assertEquals("vc-squad", (voice.currentRoom() as? VoiceRoomRef)?.channelId)
    }

    @Test
    fun theMicRefusedAfterTheDialogJoinsListenOnly() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        val voice = voice(core, platform)
        val joined = mutableListOf<CallRoomRef>()
        voice.onJoined = { joined += it }
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        voice.pressJoin(muted = false, permissions = firstTime)
        runCurrent()
        voice.permissionResult(micGranted = false)
        runCurrent()

        assertEquals(listOf("vc-squad" to VoiceJoinOptions(muted = true, deafened = false)), core.joins)
        assertEquals(listOf(Triple("Squad Up", false, true)), platform.starts)
        assertNull(voice.prejoin.value)
        assertEquals(listOf(VoiceRoomRef("c-couch", "vc-squad")), joined)
        assertEquals(CallStatus.Connected, voice.call.value?.status)
        assertEquals("no mic: the button asks for it", ControlAction.AskPermission, voice.call.value!!.controls.mic.action)
    }

    @Test
    fun refusedForGoodTheJoinListensWithoutADialog() = runTest {
        val core = FakeVoiceCore()
        val voice = voice(core)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = true)
        runCurrent()
        assertEquals("Join to listen", joinActions(voice.prejoin.value!!.mode, voice.prejoin.value!!.micDenied).single().label)
        assertEquals(VoiceJoinDecision.ListenOnly, voice.pressJoin(muted = false, permissions = neverAsk))
        runCurrent()
        assertEquals(listOf("vc-squad" to VoiceJoinOptions(muted = true, deafened = false)), core.joins)
    }

    @Test
    fun theChosenMuteSurvivesTheActivityBeingRecreatedDuringTheDialog() = runTest {
        val core = FakeVoiceCore()
        val voice = voice(core)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        // "Join muted" pressed: the dialog opens; the activity (and its Compose state) is rebuilt.
        voice.requestJoin(muted = true)
        runCurrent()
        // The new activity's launcher callback only knows the answer.
        voice.permissionResult(micGranted = true)
        runCurrent()
        assertEquals(listOf("vc-squad" to VoiceJoinOptions(muted = true, deafened = false)), core.joins)

        // An answer nobody asked for joins nothing.
        voice.permissionResult(micGranted = true)
        runCurrent()
        assertEquals(1, core.joins.size)
    }

    // ----- the call service around a join ---------------------------------------------------

    @Test
    fun theServiceStartsBeforeTheNetworkJoin() = runTest {
        val log = mutableListOf<String>()
        val core = FakeVoiceCore(log = log)
        val platform = FakePlatform(log)
        joinSquad(voice(core, platform))
        assertEquals(listOf("start", "join"), log.filter { it == "start" || it == "join" })
    }

    @Test
    fun aFailedJoinStopsTheServiceAndKeepsTheSheetWithAnError() = runTest {
        val log = mutableListOf<String>()
        val core = FakeVoiceCore(view = disconnected(), log = log).apply { joinFails = "no route" }
        val platform = FakePlatform(log)
        val voice = voice(core, platform)
        val joined = mutableListOf<CallRoomRef>()
        voice.onJoined = { joined += it }
        joinSquad(voice)

        assertEquals(listOf("start", "join", "stop"), log)
        assertEquals("no route", voice.joinError.value?.notice?.message)
        assertEquals("core did not classify it", "Couldn't join voice", voice.joinError.value?.notice?.title)
        assertNotNull("the sheet stays for another try", voice.prejoin.value)
        assertTrue(joined.isEmpty())
    }

    @Test
    fun aStartAndroidRefusedIsNotStoppedLater() = runTest {
        val platform = FakePlatform().apply { accepts = false }
        val voice = voice(FakeVoiceCore(), platform)
        joinSquad(voice)
        voice.leave()
        runCurrent()
        assertEquals("no service was started, so none is stopped", 0, platform.stops)
    }

    @Test
    fun aRetryInTheBackgroundWaitsForTheNextForeground() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        var foreground = true
        val voice = voice(core, platform, inForeground = { foreground })
        joinSquad(voice)
        val options = VoiceJoinOptions(muted = false, deafened = false)
        core.view = disconnected(ended = VoiceEnded(VoiceRoom.Channel("vc-squad", "c-couch"), VoiceEndReason.OTHER, false, "dropped", options))
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertEquals(1, platform.starts.size)

        foreground = false
        voice.retry()
        runCurrent()
        assertEquals("the join went ahead", 2, core.joins.size)
        assertEquals("but no service start from the background", 1, platform.starts.size)

        foreground = true
        voice.foregrounded()
        runCurrent()
        assertEquals(2, platform.starts.size)
        assertEquals(Triple("Squad Up", true, false), platform.starts.last())
    }

    @Test
    fun aRetryWhoseServiceWasPutOffStartsItOnceTheJoinIsIn() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        var offScreenLooks = 0
        val voice = voice(core, platform, inForeground = { offScreenLooks-- <= 0 })
        joinSquad(voice)
        val options = VoiceJoinOptions(muted = false, deafened = false)
        core.view = disconnected(ended = VoiceEnded(VoiceRoom.Channel("vc-squad", "c-couch"), VoiceEndReason.OTHER, false, "dropped", options))
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()

        offScreenLooks = 1
        voice.retry()
        runCurrent()
        assertEquals(2, platform.starts.size)
    }

    @Test
    fun aDeferredStartIsDroppedWhenTheCallEndedMeanwhile() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        var foreground = true
        val voice = voice(core, platform, inForeground = { foreground })
        joinSquad(voice)
        val options = VoiceJoinOptions(muted = false, deafened = false)
        val endedView = disconnected(ended = VoiceEnded(VoiceRoom.Channel("vc-squad", "c-couch"), VoiceEndReason.OTHER, false, "dropped", options))
        core.view = endedView
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        foreground = false
        voice.retry()
        runCurrent()
        core.view = endedView
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        foreground = true
        voice.foregrounded()
        runCurrent()
        assertEquals(1, platform.starts.size)
    }

    @Test
    fun aCallThatEndsBeforeThePostJoinReadLeavesNoServiceAndNoCallScreen() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        val voice = voice(core, platform)
        val joined = mutableListOf<CallRoomRef>()
        voice.onJoined = { joined += it }
        core.endsDuringJoin = disconnected(
            ended = VoiceEnded(
                VoiceRoom.Channel("vc-squad", "c-couch"), reason = VoiceEndReason.OTHER, whileReconnecting = false, error = "kicked",
                options = VoiceJoinOptions(muted = false, deafened = false),
            ),
        )
        joinSquad(voice)

        assertTrue("no Route.Voice for a call that is gone", joined.isEmpty())
        assertEquals(1, platform.starts.size)
        assertEquals("the service started for it is stopped", 1, platform.stops)
        assertNull(voice.call.value)
        assertNotNull("the notice says what happened", voice.ended.value)
    }

    @Test
    fun turningTheCameraOnSetsItAndTheServiceType() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        val voice = voice(core = core, platform = platform)
        joinSquad(voice)
        runCurrent()

        voice.toggleCamera()
        runCurrent()

        assertEquals(listOf(true), core.cameras)
        assertEquals("the service takes the camera type", listOf(true), platform.cameraUpdates)
        assertEquals(true, voice.call.value?.cameraOn)

        voice.toggleCamera()
        runCurrent()
        assertEquals(listOf(true, false), core.cameras)
        assertEquals(listOf(true, false), platform.cameraUpdates)
    }

    @Test
    fun theCameraPermissionAnswerTurnsAPendingCameraOn() = runTest {
        val core = FakeVoiceCore()
        val voice = voice(core = core)
        joinSquad(voice)
        runCurrent()

        voice.requestCamera()
        runCurrent()
        voice.cameraPermissionResult(granted = false)
        runCurrent()
        assertTrue("refused: no camera", core.cameras.isEmpty())

        voice.requestCamera()
        runCurrent()
        voice.cameraPermissionResult(granted = true)
        runCurrent()
        assertEquals(listOf(true), core.cameras)
    }

    @Test
    fun theCameraLabelFollowsTheSettingsPermissionOnReturn() = runTest {
        var allowed = false
        val voice = voice(cameraAllowed = { allowed })
        joinSquad(voice)
        runCurrent()
        assertEquals(ControlAction.AskPermission, voice.call.value!!.controls.camera.action)

        allowed = true
        voice.foregrounded()
        runCurrent()
        assertEquals(ControlAction.TurnOn, voice.call.value!!.controls.camera.action)
    }

    @Test
    fun theTilesOnScreenBecomeVideoDemands() = runTest {
        val core = FakeVoiceCore()
        val voice = voice(core = core)
        joinSquad(voice)
        runCurrent()

        voice.setVideoDemands(listOf(VideoTileRequest("cam-bob", 320, 180)))
        runCurrent()
        voice.setVideoDemands(listOf(VideoTileRequest("cam-bob", 320, 180)))
        runCurrent()

        assertEquals("an unchanged set is sent once", 1, core.demands.size)
        assertEquals("cam-bob", core.demands.single().single().trackSid)
        assertEquals(320u, core.demands.single().single().widthPx)
        assertEquals(180u, core.demands.single().single().heightPx)
    }

    // ----- Watch / Stop watching ----------------------------------------------------------

    /** Sam (LiveKit identity "lk-sam") with his camera and screen on. */
    private fun samStreaming(camera: Boolean = true, screen: Boolean = true) = connected(
        participants = listOf(
            participant("u-me", "Me", self = true),
            participant(
                "u-sam",
                "Sam",
                camera = VideoTrackView("c-sam", 640u, 360u).takeIf { camera },
                screenShare = VideoTrackView("s-sam", 1920u, 1080u).takeIf { screen },
            ).copy(identity = "lk-sam"),
        ),
    )

    private fun TestScope.voiceChanged(core: FakeVoiceCore, view: VoiceView) {
        core.view = view
        events.tryEmit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
    }

    private fun VoiceStore.sam() = call.value!!.participants.first { it.id == "u-sam" }

    @Test
    fun nothingIsWatchedUntilWatchAndCoreHearsEachChangeOnce() = runTest {
        val core = FakeVoiceCore(view = samStreaming())
        val voice = voice(core)
        runCurrent()
        assertTrue("no watch, nothing sent", core.watched.isEmpty())
        assertFalse(voice.sam().cameraWatched || voice.sam().screenWatched)

        voice.setWatching("u-sam", StreamKind.Screen, true)
        runCurrent()
        assertEquals("by LiveKit identity", listOf(listOf(WatchedStream("lk-sam", WatchKind.SCREEN))), core.watched)
        assertTrue(voice.sam().screenWatched)
        assertFalse("the camera is its own watch", voice.sam().cameraWatched)

        // A view that changes nothing about the watches sends nothing.
        voiceChanged(core, samStreaming())
        assertEquals(1, core.watched.size)

        voice.setWatching("u-sam", StreamKind.Camera, true)
        voice.setWatching("u-sam", StreamKind.Screen, false)
        runCurrent()
        assertEquals(listOf(WatchedStream("lk-sam", WatchKind.CAMERA)), core.watched.last())
        assertTrue(voice.sam().cameraWatched)
        assertFalse(voice.sam().screenWatched)
    }

    @Test
    fun watchingAStreamThatIsNotPublishedDoesNothingSoItsLaterPublishStaysUnwatched() = runTest {
        val core = FakeVoiceCore(view = samStreaming(camera = false, screen = false))
        val voice = voice(core)
        runCurrent()

        voice.setWatching("u-sam", StreamKind.Screen, true)
        voice.setWatching("u-sam", StreamKind.Camera, true)
        runCurrent()
        assertTrue("nothing is published: no watch sent", core.watched.isEmpty())
        assertFalse(voice.sam().screenWatched || voice.sam().cameraWatched)

        // Sam starts publishing: the watch never existed, so the stream does not start downloading.
        voiceChanged(core, samStreaming())
        assertTrue(core.watched.isEmpty())
        assertFalse(voice.sam().cameraWatched || voice.sam().screenWatched)

        // Once it is published, Watch works as usual.
        voice.setWatching("u-sam", StreamKind.Camera, true)
        runCurrent()
        assertEquals(listOf(listOf(WatchedStream("lk-sam", WatchKind.CAMERA))), core.watched)
        assertTrue(voice.sam().cameraWatched)
    }

    @Test
    fun aSameRoomRejoinSendsTheWatchesAndTheDemandsAgain() = runTest {
        val core = FakeVoiceCore(view = samStreaming())
        val voice = voice(core)
        runCurrent()
        voice.setWatching("u-sam", StreamKind.Screen, true)
        runCurrent()
        voice.setVideoDemands(listOf(VideoTileRequest("s-sam", 1080, 600)))
        runCurrent()
        assertEquals(1, core.watched.size)
        assertEquals(1, core.demands.size)

        // The call joins the same room again: core's engine starts empty, and its CONNECTING view
        // says so. The watches survive it, and both are handed over at the CONNECTED view.
        voiceChanged(core, samStreaming().copy(status = VoiceStatus.CONNECTING))
        assertEquals("nothing is sent to a connecting engine", 1, core.watched.size)
        voiceChanged(core, samStreaming())

        assertEquals(
            "the same watch is sent again",
            listOf(listOf(WatchedStream("lk-sam", WatchKind.SCREEN)), listOf(WatchedStream("lk-sam", WatchKind.SCREEN))),
            core.watched,
        )
        assertEquals("the demands are handed over again", 2, core.demands.size)
        assertEquals(listOf("s-sam"), core.demands.last().map { it.trackSid })
        assertTrue(voice.sam().screenWatched)
    }

    @Test
    fun watchingSomeoneNotInTheCallOrYourselfDoesNothing() = runTest {
        val core = FakeVoiceCore(view = samStreaming())
        val voice = voice(core)
        runCurrent()
        voice.setWatching("u-gone", StreamKind.Screen, true)
        voice.setWatching("u-me", StreamKind.Camera, true)
        runCurrent()
        assertTrue(core.watched.isEmpty())
    }

    @Test
    fun aStreamThatGoesAwayStopsBeingWatchedSoItsReturnStartsAtWatch() = runTest {
        val core = FakeVoiceCore(view = samStreaming())
        val voice = voice(core)
        runCurrent()
        voice.setWatching("u-sam", StreamKind.Screen, true)
        voice.setWatching("u-sam", StreamKind.Camera, true)
        runCurrent()

        voiceChanged(core, samStreaming(screen = false))
        assertEquals("the share ended: its watch goes", listOf(WatchedStream("lk-sam", WatchKind.CAMERA)), core.watched.last())

        voiceChanged(core, samStreaming())
        assertFalse("Sam shares again: Watch stream, not straight in", voice.sam().screenWatched)
        assertTrue(voice.sam().cameraWatched)
    }

    @Test
    fun someoneWhoLeavesTakesTheirWatches() = runTest {
        val core = FakeVoiceCore(view = samStreaming())
        val voice = voice(core)
        runCurrent()
        voice.setWatching("u-sam", StreamKind.Camera, true)
        runCurrent()

        voiceChanged(core, connected(participants = listOf(participant("u-me", "Me", self = true))))
        assertEquals(emptyList<WatchedStream>(), core.watched.last())
        voiceChanged(core, samStreaming())
        assertFalse(voice.sam().cameraWatched)
    }

    @Test
    fun aRejoinKeepsTheWatches() = runTest {
        val core = FakeVoiceCore(view = samStreaming())
        val voice = voice(core)
        runCurrent()
        voice.setWatching("u-sam", StreamKind.Screen, true)
        runCurrent()

        // A full rejoin lists nobody for a moment, then people before their tracks.
        voiceChanged(core, connected().copy(status = VoiceStatus.RECONNECTING))
        voiceChanged(core, samStreaming(screen = false, camera = false).copy(status = VoiceStatus.RECONNECTING))
        voiceChanged(core, samStreaming())

        assertEquals("never sent a Stop watching", 1, core.watched.size)
        assertTrue(voice.sam().screenWatched)
    }

    @Test
    fun leavingTheCallForgetsTheWatches() = runTest {
        val core = FakeVoiceCore(view = samStreaming())
        val voice = voice(core)
        runCurrent()
        voice.setWatching("u-sam", StreamKind.Screen, true)
        runCurrent()

        voiceChanged(core, disconnected())
        assertEquals("core hears the set is empty", emptyList<WatchedStream>(), core.watched.last())

        voiceChanged(core, samStreaming())
        assertFalse("the next call starts with nothing watched", voice.sam().screenWatched)
    }

    @Test
    fun anotherRoomForgetsTheWatches() = runTest {
        val core = FakeVoiceCore(view = samStreaming())
        val voice = voice(core)
        runCurrent()
        voice.setWatching("u-sam", StreamKind.Screen, true)
        runCurrent()

        voiceChanged(core, samStreaming().copy(channelId = "vc-other", room = VoiceRoom.Channel("vc-other", "c-couch")))
        assertEquals(emptyList<WatchedStream>(), core.watched.last())
        assertFalse(voice.sam().screenWatched)
    }

    /**
     * The fullscreen share turns the activity landscape, which recreates it: the call screen leaves
     * (it demands nothing on the way out) and comes back. The watches live in the store, not the
     * screen, so none is lost and core hears no Stop watching.
     */
    @Test
    fun anActivityRecreationKeepsTheWatches() = runTest {
        val core = FakeVoiceCore(view = samStreaming())
        val voice = voice(core)
        runCurrent()
        voice.setWatching("u-sam", StreamKind.Screen, true)
        runCurrent()
        voice.setVideoDemands(listOf(VideoTileRequest("s-sam", 1080, 600, focused = true)))
        runCurrent()

        // The old activity's call screen leaves, the new one's comes up.
        voice.setVideoDemands(emptyList())
        runCurrent()
        voice.setVideoDemands(listOf(VideoTileRequest("s-sam", 2400, 1080, focused = true)))
        runCurrent()

        assertEquals("one watch sent, never taken back", listOf(listOf(WatchedStream("lk-sam", WatchKind.SCREEN))), core.watched)
        assertTrue(voice.sam().screenWatched)
    }

    @Test
    fun onlyWatchedStreamsAreLookedUpForFrames() {
        val surfaces = mutableListOf<String>()
        val view = connected(
            participants = listOf(
                participant("u-me", "Me", self = true, camera = VideoTrackView("c-me", 640u, 360u)),
                participant(
                    "u-sam", "Sam",
                    camera = VideoTrackView("c-sam", 640u, 360u),
                    screenShare = VideoTrackView("s-sam", 1920u, 1080u),
                ),
                participant("u-bob", "Bob", camera = VideoTrackView("c-bob", 640u, 360u)),
            ),
        )
        val model = voiceCallModel(
            view,
            "Squad Up",
            videoSurface = { surfaces += it; null },
            watched = setOf(WatchedStream("u-sam", WatchKind.SCREEN), WatchedStream("u-bob", WatchKind.CAMERA)),
        )!!
        assertEquals("our camera, Sam's watched screen, Bob's watched camera", listOf("c-me", "s-sam", "c-bob"), surfaces)
        val sam = model.participants.first { it.id == "u-sam" }
        assertTrue(sam.screenWatched)
        assertFalse(sam.cameraWatched)
    }

    // ----- the call's room name, the ended notice, the mic permission -----------------------

    @Test
    fun theCallBarKeepsTheCallsRoomWhenAnotherRoomsSheetOpens() = runTest {
        val core = FakeVoiceCore()
        val voice = voice(core)
        joinSquad(voice)
        assertEquals("Squad Up", voice.call.value?.roomName)

        core.prejoin = prejoinView().copy(channelName = "AFK", channelId = "vc-afk")
        voice.openPrejoin("c-couch", "vc-afk", micDenied = false)
        runCurrent()
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()

        assertEquals("AFK", voice.prejoin.value?.roomName)
        assertEquals("the call is still Squad Up", "Squad Up", voice.call.value?.roomName)
    }

    @Test
    fun aDismissedEndedNoticeStaysDismissedAcrossReads() = runTest {
        val core = FakeVoiceCore()
        val voice = voice(core)
        joinSquad(voice)
        core.view = disconnected(
            ended = VoiceEnded(VoiceRoom.Channel("vc-squad", "c-couch"), VoiceEndReason.OTHER, true, "gone", VoiceJoinOptions(muted = false, deafened = false)),
        )
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertNotNull(voice.ended.value)

        voice.dismissEnded()
        runCurrent()
        assertNull(voice.ended.value)
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertNull("the same ending does not come back", voice.ended.value)
    }

    @Test
    fun aListenOnlyCallOffersToAllowTheMicAndThenSpeaks() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        voice.pressJoin(muted = false, permissions = firstTime)
        runCurrent()
        voice.permissionResult(micGranted = false)
        runCurrent()
        val listening = voice.call.value!!
        assertEquals(ControlAction.AskPermission, listening.controls.mic.action)
        assertEquals("Allow the microphone to speak", listening.controls.mic.label)

        // The button asks; a refusal changes nothing.
        voice.requestMic()
        runCurrent()
        voice.permissionResult(micGranted = false)
        runCurrent()
        assertEquals(ControlAction.AskPermission, voice.call.value!!.controls.mic.action)
        assertEquals(1, platform.starts.size)

        // Granted: the service restarts with the mic type, and the mic goes on.
        voice.requestMic()
        runCurrent()
        voice.permissionResult(micGranted = true)
        runCurrent()
        assertEquals(Triple("Squad Up", true, false), platform.starts.last())
        assertEquals(false, core.mutes.last())
        assertEquals(ControlAction.TurnOff, voice.call.value!!.controls.mic.action)
        assertFalse(voice.call.value!!.muted)
    }

    @Test
    fun theServiceRestartForTheMicKeepsTheCamera() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        voice.pressJoin(muted = false, permissions = firstTime)
        runCurrent()
        voice.permissionResult(micGranted = false)
        runCurrent()
        assertEquals("the first start: camera off", listOf(false), platform.startCameras)

        voice.toggleCamera()
        runCurrent()
        assertEquals(true, voice.call.value?.cameraOn)

        voice.requestMic()
        runCurrent()
        voice.permissionResult(micGranted = true)
        runCurrent()
        assertEquals("the restart tells the service the camera is on", true, platform.startCameras.last())
    }

    @Test
    fun aRoomThatOnlyLetsUsListenNeverOffersToAllowTheMic() = runTest {
        val core = FakeVoiceCore().apply { endsDuringJoin = connected().let { it.copy(local = it.local.copy(maySpeak = false)) } }
        val voice = voice(core)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        voice.joinPrejoin(muted = true, micAllowed = false)
        runCurrent()
        assertEquals("You can't speak in this channel", voice.call.value!!.controls.mic.label)
        assertEquals(ControlAction.None, voice.call.value!!.controls.mic.action)
    }

    // ----- leaving, and a call that ended --------------------------------------------------

    @Test
    fun leavingStopsTheServiceAndLeavesCore() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        voice.joinPrejoin(muted = false, micAllowed = true)
        runCurrent()
        assertEquals(0, platform.stops)

        voice.leave()
        runCurrent()
        assertEquals(1, core.leaves)
        assertEquals(1, platform.stops)
        assertNull(voice.call.value)
    }

    /** Leaves a DM call, slowly, and joins the next one meanwhile; [joinGate] holds that join back. */
    private fun TestScope.joinDuringASlowLeave(
        joinGate: kotlinx.coroutines.CompletableDeferred<Unit>?,
        leave: (VoiceStore) -> Unit,
    ): FakePlatform {
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()
        val slow = kotlinx.coroutines.CompletableDeferred<Unit>()
        core.leaveGate = slow
        leave(voice)
        runCurrent()
        core.joinGate = joinGate
        voice.pressDmJoin("dm-sam", "Sam", video = false, permissions = allGranted)
        runCurrent()
        slow.complete(Unit)
        runCurrent()
        assertEquals("both calls were joined", listOf("dm-priya", "dm-sam"), core.dmJoins.map { it.first })
        return platform
    }

    @Test
    fun aSlowLeaveKeepsTheServiceOfTheCallJoinedMeanwhile() = runTest {
        assertEquals(0, joinDuringASlowLeave(null) { it.leave() }.stops)
        assertEquals(0, joinDuringASlowLeave(null) { it.leaveDm("dm-priya") }.stops)
    }

    @Test
    fun aSlowLeaveKeepsTheServiceOfTheCallStillJoining() = runTest {
        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        assertEquals(0, joinDuringASlowLeave(gate) { it.leave() }.stops)
        assertEquals(0, joinDuringASlowLeave(gate) { it.leaveDm("dm-priya") }.stops)
        gate.complete(Unit)
        runCurrent()
    }

    @Test
    fun leavingACallThatIsStillConnectingStopsItsServiceAtOnce() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform()
        val voice = voice(core, platform)
        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        core.joinGate = gate
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()
        voice.leave()
        runCurrent()
        assertEquals("not only when the join gives up", 1, platform.stops)
        gate.complete(Unit)
        runCurrent()
    }

    @Test
    fun aCallThatEndedOnItsOwnShowsTheNoticeAndRetryRejoinsAsItWasLeft() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        val voice = voice(core, platform)
        val joined = mutableListOf<CallRoomRef>()
        voice.onJoined = { joined += it }
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        voice.joinPrejoin(muted = false, micAllowed = true)
        runCurrent()
        val options = VoiceJoinOptions(muted = true, deafened = false)
        core.view = disconnected(
            ended = VoiceEnded(VoiceRoom.Channel("vc-squad", "c-couch"), reason = VoiceEndReason.RECONNECT_FAILED, whileReconnecting = true, error = "dropped", options = options),
        )
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()

        val ended = voice.ended.value
        assertNotNull(ended)
        assertEquals("Squad Up", ended!!.model.roomName)
        assertTrue(ended.model.notice.retry)
        assertEquals(1, platform.stops)

        voice.retry()
        runCurrent()
        assertNull(voice.ended.value)
        assertEquals("vc-squad" to options, core.joins.last())
        assertEquals(Triple("Squad Up", true, true), platform.starts.last())
        assertEquals(VoiceRoomRef("c-couch", "vc-squad"), joined.last())
        assertEquals(CallStatus.Connected, voice.call.value?.status)
    }

    @Test
    fun muteAndDeafenGoToCoreAndTheNotification() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        voice.joinPrejoin(muted = false, micAllowed = true)
        runCurrent()

        voice.toggleMute()
        runCurrent()
        assertEquals(listOf(true), core.mutes)
        assertTrue(voice.call.value!!.muted)
        assertEquals(true, platform.updates.last())

        voice.toggleDeafen()
        runCurrent()
        assertEquals(listOf(true), core.deafens)
        assertTrue(voice.call.value!!.deafened)
    }

    // ----- the route and the bar -----------------------------------------------------------

    @Test
    fun theCallBarShowsOnOtherRoutesOnlyWhileACallIsUp() {
        assertFalse("no call", callBarVisible(Route.Community("c-couch"), null))
        val call = voiceCallModel(connected(), "Squad Up")!!
        assertFalse("the call's own screen has its controls", callBarVisible(Route.Voice("c-couch", "vc-squad"), call))
        assertTrue(callBarVisible(Route.Community("c-couch"), call))
        assertTrue(callBarVisible(Route.Channel("c-couch", "cc-general"), call))
    }

    @Test
    fun backingOutOfTheCallScreenKeepsTheCall() = runTest {
        val core = FakeVoiceCore()
        val voice = voice(core)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        voice.joinPrejoin(muted = false, micAllowed = true)
        runCurrent()
        val navigator = app.semaphorechat.android.screens.Navigator(Route.Community("c-couch"))
        navigator.push(Route.Voice("c-couch", "vc-squad"))
        assertEquals(Route.Voice("c-couch", "vc-squad"), navigator.top)
        assertEquals("the call's community is still the one shown", "c-couch", navigator.community)

        assertTrue(navigator.pop())
        assertEquals(Route.Community("c-couch"), navigator.top)
        assertEquals(0, core.leaves)
        assertNotNull("Back is not Leave", voice.call.value)
    }

    @Test
    fun theRoomNameSurvivesIntoTheCall() = runTest {
        val core = FakeVoiceCore()
        val voice = voice(core)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        voice.joinPrejoin(muted = false, micAllowed = true)
        runCurrent()
        assertEquals("Squad Up", voice.call.value?.roomName)
    }

    // ----- DM calls -------------------------------------------------------------------------

    @Test
    fun aDmCallJoinsWithoutASheetAndOpensItsOwnRoute() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform()
        val voice = voice(core, platform)
        val joined = mutableListOf<CallRoomRef>()
        voice.onJoined = { joined += it }
        assertEquals(
            VoiceJoinDecision.Join(false, true),
            voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted),
        )
        runCurrent()
        assertEquals(listOf("dm-priya" to VoiceJoinOptions(muted = false, deafened = false)), core.dmJoins)
        assertTrue("never a channel join", core.joins.isEmpty())
        assertEquals(listOf(Triple("Priya", true, false)), platform.starts)
        assertEquals(listOf<CallRoomRef>(DmCallRef("dm-priya")), joined)
        assertEquals(DmCallRef("dm-priya"), voice.currentRoom())
        assertEquals(DmCallRef("dm-priya"), voice.room.value)
        assertEquals("Priya", voice.call.value?.roomName)
        assertEquals("a DM call waits for its other person", "Priya", voice.call.value?.waitingFor)
        assertTrue("no camera for a voice call", core.cameras.isEmpty())
    }

    @Test
    fun aDmVideoCallTurnsTheCameraOnOnceJoinedWhenAllowed() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        voice(core).pressDmJoin("dm-priya", "Priya", video = true, permissions = allGranted)
        runCurrent()
        assertEquals(listOf(true), core.cameras)

        val refused = FakeVoiceCore(view = disconnected())
        voice(refused, cameraAllowed = { false }).pressDmJoin("dm-priya", "Priya", video = true, permissions = allGranted)
        runCurrent()
        assertTrue("its button asks instead", refused.cameras.isEmpty())
    }

    @Test
    fun aDmCallAnsweredWhileTheSystemHoldsJoinsMuted() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        assertEquals(
            VoiceJoinDecision.Join(muted = true, micAllowed = true),
            voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted, held = true),
        )
        runCurrent()
        assertEquals(listOf("dm-priya" to VoiceJoinOptions(muted = true, deafened = false)), core.dmJoins)
        assertTrue("core's mute follows the join's", core.view.muted)
    }

    @Test
    fun aDmCallAsksForTheMicFirstAndJoinsOnTheAnswer() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        assertEquals(
            VoiceJoinDecision.RequestPermissions,
            voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = firstTime),
        )
        runCurrent()
        assertTrue(core.dmJoins.isEmpty())
        voice.permissionResult(micGranted = false)
        runCurrent()
        assertEquals(listOf("dm-priya" to VoiceJoinOptions(muted = true, deafened = false)), core.dmJoins)
    }

    @Test
    fun aHeldDmCallShowsOnHoldAndResumeRestoresTheExactMuteAndDeafen() = runTest {
        for ((mutedBefore, deafenedBefore) in listOf(
            true to false,
            false to true,
            true to true,
            false to false,
        )) {
            val held = heldDm(mutedBefore, deafenedBefore)
            val call = held.voice.call.value!!
            assertTrue("model shows the hold", call.onHold)
            assertTrue("held muted", call.muted)
            assertTrue("held deafened", call.deafened)
            assertEquals("dm-priya", held.controller.onHold.value?.dmGroupId)
            assertEquals(MuteState(mutedBefore, deafenedBefore), held.controller.onHold.value?.before)
            assertEquals(1, held.actions.holds)
            assertEquals(true, held.platform.holdUpdates.lastOrNull())

            val handle = held.telecom.handle("dm-priya")!!
            val activeBefore = handle.setActiveCount
            held.voice.resumeHeld()
            runCurrent()

            assertEquals("Resume tells Telecom", activeBefore + 1, handle.setActiveCount)
            assertEquals(1, held.actions.resumes)
            assertEquals("muted-before restored", mutedBefore, held.core.view.muted)
            assertEquals("deafened-before restored", deafenedBefore, held.core.view.deafened)
            assertFalse(held.voice.call.value!!.onHold)
            assertEquals("model follows core", mutedBefore, held.voice.call.value!!.muted)
            assertEquals("model follows core", deafenedBefore, held.voice.call.value!!.deafened)
            assertEquals(false, held.platform.holdUpdates.lastOrNull())
        }
    }

    @Test
    fun pressingMuteOrDeafenWhileHeldResumesInsteadOfToggling() = runTest {
        val held = heldDm(mutedBefore = true, deafenedBefore = true)
        val handle = held.telecom.handle("dm-priya")!!
        val activeBefore = handle.setActiveCount

        held.voice.toggleMute()
        runCurrent()
        assertEquals("Mute resumed the call", activeBefore + 1, handle.setActiveCount)
        assertEquals(1, held.actions.resumes)
        assertTrue("not unmuted by a toggle", held.core.view.muted)
        assertFalse(held.voice.call.value!!.onHold)

        assertTrue(held.telecom.fireSetInactive("dm-priya") == true)
        runCurrent()
        assertTrue(held.voice.call.value!!.onHold)
        held.voice.toggleDeafen()
        runCurrent()
        assertEquals("Deafen resumed the call", activeBefore + 2, handle.setActiveCount)
        assertEquals(2, held.actions.resumes)
        assertTrue("not undeafened by a toggle", held.core.view.deafened)
        assertFalse(held.voice.call.value!!.onHold)
    }

    @Test
    fun aCallEndedWhileHeldDoesNotLeaveTheNextCallMutedOrDeafened() = runTest {
        val held = heldDm(mutedBefore = false, deafenedBefore = false)
        assertTrue(held.core.view.muted && held.core.view.deafened)

        held.controller.update(TelecomInputs(room = null))
        held.core.view = disconnected(
            ended = VoiceEnded(
                VoiceRoom.Dm("dm-priya"),
                reason = VoiceEndReason.OTHER, whileReconnecting = false,
                error = "dropped",
                options = VoiceJoinOptions(muted = true, deafened = true),
            ),
        )
        events.tryEmit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertNull(held.voice.call.value)
        assertNull(held.voice.room.value)
        assertNull(held.controller.onHold.value)

        // Core resets mute and deafen from the join options: a fresh join starts unmuted.
        held.voice.pressDmJoin("dm-sam", "Sam", video = false, permissions = allGranted)
        runCurrent()
        assertEquals(VoiceJoinOptions(muted = false, deafened = false), held.core.dmJoins.last().second)
        assertFalse(held.voice.call.value!!.muted)
        assertFalse(held.voice.call.value!!.deafened)
        assertFalse(held.voice.call.value!!.onHold)
    }

    @Test
    fun aHeldCallThatEndedCanBeRetriedWithTheMuteItHadBeforeTheHold() = runTest {
        val held = heldDm(mutedBefore = false, deafenedBefore = true)
        assertTrue(held.core.view.muted && held.core.view.deafened)

        held.controller.update(TelecomInputs(room = null))
        held.core.view = disconnected(
            ended = VoiceEnded(
                VoiceRoom.Dm("dm-priya"),
                reason = VoiceEndReason.OTHER, whileReconnecting = false,
                error = "dropped",
                options = VoiceJoinOptions(muted = true, deafened = true),
            ),
        )
        events.tryEmit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertEquals(
            "the ended options keep what the user had before the hold",
            VoiceJoinOptions(muted = false, deafened = true),
            held.voice.ended.value?.options,
        )

        held.voice.retry()
        runCurrent()
        assertEquals(
            "dm-priya" to VoiceJoinOptions(muted = false, deafened = true),
            held.core.dmJoins.last(),
        )
    }

    @Test
    fun aRefusedOrTimedOutResumeSaysSoAndALaterOneClearsIt() = runTest {
        val held = heldDm(mutedBefore = false, deafenedBefore = false)
        val handle = held.telecom.handle("dm-priya")!!
        handle.setActiveResult = false

        held.voice.resumeHeld()
        runCurrent()
        assertTrue("still held", held.voice.call.value!!.onHold)
        assertEquals(RESUME_REFUSED_TEXT, held.voice.call.value!!.error)

        handle.setActiveResult = true
        handle.hangSetActive = true
        held.voice.resumeHeld()
        runCurrent()
        advanceTimeBy(TelecomCallController.TELECOM_MS + 1)
        runCurrent()
        assertTrue("still held after a timeout", held.voice.call.value!!.onHold)
        assertEquals(RESUME_REFUSED_TEXT, held.voice.call.value!!.error)

        handle.hangSetActive = false
        held.voice.resumeHeld()
        runCurrent()
        assertFalse(held.voice.call.value!!.onHold)
        assertNull("no stale notice after a Resume that worked", held.voice.call.value!!.error)
    }

    @Test
    fun theRefusedNoticeGoesWhenTheSystemResumesTheCall() = runTest {
        val held = heldDm(mutedBefore = false, deafenedBefore = false)
        held.telecom.handle("dm-priya")!!.setActiveResult = false
        held.voice.resumeHeld()
        runCurrent()
        assertEquals(RESUME_REFUSED_TEXT, held.voice.call.value!!.error)

        assertTrue(held.telecom.fireSetActive("dm-priya") == true)
        runCurrent()
        assertFalse(held.voice.call.value!!.onHold)
        assertNull(held.voice.call.value!!.error)
    }

    @Test
    fun allowingTheMicWhileHeldKeepsCoreMutedAndTheServiceOnHold() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = firstTime)
        runCurrent()
        voice.permissionResult(micGranted = false)
        runCurrent()
        assertEquals(ControlAction.AskPermission, voice.call.value!!.controls.mic.action)

        val telecom = FakeTelecomPlatform()
        val actions = FakeCoreActions(core)
        val controller = TelecomCallController(
            platform = telecom,
            core = actions,
            scope = backgroundScope,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        voice.telecom = controller
        controller.update(
            TelecomInputs(room = DmCallRef("dm-priya"), dmName = "Priya", connected = true, othersInRoom = 1),
        )
        runCurrent()
        assertTrue(telecom.fireSetInactive("dm-priya") == true)
        runCurrent()
        assertTrue(voice.call.value!!.onHold)
        val mutes = core.mutes.size

        voice.requestMic()
        runCurrent()
        voice.permissionResult(micGranted = true)
        runCurrent()

        assertEquals("held: the mic button resumes", ControlAction.Resume, voice.call.value!!.controls.mic.action)
        assertTrue("the call is still held", voice.call.value!!.onHold)
        assertEquals("restarted with the mic and the hold", Triple("Priya", true, true), platform.starts.last())
        assertEquals(true, platform.startHolds.last())
        assertTrue("core stays muted while held", core.view.muted)
        assertTrue("core stays deafened while held", core.view.deafened)
        assertEquals("no unmute during the hold", mutes, core.mutes.size)

        assertTrue(telecom.fireSetActive("dm-priya") == true)
        runCurrent()
        assertFalse(voice.call.value!!.onHold)
        assertTrue("resume restores the mute before the hold", core.view.muted)
        assertFalse(core.view.deafened)
    }

    @Test
    fun anOlderRefreshNeverReportsTheHoldAfterANewerOne() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()
        val telecom = FakeTelecomPlatform()
        val held = TelecomCallController(
            platform = telecom,
            core = FakeCoreActions(core),
            scope = backgroundScope,
            dispatcher = StandardTestDispatcher(testScheduler),
        )
        voice.telecom = held
        held.update(TelecomInputs(room = DmCallRef("dm-priya"), dmName = "Priya", connected = true, othersInRoom = 1))
        runCurrent()

        // An older refresh, from before the hold, is still reporting the mute.
        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        platform.muteGate = gate
        core.view = core.view.copy(muted = true)
        events.tryEmit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        // The hold starts, and its own refresh runs.
        assertTrue(telecom.fireSetInactive("dm-priya") == true)
        runCurrent()
        gate.complete(Unit)
        runCurrent()

        assertEquals("the notification is left on hold", true, platform.holdUpdates.lastOrNull())
        assertEquals("never back off hold once on", listOf(false, true), platform.holdUpdates)
    }

    @Test
    fun anOlderRefreshNeverBringsBackACallThatWasLeft() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()

        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        platform.muteGate = gate
        core.view = core.view.copy(muted = true)
        events.tryEmit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        voice.leave()
        runCurrent()
        gate.complete(Unit)
        runCurrent()

        assertNull(voice.call.value)
        assertNull("the left room is not published again", voice.room.value)
        assertNull(voice.currentRoom())
    }

    @Test
    fun theOthersInThePublishedRoomAreZeroWhileAJoinMovesToAnotherCall() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()
        core.view = connected(
            participants = listOf(
                participant("u-me", "Me", self = true),
                participant("u-sam", "Sam"),
            ),
        ).copy(channelId = null, room = VoiceRoom.Dm("dm-priya"))
        events.tryEmit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertEquals(1, voice.othersInPublishedRoom())

        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        core.joinGate = gate
        voice.pressDmJoin("dm-sam", "Sam", video = false, permissions = allGranted)
        runCurrent()
        assertEquals(DmCallRef("dm-sam"), voice.room.value)
        assertEquals(DmCallRef("dm-priya"), voice.currentRoom())
        assertEquals("the last call's people are not the new call's", 0, voice.othersInPublishedRoom())

        gate.complete(Unit)
        runCurrent()
        assertEquals(DmCallRef("dm-sam"), voice.currentRoom())
        assertEquals(0, voice.othersInPublishedRoom())
    }

    @Test
    fun aDmCallKeepsItsRoomDuringARejoin() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()
        assertEquals(DmCallRef("dm-priya"), voice.room.value)

        core.view = core.view.copy(status = VoiceStatus.RECONNECTING, reconnectAttempt = 2u)
        events.tryEmit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()

        assertEquals("the room stays set for Telecom across the rejoin", DmCallRef("dm-priya"), voice.room.value)
        assertEquals(CallStatus.Reconnecting, voice.call.value?.status)
    }

    private fun TestScope.answered(voice: VoiceStore, dm: String = "dm-priya"): kotlinx.coroutines.Deferred<AnsweredJoin> {
        val result = kotlinx.coroutines.CompletableDeferred<AnsweredJoin>()
        backgroundScope.launch { result.complete(voice.joinAnsweredDm(dm, "Priya", video = false, micAllowed = true)) }
        runCurrent()
        return result
    }

    @Test
    fun anAnsweredCallJoinsWithoutAnyDialogAndLeavesNoJoinPending() = runTest {
        // Bluetooth was never granted: a press would ask, and wait for the answer.
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform(core.log)
        val voice = voice(core, platform)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = firstTime)
        runCurrent()
        assertTrue(core.dmJoins.isEmpty())

        assertEquals(AnsweredJoin.Joined, answered(voice).await())
        assertEquals(listOf(Triple("Priya", true, false)), platform.starts)
        assertTrue("the service first", core.log.indexOf("start") < core.log.indexOf("joinDm"))
        voice.permissionResult(micGranted = true)
        runCurrent()
        assertEquals("no second join from the dialog", 1, core.dmJoins.size)
        assertEquals("joined already", AnsweredJoin.Joined, answered(voice).await())
        assertEquals(1, core.dmJoins.size)
    }

    @Test
    fun anAnsweredCallTheSystemHoldsStartsMutedAndAnotherCallsMuteDoesNotCarryOver() = runTest {
        for (held in listOf(true, false)) {
            val core = FakeVoiceCore(view = disconnected().copy(muted = true, deafened = true))
            val voice = voice(core, FakePlatform(core.log))
            val joined = kotlinx.coroutines.CompletableDeferred<AnsweredJoin>()
            backgroundScope.launch {
                joined.complete(voice.joinAnsweredDm("dm-priya", "Priya", video = false, micAllowed = true, held = held))
            }
            assertEquals(AnsweredJoin.Joined, joined.await())
            assertEquals(listOf(VoiceJoinOptions(muted = held, deafened = false)), core.dmJoins.map { it.second })
        }
    }

    @Test
    fun aHangUpBeforeTheAnsweredJoinRunsLeavesNoCallServiceOrError() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform(core.log)
        val voice = voice(core, platform)
        val mine = Ring("dm-priya", "Priya", "u-priya", "Priya", false, 0, 30_000, null)
        val actions = object : AnswerActions {
            override suspend fun openScreen(ring: Ring): Boolean = true
            override fun closeScreen(ring: Ring) = Unit
            override suspend fun join(ring: Ring, video: Boolean): AnsweredJoin =
                voice.joinAnsweredDm(ring.dmGroupId, ring.name, video, micAllowed = true)
            override fun leave(dmGroupId: String) = voice.leaveDm(dmGroupId)
            override fun core(dmGroupId: String) = AnswerEvent.CoreChanged(mine, false, 0)
            override fun stopRing(dmGroupId: String) = Unit
            override suspend fun decline(ring: Ring) = Unit
            override fun missed(ring: Ring) = Unit
            override fun ringChanged() = Unit
            override fun ended(ring: Ring, cause: EndCause?) = Unit
        }
        val answering = Answering(
            actions,
            backgroundScope,
            StandardTestDispatcher(testScheduler),
            kotlinx.coroutines.flow.MutableStateFlow<Answer?>(null),
        ) { false }
        answering.answer(mine, video = false)
        // Back to back, with no turn between: the screen resumes and the call hangs up.
        answering.send(AnswerEvent.ScreenResumed)
        answering.send(AnswerEvent.HungUp("dm-priya"))
        runCurrent()
        assertTrue("no join in core", core.dmJoins.isEmpty())
        assertTrue("no call service", platform.starts.isEmpty())
        assertEquals("no service stopped either", 0, platform.stops)
        assertNull("no error notice", voice.joinError.value)
        assertNull(voice.call.value)
        assertNull(voice.room.value)
    }

    @Test
    fun anAnsweredCallIsNotJoinedInTheBackgroundOrWithoutItsService() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform()
        var foreground = false
        val voice = voice(core, platform, inForeground = { foreground })
        assertEquals(AnsweredJoin.NotVisible, answered(voice).await())
        assertNull(voice.room.value)
        foreground = true
        voice.foregrounded()
        runCurrent()
        assertTrue("no start is left for later", platform.starts.isEmpty())

        platform.accepts = false
        assertEquals(AnsweredJoin.Failed, answered(voice).await())
        assertTrue(core.dmJoins.isEmpty())
    }

    @Test
    fun anotherCallUpIsNotTheAnsweredOne() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        answered(voice, "dm-sam").await()
        assertEquals(AnsweredJoin.Joined, answered(voice, "dm-priya").await())
        assertEquals(listOf("dm-sam", "dm-priya"), core.dmJoins.map { it.first })
        assertEquals(DmCallRef("dm-priya"), voice.currentRoom())
        voice.leaveDm("dm-sam")
        runCurrent()
        assertEquals("leaving one DM leaves only that one", 0, core.leaves)
        voice.leaveDm("dm-priya")
        runCurrent()
        assertEquals(1, core.leaves)
        assertNull(voice.call.value)
    }

    @Test
    fun aCallLeftWhileItJoinsIsLeftAgainWhenTheJoinLands() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val platform = FakePlatform()
        val voice = voice(core, platform)
        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        core.joinGate = gate
        val join = answered(voice)
        voice.leaveDm("dm-priya")
        runCurrent()
        assertEquals("not in core's room yet", 0, core.leaves)
        gate.complete(Unit)
        runCurrent()
        assertEquals(AnsweredJoin.Failed, join.await())
        assertEquals(1, core.leaves)
        assertNull(voice.call.value)
        assertNull(voice.room.value)
        assertNull("nothing failed", voice.joinError.value)
        assertEquals("its service goes", 1, platform.stops)
    }

    @Test
    fun aRetryLeftWhileItJoinsLeavesNoErrorAndNothingToRetry() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()
        core.view = disconnected(
            ended = VoiceEnded(
                VoiceRoom.Dm("dm-priya"),
                reason = VoiceEndReason.OTHER, whileReconnecting = false,
                error = "dropped",
                options = VoiceJoinOptions(muted = false, deafened = false),
            ),
        )
        events.tryEmit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertNotNull(voice.ended.value)

        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        core.joinGate = gate
        voice.retry()
        runCurrent()
        assertEquals("the retry joined core", 2, core.dmJoins.size)
        voice.leaveDm("dm-priya")
        runCurrent()
        gate.complete(Unit)
        runCurrent()

        assertNull("nothing is said about a call that was hung up", voice.joinError.value)
        assertNull("nothing to retry", voice.ended.value)
        assertNull(voice.call.value)
        assertNull(voice.room.value)
        assertEquals("core was left after the join landed", 1, core.leaves)
        voice.retryJoin()
        runCurrent()
        assertEquals("no second join", 2, core.dmJoins.size)
    }

    @Test
    fun anAnswerWaitingBehindAnotherJoinIsGivenUpByAHangUp() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        core.joinGate = gate
        voice.pressDmJoin("dm-sam", "Sam", video = false, permissions = allGranted)
        runCurrent()
        val join = answered(voice)
        voice.leaveDm("dm-priya")
        runCurrent()
        gate.complete(Unit)
        runCurrent()
        assertEquals(AnsweredJoin.Failed, join.await())
        assertEquals("the other join stands", listOf("dm-sam"), core.dmJoins.map { it.first })
        assertEquals(DmCallRef("dm-sam"), voice.currentRoom())
    }

    @Test
    fun leavingADmForgetsItsJoinWaitingForTheDialog() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = firstTime)
        voice.leaveDm("dm-priya")
        runCurrent()
        voice.permissionResult(micGranted = true)
        runCurrent()
        assertTrue(core.dmJoins.isEmpty())
    }

    @Test
    fun aDmCallThatEndsCanBeRetriedIntoTheSameDm() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()
        core.view = disconnected(ended = VoiceEnded(VoiceRoom.Dm("dm-priya"), VoiceEndReason.OTHER, false, "dropped", VoiceJoinOptions(muted = true, deafened = false)))
        events.tryEmit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()
        assertEquals(DmCallRef("dm-priya"), voice.ended.value?.room)
        assertNull(voice.room.value)
        voice.retry()
        runCurrent()
        assertEquals("dm-priya" to VoiceJoinOptions(muted = true, deafened = false), core.dmJoins.last())
    }

    @Test
    fun theCallBarHidesOnBothCallScreens() {
        val call = voiceCallModel(connected(), "Squad")
        assertFalse(callBarVisible(Route.Voice("c", "v"), call))
        assertFalse(callBarVisible(Route.DmCall("dm"), call))
        assertTrue(callBarVisible(Route.Dm("dm"), call))
    }


    // ----- the failed-join alert and the call details sheet (#1185) ---------------------------

    private fun failure(cls: uniffi.semaphore.JoinFailureClass, at: Long) =
        uniffi.semaphore.JoinFailure(cls, "dial wss://10.0.0.7:7880 refused", 812uL, at.toULong())

    @Test
    fun aClassifiedJoinFailureShowsItsClassAndRetriesTheSameJoin() = runTest {
        val core = FakeVoiceCore(view = disconnected()).apply {
            joinFails = "dial wss://10.0.0.7:7880 refused"
            failureOnJoin = failure(uniffi.semaphore.JoinFailureClass.MEDIA_UNREACHABLE, 5)
        }
        val voice = voice(core)
        joinSquad(voice, muted = true)
        val notice = voice.joinError.value!!
                assertEquals("Can't connect to voice", notice.notice.title)
        assertFalse("the alert shows the class's words, not the address", notice.notice.message.contains("10.0.0.7"))
        assertTrue(notice.notice.retry)

        core.joinFails = null
        voice.retryJoin()
        runCurrent()
        assertEquals(2, core.joins.size)
        assertEquals("the same mute", true, core.joins.last().second.muted)
        assertNull(voice.joinError.value)
        assertNotNull(voice.call.value)
    }

    @Test
    fun aStaleFailureIsNotThisJoinsClass() = runTest {
        val old = failure(uniffi.semaphore.JoinFailureClass.PERMISSION, 1)
        val core = FakeVoiceCore(view = disconnected()).apply {
            diag = diag.copy(lastFailure = old)
            joinFails = "message=the call was left while joining"
            // Superseded: core keeps the earlier failure.
            failureOnJoin = old
        }
        val voice = voice(core)
        joinSquad(voice)
        assertNull("a join that was given up is not an error", voice.joinError.value)
    }

    @Test
    fun leavingWhileConnectingShowsNoError() = runTest {
        val core = FakeVoiceCore(view = disconnected())
        val voice = voice(core)
        val gate = kotlinx.coroutines.CompletableDeferred<Unit>()
        core.joinGate = gate
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()
        voice.leave()
        runCurrent()
        // Too early for core to have stopped it: the join still comes through, and is left again.
        gate.complete(Unit)
        runCurrent()
        assertEquals(2, core.leaves)
        assertNull(voice.joinError.value)
        assertNull(voice.call.value)
    }

    @Test
    fun theNotificationsLeaveGoesThroughTheStore() = runTest {
        var left = 0
        CoreCallControls(core = { null }, leaveStore = { left++; true }).leave()
        assertEquals(1, left)
    }

    @Test
    fun aNotAllowedFailureOffersNoRetry() = runTest {
        val core = FakeVoiceCore(view = disconnected()).apply {
            joinFails = "FORBIDDEN"
            failureOnJoin = failure(uniffi.semaphore.JoinFailureClass.PERMISSION, 9)
        }
        val voice = voice(core)
        joinSquad(voice)
        assertFalse(voice.joinError.value!!.notice.retry)
    }

    @Test
    fun aFailedDmJoinRetriesTheDm() = runTest {
        val core = FakeVoiceCore(view = disconnected()).apply {
            joinFails = "timeout"
            failureOnJoin = failure(uniffi.semaphore.JoinFailureClass.SERVER_UNREACHABLE, 3)
        }
        val voice = voice(core)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()
        assertNull("no pre-join sheet: the app shows the alert on its own", voice.prejoin.value)
        assertEquals("Can't reach the voice server", voice.joinError.value?.notice?.title)
        core.joinFails = null
        voice.retryJoin()
        runCurrent()
        assertEquals(listOf("dm-priya", "dm-priya"), core.dmJoins.map { it.first })
        assertNotNull(voice.call.value)
    }

    @Test
    fun aFailedDmJoinRetriesTheDmEvenAfterAPrejoinSheetOpened() = runTest {
        val core = FakeVoiceCore(view = disconnected()).apply {
            joinFails = "timeout"
            failureOnJoin = failure(uniffi.semaphore.JoinFailureClass.SERVER_UNREACHABLE, 3)
        }
        val voice = voice(core)
        voice.pressDmJoin("dm-priya", "Priya", video = false, permissions = allGranted)
        runCurrent()
        assertNotNull(voice.joinError.value)
        core.joinFails = null
        // The user tapped a channel meanwhile: its pre-join sheet clears the pending DM.
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        voice.retryJoin()
        runCurrent()
        assertEquals("Retry is still the DM", listOf("dm-priya", "dm-priya"), core.dmJoins.map { it.first })
        assertEquals("not the channel the sheet showed", 0, core.joins.size)
    }

    @Test
    fun theDetailsSheetRefreshesWhileOpenAndStopsWhenClosed() = runTest {
        val core = FakeVoiceCore()
        core.diag = core.diag.copy(
            status = VoiceStatus.CONNECTED,
            media = uniffi.semaphore.MediaDiagnostics(listOf("relay"), 40u, 1.5f, 3u, null, "opus", 64u, 32u),
            events = listOf(uniffi.semaphore.VoiceDiagnosticEvent(1uL, "join failed (MediaUnreachable): wss://10.0.0.7")),
        )
        val voice = voice(core)
        runCurrent()
        voice.openDetails()
        runCurrent()
        val model = voice.details.value!!
        assertEquals(CallStatus.Connected, model.status)
        assertEquals(40, model.media?.rttMs)
        assertEquals("lk.example.org", model.serverHost)
        assertNotNull("the call's own state too", model.call)
        assertEquals(1, core.refreshes)
        testScheduler.advanceTimeBy(DETAILS_REFRESH_MS * 3)
        runCurrent()
        assertEquals(4, core.refreshes)
        voice.closeDetails()
        runCurrent()
        assertNull(voice.details.value)
        testScheduler.advanceTimeBy(DETAILS_REFRESH_MS * 5)
        runCurrent()
        assertEquals("closed: no more refreshes", 4, core.refreshes)
        assertTrue(voice.detailsReport().startsWith("Semaphore voice diagnostics"))
    }

    @Test
    fun closingTheDetailsSheetDuringARefreshKeepsItClosed() = runTest {
        val core = FakeVoiceCore().apply { refreshDelayMs = 4_000 }
        val voice = voice(core)
        runCurrent()
        voice.openDetails()
        runCurrent()
        assertNotNull("the sheet is open", voice.details.value)
        assertEquals(1, core.refreshes)
        voice.closeDetails()
        runCurrent()
        assertNull("closed before the refresh came back", voice.details.value)
        testScheduler.advanceTimeBy(5_000)
        runCurrent()
        assertNull("the cancelled refresh must not reopen it", voice.details.value)
    }

    @Test
    fun goingToTheBackgroundClosesTheDetailsSheet() = runTest {
        val core = FakeVoiceCore()
        val voice = voice(core)
        runCurrent()
        voice.openDetails()
        runCurrent()
        assertNotNull(voice.details.value)
        voice.backgrounded()
        runCurrent()
        assertNull("no refresh loop behind a background app", voice.details.value)
        testScheduler.advanceTimeBy(DETAILS_REFRESH_MS * 3)
        runCurrent()
        assertEquals("closed: no more refreshes", 1, core.refreshes)
    }

    @Test
    fun theCopiedReportIsEmptyWhenCoreHasNone() = runTest {
        val core = FakeVoiceCore().apply { reportFails = true }
        val voice = voice(core)
        runCurrent()
        assertEquals("", voice.detailsReport())
        core.reportFails = false
        assertTrue(voice.detailsReport().startsWith("Semaphore voice diagnostics"))
    }

    @Test
    fun theReportIsReadOnTheStoresDispatcher() = runTest {
        val core = FakeVoiceCore()
        val voice = voice(core)
        runCurrent()
        var report: String? = null
        // Undispatched: the body runs on this thread, then the read moves to the store's dispatcher.
        val read = launch(start = CoroutineStart.UNDISPATCHED) { report = voice.detailsReport() }
        assertEquals("not a synchronous core read on the caller's thread", 0, core.reportReads)
        runCurrent()
        read.join()
        assertEquals(1, core.reportReads)
        assertTrue(report!!.startsWith("Semaphore voice diagnostics"))
    }

    @Test
    fun theDetailsModelKeepsOnlyTheFailuresClass() {
        val view = uniffi.semaphore.VoiceDiagnosticsView(
            VoiceStatus.DISCONNECTED,
            null,
            null,
            failure(uniffi.semaphore.JoinFailureClass.MEDIA_UNREACHABLE, 7),
            emptyList(),
        )
        val model = callDetailsModel(view, null)
        assertEquals(
            app.semaphorechat.android.screens.FailedJoinDetails("Media server unreachable", 812, 7),
            model.lastFailure,
        )
        assertFalse(model.toString().contains("10.0.0.7"))
        assertNull(model.call)
    }

    @Test
    fun everyFailureClassHasItsOwnWords() {
        val titles = uniffi.semaphore.JoinFailureClass.entries.map {
            joinFailureNotice(IllegalStateException("raw"), null, failure(it, 1)).notice.title
        }
        assertEquals(uniffi.semaphore.JoinFailureClass.entries.size, titles.toSet().size)
    }
}

// ----- views the fake core hands the store ------------------------------------------------

private const val SERVER = "https://chat.example"
private val ACCOUNT = accountKey(SERVER, "u-me")

internal fun disconnected(ended: VoiceEnded? = null) = VoiceView(
    status = VoiceStatus.DISCONNECTED,
    channelId = null,
    room = null,
    muted = false,
    deafened = false,
    participants = emptyList(),
    reconnectAttempt = null,
    error = null,
    local = media(),
    serverMuted = false,
    replay = ReplayState.Off,
    replayAudioWaitUntilMs = null,
    replayRetryAtMs = null,
    ended = ended,
)

internal fun connected(
    muted: Boolean = false,
    deafened: Boolean = false,
    participants: List<ParticipantView> = emptyList(),
    reconnectAttempt: UInt? = null,
    error: String? = null,
) = VoiceView(
    status = VoiceStatus.CONNECTED,
    channelId = "vc-squad",
    room = VoiceRoom.Channel("vc-squad", "c-couch"),
    muted = muted,
    micOff = muted,
    rightsKnown = true,
    deafened = deafened,
    participants = participants,
    reconnectAttempt = reconnectAttempt,
    error = error,
    local = media(),
    serverMuted = false,
    replay = ReplayState.Off,
    replayAudioWaitUntilMs = null,
    replayRetryAtMs = null,
    ended = null,
)

private fun media(camera: LocalShare = LocalShare.Off) = LocalMediaView(
    camera = camera,
    screen = LocalShare.Off,
    screenCodec = ShareVideoCodec.H264,
    screenVp8Reason = null,
    screenAudio = LocalShare.Off,
    mayCamera = true,
    mayShare = false,
    maySpeak = true,
    screenTracks = null,
    soundboard = null,
)

internal fun participant(
    id: String,
    name: String,
    self: Boolean = false,
    speaking: Boolean = false,
    muted: Boolean = false,
    serverMuted: Boolean = false,
    canModerate: Boolean? = null,
    camera: VideoTrackView? = null,
    screenShare: VideoTrackView? = null,
) = ParticipantView(
    identity = id,
    user = UserView(id = id, username = name, displayName = name, avatarFileId = null),
    isSelf = self,
    speaking = speaking,
    muted = muted,
    deafened = false,
    camera = camera,
    screenShare = screenShare,
    screenShareAudio = false,
    quality = uniffi.semaphore.ConnectionQuality.UNKNOWN,
    serverMuted = serverMuted,
    canModerate = canModerate,
    volumePercent = 100u,
    screenShareVolumePercent = 100u,
)

private fun prejoinView(
    state: LoadState = LoadState.Ready,
    mode: VoiceJoinMode = VoiceJoinMode.FULL,
    timedOutUntilMs: Long? = null,
) = VoicePreJoinView(
    state = state,
    channelId = "vc-squad",
    communityId = "c-couch",
    channelName = "Squad Up",
    users = listOf(
        UserView("u-priya", "pri", "Priya", null),
        UserView("u-sam", "sam", null, null),
    ),
    mode = mode,
    timedOutUntilMs = timedOutUntilMs,
    connectedElsewhere = null,
    muted = false,
    deafened = false,
)
