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

        override suspend fun answer(video: Boolean): Boolean = true
        override suspend fun setActive(): Boolean = true
        override suspend fun setInactive(): Boolean = true
        override suspend fun disconnect(cause: EndCause) = Unit
        override val endpoints: StateFlow<List<AudioOutput>> = endpointsState
        override val endpoint: StateFlow<AudioOutput?> = endpointState
        override suspend fun selectEndpoint(output: AudioOutput): Boolean {
            selected += output
            return refusals-- <= 0
        }
        override val systemMuted: Flow<Boolean> = emptyFlow()
    }

    private fun endpoint(name: String, type: Int) =
        CallEndpointCompat(name, type, ParcelUuid(UUID(0L, 0L)))

    private val earpiece = AudioOutput(AudioOutputKind.EARPIECE, "Phone")
    private val speaker = AudioOutput(AudioOutputKind.SPEAKER, "Phone speaker")
    private val wired = AudioOutput(AudioOutputKind.WIRED, "Headset wire")
    private val bluetooth = AudioOutput(AudioOutputKind.BLUETOOTH, "Headset")

    @Test
    fun endpointTypesMapOntoTheAppsOutputsAndStreamingIsHidden() {
        assertEquals(
            AudioOutput(AudioOutputKind.BLUETOOTH, "BT"),
            CoreTelecomPlatform.audioOutput(endpoint("BT", CallEndpointCompat.TYPE_BLUETOOTH)),
        )
        assertEquals(
            AudioOutput(AudioOutputKind.WIRED, "Wire"),
            CoreTelecomPlatform.audioOutput(endpoint("Wire", CallEndpointCompat.TYPE_WIRED_HEADSET)),
        )
        assertEquals(
            AudioOutput(AudioOutputKind.SPEAKER, "Speaker"),
            CoreTelecomPlatform.audioOutput(endpoint("Speaker", CallEndpointCompat.TYPE_SPEAKER)),
        )
        assertEquals(
            AudioOutput(AudioOutputKind.EARPIECE, "Phone"),
            CoreTelecomPlatform.audioOutput(endpoint("Phone", CallEndpointCompat.TYPE_EARPIECE)),
        )
        assertNull(CoreTelecomPlatform.audioOutput(endpoint("Cast", CallEndpointCompat.TYPE_STREAMING)))
        assertNull(CoreTelecomPlatform.audioOutput(endpoint("Unknown", CallEndpointCompat.TYPE_UNKNOWN)))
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
