// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import java.time.ZoneId
import app.semaphorechat.android.kit.chat.MentionTarget
import app.semaphorechat.android.kit.chat.PieceKind
import app.semaphorechat.android.screens.AttachmentLook
import app.semaphorechat.android.screens.AttachmentModel
import app.semaphorechat.android.screens.JumpLabel
import app.semaphorechat.android.screens.UploadModel
import app.semaphorechat.android.screens.fileSizeText
import app.semaphorechat.android.screens.MessageState
import app.semaphorechat.android.kit.chat.ChatKitText
import app.semaphorechat.android.kit.chat.ReactionText
import app.semaphorechat.android.screens.ReactionModel
import app.semaphorechat.android.screens.ReactionPerson
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.RowStamp
import uniffi.semaphore.AttachmentKind
import uniffi.semaphore.AttachmentView
import uniffi.semaphore.ErrorView
import uniffi.semaphore.ListOp
import uniffi.semaphore.MessagePiece
import uniffi.semaphore.MessageRow
import uniffi.semaphore.ReactionView
import uniffi.semaphore.ReplyToView
import uniffi.semaphore.SegKind
import uniffi.semaphore.SendState
import uniffi.semaphore.TextSeg
import uniffi.semaphore.TextStyle
import uniffi.semaphore.UploadView
import uniffi.semaphore.UserView
import uniffi.semaphore.WebhookView

/** The chat's pure parts, without the native library: core's list changes and the row mapping. */
class ConversationStoreTest {
    private val plain = TextStyle(bold = false, italic = false, strikethrough = false, code = false)

    /** Cuts nothing: one piece per segment, the segment's kind, as the FFI would for ASCII. */
    private object FakeRules : ChatRules {
        override fun removedLine(by: String?, reason: String?) = listOfNotNull(by, reason).joinToString("|").ifEmpty { null }
        override fun pieces(display: String, segs: List<TextSeg>): List<MessagePiece> {
            var from = 0
            return segs.map { seg ->
                val end = seg.end.toInt()
                MessagePiece(display.substring(from, end), seg.kind, seg.style).also { from = end }
            }
        }
        /** Core's rule for the segments the tests use: an emoji's name between colons. */
        override fun plainText(display: String, segs: List<TextSeg>) =
            pieces(display, segs).joinToString("") { (it.kind as? SegKind.Emoji)?.let { e -> ":${e.name}:" } ?: it.text }
        override fun typing(names: List<String>) = names.joinToString()
        override fun jump(newCount: Int) = JumpLabel("$newCount", "$newCount", newCount > 0)
        override fun imageBox(width: UInt?, height: UInt?) = (width?.toFloat() ?: 240f) to (height?.toFloat() ?: 160f)
        override fun continuations(rows: List<RowStamp>) = List(rows.size) { false }
    }

    private fun user(id: String, name: String? = null) = UserView(id, id, name, null)

    private fun row(
        seq: Long,
        author: String = "u-a",
        display: String = "m$seq",
        segs: List<TextSeg> = listOf(TextSeg(display.length.toUInt(), SegKind.Text, plain)),
        mine: Boolean = false,
        sendState: SendState = SendState.Sent,
        revision: ULong = 0u,
        reactions: List<ReactionView> = emptyList(),
        pinned: Boolean = false,
        authorName: String = author,
        mentionsMe: Boolean = false,
    ) = MessageRow(
        seq = seq, id = "id$seq", clientNonce = null, author = user(author), sentAtMs = seq * 1000,
        edited = false, mine = mine, editPending = false, removed = false, removedBy = null, removedReason = null,
        display = display, segs = segs, attachments = emptyList(), reactions = reactions, replyCount = 0u,
        lastReplyAtMs = null, replyTo = null, linkPreviews = emptyList(), gif = null, pinned = pinned,
        pinnedBy = null, pinnedAtMs = null, webhook = null, sendState = sendState, pendingAttachments = 0u,
        uploads = emptyList(), revision = revision, authorName = authorName, mentionsMe = mentionsMe,
    )

    private fun seqs(rows: List<MessageRow>) = rows.map { it.seq }

    @Test
    fun aRowCarriesWhatItsMarksAreDrawnFrom() {
        fun quote(deleted: Boolean) = ReplyToView("orig", user("u-b"), "Bo", "", "words", deleted)
        val plainRow = chatMessage(row(1), null, FakeRules)
        assertFalse(plainRow.webhook)
        assertNull(plainRow.removedBy)
        assertNull(plainRow.lastReplyAtMs)
        val message = chatMessage(
            row(2).copy(webhook = WebhookView("w1", "CI", null), lastReplyAtMs = 5_000, replyTo = quote(false)),
            null,
            FakeRules,
        )
        assertTrue(message.webhook)
        assertEquals(5_000L, message.lastReplyAtMs)
        assertEquals("orig", message.replyTo!!.messageId)
        assertNull("a deleted original has nowhere to go", chatMessage(row(3).copy(replyTo = quote(true)), null, FakeRules).replyTo!!.messageId)
        val removed = row(4).copy(removed = true, removedBy = user("u-mod", "Mo"), removedReason = "spam")
        assertEquals("Mo|spam", chatMessage(removed, null, FakeRules).removedBy)
        assertNull("only a removed row says who", chatMessage(removed.copy(removed = false), null, FakeRules).removedBy)
    }

    @Test
    fun aCustomEmojiGetsItsPicturesFileFromTheCommunitysList() {
        val segs = listOf(
            TextSeg(3u, SegKind.Text, plain),
            TextSeg(4u, SegKind.Emoji("e1", "party"), plain),
            TextSeg(5u, SegKind.Emoji("gone", "old"), plain),
        )
        val known = mapOf("e1" to CustomEmojiRef("party", "file-1"))
        val message = chatMessage(row(1, display = "hi xy", segs = segs), null, FakeRules, customEmoji = { known[it] })
        assertEquals(
            listOf(PieceKind.Text, PieceKind.Emoji("party", "file-1"), PieceKind.Emoji("old", null)),
            message.pieces.map { it.kind },
        )
        // A DM (no community list): every custom emoji is its name.
        val dm = chatMessage(row(1, display = "hi xy", segs = segs), null, FakeRules)
        assertEquals(listOf(PieceKind.Emoji("party"), PieceKind.Emoji("old")), dm.pieces.map { it.kind }.filterIsInstance<PieceKind.Emoji>())
    }

    @Test
    fun aChannelMentionTheReaderCanSeeOpensItsChannelAndOneTheyCantIsQuiet() {
        val display = "see #dev and #private-channel"
        val segs = listOf(
            TextSeg(4u, SegKind.Text, plain),
            TextSeg(8u, SegKind.ChannelMention("ch-dev", "c-1"), plain),
            TextSeg(13u, SegKind.Text, plain),
            TextSeg(display.length.toUInt(), SegKind.ChannelMention("ch-secret", null), plain),
        )
        val kinds = chatMessage(row(1, display = display, segs = segs), null, FakeRules).pieces.map { it.kind }
        assertEquals(PieceKind.Mention(MentionTarget.Channel("ch-dev", "c-1")), kinds[1])
        assertEquals(PieceKind.Mention(MentionTarget.Hidden), kinds[3])
        assertEquals("#private-channel", chatMessage(row(1, display = display, segs = segs), null, FakeRules).pieces[3].text)
    }

    @Test
    fun copyGivesACustomEmojiItsNameNotItsBlankPlaceholder() {
        val display = "hi \u2003 there"
        val segs = listOf(
            TextSeg(3u, SegKind.Text, plain),
            TextSeg(4u, SegKind.Emoji("e1", "party"), plain),
            TextSeg(display.length.toUInt(), SegKind.Text, plain),
        )
        val message = chatMessage(row(1, display = display, segs = segs), null, FakeRules)
        assertEquals("hi :party: there", message.copyText)
    }

    @Test
    fun opsApplyInOrderAndClampToTheList() {
        val rows = mutableListOf<MessageRow>()
        applyOps(rows, listOf(ListOp.Reset(listOf(row(3), row(4)))))
        assertEquals(listOf(3L, 4L), seqs(rows))
        // Older rows at the top, newer at the end, a replace, a remove; an index past the end clamps.
        applyOps(
            rows,
            listOf(
                ListOp.Insert(0u, listOf(row(1), row(2))),
                ListOp.Insert(99u, listOf(row(5))),
                ListOp.Replace(1u, listOf(row(2, display = "edited"))),
                ListOp.Remove(0u, 1u),
            ),
        )
        assertEquals(listOf(2L, 3L, 4L, 5L), seqs(rows))
        assertEquals("edited", rows[0].display)
        applyOps(rows, listOf(ListOp.Remove(3u, 50u), ListOp.Remove(99u, 1u), ListOp.Replace(99u, listOf(row(9)))))
        assertEquals(listOf(2L, 3L, 4L), seqs(rows))
        applyOps(rows, listOf(ListOp.Reset(emptyList())))
        assertTrue(rows.isEmpty())
    }

    @Test
    fun onlyOthersRowsAtTheEndOfALoadedListCountAsNew() {
        val rows = mutableListOf<MessageRow>()
        assertEquals("the first page is not news", 0, applyOps(rows, listOf(ListOp.Insert(0u, listOf(row(1), row(2))))))
        assertEquals("older rows are not news", 0, applyOps(rows, listOf(ListOp.Insert(0u, listOf(row(0))))))
        assertEquals(2, applyOps(rows, listOf(ListOp.Insert(3u, listOf(row(3), row(4), row(5, mine = true))))))
        assertEquals(0, applyOps(rows, listOf(ListOp.Reset(listOf(row(9))))))
    }

    @Test
    fun `a quoted webhook post reads the name core gave it`() {
        val quote = ReplyToView("m1", UserView("", "", null, null), "Build bot", "(APP)", "Build 42 failed", false)

        val message = chatMessage(row(8, display = "looking", segs = emptyList()).copy(replyTo = quote), meId = "u-me", rules = FakeRules)

        assertEquals("Build bot", message.replyTo?.author)
        assertEquals("(APP)", message.replyTo?.mark)
    }

    @Test
    fun aRowBecomesTheScreensMessage() {
        val display = "hi @me and @here, see https://x.example #dev"
        fun end(text: String) = (display.indexOf(text) + text.length).toUInt()
        val segs = listOf(
            TextSeg(display.indexOf("@me").toUInt(), SegKind.Text, plain),
            TextSeg(end("@me"), SegKind.UserMention("u-me"), plain),
            TextSeg(display.indexOf("@here").toUInt(), SegKind.Text, plain),
            TextSeg(end("@here"), SegKind.SpecialMention("here"), plain),
            TextSeg(display.indexOf("https").toUInt(), SegKind.Text, plain.copy(bold = true)),
            TextSeg(end("https://x.example"), SegKind.Link("https://x.example/"), plain),
            TextSeg(display.indexOf("#dev").toUInt(), SegKind.Text, plain),
            TextSeg(display.length.toUInt(), SegKind.ChannelMention("ch-dev", "c-1"), plain),
        )
        val message = chatMessage(
            row(7, display = display, segs = segs).copy(
                author = UserView("u-p", "priya", "Priya Raman", null),
                authorName = "Priya Raman",
                mentionsMe = true,
                replyTo = ReplyToView("m1", UserView("u-s", "sam", " ", null), "sam", "", "earlier", false),
                replyCount = 2u,
                attachments = listOf(
                    AttachmentView("f", "plan.pdf", "application/pdf", 2_202_010u, AttachmentKind.DOCUMENT, false, null, null),
                    AttachmentView("i", "cat.png", "image/png", 10u, AttachmentKind.IMAGE, true, 100u, 50u),
                    AttachmentView("v", "clip.mp4", "video/mp4", 10u, AttachmentKind.VIDEO, false, null, null),
                    AttachmentView("a", "tune.ogg", "audio/ogg", 10u, AttachmentKind.AUDIO, false, null, null),
                ),
                uploads = listOf(UploadView(3u, "big.zip", 100u, 40u, ErrorView("FILE_TOO_LARGE", "too big", false, null))),
            ),
            meId = "u-me",
            rules = FakeRules,
        )
        assertEquals(7L, message.key)
        assertEquals("Priya Raman", message.author)
        assertEquals("u-p", message.authorId)
        assertTrue(message.mentionsMe)
        assertEquals("sam", message.replyTo?.author)
        assertEquals(2, message.replyCount)
        assertEquals(
            listOf(
                AttachmentModel("f", "plan.pdf", "application/pdf", 2_202_010, AttachmentLook.File, 240f, 160f, false),
                AttachmentModel("i", "cat.png", "image/png", 10, AttachmentLook.Image, 100f, 50f, true),
                AttachmentModel("v", "clip.mp4", "video/mp4", 10, AttachmentLook.Video, 240f, 160f, false),
                AttachmentModel("a", "tune.ogg", "audio/ogg", 10, AttachmentLook.File, 240f, 160f, false),
            ),
            message.attachments,
        )
        val upload = message.uploads.single()
        assertEquals(UploadModel(3u, "big.zip", 100, 40, upload.failed), upload)
        assertTrue(upload.failed!!.isNotBlank())
        assertTrue(message.extras.isEmpty())
        val kinds = message.pieces.map { it.kind }
        assertEquals(PieceKind.Mention(MentionTarget.User("u-me"), mine = true), kinds[1])
        assertEquals(PieceKind.Mention(MentionTarget.None, mine = true), kinds[3])
        assertEquals(PieceKind.Link("https://x.example/"), kinds[5])
        assertEquals(PieceKind.Mention(MentionTarget.Channel("ch-dev", "c-1")), kinds[7])
        assertTrue(message.pieces[4].style.bold)
    }

    @Test
    fun theNameAndWhetherItMentionsTheReaderAreCores() {
        val message = chatMessage(row(1, authorName = "[Deleted User]", mentionsMe = true), "u-me", FakeRules)
        assertEquals("[Deleted User]", message.author)
        assertTrue(message.mentionsMe)
    }

    @Test
    fun eachRowTakesFromCoreWhetherItContinuesTheOneBefore() {
        val asked = mutableListOf<List<RowStamp>>()
        var answer = listOf(false, true)
        val rules = object : ChatRules by FakeRules {
            override fun continuations(rows: List<RowStamp>) = answer.also { asked += rows }
        }
        val mapper = RowMapper(rules, zone = { ZoneId.of("Asia/Kolkata") })
        val quote = ReplyToView("m1", UserView("u-s", "sam", null, null), "sam", "", "earlier", false)
        val rows = listOf(row(1), row(2).copy(replyTo = quote, replyCount = 2u))
        assertEquals(listOf(false, true), mapper.map(rows, null).map { it.continues })
        assertEquals(RowStamp("u-a", null, 2_000, 19_800, true, 2u), asked.single()[1])
        // The same rows, a new answer (a neighbour changed): the cached row takes it.
        answer = listOf(false, false)
        assertEquals(listOf(false, false), mapper.map(rows, null).map { it.continues })
    }

    @Test
    fun sendStatesAndWebhooksMap() {
        assertEquals(MessageState.Pending, chatMessage(row(1, sendState = SendState.Pending), null, FakeRules).state)
        val failed = chatMessage(row(1, sendState = SendState.Failed(ErrorView("RATE_LIMITED", "Slow down.", true, null))), null, FakeRules)
        assertEquals(MessageState.Failed("Slow down."), failed.state)
        val opaque = chatMessage(row(1, sendState = SendState.Failed(ErrorView("UNKNOWN", "Failed to send", true, null))), null, FakeRules)
        assertEquals("a reason with nothing to say reads \"Not sent\"", MessageState.Failed(ChatKitText.NOT_SENT), opaque.state)
        val hook = chatMessage(row(1, authorName = "Deploy bot").copy(webhook = WebhookView("w1", "Deploy bot", null)), null, FakeRules)
        assertEquals("Deploy bot", hook.author)
        assertEquals("w1", hook.authorId)
    }

    @Test
    fun someoneUnderAReactionCarriesTheirNameAndAvatar() {
        assertEquals(ReactionPerson("u-sam", "Sam", "f-sam"), reactionPerson(UserView("u-sam", "sam", "Sam", "f-sam")))
        assertEquals(ReactionPerson("u-noor", "noor", null), reactionPerson(UserView("u-noor", "noor", " ", null)))
    }

    @Test
    fun theAuthorsAvatarComesWithTheRowButAWebhookHasNone() {
        assertNull(chatMessage(row(1), null, FakeRules).authorAvatarFileId)
        val pictured = row(1).copy(author = UserView("u-a", "u-a", null, "f-a"))
        assertEquals("f-a", chatMessage(pictured, null, FakeRules).authorAvatarFileId)
        // A webhook's avatar is a URL on another site, never the author's file.
        val hook = pictured.copy(webhook = WebhookView("w1", "Deploy bot", "https://hooks.example/a.png"))
        assertNull(chatMessage(hook, null, FakeRules).authorAvatarFileId)
    }

    /** Counts the rows it maps, so a test can tell a cache hit from a miss. */
    private class CountingRules : ChatRules by FakeRules {
        var mapped = 0
        override fun pieces(display: String, segs: List<TextSeg>): List<MessagePiece> {
            mapped++
            return FakeRules.pieces(display, segs)
        }
    }

    @Test
    fun aWindowCoreLoadedAgainWithTheSameSeqsShowsItsOwnMessages() {
        val rules = CountingRules()
        val mapper = RowMapper(rules)
        val first = (1L..3L).map { row(it, display = "old $it", revision = it.toULong()) }
        mapper.reset(first)
        assertEquals(listOf("old 1", "old 2", "old 3"), mapper.map(first, null).map { it.pieces.single().text })
        // The same window sent again (a reopen): every row from the cache.
        mapper.reset(first)
        mapper.map(first, null)
        assertEquals(3, rules.mapped)

        // Core forgot the window and loaded it again: the same (seq, revision) pairs, other messages.
        val renumbered = (1L..3L).map { row(it, display = "new $it", revision = it.toULong()).copy(id = "other$it") }
        mapper.reset(renumbered)
        val shown = mapper.map(renumbered, null)
        assertEquals(listOf("new 1", "new 2", "new 3"), shown.map { it.pieces.single().text })
        assertEquals(listOf("other1", "other2", "other3"), shown.map { it.id })

        // Even with the same id and revision, a row that changed is mapped again.
        val edited = renumbered.mapIndexed { i, r -> if (i == 1) r.copy(display = "new 2!", segs = listOf(TextSeg(6u, SegKind.Text, plain))) else r }
        assertEquals("new 2!", mapper.map(edited, null)[1].pieces.single().text)
        // Rows gone from the list leave the cache.
        mapper.map(edited.take(1), null)
        assertEquals(1, mapper.size)
    }

    @Test
    fun sizesReadAsTheWebAndDesktopWriteThem() {
        assertEquals("0 Bytes", fileSizeText(0))
        assertEquals("1023 Bytes", fileSizeText(1023))
        assertEquals("1 KB", fileSizeText(1024))
        assertEquals("1.5 KB", fileSizeText(1536))
        assertEquals("2.1 MB", fileSizeText(2_202_010))
        assertEquals("2.13 MB", fileSizeText(2_233_466))
        assertEquals("10 MB", fileSizeText(10L * 1024 * 1024))
        assertEquals("1 GB", fileSizeText(1L shl 30))
    }

    private fun reactionView(emoji: String, count: UInt, me: Boolean = false, custom: String? = null) =
        ReactionView(emoji = emoji, count = count, me = me, userIds = List(count.toInt()) { "u$it" }, customEmojiId = custom)

    @Test
    fun aRowMapsItsReactionsOwnershipPinAndCopyText() {
        val mapped = chatMessage(
            row(
                1,
                display = "hello there",
                mine = true,
                pinned = true,
                reactions = listOf(
                    reactionView("\uD83D\uDC4D", 3u, me = true),
                    // A reaction with no people is not drawn (the server may leave the entry behind).
                    reactionView("\uD83D\uDE02", 0u),
                    reactionView("custom:e1", 2u, custom = "e1"),
                ),
            ),
            "me",
            FakeRules,
        )
        assertTrue(mapped.mine)
        assertTrue(mapped.pinned)
        assertEquals("hello there", mapped.copyText)
        assertEquals(
            listOf(
                ReactionModel("\uD83D\uDC4D", "\uD83D\uDC4D", "\uD83D\uDC4D", 3, mine = true),
                ReactionModel("custom:e1", ReactionText.CUSTOM_EMOJI, ReactionText.CUSTOM_LABEL, 2, mine = false),
            ),
            mapped.reactions,
        )
    }

    @Test
    fun aReactionChangeMapsAgainAndAnUnchangedRowIsReused() {
        val mapper = RowMapper(FakeRules)
        val plain = row(1, mine = false)
        val first = mapper.map(listOf(plain), "me").single()
        assertTrue("nothing reacted yet", first.reactions.isEmpty())
        // Core replaces the row (a new revision) when a reaction lands.
        val reacted = row(1, revision = 1u, reactions = listOf(reactionView("\u2764\uFE0F", 1u, me = true)))
        val second = mapper.map(listOf(reacted), "me").single()
        assertEquals(1, second.reactions.single().count)
        assertTrue(second.reactions.single().mine)
        assertTrue("the same row is not mapped again", mapper.map(listOf(reacted), "me").single() === second)
    }
}
