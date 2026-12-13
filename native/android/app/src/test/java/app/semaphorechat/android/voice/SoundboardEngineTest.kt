// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import app.semaphorechat.android.screens.CallSoundboardText
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import uniffi.semaphore.MediaException

/** The engine's soundboard (#1182): decode once, play, end, and the mute, deafen and leave that stop it. */
@OptIn(ExperimentalCoroutinesApi::class)
class SoundboardEngineTest {
    private class CountingDecoder : SoundboardDecoder {
        var decodes = 0
        var failure: Exception? = null

        override fun decode(bytes: ByteArray): SoundboardClip {
            failure?.let { throw it }
            decodes++
            return SoundboardClip(FloatArray(bytes.size) { 1f }, 48_000)
        }
    }

    private fun TestScope.engine(gateway: FakeRoomGateway, core: FakeCore, decoder: SoundboardDecoder) =
        LiveKitMediaEngine(
            gateway,
            core,
            backgroundScope,
            log = { _, _ -> },
            clock = { 0L },
            decoder = decoder,
            decoding = StandardTestDispatcher(testScheduler),
        )

    private suspend fun refused(block: suspend () -> Unit): String {
        try {
            block()
        } catch (refused: MediaException.Failed) {
            return refused.reason
        }
        fail("the sound should have been refused")
        error("unreachable")
    }

    @Test
    fun aSoundPlaysIsReportedUntilItEndsAndIsDecodedOnce() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val decoder = CountingDecoder()
        val engine = engine(gateway, core, decoder)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)

        engine.playSoundboard("s1", ByteArray(3))
        assertEquals(1, gateway.soundboardPlays.size)
        assertEquals("s1", core.reports.last().second.local.soundboard)

        gateway.endSoundboard()
        runCurrent()
        assertNull("it played out", core.reports.last().second.local.soundboard)

        engine.playSoundboard("s1", ByteArray(3))
        assertEquals("kept, not decoded again", 1, decoder.decodes)
        assertEquals(2, gateway.soundboardPlays.size)
    }

    @Test
    fun aMuteOrADeafenStopsTheSound() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = engine(gateway, core, CountingDecoder())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)

        engine.playSoundboard("s1", ByteArray(2))
        engine.setMuted(true)
        runCurrent()
        assertEquals(1, gateway.soundboardStops)
        assertNull(core.reports.last().second.local.soundboard)
        engine.setMuted(false)
        runCurrent()

        engine.playSoundboard("s2", ByteArray(2))
        engine.setDeafened(true)
        runCurrent()
        assertEquals(2, gateway.soundboardStops)
        assertNull(core.reports.last().second.local.soundboard)
    }

    @Test
    fun aStopAndALeaveStopItAndALateEndDoesNothing() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = engine(gateway, core, CountingDecoder())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.playSoundboard("s1", ByteArray(2))
        engine.stopSoundboard()
        runCurrent()
        assertEquals(1, gateway.soundboardStops)
        assertNull(core.reports.last().second.local.soundboard)

        engine.playSoundboard("s2", ByteArray(2))
        engine.disconnect()
        assertEquals(2, gateway.soundboardStops)
        val reports = core.reports.size
        gateway.endSoundboard()
        runCurrent()
        assertEquals("a stopped sound's end reports nothing", reports, core.reports.size)
    }

    @Test
    fun nothingPlaysWhenTheMicCantCarryIt() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = engine(gateway, core, CountingDecoder())
        runCurrent()
        assertEquals(CallSoundboardText.NOT_IN_CALL, refused { engine.playSoundboard("s1", ByteArray(1)) })
        engine.connect("wss://livekit.example", "token", 1u)

        engine.setMuted(true)
        runCurrent()
        assertEquals(CallSoundboardText.MUTED, refused { engine.playSoundboard("s1", ByteArray(1)) })
        engine.setDeafened(true)
        runCurrent()
        assertEquals(CallSoundboardText.DEAFENED, refused { engine.playSoundboard("s1", ByteArray(1)) })
        engine.setDeafened(false)
        engine.setMuted(false)
        runCurrent()

        gateway.canPublish = false
        assertEquals(CallSoundboardText.CANT_SPEAK, refused { engine.playSoundboard("s1", ByteArray(1)) })
        assertTrue(gateway.soundboardPlays.isEmpty())
    }

    @Test
    fun aFileThatWontDecodeIsRefusedInItsOwnWords() = runTest {
        val gateway = FakeRoomGateway()
        val decoder = CountingDecoder().apply { failure = IllegalArgumentException(CallSoundboardText.UNREADABLE) }
        val engine = engine(gateway, FakeCore(), decoder)
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        assertEquals(CallSoundboardText.UNREADABLE, refused { engine.playSoundboard("s1", ByteArray(1)) })
        assertTrue(gateway.soundboardPlays.isEmpty())
    }

    @Test
    fun losingTheRightToSpeakStopsTheSound() = runTest {
        val gateway = FakeRoomGateway()
        val core = FakeCore()
        val engine = engine(gateway, core, CountingDecoder())
        runCurrent()
        engine.connect("wss://livekit.example", "token", 1u)
        engine.playSoundboard("s1", ByteArray(2))
        gateway.canPublish = false
        gateway.emit(RoomGateway.Event.LocalPermissionsChanged(RoomGateway.Permissions(false)))
        runCurrent()
        assertEquals(1, gateway.soundboardStops)
        assertNull(core.reports.last().second.local.soundboard)
    }
}
