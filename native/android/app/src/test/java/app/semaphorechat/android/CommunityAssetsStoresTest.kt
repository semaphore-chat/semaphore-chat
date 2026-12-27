// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.EmojiItem
import app.semaphorechat.android.screens.EmojiRules
import app.semaphorechat.android.screens.EmojiText
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.SoundItem
import app.semaphorechat.android.screens.SoundRules
import app.semaphorechat.android.screens.SoundText
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CoreException
import uniffi.semaphore.ViewKey

/** Settings > Custom emoji and Settings > Soundboard over a fake core and a fake player. */
@OptIn(ExperimentalCoroutinesApi::class)
class CommunityAssetsStoresTest {
    private enum class HeldRead { Emoji, Sound }

    private class FakeBackend : CommunityAssetsBackend {
        var rights: CommunityRights? = CommunityRights(manageEmoji = true, createSound = true, deleteSound = true)
        val emojis = mutableListOf(EmojiItem("e1", "blob", "f-e1", "Ada"))
        val sounds = mutableListOf(SoundItem("s1", "Air horn", "📯", "f-s1"))
        var fails: String? = null
        var gate: CompletableDeferred<Unit>? = null
        var upload: String? = null
        var emojiReads = 0
        var soundReads = 0
        val addedEmoji = mutableListOf<Triple<String, String, Int>>()
        val addedSounds = mutableListOf<Triple<String, String?, String>>()
        val fetched = mutableListOf<String>()
        var heldRead: HeldRead? = null
        private val heldCalls = AtomicInteger(0)
        val firstHeld = CountDownLatch(1)
        val releaseHeld = CountDownLatch(1)
        val secondHeld = CountDownLatch(1)

        private fun <T> heldIf(kind: HeldRead, loading: T, ready: T): T {
            if (heldRead != kind) return ready
            return when (heldCalls.incrementAndGet()) {
                1 -> {
                    firstHeld.countDown()
                    if (!releaseHeld.await(HOLD_RELEASE_SECONDS, TimeUnit.SECONDS)) {
                        throw AssertionError("$kind: the held read was never released")
                    }
                    loading
                }
                2 -> {
                    secondHeld.countDown()
                    ready
                }
                else -> ready
            }
        }

        override fun rights(communityId: String) = rights
        override fun emojis(communityId: String): Load<List<EmojiItem>> {
            emojiReads++
            return heldIf(HeldRead.Emoji, Load.Loading, Load.Ready(emojis.toList()))
        }
        override fun emojiUpload(communityId: String) = upload
        override suspend fun addEmoji(communityId: String, name: String, file: CheckedFile) {
            gate?.await()
            fails?.let { throw CoreException.Failed(it) }
            addedEmoji += Triple(name, file.mimeType, file.bytes.size)
            emojis += EmojiItem("new", name, "f-new")
        }
        override suspend fun deleteEmoji(communityId: String, emojiId: String) {
            val index = emojis.indexOfFirst { it.id == emojiId }
            val removed = emojis.removeAt(index)
            gate?.await()
            fails?.let {
                emojis.add(index, removed)
                throw CoreException.Failed(it)
            }
        }
        override fun sounds(communityId: String): Load<List<SoundItem>> {
            soundReads++
            return heldIf(HeldRead.Sound, Load.Loading, Load.Ready(sounds.toList()))
        }
        override fun soundUpload(communityId: String) = upload
        override suspend fun addSound(communityId: String, name: String, emoji: String?, file: CheckedFile) {
            gate?.await()
            fails?.let { throw CoreException.Failed(it) }
            addedSounds += Triple(name, emoji, file.mimeType)
            sounds += SoundItem("new", name, emoji, "f-new")
        }
        override suspend fun deleteSound(communityId: String, soundId: String) {
            val index = sounds.indexOfFirst { it.id == soundId }
            val removed = sounds.removeAt(index)
            gate?.await()
            fails?.let {
                sounds.add(index, removed)
                throw CoreException.Failed(it)
            }
        }
        override suspend fun file(fileId: String): ByteArray {
            fetched += fileId
            fails?.let { throw CoreException.Failed(it) }
            return byteArrayOf(1, 2, 3)
        }
    }

    /** Plays until told: [finish] ends the current play as the platform would. */
    private class FakePreviewer : SoundPreviewer {
        /** What started playing: a play whose `stillWanted` said no at the start isn't here. */
        val played = mutableListOf<ByteArray>()
        var asked = 0
        var stops = 0
        private var onEnd: ((String?) -> Unit)? = null
        var refuse: String? = null
        /** Runs as play is asked, before it starts: another thread's Stop landing in between. */
        var meanwhile: () -> Unit = {}
        override fun play(bytes: ByteArray, stillWanted: () -> Boolean, onStart: () -> Unit, onEnd: (error: String?) -> Unit) {
            asked++
            meanwhile()
            // The real previewer's main-thread start: asks again first.
            if (!stillWanted()) return
            played += bytes
            refuse?.let { onEnd(it); return }
            this.onEnd = onEnd
        }
        override fun stop() {
            stops++
            onEnd = null
        }
        fun finish(error: String? = null) {
            val end = onEnd
            onEnd = null
            end?.invoke(error)
        }
    }

    private fun picked(name: String, mime: String, bytes: ByteArray, size: Long? = bytes.size.toLong()) =
        PickedFile(name, size, mime) { bytes }

    private fun TestScope.emoji(core: FakeBackend) =
        CustomEmojiStore("c1", core, this, io = StandardTestDispatcher(testScheduler)).also { it.read() }

    private fun TestScope.sounds(core: FakeBackend, player: FakePreviewer = FakePreviewer(), length: Long? = 2_000) =
        SoundboardAdminStore("c1", core, this, player, { length }, io = StandardTestDispatcher(testScheduler)).also { it.read() }

    // ----- custom emoji ------------------------------------------------------------------------------------

    @Test
    fun emojiReadsOnItsOwnBurstsAndRights() = runTest {
        val core = FakeBackend()
        val store = emoji(core)
        store.refresh(setOf(ViewKey.CustomEmoji("c2"), ViewKey.Soundboard("c1")), requested = false)
        assertEquals(1, core.emojiReads)
        store.refresh(setOf(ViewKey.CustomEmoji("c1")), requested = false)
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        store.refresh(emptySet(), requested = true)
        assertEquals(4, core.emojiReads)
        assertTrue(store.model.value.canManage)
    }

    @Test
    fun aPickFromAUriQueriesInTheStoreAndAFailedQuerySaysSo() = runTest {
        val store = emoji(FakeBackend())
        store.pickFrom { picked("Party Blob.png", "image/png", ByteArray(100)) }
        assertTrue(store.model.value.picking)
        advanceUntilIdle()
        assertEquals("party_blob", store.model.value.draft!!.name)
        store.cancelAdd()
        store.pickFrom { error("the provider went away") }
        advanceUntilIdle()
        assertFalse(store.model.value.picking)
        assertEquals(EmojiText.UNREADABLE, store.model.value.pickError)
    }

    @Test
    fun aPickBeforeTheRightsWaitsForThemThenGoesOnOrIsDropped() = runTest {
        // A restored process: the picker answers before the rights are read.
        val core = FakeBackend().apply { rights = null }
        val store = emoji(core)
        store.pick(picked("Party Blob.png", "image/png", ByteArray(100)))
        advanceUntilIdle()
        assertTrue("waiting, not dropped", store.model.value.picking)
        assertNull(store.model.value.draft)
        core.rights = CommunityRights(manageEmoji = true)
        store.read()
        advanceUntilIdle()
        assertEquals("party_blob", store.model.value.draft!!.name)
        assertFalse(store.model.value.picking)

        // The same, but the rights come without the right: dropped, and said.
        val other = FakeBackend().apply { rights = null }
        val denied = emoji(other)
        denied.pick(picked("Party Blob.png", "image/png", ByteArray(100)))
        other.rights = CommunityRights()
        denied.read()
        advanceUntilIdle()
        assertNull(denied.model.value.draft)
        assertFalse(denied.model.value.picking)
        assertEquals(EmojiText.NOT_ALLOWED, denied.model.value.pickError)
    }

    @Test
    fun aClipPickedBeforeTheRightsWaitsForThemThenGoesOnOrIsDropped() = runTest {
        val core = FakeBackend().apply { rights = null }
        val store = sounds(core)
        store.pickFrom { picked("horn.mp3", "audio/mpeg", ByteArray(10)) }
        advanceUntilIdle()
        assertTrue(store.model.value.picking)
        assertNull(store.model.value.draft)
        core.rights = CommunityRights(createSound = true)
        store.read()
        advanceUntilIdle()
        assertEquals("horn", store.model.value.draft!!.name)

        val other = FakeBackend().apply { rights = null }
        val denied = sounds(other)
        denied.pick(picked("horn.mp3", "audio/mpeg", ByteArray(10)))
        other.rights = CommunityRights(deleteSound = true)
        denied.read()
        advanceUntilIdle()
        assertNull(denied.model.value.draft)
        assertEquals(SoundText.NOT_ALLOWED, denied.model.value.pickError)
    }

    @Test
    fun aPickedImageOpensTheSheetWithItsShortcodeAndUploads() = runTest {
        val core = FakeBackend()
        val store = emoji(core)
        store.pick(picked("Party Blob.png", "image/png", ByteArray(100)))
        assertTrue(store.model.value.picking)
        advanceUntilIdle()
        val draft = store.model.value.draft!!
        assertEquals("party_blob", draft.name)
        assertEquals(100L, draft.sizeBytes)
        assertFalse(store.model.value.picking)
        store.setName(":party:")
        store.submit()
        assertTrue(store.model.value.adding)
        advanceUntilIdle()
        assertEquals(listOf(Triple("party", "image/png", 100)), core.addedEmoji)
        assertNull(store.model.value.draft)
        assertFalse(store.model.value.adding)
        assertEquals(listOf("blob", "party"), (store.model.value.emojis as Load.Ready).value.map { it.name })
    }

    @Test
    fun aFileTheServerWouldRefuseNeverOpensTheSheet() = runTest {
        val core = FakeBackend()
        val store = emoji(core)
        store.pick(picked("a.jpg", "image/jpeg", ByteArray(10)))
        assertEquals(EmojiRules.FILE_PROBLEM, store.model.value.pickError)
        // Bigger than it said: refused once read.
        store.pick(picked("b.png", "image/png", ByteArray(300 * 1024), size = null))
        advanceUntilIdle()
        assertEquals(EmojiRules.FILE_PROBLEM, store.model.value.pickError)
        // Unreadable, and too large on reading.
        store.pick(PickedFile("c.png", null, "image/png") { throw UnreadableFile("c.png") })
        advanceUntilIdle()
        assertEquals(EmojiText.UNREADABLE, store.model.value.pickError)
        store.pick(PickedFile("d.png", null, "image/png") { throw UnreadableFile("d.png", tooLarge = true) })
        advanceUntilIdle()
        assertEquals(EmojiRules.FILE_PROBLEM, store.model.value.pickError)
        assertNull(store.model.value.draft)
        // An octet-stream with a .gif name is a GIF.
        store.pick(picked("e.gif", "application/octet-stream", ByteArray(10)))
        advanceUntilIdle()
        assertNull(store.model.value.pickError)
        assertNotNull(store.model.value.draft)
    }

    @Test
    fun anInvalidShortcodeIsNotSentAndTheServersRefusalKeepsTheSheet() = runTest {
        val core = FakeBackend()
        val store = emoji(core)
        store.pick(picked("1.png", "image/png", ByteArray(10)))
        advanceUntilIdle()
        store.submit()
        assertEquals(EmojiRules.NAME_RULE, store.model.value.draft?.nameError)
        assertFalse(store.model.value.adding)
        store.setName("blob")
        core.fails = "An emoji named \":blob:\" already exists in this community"
        store.submit()
        advanceUntilIdle()
        assertEquals(core.fails, store.model.value.addError)
        assertEquals("blob", store.model.value.draft?.name)
        assertTrue(core.addedEmoji.isEmpty())
    }

    @Test
    fun theSheetStaysWhileItsUploadIsOnItsWayAndShowsProgress() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = emoji(core)
        store.pick(picked("party.png", "image/png", ByteArray(10)))
        advanceUntilIdle()
        store.submit()
        runCurrent()
        core.upload = "Uploading party.png… 50%"
        store.refresh(setOf(ViewKey.CustomEmoji("c1")), requested = false)
        assertEquals(core.upload, store.model.value.uploading)
        store.cancelAdd()
        assertNotNull(store.model.value.draft)
        // The right goes mid-upload: the sheet waits for the answer.
        core.rights = CommunityRights()
        store.read()
        assertNotNull(store.model.value.draft)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertNull(store.model.value.draft)
        assertNull(store.model.value.uploading)
    }

    @Test
    fun losingTheRightClosesAnIdleSheetAndQuestion() = runTest {
        val core = FakeBackend()
        val store = emoji(core)
        store.pick(picked("party.png", "image/png", ByteArray(10)))
        advanceUntilIdle()
        store.askDelete(core.emojis[0])
        core.rights = CommunityRights()
        store.read()
        assertNull(store.model.value.draft)
        assertNull(store.model.value.confirmDelete)
        assertFalse(store.model.value.canManage)
        // Without the right, nothing new opens.
        store.pick(picked("party.png", "image/png", ByteArray(10)))
        advanceUntilIdle()
        assertNull(store.model.value.draft)
    }

    @Test
    fun deleteHoldsItsEmojiWhileCoreDropsTheRowAndRestoresItOnRefusal() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = emoji(core)
        val blob = core.emojis[0]
        store.askDelete(blob)
        store.confirmDelete()
        runCurrent()
        store.read()
        assertEquals(emptyList<EmojiItem>(), (store.model.value.emojis as Load.Ready).value)
        assertEquals(blob, store.model.value.confirmDelete)
        assertTrue(store.model.value.deleting)
        store.cancelDelete()
        assertEquals(blob, store.model.value.confirmDelete)
        core.fails = "Custom emoji not found"
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals("Custom emoji not found", store.model.value.deleteError)
        assertEquals(listOf("blob"), (store.model.value.emojis as Load.Ready).value.map { it.name })
        core.fails = null
        core.gate = null
        store.confirmDelete()
        advanceUntilIdle()
        assertNull(store.model.value.confirmDelete)
        assertEquals(emptyList<EmojiItem>(), (store.model.value.emojis as Load.Ready).value)
    }

    // ----- soundboard ------------------------------------------------------------------------------------

    @Test
    fun soundsReadOnTheirBurstsTheSettingsViewAndRights() = runTest {
        val core = FakeBackend()
        val store = sounds(core)
        store.refresh(setOf(ViewKey.Soundboard("c2"), ViewKey.CustomEmoji("c1")), requested = false)
        assertEquals(1, core.soundReads)
        store.refresh(setOf(ViewKey.Soundboard("c1")), requested = false)
        store.refresh(setOf(ViewKey.CommunitySettings("c1")), requested = false)
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        assertEquals(4, core.soundReads)
    }

    @Test
    fun aPickedClipIsCheckedNamedAndUploadedWithTheServersType() = runTest {
        val core = FakeBackend()
        val store = sounds(core)
        store.pick(picked("Air horn (1).m4a", "audio/mp4", ByteArray(50)))
        advanceUntilIdle()
        val draft = store.model.value.draft!!
        assertEquals("Air horn 1", draft.name)
        store.setEmoji(" 📯 ")
        store.submit()
        advanceUntilIdle()
        assertEquals(listOf(Triple("Air horn 1", "📯", "audio/aac")), core.addedSounds)
        assertNull(store.model.value.draft)
        // No emoji: none sent.
        store.pick(picked("rim.wav", "audio/x-wav", ByteArray(50)))
        advanceUntilIdle()
        store.submit()
        advanceUntilIdle()
        assertEquals(Triple("rim", null, "audio/x-wav"), core.addedSounds.last())
    }

    @Test
    fun aClipTooBigTheWrongTypeOrTooLongIsRefusedInTheServersWords() = runTest {
        val core = FakeBackend()
        val store = sounds(core, length = 30_500)
        store.pick(picked("big.mp3", "audio/mpeg", ByteArray(1), size = 2L * 1024 * 1024))
        assertEquals(SoundRules.TOO_LARGE, store.model.value.pickError)
        store.pick(picked("a.flac", "audio/flac", ByteArray(1)))
        assertEquals(SoundRules.WRONG_TYPE, store.model.value.pickError)
        store.pick(picked("long.mp3", "audio/mpeg", ByteArray(10)))
        advanceUntilIdle()
        assertEquals(SoundRules.TOO_LONG, store.model.value.pickError)
        assertNull(store.model.value.draft)
    }

    @Test
    fun aClipWhoseLengthCantBeReadIsTheServersToJudge() = runTest {
        val core = FakeBackend()
        val store = sounds(core, length = null)
        store.pick(picked("odd.ogg", "audio/ogg", ByteArray(10)))
        advanceUntilIdle()
        assertNull(store.model.value.pickError)
        assertNotNull(store.model.value.draft)
    }

    @Test
    fun theSheetChecksTheNameAndEmojiBeforeSending() = runTest {
        val core = FakeBackend()
        val store = sounds(core)
        store.pick(picked("!!!.mp3", "audio/mpeg", ByteArray(10)))
        advanceUntilIdle()
        store.submit()
        assertEquals(SoundRules.NAME_EMPTY, store.model.value.draft?.nameError)
        store.setName("ok")
        store.setEmoji("x".repeat(17))
        store.submit()
        assertFalse(store.model.value.adding)
        assertTrue(core.addedSounds.isEmpty())
        core.fails = "A soundboard sound named \"ok\" already exists in this community"
        store.setEmoji("")
        store.submit()
        advanceUntilIdle()
        assertEquals(core.fails, store.model.value.addError)
        assertNotNull(store.model.value.draft)
    }

    @Test
    fun aPreviewPlaysOnlyOnATapOneAtATimeAndATapAgainStopsIt() = runTest {
        val core = FakeBackend()
        val player = FakePreviewer()
        val store = sounds(core, player)
        assertTrue(player.played.isEmpty())
        store.preview("s1")
        advanceUntilIdle()
        assertEquals("s1", store.model.value.playing)
        assertEquals(listOf("f-s1"), core.fetched)
        assertArrayEquals(byteArrayOf(1, 2, 3), player.played.single())
        store.preview("s1")
        assertNull(store.model.value.playing)
        // It ends by itself.
        store.preview("s1")
        advanceUntilIdle()
        player.finish()
        assertNull(store.model.value.playing)
        assertNull(store.model.value.previewError)
    }

    @Test
    fun aStopBetweenTheStoresCheckAndThePlayerStartingLeavesNothingPlaying() = runTest {
        val player = FakePreviewer()
        val store = sounds(FakeBackend(), player)
        // Stop lands after the store decided to play and before the player starts.
        player.meanwhile = { store.stopPreview() }
        store.preview("s1")
        advanceUntilIdle()
        assertEquals("the store asked", 1, player.asked)
        assertTrue("nothing started", player.played.isEmpty())
        assertNull(store.model.value.playing)
        // Without a Stop, the next tap plays.
        player.meanwhile = {}
        store.preview("s1")
        advanceUntilIdle()
        assertEquals(1, player.played.size)
        assertEquals("s1", store.model.value.playing)
    }

    @Test
    fun aNewPreviewStopsTheOldOneWhoseEndThenChangesNothing() = runTest {
        val core = FakeBackend().apply { sounds += SoundItem("s2", "Rim", null, "f-s2") }
        val player = FakePreviewer()
        val store = sounds(core, player)
        store.preview("s1")
        advanceUntilIdle()
        store.pick(picked("clip.mp3", "audio/mpeg", byteArrayOf(9)))
        advanceUntilIdle()
        // Picking a clip stopped the playing sound.
        assertNull(store.model.value.playing)
        store.preview(SoundText.PICKED)
        advanceUntilIdle()
        assertEquals(SoundText.PICKED, store.model.value.playing)
        assertArrayEquals(byteArrayOf(9), player.played.last())
        store.preview("s2")
        advanceUntilIdle()
        assertEquals("s2", store.model.value.playing)
        assertTrue(player.stops >= 2)
        // Closing the sheet leaves another sound playing.
        store.cancelAdd()
        assertEquals("s2", store.model.value.playing)
    }

    @Test
    fun aPreviewThatCantPlaySaysWhy() = runTest {
        val core = FakeBackend()
        val player = FakePreviewer().apply { refuse = SoundText.IN_CALL }
        val store = sounds(core, player)
        store.preview("s1")
        advanceUntilIdle()
        assertNull(store.model.value.playing)
        assertEquals(SoundText.IN_CALL, store.model.value.previewError)
        player.refuse = null
        core.fails = "File not found"
        store.preview("s1")
        advanceUntilIdle()
        assertEquals("File not found", store.model.value.previewError)
    }

    @Test
    fun stoppingAndLeavingEndThePreview() = runTest {
        val core = FakeBackend()
        val player = FakePreviewer()
        val store = sounds(core, player)
        store.preview("s1")
        advanceUntilIdle()
        store.stopPreview()
        assertNull(store.model.value.playing)
        store.preview("s1")
        advanceUntilIdle()
        val before = player.stops
        store.dispose()
        assertNull(store.model.value.playing)
        assertTrue(player.stops > before)
    }

    @Test
    fun aDeletedSoundStopsPlayingAndItsDialogHoldsIt() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val player = FakePreviewer()
        val store = sounds(core, player)
        store.preview("s1")
        advanceUntilIdle()
        val horn = core.sounds[0]
        store.askDelete(horn)
        store.confirmDelete()
        assertNull(store.model.value.playing)
        runCurrent()
        store.read()
        assertEquals(horn, store.model.value.confirmDelete)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertNull(store.model.value.confirmDelete)
        assertFalse(store.model.value.deleting)
    }

    @Test
    fun theRightsGateAddAndDeleteSeparately() = runTest {
        val core = FakeBackend()
        val store = sounds(core)
        store.pick(picked("clip.mp3", "audio/mpeg", byteArrayOf(1)))
        advanceUntilIdle()
        store.preview(SoundText.PICKED)
        advanceUntilIdle()
        store.askDelete(core.sounds[0])
        // Add goes: the idle sheet closes and its clip stops; the delete question stays.
        core.rights = CommunityRights(deleteSound = true)
        store.read()
        assertNull(store.model.value.draft)
        assertNull(store.model.value.playing)
        assertFalse(store.model.value.canAdd)
        assertNotNull(store.model.value.confirmDelete)
        // Delete goes: the question closes.
        core.rights = CommunityRights(createSound = true)
        store.read()
        assertNull(store.model.value.confirmDelete)
        store.askDelete(core.sounds[0])
        assertNull(store.model.value.confirmDelete)
    }

    /** Without the read lock the second read stores Ready first, then the stale Loading overwrites it. */
    private fun aLateReadDoesNotOverwriteANewerOne(
        core: FakeBackend,
        snapshotReady: () -> Boolean,
        firstRead: () -> Unit,
        secondRead: () -> Unit,
    ) {
        val firstFailure = AtomicReference<Throwable?>()
        val secondFailure = AtomicReference<Throwable?>()
        val first = Thread({
            try {
                firstRead()
            } catch (failure: Throwable) {
                firstFailure.set(failure)
            }
        }, "assets-first-read")
        val second = Thread({
            try {
                secondRead()
            } catch (failure: Throwable) {
                secondFailure.set(failure)
            }
        }, "assets-second-read")
        try {
            first.start()
            assertTrue(
                "the first read never took its Loading snapshot",
                core.firstHeld.await(HOLD_RELEASE_SECONDS, TimeUnit.SECONDS),
            )
            second.start()
            if (core.secondHeld.await(SECOND_READ_WAIT_MS, TimeUnit.MILLISECONDS)) {
                second.join(HOLD_RELEASE_SECONDS * 1000)
                assertFalse("the second read did not finish", second.isAlive)
            }
        } finally {
            core.releaseHeld.countDown()
        }
        first.join(HOLD_RELEASE_SECONDS * 1000)
        assertFalse("the first read did not finish", first.isAlive)
        second.join(HOLD_RELEASE_SECONDS * 1000)
        assertFalse("the second read did not finish", second.isAlive)
        firstFailure.get()?.let { throw AssertionError("the first read failed", it) }
        secondFailure.get()?.let { throw AssertionError("the second read failed", it) }
        assertTrue("the older Loading snapshot overwrote the newer Ready one", snapshotReady())
    }

    @Test
    fun aLateEmojiReadDoesNotOverwriteANewerOne() = runTest {
        val core = FakeBackend().apply { heldRead = HeldRead.Emoji }
        val store = CustomEmojiStore("c1", core, this, io = StandardTestDispatcher(testScheduler))
        aLateReadDoesNotOverwriteANewerOne(
            core,
            { store.model.value.emojis is Load.Ready },
            { store.read() },
            { store.refresh(emptySet(), requested = true) },
        )
    }

    @Test
    fun aLateSoundboardReadDoesNotOverwriteANewerOne() = runTest {
        val core = FakeBackend().apply { heldRead = HeldRead.Sound }
        val store = SoundboardAdminStore("c1", core, this, FakePreviewer(), { 2_000L }, io = StandardTestDispatcher(testScheduler))
        aLateReadDoesNotOverwriteANewerOne(
            core,
            { store.model.value.sounds is Load.Ready },
            { store.read() },
            { store.refresh(emptySet(), requested = true) },
        )
    }

    private companion object {
        const val HOLD_RELEASE_SECONDS = 10L
        const val SECOND_READ_WAIT_MS = 500L
    }
}
