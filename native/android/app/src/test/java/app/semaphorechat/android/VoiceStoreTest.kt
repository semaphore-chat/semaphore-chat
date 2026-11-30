// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.screens.JoinMode
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.joinActions
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.LoadState
import uniffi.semaphore.LocalMediaView
import uniffi.semaphore.LocalShare
import uniffi.semaphore.ParticipantView
import uniffi.semaphore.ReplayState
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey
import uniffi.semaphore.VoiceEnded
import uniffi.semaphore.VoiceJoinMode
import uniffi.semaphore.VoiceJoinOptions
import uniffi.semaphore.VoicePreJoinView
import uniffi.semaphore.VoiceRoom
import uniffi.semaphore.VoiceStatus
import uniffi.semaphore.VoiceView

/**
 * The FFI → screen-model adapter, the pre-join's permission branches, leaving, retrying a call
 * that ended, and when the call bar shows: all over a fake core and a fake call service, so the
 * rules run without the FFI, a LiveKit room or Android.
 */
class VoiceStoreTest {
    private val events = MutableSharedFlow<CoreEvent>(extraBufferCapacity = 16)

    private class FakeVoiceCore(
        var view: VoiceView = connected(),
        var prejoin: VoicePreJoinView = prejoinView(),
    ) : VoiceCore {
        val joins = mutableListOf<Pair<String, VoiceJoinOptions>>()
        var leaves = 0
        val mutes = mutableListOf<Boolean>()
        val deafens = mutableListOf<Boolean>()

        override fun view(): VoiceView = view

        override fun prejoin(communityId: String, channelId: String): VoicePreJoinView = prejoin

        override suspend fun join(channelId: String, options: VoiceJoinOptions) {
            joins += channelId to options
            view = connected(muted = options.muted, deafened = options.deafened)
        }

        override suspend fun leave() {
            leaves++
            view = disconnected()
        }

        override suspend fun setMuted(muted: Boolean) {
            mutes += muted
            view = view.copy(muted = muted)
        }

        override suspend fun setDeafened(deafened: Boolean) {
            deafens += deafened
            view = view.copy(deafened = deafened, muted = deafened || view.muted)
        }

        override suspend fun refreshPresence() = Unit
    }

    private class FakePlatform : CallPlatform {
        val starts = mutableListOf<Triple<String, Boolean, Boolean>>()
        var stops = 0
        val updates = mutableListOf<Boolean>()
        override fun start(room: String, micAllowed: Boolean, muted: Boolean) {
            starts += Triple(room, micAllowed, muted)
        }

        override fun stop() {
            stops++
        }

        override fun updateMuted(muted: Boolean) {
            updates += muted
        }

        override val micDowngraded = kotlinx.coroutines.flow.MutableStateFlow(false)
    }

    private fun TestScope.voice(
        core: FakeVoiceCore = FakeVoiceCore(),
        platform: FakePlatform = FakePlatform(),
    ): VoiceStore = VoiceStore(
        core = core,
        events = events,
        scope = backgroundScope,
        platform = platform,
        voiceHost = VoiceHost(backgroundScope) { },
    )

    // ----- the adapter ---------------------------------------------------------------------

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
    fun theEndedCallBecomesTheNotice() {
        val ended = VoiceEnded(
            room = VoiceRoom.Channel("vc-squad", "c-couch"),
            whileReconnecting = true,
            error = "gone",
            options = VoiceJoinOptions(muted = true, deafened = false),
        )
        assertEquals("Lost connection to voice and could not reconnect", app.semaphorechat.android.screens.callEndedTitle(voiceEndedModel(ended, "Squad Up")))
        assertTrue(voiceEndedModel(ended, "Squad Up").whileReconnecting)
    }

    @Test
    fun thePrejoinMapsTheUsersModeAndNotes() {
        val model = prejoinModel(prejoinView(), micDenied = false, time = { "6:12 PM" })
        assertEquals("Squad Up", model.roomName)
        assertEquals(listOf("Priya", "sam"), model.people!!.map { it.name })
        assertEquals(JoinMode.Full, model.mode)
        val timedOut = prejoinModel(prejoinView(mode = VoiceJoinMode.LISTEN_ONLY, timedOutUntilMs = 1L), micDenied = false, time = { "6:12 PM" })
        assertEquals(JoinMode.ListenOnly, timedOut.mode)
        assertEquals("6:12 PM", timedOut.timedOutUntil)
        val loading = prejoinModel(prejoinView(state = LoadState.Loading), micDenied = false)
        assertNull(loading.people)
    }

    // ----- the join's permission branches --------------------------------------------------

    @Test
    fun thePermissionsAreTheMicAlwaysAndBluetoothFrom31() {
        assertEquals(listOf(VOICE_RECORD_AUDIO), voicePermissions(30))
        assertEquals(listOf(VOICE_RECORD_AUDIO, VOICE_BLUETOOTH_CONNECT), voicePermissions(31))
        assertEquals(listOf(VOICE_RECORD_AUDIO, VOICE_BLUETOOTH_CONNECT), voicePermissions(34))
    }

    @Test
    fun grantedItJoinsWithTheMicAsPressed() {
        val granted = joinActions(JoinMode.Full, micDenied = false)
        assertEquals("Join voice", granted.first().label)
        assertEquals(VoiceJoinRequest(muted = false, micAllowed = true), voiceJoinRequest(granted.first(), JoinMode.Full, micGranted = true))
        assertEquals(VoiceJoinRequest(muted = true, micAllowed = true), voiceJoinRequest(granted.last(), JoinMode.Full, micGranted = true))
    }

    @Test
    fun aDeniedBluetoothChangesNothing() {
        // The result map is what it is; only the mic decides. The system routes the audio.
        val granted = joinActions(JoinMode.Full, micDenied = false).first()
        val withBluetoothDenied = mapOf(VOICE_RECORD_AUDIO to true, VOICE_BLUETOOTH_CONNECT to false)
        assertEquals(
            VoiceJoinRequest(muted = false, micAllowed = true),
            voiceJoinRequest(granted, JoinMode.Full, micGranted = withBluetoothDenied[VOICE_RECORD_AUDIO] == true),
        )
    }

    @Test
    fun micDeniedTheSheetOffersListeningAndThatJoinsListenOnly() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        val voice = voice(core, platform)
        val joined = mutableListOf<VoiceRoomRef>()
        voice.onJoined = { joined += it }
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        assertNotNull(voice.prejoin.value)

        voice.micDenied()
        val sheet = voice.prejoin.value!!
        assertTrue(sheet.micDenied)
        val action = joinActions(sheet.mode, sheet.micDenied).single()
        assertEquals("Join to listen", action.label)
        val request = voiceJoinRequest(action, sheet.mode, micGranted = false)
        assertTrue(request.muted)
        assertFalse(request.micAllowed)
        voice.joinPrejoin(request.muted, request.micAllowed)
        runCurrent()

        assertEquals(listOf("vc-squad" to VoiceJoinOptions(muted = true, deafened = false)), core.joins)
        assertEquals(listOf(Triple("Squad Up", false, true)), platform.starts)
        assertNull(voice.prejoin.value)
        assertEquals(listOf(VoiceRoomRef("c-couch", "vc-squad")), joined)
        assertEquals(CallStatus.Connected, voice.call.value?.status)
    }

    @Test
    fun grantedItJoinsUnmutedAndStartsTheServiceWithTheMic() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        val voice = voice(core, platform)
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        val action = joinActions(JoinMode.Full, micDenied = false).first()
        val request = voiceJoinRequest(action, JoinMode.Full, micGranted = true)
        voice.joinPrejoin(request.muted, request.micAllowed)
        runCurrent()

        assertEquals(listOf("vc-squad" to VoiceJoinOptions(muted = false, deafened = false)), core.joins)
        assertEquals(listOf(Triple("Squad Up", true, false)), platform.starts)
        assertEquals("vc-squad", voice.currentRoom()?.channelId)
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

    @Test
    fun aCallThatEndedOnItsOwnShowsTheNoticeAndRetryRejoinsAsItWasLeft() = runTest {
        val core = FakeVoiceCore()
        val platform = FakePlatform()
        val voice = voice(core, platform)
        val joined = mutableListOf<VoiceRoomRef>()
        voice.onJoined = { joined += it }
        voice.openPrejoin("c-couch", "vc-squad", micDenied = false)
        runCurrent()
        voice.joinPrejoin(muted = false, micAllowed = true)
        runCurrent()
        val options = VoiceJoinOptions(muted = true, deafened = false)
        core.view = disconnected(
            ended = VoiceEnded(VoiceRoom.Channel("vc-squad", "c-couch"), whileReconnecting = true, error = "dropped", options = options),
        )
        events.emit(CoreEvent.ViewChanged(ViewKey.Voice))
        runCurrent()

        val ended = voice.ended.value
        assertNotNull(ended)
        assertEquals("Squad Up", ended!!.model.roomName)
        assertTrue(ended.model.whileReconnecting)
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
}

// ----- views the fake core hands the store ------------------------------------------------

private fun disconnected(ended: VoiceEnded? = null) = VoiceView(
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

private fun connected(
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

private fun media() = LocalMediaView(
    camera = LocalShare.Off,
    screen = LocalShare.Off,
    screenAudio = LocalShare.Off,
    mayCamera = false,
    mayShare = false,
    maySpeak = true,
    screenTracks = null,
    soundboard = null,
)

private fun participant(
    id: String,
    name: String,
    self: Boolean = false,
    speaking: Boolean = false,
    muted: Boolean = false,
    serverMuted: Boolean = false,
) = ParticipantView(
    identity = id,
    user = UserView(id = id, username = name, displayName = name, avatarFileId = null),
    isSelf = self,
    speaking = speaking,
    muted = muted,
    deafened = false,
    camera = null,
    screenShare = null,
    screenShareAudio = false,
    quality = uniffi.semaphore.ConnectionQuality.UNKNOWN,
    serverMuted = serverMuted,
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
