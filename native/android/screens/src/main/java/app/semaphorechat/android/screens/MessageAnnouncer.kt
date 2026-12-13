// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

/** Messages arriving within this window of the first one share an announcement (the web's `ANNOUNCEMENT_BATCH_WINDOW_MS`). */
const val ANNOUNCEMENT_WINDOW_MS = 2_000L

/** A preview stops here, with an ellipsis, as the web's `PREVIEW_MAX_LENGTH`. */
const val ANNOUNCEMENT_PREVIEW_CHARS = 80

/** Between clearing the live region and setting its words, so the same words twice are said twice. */
const val ANNOUNCEMENT_SETTLE_MS = 16L

/** What [MessageAnnouncer.flush] said. [seq] makes the same words twice two announcements. */
data class Said(val seq: Long, val text: String)

/**
 * Screen-reader announcements of new messages: the web's `useMessageListAnnouncer` and the
 * desktop's `messages::announce`.
 *
 * Only messages that arrive while the reader is away from the live edge are announced, and never
 * the reader's own or one still on its way. Rows added above what the list ended at (older
 * history), an edit and a removal are not arrivals. The first qualifying message starts a
 * two-second window; everything that arrives in it is one announcement: one message reads
 * "Author: preview", several read "N new messages". A reset (the first page, a channel switch)
 * drops a pending batch: the page that loads then is not news, and a timer from before the reset
 * says nothing (the epoch).
 *
 * This is the decision only, with no Android types: [observe] says whether a window has just
 * started (the screen arms its timer then), and [flush] is what a fired timer asks.
 */
class MessageAnnouncer {
    private data class Queued(val author: String, val preview: String)

    private val pending = ArrayList<Queued>()
    /** Bumped by a reset, so a timer armed before it says nothing. */
    private var epoch = 0L
    /** A flush is due: this batch already has its window. */
    private var armed = false
    /** Each flush that says something gets a fresh number. */
    private var seq = 0L
    /** Whether the list has been seen at all: its first sight is the baseline, never news. */
    private var started = false
    /** The row the list last ended at, whose key the next arrivals follow. */
    private var newest: Long? = null

    /**
     * Takes the list as it now is, decided before the screen draws it: [away] whether the reader is
     * scrolled away from the live edge (not following the tail and not detached from it: the
     * desktop's rule) and [loading] whether the list is still loading. `true` when a batch's window
     * has just started.
     */
    fun observe(messages: List<ChatMessage>, away: Boolean, loading: Boolean): Boolean {
        val latest = messages.lastOrNull()?.key
        if (!started) {
            // The first page this announcer sees (a fresh screen, or the first rows after a
            // reset) is the baseline: nothing in it arrived while the reader was away.
            started = true
            newest = latest
            return false
        }
        val previous = newest
        newest = latest
        if (loading || !away) return false
        val from = if (previous == null) {
            0
        } else {
            val index = messages.indexOfLast { it.key == previous }
            // The row the list ended at is gone (a removal, or a window replaced without a reset):
            // that is an absence, not an arrival.
            if (index < 0) return false
            index + 1
        }
        for (index in from until messages.size) {
            val message = messages[index]
            if (message.mine || message.state != MessageState.Sent) continue
            pending += Queued(message.author, previewOf(message))
        }
        val startedWindow = !armed && pending.isNotEmpty()
        armed = armed || startedWindow
        return startedWindow
    }

    /** The number a timer must carry to be allowed to flush: a reset moves it on. */
    fun epoch(): Long = epoch

    /** A first page, a channel switch, a conversation opened again: the last context's batch goes. */
    fun reset() {
        pending.clear()
        armed = false
        epoch++
        started = false
        newest = null
    }

    /**
     * What a fired timer says, if this is the batch it was armed for. One message reads
     * "Author: preview", several "N new messages".
     */
    fun flush(epoch: Long): Said? {
        if (epoch != this.epoch) return null
        armed = false
        if (pending.isEmpty()) return null
        val batch = pending.toList()
        pending.clear()
        val text = if (batch.size == 1) {
            ChatText.newMessage(batch[0].author, batch[0].preview)
        } else {
            ChatText.newMessages(batch.size)
        }
        seq++
        return Said(seq, text)
    }
}

/** The message as one line: what Copy gives ([ChatMessage.copyText]), whitespace collapsed and cut to [ANNOUNCEMENT_PREVIEW_CHARS]. */
private fun previewOf(message: ChatMessage): String {
    val joined = message.copyText.split(WHITESPACE).filter { it.isNotEmpty() }.joinToString(" ")
    if (joined.isEmpty()) {
        return if (message.attachments.isEmpty()) ChatText.NEW_MESSAGE else ChatText.SENT_ATTACHMENT
    }
    if (joined.codePointCount(0, joined.length) <= ANNOUNCEMENT_PREVIEW_CHARS) return joined
    val cut = joined.substring(0, joined.offsetByCodePoints(0, ANNOUNCEMENT_PREVIEW_CHARS))
    return cut.trimEnd() + "…"
}

private val WHITESPACE = Regex("\\s+")
