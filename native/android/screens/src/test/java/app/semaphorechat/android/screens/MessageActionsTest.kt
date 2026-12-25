// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.chat.EmojiCell
import app.semaphorechat.android.kit.chat.ChatPiece
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Who may do what to a message: the rules behind the actions sheet. */
class MessageActionsTest {
    private fun message(
        mine: Boolean = false,
        pinned: Boolean = false,
        state: MessageState = MessageState.Sent,
        id: String? = "m1",
        removed: Boolean = false,
        reactions: List<ReactionModel> = emptyList(),
        copy: String = "words",
    ) = ChatMessage(
        key = 1, id = id, authorId = "u", author = "Ann", sentAtMs = 0, pieces = listOf(ChatPiece(copy)),
        state = state, removed = removed, mine = mine, pinned = pinned, copyText = copy, reactions = reactions,
    )

    private val channel = MessageRights()
    private val dm = MessageRights(inDm = true)
    private val moderator = MessageRights(pin = true, unpin = true, removeAny = true)

    @Test
    fun deleteIsForYourOwnMessagesOrAModeratorInAChannel() {
        assertTrue(messageActions(message(mine = true), channel)!!.canDelete)
        assertFalse("someone else's, no rights", messageActions(message(), channel)!!.canDelete)
        assertTrue("someone else's, with rights", messageActions(message(), moderator)!!.canDelete)
        // Rights to remove others' messages mean nothing in a DM: only the author deletes there.
        assertFalse(messageActions(message(), dm.copy(removeAny = true))!!.canDelete)
        assertTrue(messageActions(message(mine = true), dm)!!.canDelete)
    }

    @Test
    fun replyInThreadGoesByItsOwnRightNotByPosting() {
        val readOnly = messageActions(message(), channel, canPost = false, canReplyInThread = true)!!
        assertTrue(readOnly.canReplyInThread)
        assertFalse(readOnly.canReply)
        assertFalse(messageActions(message(), channel, canPost = true, canReplyInThread = false)!!.canReplyInThread)
        assertFalse("never inside a thread", messageActions(message(), channel, inThread = true, canReplyInThread = true)!!.canReplyInThread)
    }

    @Test
    fun pinAndUnpinAreChannelOnlyAndEachBehindItsOwnRight() {
        assertEquals(PinAction.Pin, messageActions(message(), moderator)!!.pin)
        assertEquals(PinAction.Unpin, messageActions(message(pinned = true), moderator)!!.pin)
        assertNull("no right to pin", messageActions(message(), channel)!!.pin)
        // Pin only: a pinned message can't be unpinned, and an unpinned one can be pinned.
        val pinOnly = MessageRights(pin = true)
        assertEquals(PinAction.Pin, messageActions(message(), pinOnly)!!.pin)
        assertNull(messageActions(message(pinned = true), pinOnly)!!.pin)
        val unpinOnly = MessageRights(unpin = true)
        assertNull(messageActions(message(), unpinOnly)!!.pin)
        assertEquals(PinAction.Unpin, messageActions(message(pinned = true), unpinOnly)!!.pin)
        // Never in a DM, whatever the rights say.
        assertNull(messageActions(message(), dm.copy(pin = true, unpin = true))!!.pin)
        assertNull(messageActions(message(pinned = true), dm.copy(pin = true, unpin = true))!!.pin)
    }

    @Test
    fun replyIsForAnySentMessageAndEditForYourOwnWhileYouMayPost() {
        val theirs = messageActions(message(), channel)!!
        assertTrue(theirs.canReply)
        assertFalse("only the author edits", theirs.canEdit)
        val mine = messageActions(message(mine = true), channel)!!
        assertTrue(mine.canReply && mine.canEdit)
        assertTrue("in a DM too", messageActions(message(mine = true), dm)!!.canEdit)
        // Nothing to reply with or edit in while the reader can't post (read-only, timed out).
        val blocked = messageActions(message(mine = true), channel, canPost = false)!!
        assertFalse(blocked.canReply)
        assertFalse(blocked.canEdit)
        assertTrue("copy stays", blocked.canCopy)
        // Not on a send still on its way or failed (no id the server knows), nor a removed one.
        val pending = messageActions(message(mine = true, id = null, state = MessageState.Pending), channel)
        assertTrue(pending == null || (!pending.canReply && !pending.canEdit))
        val failed = messageActions(message(mine = true, state = MessageState.Failed("x")), channel)
        assertTrue(failed == null || (!failed.canReply && !failed.canEdit))
        assertNull(messageActions(message(mine = true, removed = true), channel))
    }

    @Test
    fun reactingFollowsTheChannelsPermission() {
        assertTrue(messageActions(message(), channel)!!.canReact)
        // A read-only channel or a timeout: copy stays, reacting goes.
        val readOnly = messageActions(message(), MessageRights(canReact = false))!!
        assertFalse(readOnly.canReact)
        assertTrue(readOnly.canCopy)
        assertTrue(messageActions(message(), dm)!!.canReact)
    }

    @Test
    fun seeReactionsNeedsAReactionWithPeople() {
        assertFalse(messageActions(message(), channel)!!.seeReactions)
        val reaction = ReactionModel("k", "e", "e", 2, mine = false)
        assertTrue(messageActions(message(reactions = listOf(reaction)), channel)!!.seeReactions)
        assertFalse(messageActions(message(reactions = listOf(reaction.copy(count = 0))), channel)!!.seeReactions)
    }

    @Test
    fun aMessageNotSentYetOffersOnlyWhatDoesNotNeedTheServer() {
        val pending = messageActions(message(mine = true, state = MessageState.Pending, id = null), moderator)
        // Copy of words still on their way is not offered either; nothing at all, so no sheet.
        assertNull(pending)
        val failed = messageActions(message(mine = true, state = MessageState.Failed("Not sent"), id = null), moderator)!!
        assertTrue("a failed send's words may be copied", failed.canCopy)
        assertFalse("a failed send has no link", failed.canCopyLink)
        assertFalse(failed.canDelete)
        assertFalse(failed.canReact)
        assertNull(failed.pin)
    }

    @Test
    fun aSentMessageHasALinkToCopy() {
        assertTrue(messageActions(message(), channel)!!.canCopyLink)
        assertTrue("read-only too", messageActions(message(), MessageRights(canReact = false))!!.canCopyLink)
    }

    @Test
    fun aRemovedMessageOffersNothing() {
        assertNull(messageActions(message(removed = true, mine = true), moderator))
    }

    @Test
    fun noWordsNoCopy() {
        val none = messageActions(message(copy = ""), channel)!!
        assertFalse(none.canCopy)
        assertNotNull(none)
    }

    @Test
    fun nothingToOfferGivesNoModel() {
        // Someone else's wordless message, no reactions, in a read-only channel (no posting, so no
        // Reply either), no rights: its link is still there to copy, as on Discord.
        val wordless = messageActions(message(copy = ""), MessageRights(canReact = false), canPost = false)!!
        assertEquals(MessageActionsModel(canReact = false, canCopy = false, canCopyLink = true, canDelete = false, pin = null, seeReactions = false), wordless)
        // A wordless send that failed: no words, no link, nothing to offer.
        assertNull(messageActions(message(copy = "", state = MessageState.Failed("Not sent"), id = null), MessageRights(canReact = false), canPost = false))
    }

    @Test
    fun theWordsAreTheWebs() {
        assertEquals("Message from Ann", MessageActionText.title("Ann"))
        assertEquals("React with thumbs up", MessageActionText.react(QUICK_REACTIONS.first().name))
        assertEquals("This message has 1 thread reply. Deleting it will also delete all replies.", MessageActionText.confirmReplies(1))
        assertEquals("This message has 3 thread replies. Deleting it will also delete all replies.", MessageActionText.confirmReplies(3))
        assertEquals("and 15 more", MessageActionText.more(15))
    }

    @Test
    fun theQuickReactionsAreTheWebsPhoneSheet() {
        assertEquals(
            listOf("thumbs up", "heart", "laughing", "surprised", "sad", "party"),
            QUICK_REACTIONS.map { it.name },
        )
        assertEquals(listOf("👍", "❤️", "😂", "😮", "😢", "🎉"), QUICK_REACTIONS.map { it.emoji })
    }

    @Test
    fun recentEmojiLeadTheQuickReactionsAndTheDefaultsFillTheRow() {
        assertEquals("no picks: the defaults", QUICK_REACTIONS, quickReactions(emptyList()))
        val row = quickReactions(
            listOf(
                EmojiCell.Unicode("🔥", "fire"),
                EmojiCell.Custom("e1", "party_parrot", "emoji-1"),
                EmojiCell.Unicode("😂", "face with tears of joy"),
            ),
        )
        // The custom emoji stays in the picker; a recent default isn't repeated; six in all.
        assertEquals(listOf("🔥", "😂", "👍", "❤️", "😮", "😢"), row.map { it.emoji })
        assertEquals("fire", row.first().name)
        val many = quickReactions((0 until 10).map { EmojiCell.Unicode("e$it", "e$it") })
        assertEquals((0 until 6).map { "e$it" }, many.map { it.emoji })
    }

    @Test
    fun theFirstRowFromTheRecentListLeavesCustomEmojiOut() {
        val row = quickReactionsFromTokens(listOf("custom:e1", "🔥", "custom:e2", "👍"))
        assertEquals(listOf("🔥", "👍", "❤️", "😂", "😮", "😢"), row.map { it.emoji })
        assertEquals("🔥", row.first().name)
        assertTrue(row.none { it.emoji.startsWith("custom:") || it.name.startsWith("custom:") })
        assertEquals("only custom picks: the defaults", QUICK_REACTIONS, quickReactionsFromTokens(listOf("custom:e1")))
    }
}
