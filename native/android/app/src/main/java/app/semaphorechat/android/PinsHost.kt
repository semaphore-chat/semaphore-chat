// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import app.semaphorechat.android.screens.LocalAuthorColours
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import app.semaphorechat.android.kit.chat.LocalAttachmentImages
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.PinsActions
import app.semaphorechat.android.screens.PinsModel
import app.semaphorechat.android.screens.PinsSheet
import app.semaphorechat.android.screens.ChatFormat
import uniffi.semaphore.Conversation

/**
 * The pinned messages sheet for [channelId] in [communityId], over the channel. Its store lives
 * while the sheet is open. A tapped pin closes the sheet and jumps to it ([AppModel.openMessage]).
 * Draw it after the screens.
 */
@Composable
fun PinsHost(model: AppModel, communityId: String, channelId: String, format: ChatFormat, onClose: () -> Unit) {
    val store = remember(channelId) { model.store.pins(channelId) }
    DisposableEffect(store) { onDispose { model.store.closePins(store) } }
    val state by store.model.collectOnMain()
    val close by rememberUpdatedState(onClose)
    val actions = remember(store) {
        PinsActions(
            onJump = { pin ->
                close()
                model.openMessage(communityId, Conversation.Channel(channelId), pin.messageId, pin.parentMessageId)
            },
            onUnpin = { store.unpin(it.messageId) },
            // Core retries what failed; the refresh after it reads the pins again.
            onRetry = model.store::retry,
            onDismissError = store::dismissError,
        )
    }
    val colours by remember(communityId) { model.store.authorColours(communityId) }.collectOnMain()
    val images = remember { checkNotNull(SemaphoreHost.current()).images }
    CompositionLocalProvider(LocalAuthorColours provides colours, LocalAttachmentImages provides images) {
        PinsSheet(
            open = true,
            model = PinsModel(state.pins, canUnpin = state.canUnpin, unpinFailed = state.unpinFailed),
            format = format,
            actions = actions,
            onClose = onClose,
        )
    }
}
