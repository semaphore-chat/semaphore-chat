// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import androidx.compose.ui.graphics.Color
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import androidx.compose.ui.text.font.FontStyle
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

// Robolectric: the story palette reads its JSON through Android's org.json.
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class MessageTextTest {
    @Test
    fun codeBlocksStandAloneAndTheirEdgeLineBreaksGo() {
        val blocks = blocksOf(
            listOf(
                ChatPiece("before\n"),
                ChatPiece("\ncode()\n", PieceKind.CodeBlock),
                ChatPiece("\nafter "),
                ChatPiece("@a", PieceKind.Mention(MentionTarget.None)),
            ),
        )
        assertEquals(
            listOf(
                TextBlock.Inline(listOf(ChatPiece("before"))),
                TextBlock.Code("code()"),
                TextBlock.Inline(listOf(ChatPiece("after "), ChatPiece("@a", PieceKind.Mention(MentionTarget.None)))),
            ),
            blocks,
        )
    }

    @Test
    fun onlyCodeOrNothingGivesNoEmptyParagraph() {
        assertEquals(listOf(TextBlock.Code("x")), blocksOf(listOf(ChatPiece("\n"), ChatPiece("x", PieceKind.CodeBlock), ChatPiece("\n"))))
        assertEquals(emptyList<TextBlock>(), blocksOf(emptyList()))
    }

    @Test
    fun anEmojiDrawsItsNameBetweenColons() {
        assertEquals(":party:", drawnText(ChatPiece("x", PieceKind.Emoji("party"))))
        assertEquals("plain", drawnText(ChatPiece("plain")))
    }

    private fun text(pieces: List<ChatPiece>, pictures: Set<String>) =
        inlineText(pieces, STORY_THEMES.first().palette, Color.White, Color.Gray, {}, {}, pictures)

    private val inlineTag = "androidx.compose.foundation.text.inlineContent"

    @Test
    fun aLoadedEmojiIsAnInlinePictureWhoseTextIsItsName() {
        val pieces = listOf(ChatPiece("hi "), ChatPiece("x", PieceKind.Emoji("party", "f1")), ChatPiece(" there"))
        val drawn = text(pieces, setOf("f1"))
        // Copying or reading the message aloud gives the name, as the web's alt text does.
        assertEquals("hi :party: there", drawn.text)
        val inline = drawn.getStringAnnotations(inlineTag, 0, drawn.length)
        assertEquals(listOf(emojiContentId("f1")), inline.map { it.item })
        assertEquals(3, inline.single().start)
        assertEquals(10, inline.single().end)
    }

    @Test
    fun anEmojiStillLoadingFailedOrWithoutAPictureIsItsNameAsText() {
        val pieces = listOf(ChatPiece("x", PieceKind.Emoji("party", "f1")), ChatPiece("x", PieceKind.Emoji("dm_one")))
        val drawn = text(pieces, emptySet())
        assertEquals(":party::dm_one:", drawn.text)
        assertTrue(drawn.getStringAnnotations(inlineTag, 0, drawn.length).isEmpty())
        // A picture loaded for one file never stands in for another.
        assertTrue(text(pieces, setOf("other")).getStringAnnotations(inlineTag, 0, drawn.length).isEmpty())
    }

    @Test
    fun aHiddenChannelMentionIsQuietItalicAndNotPressable() {
        val pieces = listOf(
            ChatPiece("#private-channel", PieceKind.Mention(MentionTarget.Hidden)),
            ChatPiece(" "),
            ChatPiece("#dev", PieceKind.Mention(MentionTarget.Channel("ch-dev", "c-1"))),
        )
        val palette = STORY_THEMES.first().palette
        val drawn = text(pieces, emptySet())
        val hidden = drawn.spanStyles.first { it.start == 0 }.item
        assertEquals(palette.textSecondary, hidden.color)
        assertEquals(FontStyle.Italic, hidden.fontStyle)
        assertTrue("no chip", hidden.background == Color.Unspecified)
        // Only the visible mention carries a tap.
        val links = drawn.getLinkAnnotations(0, drawn.length)
        assertEquals(1, links.size)
        assertEquals("#private-channel ".length, links.single().start)
    }
}
