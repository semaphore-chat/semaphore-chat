// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import app.semaphorechat.android.telecom.FakeTelecomHandle
import app.semaphorechat.android.voice.SwitchableAudioHandler.Mode
import io.livekit.android.audio.AudioHandler
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * Following the call's audio owner: Telecom's owner sets the Telecom mode before a connect and
 * takes LiveKit's handler out; losing Telecom starts it back after the fallback delay.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class AudioOwnerFollowerTest {
    private class Recording : AudioHandler {
        val calls = mutableListOf<String>()
        var onStart: () -> Unit = {}
        override fun start() {
            calls += "start"
            onStart()
        }
        override fun stop() { calls += "stop" }
    }

    private fun telecom(dm: String = "dm-1") = TelecomAudio(dm, FakeTelecomHandle(dm, mutableListOf()))

    private class World(scope: TestScope) {
        val inner = Recording()
        val handler = SwitchableAudioHandler(inner)
        val owner = MutableStateFlow<TelecomAudio?>(null)
        var connecting = false
        var roomOpen = true
        val follower = AudioOwnerFollower(
            handler = handler,
            owner = owner,
            scope = scope.backgroundScope,
            connecting = { connecting },
            roomLive = { roomOpen },
        )
        val calls: List<String> get() = inner.calls
    }

    private fun TestScope.world(): World = World(this)

    @Test
    fun anOwnerAppearingInTheMiddleOfAConnectStopsLiveKitAndStaysTelecom() = runTest {
        val w = world()
        w.connecting = true
        runCurrent()
        w.follower.beforeConnect()
        assertEquals(Mode.SWITCH, w.handler.mode)
        w.handler.start()
        assertEquals(listOf("start"), w.calls)

        w.owner.value = telecom("dm-1")
        runCurrent()
        assertEquals(Mode.TELECOM, w.handler.mode)
        assertEquals(listOf("start", "stop"), w.calls)

        // Room.connect's own start after the owner appeared must not bring it back.
        w.handler.start()
        assertEquals(listOf("start", "stop"), w.calls)
    }

    @Test
    fun telecomLostInTheMiddleOfACallStartsLiveKitAfterTheFallbackDelay() = runTest {
        val w = world()
        w.owner.value = telecom()
        runCurrent()
        assertEquals(Mode.TELECOM, w.handler.mode)
        assertEquals(emptyList<String>(), w.calls)

        w.owner.value = null
        advanceTimeBy(AUDIO_FALLBACK_MS - 1)
        runCurrent()
        assertEquals("not before the delay", emptyList<String>(), w.calls)

        advanceTimeBy(1)
        runCurrent()
        assertEquals(Mode.SWITCH, w.handler.mode)
        assertEquals(listOf("start"), w.calls)
    }

    @Test
    fun aRoomThatClosesDuringTheFallbackDelayNeverGetsAStart() = runTest {
        val w = world()
        w.owner.value = telecom()
        runCurrent()

        w.owner.value = null
        advanceTimeBy(AUDIO_FALLBACK_MS / 2)
        runCurrent()
        w.roomOpen = false
        advanceTimeBy(AUDIO_FALLBACK_MS)
        runCurrent()
        assertEquals(emptyList<String>(), w.calls)
    }

    @Test
    fun aRoomThatClosesExactlyAroundTheFallbackIsStoppedAfterItsStart() = runTest {
        val w = world()
        w.owner.value = telecom()
        runCurrent()
        w.inner.onStart = { w.roomOpen = false }

        w.owner.value = null
        advanceTimeBy(AUDIO_FALLBACK_MS)
        runCurrent()

        assertEquals(listOf("start", "stop"), w.calls)
    }

    @Test
    fun aFailedConnectLeavesNoHandlerStarted() = runTest {
        val w = world()
        w.connecting = true
        runCurrent()
        w.follower.beforeConnect()
        w.handler.start()
        assertEquals(listOf("start"), w.calls)

        w.connecting = false
        w.roomOpen = false
        w.follower.connectFailed()
        assertEquals(listOf("start", "stop"), w.calls)
    }

    @Test
    fun aTelecomDmThenAChannelCallThenBackFollowsTheOwner() = runTest {
        val w = world()
        w.owner.value = telecom()
        runCurrent()
        w.follower.beforeConnect()
        w.handler.start()
        assertEquals("Telecom owns the DM call", emptyList<String>(), w.calls)

        // Core moved us to a channel: Telecom's call is gone and the room is still up.
        w.owner.value = null
        advanceTimeBy(AUDIO_FALLBACK_MS)
        runCurrent()
        assertEquals(listOf("start"), w.calls)

        // Back into the DM: Telecom owns the sound again and LiveKit's handler stops.
        w.owner.value = telecom()
        runCurrent()
        assertEquals(listOf("start", "stop"), w.calls)
        assertEquals(Mode.TELECOM, w.handler.mode)
    }

    @Test
    fun withNoOwnerEverTheInnerHandlerOnlyGetsLiveKitsOwnCalls() = runTest {
        val w = world()
        runCurrent()
        w.follower.beforeConnect()
        w.handler.start()
        w.handler.stop()
        advanceTimeBy(AUDIO_FALLBACK_MS * 2)
        runCurrent()
        assertEquals(listOf("start", "stop"), w.calls)
    }
}
