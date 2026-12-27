// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.MicStart

/**
 * A moderator's mute (or lost SPEAK) on every path, and what core says about the network. As the
 * desktop engine: nothing opens the mic while the mute stands; once it is lifted, holding push to
 * talk does, and on voice activity the mic waits for an unmute.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class RoomMuteEngineTest {
    private val gateway = FakeRoomGateway()
    private val core = FakeCore()

    private fun TestScope.engine(pushToTalk: Boolean = true): LiveKitMediaEngine {
        val engine = LiveKitMediaEngine(
            gateway, core, backgroundScope, { _, _ -> }, clock = { testScheduler.currentTime },
        )
        runCurrent()
        if (pushToTalk) engine.setMediaSettings(MediaSettings(inputMode = InputMode.PushToTalk))
        runCurrent()
        return engine
    }

    /** As core joins: what the mic starts as, then the connect. */
    private suspend fun TestScope.join(
        engine: LiveKitMediaEngine,
        call: ULong = 1u,
        muted: Boolean = false,
        deafened: Boolean = false,
        roomMuted: Boolean = false,
    ) {
        engine.startWith(call, MicStart(muted = muted, deafened = deafened, roomMuted = roomMuted))
        engine.connect("wss://livekit.example", "token", call)
        runCurrent()
    }

    private fun TestScope.moderatorMutes() {
        gateway.canPublishMicrophone = false
        gateway.emit(RoomGateway.Event.LocalPermissionsChanged(RoomGateway.Permissions(true, canPublishMicrophone = false)))
        runCurrent()
    }

    private fun TestScope.moderatorLifts() {
        gateway.canPublishMicrophone = null
        gateway.emit(RoomGateway.Event.LocalPermissionsChanged(RoomGateway.Permissions(true)))
        runCurrent()
    }

    private fun TestScope.hold(engine: LiveKitMediaEngine) {
        engine.setPushToTalkHeld(false)
        engine.setPushToTalkHeld(true)
        runCurrent()
    }

    /** What is said now goes out: the button's gate, our own gate and the room's mic are all open. */
    private val talking get() = gateway.pushToTalkHeld && gateway.micOpen && gateway.mic.lastOrNull() == true

    private val report get() = core.reports.last().second

    @Test
    fun aJoinUnderTheMuteStaysShutUntilItIsLifted() = runTest {
        gateway.canPublishMicrophone = false
        val engine = engine()
        join(engine)
        hold(engine)
        assertFalse(talking)
        assertFalse("never published: ${gateway.mic}", gateway.mic.contains(true))
        assertTrue(report.roomMuted)

        moderatorLifts()
        hold(engine)
        assertTrue("the talk button works again", talking)
        assertFalse(report.roomMuted)
        assertFalse(report.muted)
    }

    @Test
    fun aRetryOfARoomMutedCallTalksOnceNothingMutesIt() = runTest {
        val engine = engine()
        join(engine, roomMuted = true)
        hold(engine)
        assertTrue("the mute was lifted before the retry", talking)
        assertFalse(report.muted)
    }

    @Test
    fun aRetryWhileTheMuteStandsStaysShut() = runTest {
        gateway.canPublishMicrophone = false
        val engine = engine()
        join(engine, roomMuted = true)
        hold(engine)
        assertFalse(talking)
        assertFalse(gateway.mic.contains(true))
        assertTrue(report.muted)
        assertTrue(report.roomMuted)
    }

    @Test
    fun aRetryOnVoiceActivityWaitsForAnUnmute() = runTest {
        val engine = engine(pushToTalk = false)
        join(engine, roomMuted = true)
        assertFalse("opened by itself: ${gateway.mic}", gateway.mic.contains(true))
        assertTrue(report.muted)
        assertTrue("and the next retry starts so too", report.roomMuted)

        engine.setMuted(false)
        runCurrent()
        assertEquals(true, gateway.mic.last())
        assertFalse(report.roomMuted)
    }

    @Test
    fun theUsersOwnMuteIsNotLiftedAsTheRooms() = runTest {
        val engine = engine()
        join(engine, muted = true, roomMuted = true)
        hold(engine)
        assertFalse(talking)
        assertFalse(report.roomMuted)

        moderatorMutes()
        moderatorLifts()
        hold(engine)
        assertFalse("their own mute stays", talking)
    }

    @Test
    fun undeafeningARetryUnderTheMuteOpensNothing() = runTest {
        gateway.canPublishMicrophone = false
        val engine = engine()
        join(engine, deafened = true, roomMuted = true)
        engine.setDeafened(false)
        hold(engine)
        assertFalse(talking)

        moderatorLifts()
        hold(engine)
        assertTrue(talking)
    }

    @Test
    fun aMuteTakenBeforeTheConnectWinsOverTheStart() = runTest {
        val engine = engine(pushToTalk = false)
        engine.startWith(1u, MicStart(muted = false, deafened = false, roomMuted = false))
        engine.setMuted(true)
        engine.connect("wss://livekit.example", "token", 1u)
        runCurrent()
        assertFalse(gateway.mic.contains(true))
        assertTrue(report.muted)
        assertFalse(gateway.micOpen)
    }

    @Test
    fun aNewCallsStartOpensNothingInTheOldOne() = runTest {
        val engine = engine(pushToTalk = false)
        join(engine, muted = true)
        gateway.mic.clear()
        engine.startWith(2u, MicStart(muted = false, deafened = false, roomMuted = false))
        runCurrent()
        assertFalse(gateway.mic.contains(true))
        engine.connect("wss://livekit.example", "token", 2u)
        runCurrent()
        assertEquals(true, gateway.mic.last())
        assertTrue(gateway.micOpen)
    }

    /** An unmute or an undeafen meant for the next call must not open the one it replaces. */
    @Test
    fun whatACallStartsWithWaitsForTheOneBeforeAndTakesLaterPresses() = runTest {
        val engine = engine(pushToTalk = false)
        join(engine, muted = true)
        gateway.mic.clear()
        engine.startWith(2u, MicStart(muted = false, deafened = false, roomMuted = false))
        engine.setMuted(false)
        runCurrent()
        assertFalse("the old call's mic stays shut: ${gateway.mic}", gateway.mic.contains(true))
        assertFalse(gateway.micOpen)
        engine.connect("wss://livekit.example", "token", 2u)
        runCurrent()
        assertEquals(true, gateway.mic.last())

        engine.startWith(3u, MicStart(muted = false, deafened = false, roomMuted = false))
        engine.setMuted(true)
        runCurrent()
        assertFalse("a mute shuts at once", gateway.micOpen)
        engine.connect("wss://livekit.example", "token", 3u)
        runCurrent()
        assertFalse("and is not overwritten", gateway.micOpen)
    }

    @Test
    fun anUndeafenForTheNextCallOpensNothingInTheOldOne() = runTest {
        val engine = engine(pushToTalk = false)
        join(engine, deafened = true)
        gateway.mic.clear()
        engine.startWith(2u, MicStart(muted = false, deafened = false, roomMuted = false))
        engine.setDeafened(false)
        runCurrent()
        assertFalse("the old call's mic stays shut: ${gateway.mic}", gateway.mic.contains(true))
        assertFalse(gateway.micOpen)
        engine.connect("wss://livekit.example", "token", 2u)
        runCurrent()
        assertEquals(true, gateway.mic.last())

        engine.startWith(3u, MicStart(muted = false, deafened = false, roomMuted = false))
        engine.setDeafened(true)
        engine.connect("wss://livekit.example", "token", 3u)
        runCurrent()
        assertFalse(gateway.micOpen)
        assertTrue(report.deafened)
    }

    private fun TestScope.changeToPushToTalk(engine: LiveKitMediaEngine) {
        engine.setMediaSettings(MediaSettings(inputMode = InputMode.PushToTalk))
        runCurrent()
    }

    @Test
    fun changingToPushToTalkReleasesALiftedMute() = runTest {
        val engine = engine(pushToTalk = false)
        join(engine)
        moderatorMutes()
        moderatorLifts()
        assertTrue("on voice activity the user unmutes", report.muted)

        changeToPushToTalk(engine)
        assertFalse(report.muted)
        assertFalse(report.roomMuted)
        assertFalse("not until the button is held", gateway.pushToTalkHeld)
        hold(engine)
        assertTrue(talking)
    }

    @Test
    fun changingToPushToTalkOpensNothingAModeratorHolds() = runTest {
        val engine = engine(pushToTalk = false)
        join(engine)
        moderatorMutes()
        changeToPushToTalk(engine)
        hold(engine)
        assertFalse(talking)
        assertTrue(report.roomMuted)
    }

    @Test
    fun changingToPushToTalkKeepsTheUsersOwnMute() = runTest {
        val engine = engine(pushToTalk = false)
        join(engine)
        engine.setMuted(true)
        moderatorMutes()
        moderatorLifts()
        changeToPushToTalk(engine)
        hold(engine)
        assertFalse(talking)
        assertTrue(report.muted)
    }

    @Test
    fun changingToPushToTalkWhileDeafenedOpensNothing() = runTest {
        val engine = engine(pushToTalk = false)
        join(engine)
        moderatorMutes()
        moderatorLifts()
        engine.setDeafened(true)
        changeToPushToTalk(engine)
        hold(engine)
        assertFalse(talking)
        assertFalse(gateway.micOpen)

        engine.setDeafened(false)
        hold(engine)
        assertTrue(talking)
    }

    @Test
    fun theNetworkToldInAHealthyCallOrAfterALeaveJoinsNothing() = runTest {
        val engine = engine(pushToTalk = false)
        join(engine)
        engine.connectivityChanged(false)
        engine.connectivityChanged(true)
        advanceTimeBy(60_000)
        runCurrent()
        assertEquals(1, gateway.connects.size)

        engine.disconnect()
        engine.connectivityChanged(true)
        advanceTimeBy(60_000)
        runCurrent()
        assertEquals(1, gateway.connects.size)
    }

    @Test
    fun aRejoinAfterADropKeepsTheMute() = runTest {
        val engine = engine()
        join(engine)
        moderatorMutes()
        gateway.drop()
        runCurrent()
        hold(engine)
        advanceTimeBy(500)
        runCurrent()
        assertEquals(2, gateway.connects.size)
        hold(engine)
        assertFalse(talking)
        assertFalse(gateway.mic.drop(1).contains(true))
        assertTrue(report.roomMuted)

        moderatorLifts()
        hold(engine)
        assertTrue(talking)
    }

    @Test
    fun aMuteDuringAReconnectHolds() = runTest {
        val engine = engine()
        join(engine)
        gateway.emit(RoomGateway.Event.Reconnecting)
        runCurrent()
        // No permission event: the reconnect's end reads the room.
        gateway.canPublishMicrophone = false
        gateway.emit(RoomGateway.Event.Reconnected)
        runCurrent()
        hold(engine)
        assertFalse(talking)
        assertTrue(report.roomMuted)

        moderatorLifts()
        hold(engine)
        assertTrue(talking)
    }

    @Test
    fun aTalkButtonHeldThroughTheMuteOpensAtTheLift() = runTest {
        val engine = engine()
        join(engine)
        hold(engine)
        assertTrue(talking)

        moderatorMutes()
        assertFalse(gateway.pushToTalkHeld)
        hold(engine)
        assertFalse("never while it stands", gateway.pushToTalkHeld)

        moderatorLifts()
        assertTrue("still held, and lifted", talking)
    }

    @Test
    fun aRoomMuteFromCoreMutesUntilLifted() = runTest {
        val engine = engine(pushToTalk = false)
        join(engine)
        engine.setRoomMuted()
        runCurrent()
        assertEquals(false, gateway.mic.last())
        assertTrue(report.muted)
        assertTrue(report.roomMuted)
    }

    @Test
    fun aNetworkToldBackSkipsTheRestOfTheBackOff() = runTest {
        val engine = engine(pushToTalk = false)
        join(engine)
        gateway.failConnects = 5
        gateway.drop()
        runCurrent()
        advanceTimeBy(500 + 1_000 + 2_000 + 4_000 + 8_000L)
        runCurrent()
        assertEquals(6, gateway.connects.size)

        // A new network with no loss first (Wi-Fi to mobile data), or the phone waking.
        engine.connectivityChanged(true)
        runCurrent()
        assertEquals("not after the 15 s", 7, gateway.connects.size)
    }

    @Test
    fun aChannelsBitrateGoesToTheRoomWithTheCallAndOnAChange() = runTest {
        val engine = engine()
        engine.startWith(1u, MicStart(muted = false, deafened = false, roomMuted = false, channelKbps = 256u))
        engine.connect("wss://livekit.example", "token", 1u)
        runCurrent()
        engine.setChannelBitrate(64u)
        engine.setChannelBitrate(null)
        runCurrent()
        assertEquals(listOf(256u, 64u, null), gateway.channelBitrates)
    }
}
