// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.kit.chat.EmojiCell
import app.semaphorechat.android.kit.chat.RECENT_EMOJI_MAX
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The recent emoji kept on the device (#1164): per account, the web's rules, nothing while signed out. */
class RecentEmojiTest {
    private class MemoryStorage : RecentEmojiStorage {
        val lists = HashMap<String, List<String>>()
        var saves = 0
        override fun load(account: String) = lists[account].orEmpty()
        override fun save(account: String, tokens: List<String>) {
            saves++
            lists[account] = tokens
        }
    }

    private val thumbs = EmojiCell.Unicode("👍", "thumbs up")
    private val fire = EmojiCell.Unicode("🔥", "fire")
    private val parrot = EmojiCell.Custom("e1", "party_parrot", "emoji-1")

    @Test
    fun picksAreKeptNewestFirstForTheAccountSignedIn() {
        val storage = MemoryStorage()
        var account: String? = "u-me"
        val recent = RecentEmoji(storage) { account }
        recent.note(thumbs)
        recent.note(parrot)
        recent.note(fire)
        recent.note(thumbs)
        assertEquals(listOf("👍", "🔥", "custom:e1"), recent.tokens.value)
        assertEquals(listOf("👍", "🔥", "custom:e1"), storage.lists["u-me"])

        // Another account on this phone has its own list; coming back finds the first again.
        account = "u-other"
        assertEquals(emptyList<String>(), recent.tokens.value)
        recent.note(fire)
        assertEquals(listOf("🔥"), storage.lists["u-other"])
        account = "u-me"
        assertEquals(listOf("👍", "🔥", "custom:e1"), recent.tokens.value)
    }

    @Test
    fun signedOutNothingIsReadOrKept() {
        val storage = MemoryStorage()
        storage.lists["u-me"] = listOf("👍")
        val recent = RecentEmoji(storage) { null }
        recent.note(thumbs)
        assertEquals(emptyList<String>(), recent.tokens.value)
        assertEquals(0, storage.saves)
    }

    @Test
    fun aDamagedStoredListIsCleanedAndAnUnchangedPickWritesNothing() {
        val storage = MemoryStorage()
        storage.lists["u-me"] = listOf("", "👍", "👍") + (1..30).map { "e$it" }
        val recent = RecentEmoji(storage) { "u-me" }
        val read = recent.tokens.value
        assertEquals(RECENT_EMOJI_MAX, read.size)
        assertEquals("👍", read.first())
        assertTrue(read.distinct() == read)
        recent.note(thumbs)
        assertEquals("the front pick again saves nothing", 0, storage.saves)
    }
}
