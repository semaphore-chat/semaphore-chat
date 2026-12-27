// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunityRights
import app.semaphorechat.android.screens.CommunitySection
import app.semaphorechat.android.screens.EmojiItem
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SoundItem
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.WallClock

/** CoreStore keeps Custom emoji's and Soundboard's stores only while their pages are on the stack; leaving stops a preview. */
class CoreStoreAssetPagesJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private object Assets : CommunityAssetsBackend {
        override fun rights(communityId: String) = CommunityRights(manageEmoji = true, createSound = true, deleteSound = true)
        override fun emojis(communityId: String): Load<List<EmojiItem>> = Load.Ready(listOf(EmojiItem("e1", "blob", "f1")))
        override fun emojiUpload(communityId: String): String? = null
        override suspend fun addEmoji(communityId: String, name: String, file: CheckedFile) = Unit
        override suspend fun deleteEmoji(communityId: String, emojiId: String) = Unit
        override fun sounds(communityId: String): Load<List<SoundItem>> = Load.Ready(listOf(SoundItem("s1", "Air horn", null, "f2")))
        override fun soundUpload(communityId: String): String? = null
        override suspend fun addSound(communityId: String, name: String, emoji: String?, file: CheckedFile) = Unit
        override suspend fun deleteSound(communityId: String, soundId: String) = Unit
        override suspend fun file(fileId: String) = byteArrayOf(1)
    }

    /** Plays until stopped. */
    private class Player : SoundPreviewer {
        @Volatile var stops = 0
        @Volatile var plays = 0
        override fun play(bytes: ByteArray, stillWanted: () -> Boolean, onStart: () -> Unit, onEnd: (error: String?) -> Unit) {
            plays++
        }
        override fun stop() {
            stops++
        }
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 15_000_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    @Test
    fun aPoppedPageTakesItsStoreAndItsPreviewWithIt() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val player = Player()
        val store = CoreStore(SemaphoreCore(Clock, Quiet), scope, EventPipe().events, assets = AssetPlatform(backend = { Assets }, previewer = { player }))
        try {
            val base = listOf(Route.Community("c1"), Route.CommunitySettings("c1"))
            val emojiPage = Route.CommunitySettings("c1", CommunitySection.CustomEmoji)
            val soundPage = Route.CommunitySettings("c1", CommunitySection.Soundboard)
            var stack = base + emojiPage
            val emoji = store.customEmoji("c1")
            emoji.askDelete(EmojiItem("e1", "blob", "f1"))
            store.keepAssetPages { stack }
            assertSame(emoji, store.customEmoji("c1"))
            stack = base + soundPage
            val sounds = store.soundboardAdmin("c1")
            sounds.preview("s1")
            until("the preview") { player.plays == 1 }
            assertEquals("s1", sounds.model.value.playing)
            // The emoji page left the stack: its store goes, and its question with it.
            store.keepAssetPages { stack }
            assertSame(sounds, store.soundboardAdmin("c1"))
            stack = base + emojiPage
            val again = store.customEmoji("c1")
            assertNotSame(emoji, again)
            assertNull(again.model.value.confirmDelete)
            // The soundboard left: its preview stops.
            val stopsBefore = player.stops
            store.keepAssetPages { stack }
            assertTrue(player.stops > stopsBefore)
            assertNull(sounds.model.value.playing)
            assertNotSame(sounds, store.soundboardAdmin("c1"))
        } finally {
            scope.cancel()
        }
    }
}
