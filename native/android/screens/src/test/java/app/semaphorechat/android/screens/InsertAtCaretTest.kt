// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class InsertAtCaretTest {
    @Test
    fun insertsAtTheCaretAndMovesItPastTheInsertion() {
        val out = insertAtCaret(TextFieldValue("hello world", TextRange(5)), "😀")
        assertEquals("hello😀 world", out.text)
        assertEquals(TextRange(5 + "😀".length), out.selection)
    }

    @Test
    fun aSelectionIsReplaced() {
        val out = insertAtCaret(TextFieldValue("hello world", TextRange(6, 11)), ":ship_it:")
        assertEquals("hello :ship_it:", out.text)
        assertEquals(TextRange(15), out.selection)
    }

    @Test
    fun aBackwardsSelectionIsReplacedToo() {
        val out = insertAtCaret(TextFieldValue("abcdef", TextRange(4, 1)), "X")
        assertEquals("aXef", out.text)
        assertEquals(TextRange(2), out.selection)
    }

    @Test
    fun anEmptyFieldTakesTheEmoji() {
        val out = insertAtCaret(TextFieldValue(), "👍")
        assertEquals("👍", out.text)
        assertEquals(TextRange(2), out.selection)
    }

    @Test
    fun theCaretAtTheEndAppends() {
        val out = insertAtCaret(TextFieldValue("hi", TextRange(2)), "👍")
        assertEquals("hi👍", out.text)
    }

    @Test
    fun aCaretPastTheEndIsClamped() {
        val out = insertAtCaret(TextFieldValue("hi", TextRange(40)), "👍")
        assertEquals("hi👍", out.text)
    }

    @Test
    fun twoPicksInARowLandInOrder() {
        var value = TextFieldValue("a b", TextRange(1))
        value = insertAtCaret(value, "😀")
        value = insertAtCaret(value, "🎉")
        assertEquals("a😀🎉 b", value.text)
    }

    @Test
    fun everyKindOfPickLandsWholeWithTheCaretAfterIt() {
        // A ZWJ family, a flag (two regional indicators), a skin-toned emoji, and a community emoji's name.
        for (insert in listOf("👨‍👩‍👧", "🇬🇧", "👍🏽", ":party_parrot:")) {
            val out = insertAtCaret(TextFieldValue("a b", TextRange(1)), insert)
            assertEquals("a$insert b", out.text)
            assertEquals("the caret is after the whole pick", 1 + insert.length, out.selection.start)
            assertEquals(out.selection.start, out.selection.end)
            assertTrue("the text before the caret ends with the whole pick", out.text.substring(0, out.selection.start).endsWith(insert))
        }
    }

    @Test
    fun aSelectionHoldingAnEmojiIsReplacedWhole() {
        val family = "👨‍👩‍👧"
        val text = "hi $family there"
        val start = text.indexOf(family)
        val out = insertAtCaret(TextFieldValue(text, TextRange(start, start + family.length)), "👍🏽")
        assertEquals("hi 👍🏽 there", out.text)
        assertEquals(start + "👍🏽".length, out.selection.start)
        assertTrue(out.text.substring(0, out.selection.start).endsWith("👍🏽"))
    }
}
