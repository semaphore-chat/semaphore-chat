// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZoneOffset
import java.time.format.DateTimeFormatter
import java.util.Locale

/**
 * Times and days as the chat writes them, in English like the rest of the app: the clock follows
 * the phone's 12/24-hour setting (as Discord mobile does), the days the web's rules (desktop's
 * `messages/format.rs`). The zone, the setting and "now" are parameters, so the stories and the
 * tests don't depend on the device.
 */
class ChatFormat(
    private val zone: ZoneId,
    private val use24Hour: Boolean,
    private val nowMs: () -> Long,
) {
    private val clock12 = DateTimeFormatter.ofPattern("h:mm a", Locale.ENGLISH)
    private val clock24 = DateTimeFormatter.ofPattern("HH:mm", Locale.ENGLISH)
    private val thisYear = DateTimeFormatter.ofPattern("EEEE, MMMM d", Locale.ENGLISH)
    private val otherYear = DateTimeFormatter.ofPattern("EEEE, MMMM d, yyyy", Locale.ENGLISH)
    private val shortThisYear = DateTimeFormatter.ofPattern("MMM d", Locale.ENGLISH)
    private val shortOtherYear = DateTimeFormatter.ofPattern("MMM d, yyyy", Locale.ENGLISH)

    private fun zoned(ms: Long) = Instant.ofEpochMilli(ms).atZone(zone)

    /** "8:19 PM", or "20:19" with the 24-hour clock. */
    fun time(ms: Long): String = zoned(ms).format(if (use24Hour) clock24 else clock12)

    /** The calendar day, for comparing two rows. */
    fun day(ms: Long): LocalDate = zoned(ms).toLocalDate()

    /** "Today", "Yesterday", "Friday, September 18", with the year when it isn't this year. */
    fun dayLabel(ms: Long): String {
        val today = day(nowMs())
        val day = day(ms)
        return when {
            day == today -> "Today"
            day == today.minusDays(1) -> "Yesterday"
            day.year == today.year -> zoned(ms).format(thisYear)
            else -> zoned(ms).format(otherYear)
        }
    }

    /**
     * A list row's time (the web's `inboxTime`, as Discord's lists): the clock today, "Yesterday",
     * the day this year ("Nov 3"), else with the year.
     */
    fun listTime(ms: Long): String {
        val today = day(nowMs())
        val day = day(ms)
        return when {
            day == today -> time(ms)
            day == today.minusDays(1) -> "Yesterday"
            day.year == today.year -> zoned(ms).format(shortThisYear)
            else -> zoned(ms).format(shortOtherYear)
        }
    }

    /** A day with its year, "Mar 12, 2025": a profile's "Member since". */
    fun date(ms: Long): String = zoned(ms).format(shortOtherYear)

    /** A moment, near or ahead: the clock today ("8:19 PM"), else the day too ("Mar 12, 2027, 8:19 PM"). */
    fun moment(ms: Long): String = if (day(ms) == day(nowMs())) time(ms) else "${date(ms)}, ${time(ms)}"

    companion object {
        /** A fixed clock in UTC, for stories and tests. */
        fun fixed(nowMs: Long, use24Hour: Boolean = false) = ChatFormat(ZoneOffset.UTC, use24Hour) { nowMs }
    }
}

/** Rows this close together, by one author on one day, are one group (desktop's `GROUP_WINDOW_MS`). */
const val GROUP_WINDOW_MS: Long = 5 * 60 * 1000

/** What the list draws, oldest first: the day separators and the messages. */
sealed interface ChatEntry {
    val key: String

    /**
     * Keyed by the message it comes before, not by the day: rows out of day order (a phone clock
     * a day off) give the same day twice, and a list can't hold one key twice.
     */
    data class Day(val label: String, val epochDay: Long, val beforeKey: Long) : ChatEntry {
        override val key get() = "day-$beforeKey"
    }

    /** Where the unread messages start: below the row [afterKey]. One per list. */
    data class Unread(val afterKey: Long) : ChatEntry {
        override val key get() = UNREAD_KEY
    }

    /** [continued]: drawn without the avatar and the header, under the row before. */
    data class Message(val message: ChatMessage, val continued: Boolean) : ChatEntry {
        override val key get() = "m-${message.key}"
    }
}

/**
 * Whether [row] continues [previous]'s group: the same author, less than [GROUP_WINDOW_MS] later on
 * the same day, [row] not a reply and [previous] with no thread (desktop's `should_group`).
 */
fun continues(previous: ChatMessage, row: ChatMessage, format: ChatFormat): Boolean {
    if (row.authorId.isEmpty() || row.authorId != previous.authorId) return false
    val gap = row.sentAtMs - previous.sentAtMs
    return gap in 0 until GROUP_WINDOW_MS &&
        format.day(row.sentAtMs) == format.day(previous.sentAtMs) &&
        row.replyTo == null &&
        previous.replyCount == 0
}

/** The list key of [ChatEntry.Unread]. */
const val UNREAD_KEY = "unread"

/**
 * [messages] (oldest first) with a separator before each new day, and each row's grouping. With
 * [unreadAfter], the unread divider goes below that row when a row follows it (above a day's
 * separator there), and the row after it starts a new group.
 */
fun chatEntries(messages: List<ChatMessage>, format: ChatFormat, unreadAfter: Long? = null): List<ChatEntry> {
    val entries = ArrayList<ChatEntry>(messages.size + 8)
    var previous: ChatMessage? = null
    for (message in messages) {
        val day = format.day(message.sentAtMs)
        val newDay = previous == null || format.day(previous.sentAtMs) != day
        val before = previous
        val unreadHere = before != null && unreadAfter != null && before.key == unreadAfter
        if (unreadHere && unreadAfter != null) entries += ChatEntry.Unread(unreadAfter)
        if (newDay) entries += ChatEntry.Day(format.dayLabel(message.sentAtMs), day.toEpochDay(), message.key)
        val continued = !newDay && !unreadHere && before != null && continues(before, message, format)
        entries += ChatEntry.Message(message, continued)
        previous = message
    }
    return entries
}

/**
 * A thread's entries under its parent: [chatEntries] of the parent and its replies with the
 * parent's own row dropped, since the thread draws it above its reply count. A first reply on
 * another day than the parent keeps its day divider.
 */
fun threadEntries(parent: ChatMessage?, replies: List<ChatMessage>, format: ChatFormat): List<ChatEntry> {
    val all = chatEntries(listOfNotNull(parent) + replies, format)
    if (parent == null) return all
    val parentRow = all.indexOfFirst { it is ChatEntry.Message }
    return if (parentRow < 0) emptyList() else all.drop(parentRow + 1)
}

/**
 * A file's size as the web's `formatFileSize` and desktop's `file_size` write it: "0 Bytes",
 * "1023 Bytes", "1 KB", "2.13 MB", "10 MB" (1024 steps, at most two decimals, no trailing zeros).
 */
fun fileSizeText(bytes: Long): String {
    val units = listOf("Bytes", "KB", "MB", "GB", "TB", "PB")
    if (bytes <= 0) return "0 Bytes"
    var unit = 0
    while (unit + 1 < units.size && bytes.toDouble() >= Math.pow(1024.0, (unit + 1).toDouble())) unit++
    val scaled = Math.round(bytes / Math.pow(1024.0, unit.toDouble()) * 100) / 100.0
    val number = java.math.BigDecimal.valueOf(scaled).stripTrailingZeros().toPlainString()
    return "$number ${units[unit]}"
}
