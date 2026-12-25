// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import app.semaphorechat.android.screens.LocalAuthorColours
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SearchActions
import app.semaphorechat.android.screens.SearchScreen

/**
 * Message search over a channel or a DM ([route]): its store, kept for the session by [CoreStore].
 * A result jumps to its message ([AppModel.openMessage], which takes the search off the stack,
 * except for a thread: that opens over it).
 */
@Composable
fun SearchHost(model: AppModel, route: Route.Search, format: ChatFormat, inPanel: Boolean = false) {
    val beside by rememberUpdatedState(inPanel)
    val store = remember(route) { model.store.search(route) }
    val state by store.model.collectOnMain()
    val actions = remember(store) {
        SearchActions(
            onBack = { model.back() },
            onQueryChange = store::onQueryChange,
            onWhere = store::onWhere,
            // Core retries what failed; the refresh after it reads the search again.
            onRetry = model.store::retry,
            onLoadMore = store::loadMore,
            onOpen = { item ->
                store.hit(item.messageId)?.let { hit ->
                    model.openMessage(route.communityId, hit.conversation, item.messageId, hit.parentMessageId, besideChat = beside, fromSearch = true)
                }
            },
        )
    }
    // Only as the search opens: Back from a result's thread finds the keyboard down.
    val focus = remember(store) { store.focusPending }
    DisposableEffect(store) { onDispose { store.focusPending = false } }
    val colours by remember(route) { model.store.authorColours(route.communityId) }.collectOnMain()
    CompositionLocalProvider(LocalAuthorColours provides colours) {
        SearchScreen(
            model = state,
            format = format,
            actions = actions,
            place = store.place,
            focusOnOpen = focus,
            inPanel = inPanel,
        )
    }
}
