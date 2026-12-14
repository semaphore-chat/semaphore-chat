// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.content.SharedPreferences
import app.semaphorechat.android.kit.chat.EmojiCell
import app.semaphorechat.android.kit.chat.cleanRecentEmoji
import app.semaphorechat.android.kit.chat.noteRecentEmoji
import app.semaphorechat.android.kit.chat.reactionKey
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/** Where the recent emoji are kept on this device: one list per account. */
interface RecentEmojiStorage {
    fun load(account: String): List<String>
    fun save(account: String, tokens: List<String>)
}

/**
 * [RecentEmojiStorage] in SharedPreferences: a list is its entries one per line (an emoji or a
 * `custom:<id>` has no line break), under the account's key.
 */
class PrefsRecentEmoji(private val prefs: SharedPreferences) : RecentEmojiStorage {
    constructor(context: Context) : this(context.getSharedPreferences(FILE, Context.MODE_PRIVATE))

    override fun load(account: String): List<String> =
        runCatching { prefs.getString(key(account), null) }.getOrNull()?.split('\n').orEmpty()

    override fun save(account: String, tokens: List<String>) {
        prefs.edit().putString(key(account), tokens.joinToString("\n")).apply()
    }

    private fun key(account: String) = "$RECENT$account"

    companion object {
        const val FILE = "recent_emoji"
        private const val RECENT = "recent:"
    }
}

/**
 * The emoji picker's "Recently used" (#1164), as the web keeps it (`useEmojiPicker`: newest first,
 * no repeats, at most 16, a pick's character or `custom:<id>`), but per account on this device
 * rather than per browser. [account] is the signed-in user's id, null while signed out (nothing is
 * read or kept). Every conversation's picker shares one instance, so a pick shows everywhere.
 *
 * Signing out keeps the list on purpose: it stays under that account's key, so signing in again
 * brings the same recents back, and another account on the phone never sees it. The file stays on
 * the device: the app's backup is off (`allowBackup="false"`).
 */
class RecentEmoji(private val storage: RecentEmojiStorage, private val account: () -> String?) {
    private val lock = Any()
    private var loadedFor: String? = null
    private val state = MutableStateFlow<List<String>>(emptyList())

    /** The signed-in account's list; [refresh] reads it again after an account change. */
    val tokens: StateFlow<List<String>> get() = state.also { refresh() }

    /** Reads the list when the account changed since the last read (or there was none). */
    fun refresh() = synchronized(lock) {
        val now = account()
        if (now == loadedFor) return@synchronized
        loadedFor = now
        state.value = now?.let { cleanRecentEmoji(runCatching { storage.load(it) }.getOrDefault(emptyList())) }.orEmpty()
    }

    /** [cell] was picked: it moves to the front, and the list is kept for this account. */
    fun note(cell: EmojiCell) = synchronized(lock) {
        refresh()
        val now = loadedFor ?: return@synchronized
        val next = noteRecentEmoji(state.value, cell.reactionKey())
        if (next == state.value) return@synchronized
        state.value = next
        runCatching { storage.save(now, next) }
    }
}
