// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import app.semaphorechat.android.kit.stories.storyEmojiData
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** "Recently used" (#1164): the web's rules (`useEmojiPicker`), and where the section goes. */
class RecentEmojiRulesTest {
    @Test
    fun aPickMovesToTheFrontWithoutRepeatsAndTheListKeepsSixteen() {
        assertEquals(listOf("👍"), noteRecentEmoji(emptyList(), "👍"))
        assertEquals(listOf("🔥", "👍", "😂"), noteRecentEmoji(listOf("👍", "🔥", "😂"), "🔥"))
        val full = (1..RECENT_EMOJI_MAX).map { "e$it" }
        val next = noteRecentEmoji(full, "new")
        assertEquals(RECENT_EMOJI_MAX, next.size)
        assertEquals("new", next.first())
        assertTrue("the oldest goes", "e$RECENT_EMOJI_MAX" !in next)
        assertEquals("a blank pick changes nothing", full, noteRecentEmoji(full, ""))
    }

    @Test
    fun aStoredListIsCleanedOfBlanksAndRepeatsAndCut() {
        assertEquals(listOf("a", "b"), cleanRecentEmoji(listOf("a", "", "a", "b")))
        assertEquals(RECENT_EMOJI_MAX, cleanRecentEmoji((1..40).map { "e$it" }).size)
    }

    @Test
    fun aCustomPickIsKeptByItsIdLikeAReaction() {
        assertEquals("custom:e1", EmojiCell.Custom("e1", "party_parrot", "emoji-1").reactionKey())
        assertEquals("👍", EmojiCell.Unicode("👍", "thumbs up").reactionKey())
    }

    @Test
    fun recentTokensBecomeCellsAndAnotherCommunitysEmojiIsLeftOut() {
        val hits = listOf(EmojiCell.Custom("e1", "party_parrot", "emoji-1"), EmojiCell.Unicode("👍", "thumbs up"))
        val cells = recentEmojiCells(listOf("custom:gone", "👍", "custom:e1", "🫠"), hits)
        assertEquals(
            listOf(EmojiCell.Unicode("👍", "thumbs up"), EmojiCell.Custom("e1", "party_parrot", "emoji-1"), EmojiCell.Unicode("🫠", "🫠")),
            cells,
        )
    }

    @Test
    fun theSectionLeadsABlankQueryAndASearchHidesIt() {
        val data = storyEmojiData(recent = listOf("🔥", "custom:e1"))
        val blank = emojiSections(data, "")
        assertEquals("recent", blank.first().id)
        assertEquals(EmojiPickerText.RECENT, blank.first().title)
        assertEquals(listOf("🔥", "custom:e1"), blank.first().cells.map { it.reactionKey() })
        assertEquals("custom", blank[1].id)
        assertTrue(emojiSections(data, "face").none { it.id == "recent" })
        assertTrue("no picks, no section", emojiSections(storyEmojiData(), "").none { it.id == "recent" })
    }
}
