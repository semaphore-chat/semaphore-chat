// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import org.junit.Assert.assertEquals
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
}
