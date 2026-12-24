// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.telecom

import android.app.Application
import android.os.ParcelUuid
import androidx.core.telecom.CallEndpointCompat
import app.semaphorechat.android.NativeSharingTestRunner
import app.semaphorechat.android.voice.AudioOutput
import app.semaphorechat.android.voice.AudioOutputKind
import java.util.UUID
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config

/** Telecom's endpoint mapping and the routes the app offers over a call handle. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
@OptIn(ExperimentalCoroutinesApi::class)
class TelecomAudioRoutesTest {
    private class FakeHandle : TelecomCallHandle {
        val endpointsState = MutableStateFlow<List<AudioOutput>>(emptyList())
        val endpointState = MutableStateFlow<AudioOutput?>(null)
        val selected = mutableListOf<AudioOutput>()

        /** How many endpoint changes Telecom still refuses (the call isn't answered yet). */
        var refusals = 0

        /** Telecom refuses every change until the call is answered. */
        var refusesUntilPickedUp = false
        override val pickedUp = MutableStateFlow(false)

        override suspend fun answer(video: Boolean): Boolean = true
        override suspend fun setActive(): Boolean = true
        override suspend fun setInactive(): Boolean = true

        override suspend fun stillHeld(): Boolean = true
        override suspend fun disconnect(cause: EndCause) = Unit
        override val endpoints: StateFlow<List<AudioOutput>> = endpointsState
        override val endpoint: StateFlow<AudioOutput?> = endpointState
        override suspend fun selectEndpoint(output: AudioOutput): Boolean {
            selected += output
            if (refusesUntilPickedUp && !pickedUp.value) return false
            return refusals-- <= 0
        }
        override val systemMuted: Flow<Boolean> = emptyFlow()
    }

    private fun endpoint(name: String, type: Int, id: UUID = UUID(0L, 0L)) =
        CallEndpointCompat(name, type, ParcelUuid(id))

    private fun endpointId(id: UUID): String = ParcelUuid(id).toString()

    private val earpiece = AudioOutput(endpointId(UUID(0L, 0L)), AudioOutputKind.EARPIECE, "Phone")
    private val speaker = AudioOutput(endpointId(UUID(0L, 0L)), AudioOutputKind.SPEAKER, "Phone speaker")
    private val wired = AudioOutput(endpointId(UUID(0L, 0L)), AudioOutputKind.WIRED, "Headset wire")
    private val bluetooth = AudioOutput(endpointId(UUID(0L, 0L)), AudioOutputKind.BLUETOOTH, "Headset")

    @Test
    fun endpointTypesMapOntoTheAppsOutputsAndStreamingIsHidden() {
        assertEquals(
            AudioOutput(endpointId(UUID(0L, 0L)), AudioOutputKind.BLUETOOTH, "BT"),
            CoreTelecomPlatform.audioOutput(endpoint("BT", CallEndpointCompat.TYPE_BLUETOOTH)),
        )
        assertEquals(
            AudioOutput(endpointId(UUID(0L, 0L)), AudioOutputKind.WIRED, "Wire"),
            CoreTelecomPlatform.audioOutput(endpoint("Wire", CallEndpointCompat.TYPE_WIRED_HEADSET)),
        )
        assertEquals(
            AudioOutput(endpointId(UUID(0L, 0L)), AudioOutputKind.SPEAKER, "Speaker"),
            CoreTelecomPlatform.audioOutput(endpoint("Speaker", CallEndpointCompat.TYPE_SPEAKER)),
        )
        assertEquals(
            AudioOutput(endpointId(UUID(0L, 0L)), AudioOutputKind.EARPIECE, "Phone"),
            CoreTelecomPlatform.audioOutput(endpoint("Phone", CallEndpointCompat.TYPE_EARPIECE)),
        )
        assertNull(CoreTelecomPlatform.audioOutput(endpoint("Cast", CallEndpointCompat.TYPE_STREAMING)))
        assertNull(CoreTelecomPlatform.audioOutput(endpoint("Unknown", CallEndpointCompat.TYPE_UNKNOWN)))
    }

    @Test
    fun twoBluetoothDevicesKeepTheirEndpointIdsAndSelectionUsesTheId() = runTest {
        val firstId = UUID(1L, 0L)
        val secondId = UUID(2L, 0L)
        val first = AudioOutput(endpointId(firstId), AudioOutputKind.BLUETOOTH, "Buds A")
        val second = AudioOutput(endpointId(secondId), AudioOutputKind.BLUETOOTH, "Buds B")
        assertEquals(first, CoreTelecomPlatform.audioOutput(endpoint("Buds A", CallEndpointCompat.TYPE_BLUETOOTH, firstId)))
        assertEquals(second, CoreTelecomPlatform.audioOutput(endpoint("Buds B", CallEndpointCompat.TYPE_BLUETOOTH, secondId)))

        val handle = FakeHandle()
        val routes = TelecomAudioRoutes(handle, backgroundScope)
        runCurrent()
        handle.endpointsState.value = listOf(first, second)
        handle.endpointState.value = first
        runCurrent()
        assertEquals(listOf(first, second), routes.available())
        assertEquals(first, routes.selected())

        routes.select(second)
        runCurrent()
        assertEquals(listOf(second), handle.selected)
    }

    @Test
    fun theEarpieceWithoutAHeadsetAsksForTheSpeakerOnce() = runTest {
        val handle = FakeHandle()
        val routes = TelecomAudioRoutes(handle, backgroundScope)
        runCurrent()

        handle.endpointsState.value = listOf(earpiece, speaker)
        handle.endpointState.value = earpiece
        runCurrent()
        assertEquals(listOf(AudioOutputKind.SPEAKER), handle.selected.map { it.kind })

        // The system putting the earpiece back is not asked again.
        handle.endpointState.value = null
        handle.endpointState.value = earpiece
        runCurrent()
        assertEquals(1, handle.selected.size)
    }

    @Test
    fun aSpeakerRequestRefusedBeforeTheCallIsAnsweredIsTriedAgainUntilTheUserPicks() = runTest {
        val handle = FakeHandle()
        handle.refusals = 2
        val routes = TelecomAudioRoutes(handle, backgroundScope)
        handle.endpointsState.value = listOf(earpiece, speaker)
        handle.endpointState.value = earpiece
        runCurrent()
        assertEquals(1, handle.selected.size)
        advanceTimeBy(5_000)
        assertEquals("accepted on the third try, then left alone", 3, handle.selected.size)

        val other = FakeHandle()
        other.refusals = 10
        val picked = TelecomAudioRoutes(other, backgroundScope)
        other.endpointsState.value = listOf(earpiece, speaker)
        other.endpointState.value = earpiece
        runCurrent()
        picked.select(earpiece)
        advanceTimeBy(5_000)
        assertEquals(listOf(AudioOutputKind.SPEAKER, AudioOutputKind.EARPIECE), other.selected.map { it.kind })
    }

    @Test
    fun aCallThatRingsLongerThanTheTriesStillStartsOnTheSpeaker() = runTest {
        val handle = FakeHandle()
        handle.refusesUntilPickedUp = true
        TelecomAudioRoutes(handle, backgroundScope)
        handle.endpointsState.value = listOf(earpiece, speaker)
        handle.endpointState.value = earpiece
        runCurrent()
        advanceTimeBy(30_000)
        val whileRinging = handle.selected.size
        assertEquals("a few tries, not one every half second for as long as it rings", 6, whileRinging)

        handle.pickedUp.value = true
        runCurrent()
        assertEquals("asked again once answered, and accepted", whileRinging + 1, handle.selected.size)
        advanceTimeBy(30_000)
        assertEquals("then left alone", whileRinging + 1, handle.selected.size)
    }

    @Test
    fun aPickOrAHeadsetDuringALongRingIsNotOverriddenWhenItIsAnswered() = runTest {
        val picked = FakeHandle().also { it.refusesUntilPickedUp = true }
        val routes = TelecomAudioRoutes(picked, backgroundScope)
        val headset = FakeHandle().also { it.refusesUntilPickedUp = true }
        TelecomAudioRoutes(headset, backgroundScope)
        for (handle in listOf(picked, headset)) {
            handle.endpointsState.value = listOf(earpiece, speaker)
            handle.endpointState.value = earpiece
        }
        runCurrent()
        advanceTimeBy(10_000)

        routes.select(earpiece)
        headset.endpointsState.value = listOf(bluetooth, earpiece, speaker)
        headset.endpointState.value = bluetooth
        runCurrent()
        val before = picked.selected.size to headset.selected.size
        picked.pickedUp.value = true
        headset.pickedUp.value = true
        advanceTimeBy(10_000)
        assertEquals(before, picked.selected.size to headset.selected.size)
    }

    @Test
    fun aPickByTheUserWinsFromThenOn() = runTest {
        val handle = FakeHandle()
        val routes = TelecomAudioRoutes(handle, backgroundScope)
        runCurrent()

        routes.select(earpiece)
        runCurrent()
        handle.endpointsState.value = listOf(earpiece, speaker)
        handle.endpointState.value = earpiece
        runCurrent()
        assertEquals(listOf(AudioOutputKind.EARPIECE), handle.selected.map { it.kind })
    }

    @Test
    fun aHeadsetConnectedLaterByTheSystemIsNotFought() = runTest {
        val handle = FakeHandle()
        val routes = TelecomAudioRoutes(handle, backgroundScope)
        runCurrent()

        handle.endpointsState.value = listOf(earpiece, speaker)
        handle.endpointState.value = earpiece
        runCurrent()
        assertEquals(listOf(AudioOutputKind.SPEAKER), handle.selected.map { it.kind })

        // The system plugs in Bluetooth and sends the sound there: we leave it alone.
        handle.endpointsState.value = listOf(bluetooth, earpiece, speaker)
        handle.endpointState.value = bluetooth
        runCurrent()
        assertEquals(listOf(AudioOutputKind.SPEAKER), handle.selected.map { it.kind })

        // Even if Bluetooth goes again, the speaker was only asked for once.
        handle.endpointsState.value = listOf(earpiece, speaker)
        handle.endpointState.value = earpiece
        runCurrent()
        assertEquals(1, handle.selected.size)
    }

    @Test
    fun aHeadsetAlreadyThereMeansNoSpeakerRequest() = runTest {
        val handle = FakeHandle()
        val routes = TelecomAudioRoutes(handle, backgroundScope)
        runCurrent()

        handle.endpointsState.value = listOf(bluetooth, earpiece, speaker)
        handle.endpointState.value = bluetooth
        runCurrent()
        assertEquals(emptyList<AudioOutput>(), handle.selected)
    }
}
