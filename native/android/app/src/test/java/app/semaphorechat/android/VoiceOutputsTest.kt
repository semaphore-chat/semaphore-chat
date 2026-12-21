// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.telecom.CoreActions
import app.semaphorechat.android.telecom.EndCause
import app.semaphorechat.android.telecom.FakeTelecomPlatform
import app.semaphorechat.android.telecom.MuteState
import app.semaphorechat.android.telecom.TelecomCallController
import app.semaphorechat.android.telecom.TelecomCallHandle
import app.semaphorechat.android.telecom.TelecomInputs
import app.semaphorechat.android.voice.AudioOutput
import app.semaphorechat.android.voice.AudioOutputKind
import app.semaphorechat.android.voice.CallAudioOwnership
import app.semaphorechat.android.voice.CallAudioRoutes
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test

/** Which call's routes the output sheet uses: Telecom's for its DM call, LiveKit's for all else. */
@OptIn(ExperimentalCoroutinesApi::class)
class VoiceOutputsTest {
    private class FakeRoutes(val name: String, val devices: List<AudioOutput>) : CallAudioRoutes {
        private val events = MutableSharedFlow<Unit>(extraBufferCapacity = 1)
        override val changes: Flow<Unit> = events
        val selected = mutableListOf<AudioOutput>()
        var current: AudioOutput? = devices.firstOrNull()

        override fun available(): List<AudioOutput> = devices
        override fun selected(): AudioOutput? = current
        override fun select(output: AudioOutput) {
            selected += output
            current = output
            events.tryEmit(Unit)
        }
    }

    private class FakeCore : CoreActions {
        val log = mutableListOf<String>()
        override suspend fun answer(dm: String, video: Boolean, held: Boolean) { log += "answer:$dm" }
        override suspend fun decline(dm: String, token: String?) = Unit
        override suspend fun leave(dm: String) { log += "leave:$dm" }
        override suspend fun hold(): MuteState? = null
        override suspend fun resume(before: MuteState) = Unit
        override suspend fun setMuted(muted: Boolean) = Unit
        override fun resumeNotice(dm: String, shown: Boolean) = Unit
        override suspend fun systemAnswered(ring: Ring, video: Boolean) = Unit
        override fun keepAlive(ring: Ring, refused: () -> Unit) = Unit
        override fun release(dm: String) = Unit
    }

    private class World(scope: TestScope) {
        val platform = FakeTelecomPlatform()
        val ownership = CallAudioOwnership()
        val controller = TelecomCallController(
            platform = platform,
            core = FakeCore(),
            scope = scope.backgroundScope,
            dispatcher = StandardTestDispatcher(scope.testScheduler),
            onAudio = ownership::telecom,
        )
        val switch = FakeRoutes("switch", listOf(AudioOutput("speaker", AudioOutputKind.SPEAKER, "switch")))
        private val telecom = mutableMapOf<TelecomCallHandle, FakeRoutes>()
        val outputs = VoiceOutputs(
            switch = switch,
            ownership = ownership,
            scope = scope.backgroundScope,
            makeTelecom = { handle, _ ->
                telecom.getOrPut(handle) {
                    FakeRoutes("telecom", listOf(AudioOutput("earpiece", AudioOutputKind.EARPIECE, "telecom")))
                }
            },
        )
        val telecomRoutes: (TelecomCallHandle) -> FakeRoutes = { requireNotNull(telecom[it]) }
    }

    private fun TestScope.world(): World = World(this)

    private fun ring(dm: String = "dm-1") =
        Ring(dm, "Priya", "u-priya", "Priya", false, 0, 30_000, null)

    private fun World.routeName(): String = outputs.available().single().name ?: ""

    @Test
    fun aChannelCallUsesTheSwitchHandlerRoutes() = runTest {
        val w = world()
        w.ownership.room(VoiceRoomRef("c-couch", "vc-squad"))
        runCurrent()
        assertEquals("switch", w.routeName())
        assertEquals("speaker", w.outputs.selectedId())

        w.outputs.select("speaker")
        assertEquals(listOf(AudioOutputKind.SPEAKER), w.switch.selected.map { it.kind })
    }

    @Test
    fun aDmCallHeldByTelecomUsesTelecomRoutesOnceAnsweredActiveOrHeld() = runTest {
        val w = world()
        w.ownership.room(DmCallRef("dm-1"))
        w.controller.update(TelecomInputs(ring = ring()))
        runCurrent()
        val handle = requireNotNull(w.platform.handle("dm-1"))
        assertEquals("ringing is not answered yet", "switch", w.routeName())

        w.controller.answer("dm-1", video = false)
        runCurrent()
        assertEquals("answered", "telecom", w.routeName())
        w.outputs.select("earpiece")
        assertEquals(
            "the output sheet's pick reaches Telecom's call",
            listOf(AudioOutputKind.EARPIECE),
            w.telecomRoutes(handle).selected.map { it.kind },
        )

        w.controller.update(TelecomInputs(room = DmCallRef("dm-1"), connected = true))
        runCurrent()
        assertEquals("active", "telecom", w.routeName())

        backgroundScope.launch { w.platform.fireSetInactive("dm-1") }
        runCurrent()
        assertEquals("held", "telecom", w.routeName())
    }

    @Test
    fun aDmRefusedByTelecomUsesTheSwitchHandlerRoutes() = runTest {
        val w = world()
        w.platform.refuseAdd = true
        w.ownership.room(DmCallRef("dm-1"))
        w.controller.update(TelecomInputs(ring = ring()))
        runCurrent()
        w.controller.answer("dm-1", video = false)
        runCurrent()
        assertEquals("switch", w.routeName())
    }

    @Test
    fun telecomLostDuringTheCallFallsBackToTheSwitchHandlerRoutes() = runTest {
        val w = world()
        w.ownership.room(DmCallRef("dm-1"))
        w.controller.update(TelecomInputs(ring = ring()))
        runCurrent()
        w.controller.answer("dm-1", video = false)
        runCurrent()
        w.controller.update(TelecomInputs(room = DmCallRef("dm-1"), connected = true))
        runCurrent()
        assertEquals("telecom", w.routeName())

        backgroundScope.launch { w.platform.fireDisconnect("dm-1", EndCause.ERROR) }
        runCurrent()
        assertEquals("no Telecom call owns audio now", null, w.ownership.owner.value)
        assertEquals("switch", w.routeName())
    }

    @Test
    fun twoBluetoothDevicesStayApartByIdNotByKind() = runTest {
        val first = AudioOutput("bt-1", AudioOutputKind.BLUETOOTH, "Buds A")
        val second = AudioOutput("bt-2", AudioOutputKind.BLUETOOTH, "Buds B")
        val speaker = AudioOutput("speaker", AudioOutputKind.SPEAKER, "Phone speaker")
        val switch = FakeRoutes("switch", listOf(first, second, speaker))
        val outputs = VoiceOutputs(switch = switch, ownership = CallAudioOwnership(), scope = backgroundScope)
        runCurrent()

        assertEquals(listOf("bt-1", "bt-2", "speaker"), outputs.available().map { it.id })
        assertEquals("bt-1", outputs.selectedId())
        outputs.select("bt-2")
        assertEquals(listOf(second), switch.selected)
        assertEquals("bt-2", outputs.selectedId())
    }

    @Test
    fun aTelecomDmToAChannelCallAndBackFollowsTheRoom() = runTest {
        val w = world()
        w.ownership.room(DmCallRef("dm-1"))
        w.controller.update(TelecomInputs(ring = ring()))
        runCurrent()
        w.controller.answer("dm-1", video = false)
        runCurrent()
        w.controller.update(TelecomInputs(room = DmCallRef("dm-1"), connected = true))
        runCurrent()
        assertEquals("telecom", w.routeName())

        w.ownership.room(VoiceRoomRef("c-couch", "vc-squad"))
        runCurrent()
        assertEquals("switch", w.routeName())

        w.ownership.room(DmCallRef("dm-1"))
        runCurrent()
        assertEquals("telecom", w.routeName())
    }
}
