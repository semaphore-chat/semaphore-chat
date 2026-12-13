// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The announcement rules, as the desktop's `messages::announce` tests port them (#1193). */
class MessageAnnouncerTest {
    private fun row(
        key: Long,
        text: String = "",
        author: String = "Ava",
        mine: Boolean = false,
        state: MessageState = MessageState.Sent,
        attachments: List<AttachmentModel> = emptyList(),
    ) = ChatMessage(
        key = key,
        id = "m$key",
        authorId = "u-${author.lowercase()}",
        author = author,
        sentAtMs = key,
        pieces = emptyList(),
        state = state,
        mine = mine,
        copyText = text,
        attachments = attachments,
    )

    /** A list seen first (the baseline), then each one shown in turn while the reader is away. */
    private fun MessageAnnouncer.show(rows: List<ChatMessage>, away: Boolean = true, loading: Boolean = false) =
        observe(rows, away, loading)

    private fun MessageAnnouncer.flushNow(): String? = flush(epoch())?.text

    private fun started(): MessageAnnouncer = MessageAnnouncer().apply { show(emptyList(), away = false) }

    @Test
    fun theFirstLoadIsNotNews() {
        val announcer = MessageAnnouncer()
        assertFalse(announcer.show(listOf(row(1, "hello"))))
        assertNull(announcer.flushNow())
    }

    @Test
    fun nothingIsAnnouncedWhileFollowingTheBottom() {
        val announcer = started()
        assertFalse(announcer.show(listOf(row(1, "hello")), away = false))
        assertNull(announcer.flushNow())
    }

    @Test
    fun nothingWhileLoading() {
        val announcer = started()
        assertFalse(announcer.show(listOf(row(1, "hello")), loading = true))
        assertNull(announcer.flushNow())
        // The rows that landed while loading are the baseline now: the next look is not an arrival.
        assertFalse(announcer.show(listOf(row(1, "hello"))))
        assertNull(announcer.flushNow())
    }

    @Test
    fun olderHistoryAtTheTopEditsAndRemovalsAreNotNews() {
        val rows = (1L..10L).map { row(it, "message $it") }
        val announcer = MessageAnnouncer().apply { show(rows) }
        // A page of older history, inserted at the top while away from the bottom.
        assertFalse(announcer.show(listOf(row(0, "an old message")) + rows))
        // An edit of the newest row, its key unchanged.
        assertFalse(announcer.show(rows.dropLast(1) + row(10, "edited")))
        // A removal of the newest row is an absence, not an arrival.
        assertFalse(announcer.show(rows.dropLast(1)))
        assertNull(announcer.flushNow())
    }

    @Test
    fun anEditUnderTheNewestRowIsNotNews() {
        val rows = (1L..10L).map { row(it, "message $it") }
        val announcer = MessageAnnouncer().apply { show(rows) }
        // The newest row stays; only the one above it changes text.
        assertFalse(announcer.show(rows.dropLast(1) + row(9, "edited")))
        assertNull(announcer.flushNow())
    }

    @Test
    fun aPageLoadedWhileDetachedIsNotNewsEither() {
        // A detached list is not away from the edge but at it: its newer pages are history too.
        val announcer = MessageAnnouncer().apply { show((1L..10L).map { row(it, "message $it") }) }
        assertFalse(announcer.show((1L..11L).map { row(it, "message $it") }, away = false))
        assertNull(announcer.flushNow())
    }

    @Test
    fun theReadersOwnMessagesAndPendingSendsAreSilent() {
        val announcer = started()
        assertFalse(
            announcer.show(
                listOf(
                    row(1, "mine", mine = true),
                    row(2, "not yet sent", state = MessageState.Pending),
                ),
            ),
        )
        assertNull(announcer.flushNow())
    }

    @Test
    fun oneMessageReadsAuthorAndPreview() {
        val announcer = started()
        assertTrue(announcer.show(listOf(row(1, "hello there"))))
        assertEquals("Ava: hello there", announcer.flushNow())
    }

    @Test
    fun severalMessagesInOneWindowAreCounted() {
        val announcer = started()
        assertTrue(announcer.show(listOf(row(1, "one"))))
        assertFalse(announcer.show(listOf(row(1, "one"), row(2, "two"))))
        assertFalse(announcer.show(listOf(row(1, "one"), row(2, "two"), row(3, "three"))))
        assertEquals("3 new messages", announcer.flushNow())
    }

    @Test
    fun aMessagesTextIsCutToEightyCharacters() {
        val announcer = started()
        announcer.show(listOf(row(1, "x".repeat(100))))
        val text = announcer.flushNow().orEmpty()
        val preview = text.removePrefix("Ava: ")
        assertEquals(ANNOUNCEMENT_PREVIEW_CHARS + 1, preview.codePointCount(0, preview.length))
        assertTrue(preview.endsWith("…"))
        assertEquals("x".repeat(ANNOUNCEMENT_PREVIEW_CHARS), preview.dropLast(1))
    }

    @Test
    fun whitespaceIsCollapsedBeforeTheCut() {
        val announcer = started()
        announcer.show(listOf(row(1, "  two\n\nlines\there  ")))
        assertEquals("Ava: two lines here", announcer.flushNow())
    }

    @Test
    fun aMessageOfOnlyFilesSaysSo() {
        val announcer = started()
        announcer.show(
            listOf(
                row(
                    1,
                    attachments = listOf(AttachmentModel("f1", "notes.pdf", "application/pdf", 10, AttachmentLook.File)),
                ),
            ),
        )
        assertEquals("Ava: Sent an attachment", announcer.flushNow())
    }

    @Test
    fun nothingToReadStillSaysSomething() {
        val announcer = started()
        announcer.show(listOf(row(1)))
        assertEquals("Ava: New message", announcer.flushNow())
    }

    @Test
    fun anArrivalWithNoNameReadsOnlyItsPreview() {
        val announcer = started()
        announcer.show(listOf(row(1, "hi", author = "")))
        assertEquals("hi", announcer.flushNow())
    }

    @Test
    fun aWebhookSpeaksWithItsOwnName() {
        // The row already names a webhook: ConversationStore puts its name in `author`.
        val announcer = started()
        announcer.show(listOf(row(1, "a release", author = "Deploy Bot")))
        assertEquals("Deploy Bot: a release", announcer.flushNow())
    }

    @Test
    fun aChannelSwitchDropsAPendingBatch() {
        val announcer = started()
        assertTrue(announcer.show(listOf(row(1, "hello"))))
        val epoch = announcer.epoch()
        announcer.reset()
        assertNull("the old timer says nothing", announcer.flush(epoch))
        assertNull("and nothing was left queued", announcer.flushNow())
    }

    @Test
    fun afterAResetThePageThatLandsIsTheBaseline() {
        val announcer = started()
        assertTrue(announcer.show(listOf(row(1, "hello"))))
        announcer.reset()
        // The page loaded by the switch is the first sight after the reset: not news.
        assertFalse(announcer.show(listOf(row(1, "hello"), row(2, "another channel"))))
        assertNull(announcer.flushNow())
    }

    @Test
    fun theSameWordsTwiceAreTwoAnnouncements() {
        val announcer = started()
        announcer.show(listOf(row(1, "hello")))
        val first = announcer.flush(announcer.epoch())!!
        announcer.show(listOf(row(1, "hello"), row(2, "hello")))
        val second = announcer.flush(announcer.epoch())!!
        assertEquals(first.text, second.text)
        assertTrue(second.seq > first.seq)
    }
}
