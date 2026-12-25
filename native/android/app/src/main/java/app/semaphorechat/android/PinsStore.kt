// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.AttachmentLook
import app.semaphorechat.android.screens.AttachmentModel
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PinItem
import app.semaphorechat.android.screens.previewLine
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.semaphore.AttachmentKind
import uniffi.semaphore.AttachmentView
import uniffi.semaphore.CoreException
import uniffi.semaphore.LoadState
import uniffi.semaphore.PinnedList
import uniffi.semaphore.PinnedRow
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.ViewKey

/** The calls the pins list makes on core; a fake in the unit tests. */
interface PinsBackend {
    /** The channel's pins, oldest pin first (fetched on the first read). */
    fun pinned(channelId: String): PinnedList
    /** The reader may unpin in the channel. */
    fun canUnpin(channelId: String): Boolean
    suspend fun unpin(messageId: String)
}

/** [PinsBackend] over core. */
class CorePins(private val core: SemaphoreCoreInterface) : PinsBackend {
    override fun pinned(channelId: String) = core.pinnedMessages(channelId)
    override fun canUnpin(channelId: String) = core.channelModeration(channelId).allowed.unpin
    override suspend fun unpin(messageId: String) = core.unpinMessage(messageId, null)
}

/** What the pins store holds: the list (newest pin first), the Unpin right, and a refused Unpin. */
data class PinsState(
    val pins: Load<List<PinItem>> = Load.Loading,
    val canUnpin: Boolean = false,
    val unpinFailed: Boolean = false,
) {
    /** How many are pinned, for the channel sheet's "Pinned messages (3)"; null until it is known. */
    val count: Int? get() = (pins as? Load.Ready)?.value?.size
}

/** The attachment a pin draws small. */
private fun pinPreview(view: AttachmentView) = AttachmentModel(
    view.fileId,
    view.filename,
    view.mimeType,
    view.sizeBytes.toLong(),
    if (view.kind == AttachmentKind.VIDEO) AttachmentLook.Video else AttachmentLook.Image,
    thumbnail = view.hasThumbnail,
)

/** A pin as its row shows it, or null for one with no id (it can't be jumped to or unpinned). */
fun pinItem(pin: PinnedRow, plainText: PlainText = NativePlainText): PinItem? {
    val row = pin.row
    val id = row.id ?: return null
    return PinItem(
        messageId = id,
        parentMessageId = pin.parentMessageId,
        authorId = row.webhook?.id ?: row.author.id,
        author = row.authorName,
        authorAvatarFileId = row.author.avatarFileId.takeIf { row.webhook == null },
        sentAtMs = row.sentAtMs,
        text = if (row.removed) "" else previewLine(plainText(row.display, row.segs)),
        files = if (row.removed) 0 else row.attachments.size,
        preview = row.attachments
            .takeUnless { row.removed }
            ?.firstOrNull { it.kind == AttachmentKind.IMAGE || it.kind == AttachmentKind.VIDEO }
            ?.let(::pinPreview),
    )
}

/**
 * One channel's pinned messages, read from core and again whenever core says the pins or the
 * reader's rights there changed ([refresh], from [CoreStore]'s collector: a pin added or removed
 * by anyone shows while the list is open). Core lists the oldest pin first; this lists the newest
 * first, as Discord does. Unpin takes the row away at once (core puts it back if refused, and this
 * says so).
 */
class PinsStore(
    val channelId: String,
    private val backend: PinsBackend,
    private val scope: CoroutineScope,
    private val plainText: PlainText = NativePlainText,
) {
    private val state = MutableStateFlow(PinsState())

    val model: StateFlow<PinsState> = state

    /** Reads the pins and the right now (and asks core to load them, the first time). */
    fun read() {
        val list = backend.pinned(channelId)
        val pins: Load<List<PinItem>> = when (val load = list.state) {
            LoadState.Ready -> Load.Ready(list.rows.mapNotNull { pinItem(it, plainText) }.asReversed().toList())
            LoadState.Loading -> Load.Loading
            is LoadState.Failed -> Load.Failed(viewErrorText(load.error))
        }
        val canUnpin = backend.canUnpin(channelId)
        state.update { it.copy(pins = pins, canUnpin = canUnpin) }
    }

    /** Core's burst named [views] ([requested]: a refresh asks for everything). */
    fun refresh(views: Set<ViewKey>, requested: Boolean) {
        val mine = views.any {
            (it is ViewKey.Pins && it.channelId == channelId) || (it is ViewKey.ChannelModeration && it.channelId == channelId)
        }
        if (requested || mine) read()
    }

    /** Numbers the unpins: only the newest one's refusal is reported. */
    private val unpins = AtomicLong()

    fun unpin(messageId: String) {
        val attempt = unpins.incrementAndGet()
        state.update { it.copy(unpinFailed = false) }
        scope.launch {
            try {
                backend.unpin(messageId)
            } catch (error: CoreException) {
                if (unpins.get() == attempt) state.update { it.copy(unpinFailed = true) }
            }
        }
    }

    fun dismissError() = state.update { it.copy(unpinFailed = false) }
}
