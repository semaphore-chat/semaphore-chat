// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.chat.EmojiCategory
import app.semaphorechat.android.kit.chat.EmojiCell
import app.semaphorechat.android.kit.chat.EmojiData
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import uniffi.semaphore.EmojiHit
import uniffi.semaphore.SemaphoreCoreInterface

/** Core's search hit as a picker cell. */
fun emojiCell(hit: EmojiHit): EmojiCell = when (hit) {
    is EmojiHit.Unicode -> EmojiCell.Unicode(hit.emoji, hit.label)
    is EmojiHit.Custom -> EmojiCell.Custom(hit.id, hit.name, hit.fileId)
}

/**
 * The emoji picker's data from core (#997): the categories once, and `search_emoji` for the grid
 * (the community's emoji first, then the built-in ones). A DM has no community, so
 * [communityId] null reads built-ins only. [version] changes when the community's emoji did. A
 * failed read draws as no emoji rather than ending the process. [recent] is the reader's
 * "Recently used", noted on every pick.
 */
fun emojiData(core: SemaphoreCoreInterface, communityId: String?, version: StateFlow<Int>, recent: RecentEmoji? = null): EmojiData {
    val categories = runCatching { core.emojiCatalogue().categories.map { EmojiCategory(it.name, it.emoji) } }.getOrDefault(emptyList())
    return EmojiData(
        categories,
        search = { query -> runCatching { core.searchEmoji(query, communityId).map(::emojiCell) }.getOrDefault(emptyList()) },
        version = version,
        recent = recent?.tokens ?: MutableStateFlow(emptyList()),
        noteUsed = { cell -> recent?.note(cell) },
    )
}
