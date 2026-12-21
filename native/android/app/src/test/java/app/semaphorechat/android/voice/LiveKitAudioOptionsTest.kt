// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import android.app.Application
import app.semaphorechat.android.NativeSharingTestRunner
import io.livekit.android.AudioType
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config

/** Robolectric: [AudioType.CallAudioType] builds Android's `AudioAttributes`. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class LiveKitAudioOptionsTest {
    /**
     * Prewarm stays off: its record thread can hand WebRTC an empty buffer before native
     * InitRecording finishes, which aborts the app (#1044, #1262; see [liveKitAudioOptions]).
     */
    @Test
    fun theMicIsNotPrewarmed() {
        assertTrue(liveKitAudioOptions(MicProcessor()).disableAudioPrewarming)
    }

    @Test
    fun callsAreRoutedAsCallsAndTheMicProcessorRunsAfterWebRtc() {
        val mic = MicProcessor()
        val options = liveKitAudioOptions(mic)
        assertTrue(options.audioOutputType is AudioType.CallAudioType)
        assertSame(mic, options.audioProcessorOptions?.capturePostProcessor)
    }
}
