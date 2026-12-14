// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.ChannelMenuActions
import app.semaphorechat.android.screens.ChannelMenuModel
import app.semaphorechat.android.screens.ChannelMenuSheet
import app.semaphorechat.android.screens.ChannelMenuText
import app.semaphorechat.android.screens.Load
import kotlinx.coroutines.launch

/**
 * The channel sheet for [channelId] in [communityId], over the community home (a long press on
 * its row) or the channel (its header). Its store lives while the sheet is open. Draw it after
 * the screens.
 */
@Composable
fun ChannelMenuHost(
    model: AppModel,
    communityId: String,
    channelId: String,
    onOpenPins: () -> Unit,
    onOpenSearch: () -> Unit,
    onClose: () -> Unit,
) {
    val store = remember(channelId) { model.store.channelMenu(channelId) }
    DisposableEffect(store) { onDispose { model.store.closeChannelMenu(store) } }
    // The pins, for "Pinned messages (3)": reading them here also loads them for the sheet.
    val pinsStore = remember(channelId) { model.store.pins(channelId) }
    DisposableEffect(pinsStore) { onDispose { model.store.closePins(pinsStore) } }
    val pins by pinsStore.model.collectOnMain()
    val openPins by rememberUpdatedState(onOpenPins)
    val openSearch by rememberUpdatedState(onOpenSearch)
    val channels by remember(communityId) { model.store.watch(communityId) }.collectOnMain()
    val channel = (channels as? Load.Ready)?.value?.text?.firstOrNull { it.id == channelId }
    val state by store.model.collectOnMain()
    var levelsOpen by rememberSaveable(channelId) { mutableStateOf(false) }
    val ui = rememberCoroutineScope()
    val close by rememberUpdatedState(onClose)
    val context = LocalContext.current
    val actions = remember(store) {
        ChannelMenuActions(
            // The callback runs on the store's scope: hop to the UI before closing.
            onMarkRead = { store.markRead { ui.launch(UiDispatcher) { close() } } },
            onSetLevel = store::setLevel,
            // Core retries what failed; the refresh after it reads the level again.
            onRetryLevel = model.store::retry,
            onDismissError = store::dismissError,
            onSearch = { openSearch() },
            onPins = { openPins() },
            onCopyLink = model.channelLink(communityId, channelId)?.let { url ->
                {
                    copyToClipboard(context, "link", url, ChannelMenuText.LINK_COPIED)
                    close()
                }
            },
        )
    }
    ChannelMenuSheet(
        open = true,
        model = ChannelMenuModel(
            name = channel?.name.orEmpty(),
            unread = channel != null && (channel.unread || channel.mentions > 0),
            level = state.level,
            levelLoadFailed = state.levelLoadFailed,
            levelFailed = state.levelFailed,
            markingRead = state.markingRead,
            markFailed = state.markFailed,
            pinnedCount = pins.count,
        ),
        levelsOpen = levelsOpen,
        onLevelsOpenChange = { levelsOpen = it },
        actions = actions,
        onClose = onClose,
    )
}
