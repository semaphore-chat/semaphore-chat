// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.EntranceSoundState
import app.semaphorechat.android.screens.EntranceWords
import app.semaphorechat.android.screens.SoundText
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CoreException
import uniffi.semaphore.EntranceSoundView
import uniffi.semaphore.EntranceState
import uniffi.semaphore.ErrorView
import uniffi.semaphore.SoundboardSound
import uniffi.semaphore.ViewKey

/** The "Entrance sound" sheet over a fake core: a pick, a refused one, None, and the preview's ends. */
@OptIn(ExperimentalCoroutinesApi::class)
class EntranceSoundStoreTest {
    private val words = EntranceWords("Entrance sound", "None", "Play", "Stop", "Your sound", "", "", "", "", "", "", "", "", "")

    private class FakeBackend : EntranceSoundBackend {
        var view = EntranceSoundView(
            "c1",
            EntranceState.READY,
            listOf(SoundboardSound("s1", "Airhorn", "📯", "f1"), SoundboardSound("s2", "Rimshot", null, "f2")),
            "s1",
            "note",
            null,
        )
        val sets = mutableListOf<String?>()
        var refusal: CoreException? = null
        var cleared = 0
        var fileGate: CompletableDeferred<Unit>? = null
        var fileFails: CoreException? = null

        override fun view(communityId: String) = view
        override fun clearError(communityId: String) {
            cleared++
        }

        /** As core: the pick shows at once and goes back if refused. */
        override suspend fun set(communityId: String, soundId: String?) {
            sets += soundId
            val before = view
            view = view.copy(selected = soundId, error = null)
            refusal?.let {
                view = before.copy(error = ErrorView("FORBIDDEN", "no", false, null))
                throw it
            }
        }

        override suspend fun file(fileId: String): ByteArray {
            fileGate?.await()
            fileFails?.let { throw it }
            return fileId.toByteArray()
        }
    }

    private class FakePreviewer : SoundPreviewer {
        val played = mutableListOf<String>()
        var stops = 0
        var end: ((String?) -> Unit)? = null
        /** False: the player is still preparing, until the test calls [start]. */
        var startsAtOnce = true
        var start: () -> Unit = {}

        override fun play(bytes: ByteArray, stillWanted: () -> Boolean, onStart: () -> Unit, onEnd: (error: String?) -> Unit) {
            if (!stillWanted()) return
            played += String(bytes)
            end = onEnd
            start = onStart
            if (startsAtOnce) onStart()
        }

        override fun stop() {
            stops++
        }
    }

    private val core = FakeBackend()
    private val player = FakePreviewer()

    private fun TestScope.store() = EntranceSoundStore("c1", core, words, this, player, maxMs = 6_000)

    private fun TestScope.playing(): EntranceSoundStore = store().also {
        it.togglePreview()
        runCurrent()
        assertTrue(it.model.value.playing)
        assertEquals(listOf("f1"), player.played)
    }

    @Test
    fun openingClearsTheLastErrorAndShowsTheChoice() = runTest {
        val store = store()
        assertEquals(1, core.cleared)
        assertEquals(EntranceSoundState.Ready, store.model.value.state)
        assertEquals("s1", store.model.value.selected)
        assertEquals("note", store.model.value.note)
        assertEquals(listOf("Airhorn", "Rimshot"), store.model.value.sounds.map { it.name })
    }

    @Test
    fun aPickSavesAtOnceAndARefusedOneGoesBackWithAWord() = runTest {
        val store = store()
        store.pick("s2")
        assertEquals("sent before pick returns", listOf<String?>("s2"), core.sets)
        assertEquals("s2", store.model.value.selected)
        assertFalse(store.model.value.saveFailed)

        core.refusal = CoreException.Refused("FORBIDDEN", "no")
        store.pick("s1")
        assertEquals("s2", store.model.value.selected)
        assertTrue(store.model.value.saveFailed)

        store.pick("s2")
        assertEquals("the same choice is not sent again", listOf<String?>("s2", "s1"), core.sets)
    }

    @Test
    fun withoutTheRightOnlyNoneIsSent() = runTest {
        core.view = core.view.copy(state = EntranceState.NO_RIGHT, sounds = emptyList())
        val store = store()
        store.pick("s2")
        store.pick(null)
        assertEquals(listOf<String?>(null), core.sets)
        assertNull(store.model.value.selected)
    }

    @Test
    fun pickingNoneAfterADeletedSoundStillSaves() = runTest {
        core.view = core.view.copy(state = EntranceState.DELETED, selected = null)
        store().pick(null)
        assertEquals(listOf<String?>(null), core.sets)
    }

    @Test
    fun thePreviewIsCutAfterSixSeconds() = runTest {
        val store = playing()
        advanceTimeBy(5_999)
        assertTrue(store.model.value.playing)
        val stops = player.stops
        advanceTimeBy(2)
        assertFalse(store.model.value.playing)
        assertEquals(stops + 1, player.stops)
    }

    @Test
    fun theSixSecondsCountFromWhenTheSoundStarts() = runTest {
        player.startsAtOnce = false
        val store = playing()
        advanceTimeBy(20_000)
        assertTrue("still preparing", store.model.value.playing)
        player.start()
        advanceTimeBy(5_999)
        assertTrue(store.model.value.playing)
        advanceTimeBy(2)
        assertFalse(store.model.value.playing)
    }

    @Test
    fun aClipThatNeverStartsCanBeStoppedAndAFailedOneResetsTheButton() = runTest {
        player.startsAtOnce = false
        val store = playing()
        store.togglePreview()
        assertFalse(store.model.value.playing)

        store.togglePreview()
        runCurrent()
        player.end!!(SoundText.PLAY_FAILED)
        assertFalse(store.model.value.playing)
        assertEquals(SoundText.PLAY_FAILED, store.model.value.previewError)
    }

    @Test
    fun stopAnotherPickAndClosingEachStopThePreview() = runTest {
        for (stop in listOf<(EntranceSoundStore) -> Unit>({ it.togglePreview() }, { it.pick("s2") }, { it.stopPreview() }, { it.dispose() })) {
            core.view = core.view.copy(selected = "s1")
            player.played.clear()
            val store = playing()
            val stops = player.stops
            stop(store)
            assertFalse(store.model.value.playing)
            assertTrue(player.stops > stops)
        }
    }

    @Test
    fun aChoiceThatChangesElsewhereStopsThePreview() = runTest {
        val store = playing()
        core.view = core.view.copy(selected = "s2")
        store.refresh(setOf(ViewKey.EntranceSound("c1")), requested = false)
        assertFalse(store.model.value.playing)
    }

    @Test
    fun aClipThatEndsOrCannotBeFetchedEndsThePlayAndSaysWhy() = runTest {
        val store = playing()
        player.end!!(SoundText.IN_CALL)
        assertFalse(store.model.value.playing)
        assertEquals(SoundText.IN_CALL, store.model.value.previewError)

        core.fileFails = CoreException.Refused("NOT_FOUND", "Gone.")
        store.togglePreview()
        runCurrent()
        assertFalse(store.model.value.playing)
        assertTrue(store.model.value.previewError != null)
        advanceTimeBy(10_000)
    }

    @Test
    fun aStopWhileTheClipIsStillComingPlaysNothing() = runTest {
        core.fileGate = CompletableDeferred()
        val store = store()
        store.togglePreview()
        runCurrent()
        store.togglePreview()
        core.fileGate!!.complete(Unit)
        runCurrent()
        assertEquals(emptyList<String>(), player.played)
    }
}
