// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.kit.chat.AudioPhase
import app.semaphorechat.android.kit.chat.AudioText
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The chat's one audio player (#1176): a row goes idle -> loading -> playing -> paused -> ended,
 * starting another file stops the first, lost focus pauses it, and a source that fails says so.
 * The player and the audio are fakes: no MediaPlayer and no real focus here.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class AudioPlayerTest {
    private class FakeAudio : PlaybackAudio {
        var granted = true
        var calling = false
        var acquires = 0
        var abandons = 0
        var interrupt: (() -> Unit)? = null

        override fun acquire(onInterrupt: () -> Unit): Boolean {
            acquires++
            interrupt = onInterrupt
            return granted
        }

        override fun abandon() {
            abandons++
            interrupt = null
        }

        override fun inCall(): Boolean = calling

        fun loseFocus() = interrupt?.invoke()
    }

    private class FakeEngine : AudioEngine {
        var listener: AudioListener? = null
        var plays = 0
        var pauses = 0
        var releases = 0
        val seeks = mutableListOf<Long>()
        var position = 0L
        var rate = 1f

        override fun setSpeed(speed: Float) {
            rate = speed
        }

        override fun open(listener: AudioListener) {
            this.listener = listener
        }

        override fun play() {
            plays++
        }

        override fun pause() {
            pauses++
        }

        override fun seekTo(ms: Long) {
            seeks += ms
        }

        override val positionMs: Long get() = position

        override fun release() {
            releases++
        }
    }

    private class FakeEngines : AudioEngines {
        val made = mutableListOf<FakeEngine>()

        override fun create(fileId: String): AudioEngine = FakeEngine().also { made += it }
    }

    private val SPEEDS = PlaybackSpeeds(listOf(0.5f, 1f, 2f)) { "${it}x" }

    @Test
    fun theSpeedButtonGoesRoundTheSpeedsAndTheNextSoundKeepsIt() = runTest(UnconfinedTestDispatcher()) {
        val engines = FakeEngines()
        val player = AudioPlayer(engines, FakeAudio(), backgroundScope, SPEEDS)
        player.toggle("f-1")
        engines.made.last().listener!!.prepared(10_000)
        assertEquals("1.0x", player.model.value.speedLabel)
        player.nextSpeed("another")
        assertEquals("only the sound that plays", 1f, engines.made.last().rate)
        player.nextSpeed("f-1")
        assertEquals(2f, engines.made.last().rate)
        assertEquals("2.0x", player.model.value.speedLabel)
        player.nextSpeed("f-1")
        assertEquals("round to the slowest", 0.5f, engines.made.last().rate)
        player.toggle("f-2")
        assertEquals(0.5f, engines.made.last().rate)
        assertEquals("0.5x", player.model.value.speedLabel)
    }

    @Test
    fun aRowLoadsPlaysPausesAndResumes() = runTest(UnconfinedTestDispatcher()) {
        val engines = FakeEngines()
        val audio = FakeAudio()
        val player = AudioPlayer(engines, audio, backgroundScope, SPEEDS)

        player.toggle("f-1")
        assertEquals(AudioPhase.Loading, player.model.value.phase)
        assertEquals("f-1", player.model.value.fileId)
        assertEquals("one player, one focus request", 1, audio.acquires)

        val engine = engines.made.single()
        engine.listener!!.prepared(120_000)
        assertEquals(AudioPhase.Playing, player.model.value.phase)
        assertEquals(120_000, player.model.value.durationMs)
        assertEquals(1, engine.plays)

        engine.position = 1_000
        testScheduler.advanceTimeBy(AUDIO_TICK_MS + 1)
        assertEquals("the ticker reads the player", 1_000, player.model.value.positionMs)

        player.toggle("f-1")
        assertEquals(AudioPhase.Paused, player.model.value.phase)
        assertEquals(1, engine.pauses)
        engine.position = 2_000
        testScheduler.advanceTimeBy(AUDIO_TICK_MS * 3)
        assertEquals("paused, no ticker runs", 1_000, player.model.value.positionMs)

        player.toggle("f-1")
        assertEquals(AudioPhase.Playing, player.model.value.phase)
        assertEquals(2, engine.plays)
        assertEquals("resuming asks again", 2, audio.acquires)
    }

    @Test
    fun startingAnotherFileStopsTheFirst() = runTest(UnconfinedTestDispatcher()) {
        val engines = FakeEngines()
        val audio = FakeAudio()
        val player = AudioPlayer(engines, audio, backgroundScope, SPEEDS)

        player.toggle("a")
        val first = engines.made.single()
        first.listener!!.prepared(60_000)
        assertEquals(AudioPhase.Playing, player.model.value.phase)

        player.toggle("b")
        assertEquals(1, first.releases)
        assertEquals("b", player.model.value.fileId)
        assertEquals(AudioPhase.Loading, player.model.value.phase)
        assertEquals(2, audio.acquires)

        val second = engines.made.last()
        second.listener!!.prepared(90_000)
        assertEquals(AudioPhase.Playing, player.model.value.phase)
        assertEquals(90_000, player.model.value.durationMs)

        // The first player's late callback changes nothing.
        first.listener!!.completed()
        assertEquals(AudioPhase.Playing, player.model.value.phase)
        assertEquals("b", player.model.value.fileId)
    }

    @Test
    fun lostFocusPausesAndAReplayStartsANewPlayer() = runTest(UnconfinedTestDispatcher()) {
        val engines = FakeEngines()
        val audio = FakeAudio()
        val player = AudioPlayer(engines, audio, backgroundScope, SPEEDS)

        player.toggle("f-1")
        val engine = engines.made.single()
        engine.listener!!.prepared(10_000)
        engine.position = 4_000

        audio.loseFocus()
        assertEquals(AudioPhase.Paused, player.model.value.phase)
        assertEquals(1, engine.pauses)
        assertEquals(4_000, player.model.value.positionMs)
        assertEquals("the row keeps its file", "f-1", player.model.value.fileId)

        player.toggle("f-1")
        assertEquals(AudioPhase.Playing, player.model.value.phase)

        engine.listener!!.completed()
        assertEquals(AudioPhase.Ended, player.model.value.phase)
        assertEquals(1, engine.releases)
        assertEquals("the focus goes with the player", 2, audio.abandons)

        player.toggle("f-1")
        assertEquals("Play again makes a new player", 2, engines.made.size)
        assertEquals(AudioPhase.Loading, player.model.value.phase)
    }

    @Test
    fun aSourceThatFailsSaysSoAndLetsItsPlayerGo() = runTest(UnconfinedTestDispatcher()) {
        val engines = FakeEngines()
        val audio = FakeAudio()
        val player = AudioPlayer(engines, audio, backgroundScope, SPEEDS)

        player.toggle("broken")
        val engine = engines.made.single()
        engine.listener!!.failed()

        assertEquals(AudioPhase.Failed, player.model.value.phase)
        assertEquals(AudioText.FAILED, player.model.value.error)
        assertEquals(1, engine.releases)
        assertEquals(1, audio.abandons)
    }

    @Test
    fun aSeekMovesThePlayingFileOnly() = runTest(UnconfinedTestDispatcher()) {
        val engines = FakeEngines()
        val audio = FakeAudio()
        val player = AudioPlayer(engines, audio, backgroundScope, SPEEDS)

        player.toggle("f-1")
        val engine = engines.made.single()
        engine.listener!!.prepared(30_000)

        player.seek("f-1", 12_000)
        assertEquals(listOf(12_000L), engine.seeks)
        assertEquals(12_000, player.model.value.positionMs)

        player.seek("f-1", 99_000)
        assertEquals("clamped to the file", listOf(12_000L, 30_000L), engine.seeks)

        player.seek("another", 5_000)
        assertEquals("only the file that plays", listOf(12_000L, 30_000L), engine.seeks)
    }

    @Test
    fun noSoundStartsDuringACallAndStopLetsTheRowGo() = runTest(UnconfinedTestDispatcher()) {
        val engines = FakeEngines()
        val audio = FakeAudio()
        val player = AudioPlayer(engines, audio, backgroundScope, SPEEDS)

        audio.calling = true
        player.toggle("f-1")
        assertEquals(AudioPhase.Failed, player.model.value.phase)
        assertEquals(AudioText.IN_CALL, player.model.value.error)
        assertTrue("nothing is made", engines.made.isEmpty())

        audio.calling = false
        player.toggle("f-2")
        val engine = engines.made.single()
        engine.listener!!.prepared(5_000)
        player.stop()
        assertEquals(AudioPhase.Idle, player.model.value.phase)
        assertNull(player.model.value.fileId)
        assertEquals(1, engine.releases)
    }

    @Test
    fun aRefusedFocusFailsInsteadOfPlayingSilently() = runTest(UnconfinedTestDispatcher()) {
        val engines = FakeEngines()
        val audio = FakeAudio()
        audio.granted = false
        val player = AudioPlayer(engines, audio, backgroundScope, SPEEDS)

        player.toggle("f-1")
        assertEquals(AudioPhase.Failed, player.model.value.phase)
        assertEquals(AudioText.FAILED, player.model.value.error)
        assertTrue(engines.made.isEmpty())
    }
}
