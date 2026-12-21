// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import app.semaphorechat.android.telecom.TelecomSwitch
import io.livekit.android.audio.AudioHandler
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

/** The handler LiveKit starts and stops around Telecom's own audio ownership. */
class SwitchableAudioHandlerTest {
    private class Recording : AudioHandler {
        val calls = mutableListOf<String>()
        override fun start() { calls += "start" }
        override fun stop() { calls += "stop" }
    }

    @Test
    fun inSwitchModeStartAndStopDelegate() {
        val inner = Recording()
        val handler = SwitchableAudioHandler(inner)
        handler.start()
        handler.stop()
        assertEquals(listOf("start", "stop"), inner.calls)
    }

    @Test
    fun inTelecomModeStartDoesNothingAndAStopNeverStartedDoesNothing() {
        val inner = Recording()
        val handler = SwitchableAudioHandler(inner)
        handler.setMode(SwitchableAudioHandler.Mode.TELECOM)
        handler.start()
        handler.stop()
        assertEquals(emptyList<String>(), inner.calls)
    }

    @Test
    fun aStopAfterAModeChangeStopsWhatWasReallyStarted() {
        val inner = Recording()
        val handler = SwitchableAudioHandler(inner)
        handler.start()
        handler.setMode(SwitchableAudioHandler.Mode.TELECOM)
        handler.stop()
        assertEquals(listOf("start", "stop"), inner.calls)
    }

    @Test
    fun aTelecomCallThatFallsBackStartsTheSwitchHandlerThen() {
        val inner = Recording()
        val handler = SwitchableAudioHandler(inner)
        handler.setMode(SwitchableAudioHandler.Mode.TELECOM)
        handler.start()
        assertEquals(emptyList<String>(), inner.calls)

        // Telecom gave the call back while the room goes on.
        handler.setMode(SwitchableAudioHandler.Mode.SWITCH)
        handler.start()
        handler.stop()
        assertEquals(listOf("start", "stop"), inner.calls)
    }

    @Test
    fun telecomTakingOverDuringACallStopsTheSwitchHandler() {
        val inner = Recording()
        val handler = SwitchableAudioHandler(inner)
        handler.start()
        handler.setMode(SwitchableAudioHandler.Mode.TELECOM)
        handler.stop()
        handler.setMode(SwitchableAudioHandler.Mode.SWITCH)
        handler.start()
        handler.stop()
        assertEquals(listOf("start", "stop", "start", "stop"), inner.calls)
    }

    @Test
    fun doubleStartAndDoubleStopReachTheInnerHandlerOnce() {
        val inner = Recording()
        val handler = SwitchableAudioHandler(inner)
        handler.start()
        handler.start()
        handler.stop()
        handler.stop()
        assertEquals(listOf("start", "stop"), inner.calls)
    }

    @Test
    fun withTelecomOffTheWrapperBehavesLikeTheBareHandler() {
        assertFalse("the feature stays off", TelecomSwitch.DEFAULT)
        val bare = Recording()
        val inner = Recording()
        val handler = SwitchableAudioHandler(inner)
        assertEquals(SwitchableAudioHandler.Mode.SWITCH, handler.mode)

        bare.start()
        handler.start()
        bare.stop()
        handler.stop()
        assertEquals(bare.calls, inner.calls)
        assertEquals(SwitchableAudioHandler.Mode.SWITCH, handler.mode)
    }
}
