// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.ChannelEditActions
import app.semaphorechat.android.screens.ChannelEditScreen
import app.semaphorechat.android.screens.ChannelRights
import app.semaphorechat.android.screens.ChannelType
import app.semaphorechat.android.screens.ChannelsPageActions
import app.semaphorechat.android.screens.ChannelsScreen
import app.semaphorechat.android.screens.CreateChannelActions
import app.semaphorechat.android.screens.CreateChannelSheet
import app.semaphorechat.android.screens.CreateOrigin
import app.semaphorechat.android.screens.Route

/** A community's channel settings store while [communityId] is on the stack (CoreStore keeps it). */
@Composable
fun rememberCommunityChannels(model: AppModel, communityId: String): CommunityChannelsStore =
    remember(communityId) { model.store.communityChannels(communityId) }

/**
 * Create channel over whatever opened it (the home's "+" and menu, or Settings > Channels). A
 * text channel made from the home opens; from the settings the list shows it.
 */
@Composable
fun CreateChannelSheetHost(model: AppModel, store: CommunityChannelsStore) {
    val state by store.model.collectOnMain()
    val created = state.created
    LaunchedEffect(created) {
        if (created == null) return@LaunchedEffect
        if (created.origin == CreateOrigin.Home && created.type == ChannelType.Text) model.openChannel(created.id)
        store.consumeCreated(created)
    }
    val actions = remember(store) {
        CreateChannelActions(
            onName = store::setCreateName,
            onType = store::setCreateType,
            onPrivate = store::setCreatePrivate,
            onCreate = store::create,
            onClose = store::closeCreate,
        )
    }
    CreateChannelSheet(state.create, actions)
}

/** Settings > Channels. */
@Composable
internal fun ChannelsHost(model: AppModel, communityId: String, onRetry: () -> Unit, onBack: () -> Unit) {
    val store = rememberCommunityChannels(model, communityId)
    val state by store.model.collectOnMain()
    val actions = remember(store) {
        ChannelsPageActions(
            onCreate = { store.openCreate(CreateOrigin.Settings) },
            onOpen = store::openRow,
            onMove = store::move,
            onEdit = { model.navigator.openChannelSettings(communityId, it) },
            onAskDelete = store::askDelete,
            onConfirmDelete = store::confirmDelete,
            onCancelDelete = store::cancelDelete,
            onRetry = onRetry,
        )
    }
    ChannelsScreen(state.page(), actions, onBack)
    CreateChannelSheetHost(model, store)
}

/**
 * Route.ChannelSettings: Edit channel. The page leaves the stack once the channel is gone (deleted
 * here or elsewhere) or the user can neither edit nor delete it any more.
 */
@Composable
fun ChannelSettingsHost(model: AppModel, route: Route.ChannelSettings) {
    val store = rememberCommunityChannels(model, route.communityId)
    val state by store.model.collectOnMain()
    val id = route.channelId
    // Before the first frame, so an edit is never typed into no draft; the same channel keeps its own.
    remember(store, id) { store.openEditor(id) }
    val rights = ChannelRights.of(state.rights)
    // Not while its delete is on its way: core takes the row out first and puts it back on a refusal.
    val gone = state.gone(id)
    val closed = state.rights != null && !rights.update && !rights.delete
    LaunchedEffect(gone, closed) {
        if (gone || closed) model.navigator.closeChannelSettings(id)
    }
    val actions = remember(store, id) {
        ChannelEditActions(
            onName = { store.setName(id, it) },
            onSlowmode = { store.setSlowmode(id, it) },
            onPrivate = { store.setPrivate(id, it) },
            onReset = { store.resetEdits(id) },
            onSave = { store.save(id) },
            onFlag = { store.flag(id) },
            onAskDelete = { store.askDeleteEdited(id) },
            onConfirmDelete = { store.confirmDeleteEdited(id) },
            onCancelDelete = { store.cancelDeleteEdited(id) },
            onRetry = model.store::retry,
        )
    }
    ChannelEditScreen(state.editForm(id), actions, onBack = { model.back() })
}
