// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CallSound
import app.semaphorechat.android.screens.CallSoundboardText
import app.semaphorechat.android.screens.Load
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CoreException
import uniffi.semaphore.ErrorView
import uniffi.semaphore.LoadState
import uniffi.semaphore.SoundboardBlocked
import uniffi.semaphore.SoundboardSound
import uniffi.semaphore.SoundboardView
import uniffi.semaphore.ViewKey

/** The call's soundboard (#1182) over a fake core: the button's right, the list, a press and its answer. */
@OptIn(ExperimentalCoroutinesApi::class)
class CallSoundboardStoreTest {
    private class FakeBackend : CallSoundboardBackend {
        var rights: SoundboardRights? = SoundboardRights(read = true, add = false)
        var view = SoundboardView(
            "c1",
            LoadState.Ready,
            listOf(SoundboardSound("s1", "Airhorn", "📯", "f1"), SoundboardSound("s2", "Rimshot", null, "f2")),
            null,
            null,
        )
        var listReads = 0
        val plays = mutableListOf<String>()
        var stops = 0
        var playGate: CompletableDeferred<Unit>? = null
        var playFails: CoreException? = null

        override fun rights(communityId: String) = rights
        override fun sounds(communityId: String): SoundboardView {
            listReads++
            return view
        }
        override suspend fun play(soundId: String) {
            plays += soundId
            playGate?.await()
            playFails?.let { throw it }
        }
        override fun stop() {
            stops++
        }
    }

    @Test
    fun theButtonFollowsTheRightAndTheListIsReadOnlyWhileTheSheetIsOpen() = runTest {
        val core = FakeBackend().apply { rights = null }
        val store = CallSoundboardStore("c1", core, this)
        assertFalse("rights not known yet", store.model.value.available)
        core.rights = SoundboardRights(read = true, add = true)
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        assertTrue(store.model.value.available)
        assertEquals("the list waits for the sheet", 0, core.listReads)
        assertEquals(Load.Loading, store.model.value.sheet.sounds)

        store.open()
        assertEquals(
            Load.Ready(listOf(CallSound("s1", "Airhorn", "📯"), CallSound("s2", "Rimshot"))),
            store.model.value.sheet.sounds,
        )
        assertTrue(store.model.value.sheet.canAdd)

        core.rights = SoundboardRights(read = false, add = false)
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        assertFalse("the right went: no button", store.model.value.available)

        // Another community's burst reads nothing.
        val reads = core.listReads
        store.refresh(setOf(ViewKey.Soundboard("c2")), requested = false)
        assertEquals(reads, core.listReads)
    }

    @Test
    fun aFailedListSaysWhyInTheServersWords() = runTest {
        val core = FakeBackend().apply {
            view = view.copy(state = LoadState.Failed(ErrorView("FORBIDDEN", "You can't see this soundboard.", false, null)), sounds = emptyList())
        }
        val store = CallSoundboardStore("c1", core, this)
        store.open()
        assertEquals(Load.Failed("You can't see this soundboard."), store.model.value.sheet.sounds)
    }

    @Test
    fun aPressWaitsForCoreThenShowsWhatPlays() = runTest {
        val core = FakeBackend().apply { playGate = CompletableDeferred() }
        val store = CallSoundboardStore("c1", core, this)
        store.open()
        store.play("s1")
        runCurrent()
        assertEquals("s1", store.model.value.sheet.starting)
        store.play("s2")
        runCurrent()
        assertEquals("a second press waits for the first", listOf("s1"), core.plays)

        core.view = core.view.copy(playing = "s1")
        core.playGate!!.complete(Unit)
        runCurrent()
        assertNull(store.model.value.sheet.starting)
        assertEquals("s1", store.model.value.sheet.playing)

        store.stop()
        assertEquals(1, core.stops)
    }

    @Test
    fun aRefusedPressShowsCoresWordsAndOpeningAgainClearsThem() = runTest {
        val core = FakeBackend().apply { playFails = CoreException.Failed("The call refused the soundboard.") }
        val store = CallSoundboardStore("c1", core, this)
        store.open()
        store.play("s1")
        runCurrent()
        assertEquals("The call refused the soundboard.", store.model.value.sheet.error)
        assertNull(store.model.value.sheet.starting)

        core.playFails = CoreException.Refused("FORBIDDEN", "The server said no.")
        store.play("s1")
        runCurrent()
        assertEquals("a refusal's own words", "The server said no.", store.model.value.sheet.error)

        core.playFails = CoreException.Unavailable("the soundboard")
        store.play("s1")
        runCurrent()
        assertEquals("no words of core's own: ours", CallSoundboardText.FAILED, store.model.value.sheet.error)

        store.close()
        store.open()
        assertNull(store.model.value.sheet.error)
    }

    @Test
    fun coresReasonShowsAndStopsAPress() = runTest {
        val core = FakeBackend().apply { view = view.copy(blocked = SoundboardBlocked.DEAFENED) }
        val store = CallSoundboardStore("c1", core, this)
        store.open()
        assertEquals(CallSoundboardText.DEAFENED, store.model.value.sheet.blocked)
        store.play("s1")
        runCurrent()
        assertTrue(core.plays.isEmpty())

        core.view = core.view.copy(blocked = null)
        store.refresh(setOf(ViewKey.Voice), requested = false)
        assertNull("an undeafen is heard from core's voice view", store.model.value.sheet.blocked)
    }

    @Test
    fun aCooldownTurnsTheBoardOffWithoutWords() = runTest {
        val core = FakeBackend().apply { view = view.copy(cooldownUntilMs = 5_000u) }
        val store = CallSoundboardStore("c1", core, this)
        store.open()
        assertTrue(store.model.value.sheet.cooling)
        assertNull(store.model.value.sheet.blocked)
        assertNull(store.model.value.sheet.error)
        store.play("s1")
        runCurrent()
        assertTrue(core.plays.isEmpty())

        core.view = core.view.copy(cooldownUntilMs = null)
        store.refresh(setOf(ViewKey.Soundboard("c1")), requested = false)
        assertFalse(store.model.value.sheet.cooling)
    }

    @Test
    fun everyReasonCoreGivesHasWords() {
        assertEquals(
            listOf(
                CallSoundboardText.NOT_IN_CALL,
                CallSoundboardText.DEAFENED,
                CallSoundboardText.SERVER_MUTED,
                CallSoundboardText.CANT_SPEAK,
            ),
            SoundboardBlocked.entries.map(::soundboardBlockText),
        )
        assertNull(soundboardBlockText(null))
    }
}
