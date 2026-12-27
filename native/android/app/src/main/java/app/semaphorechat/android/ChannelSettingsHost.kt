// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.view.WindowManager
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.AdvancedPermissionsScreen
import app.semaphorechat.android.screens.ChannelAdminItem
import app.semaphorechat.android.screens.ChannelEditActions
import app.semaphorechat.android.screens.ChannelEditScreen
import app.semaphorechat.android.screens.ChannelMembersActions
import app.semaphorechat.android.screens.ChannelMembersScreen
import app.semaphorechat.android.screens.ChannelPage
import app.semaphorechat.android.screens.ChannelPermissionsActions
import app.semaphorechat.android.screens.ChannelPermissionsScreen
import app.semaphorechat.android.screens.ChannelRights
import app.semaphorechat.android.screens.ChannelType
import app.semaphorechat.android.screens.ChannelsPageActions
import app.semaphorechat.android.screens.ChannelsScreen
import app.semaphorechat.android.screens.CreateChannelActions
import app.semaphorechat.android.screens.CreateChannelSheet
import app.semaphorechat.android.screens.CreateOrigin
import app.semaphorechat.android.screens.PrivateChannelsModel
import app.semaphorechat.android.screens.PrivateChannelsScreen
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.WebhookText
import app.semaphorechat.android.screens.WebhooksActions
import app.semaphorechat.android.screens.WebhooksScreen
import app.semaphorechat.android.screens.canManageMembers
import app.semaphorechat.android.screens.canManageWebhooks
import app.semaphorechat.android.screens.canOpenChannel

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
            onMembers = { model.navigator.openChannelSettings(communityId, it, ChannelPage.Members) },
            onWebhooks = { model.navigator.openChannelSettings(communityId, it, ChannelPage.Webhooks) },
            onPermissions = { model.navigator.openChannelSettings(communityId, it, ChannelPage.Permissions) },
            onAskDelete = store::askDelete,
            onConfirmDelete = store::confirmDelete,
            onCancelDelete = store::cancelDelete,
            onRetry = onRetry,
        )
    }
    ChannelsScreen(state.page(), actions, onBack)
    CreateChannelSheetHost(model, store)
}

/** Route.ChannelSettings: Edit channel, or the channel's Members, Webhooks or Permissions. */
@Composable
fun ChannelSettingsHost(model: AppModel, route: Route.ChannelSettings) = when (route.page) {
    ChannelPage.Edit -> ChannelEditHost(model, route)
    ChannelPage.Members -> ChannelMembersHost(model, route)
    ChannelPage.Webhooks -> WebhooksHost(model, route)
    ChannelPage.Permissions, ChannelPage.AdvancedPermissions -> ChannelPermissionsHost(model, route)
}

/**
 * Edit channel. The page leaves the stack once the channel is gone (deleted here or elsewhere) or
 * the user can open none of its pages any more (a MANAGE_WEBHOOKS-only user opens it for Webhooks).
 */
@Composable
private fun ChannelEditHost(model: AppModel, route: Route.ChannelSettings) {
    val store = rememberCommunityChannels(model, route.communityId)
    val state by store.model.collectOnMain()
    val id = route.channelId
    // Before the first frame, so an edit is never typed into no draft; the same channel keeps its own.
    remember(store, id) { store.openEditor(id) }
    val rights = ChannelRights.of(state.rights)
    // Not while its delete is on its way: core takes the row out first and puts it back on a refusal.
    val gone = state.gone(id)
    val channel = state.channel(id)
    val closed = state.rights != null &&
        if (channel != null) !canOpenChannel(channel, rights) else !rights.update && !rights.delete && !rights.webhooks
    LaunchedEffect(gone, closed) {
        if (gone || closed) model.navigator.closeChannelSettings(id)
    }
    val actions = remember(store, id) {
        ChannelEditActions(
            onName = { store.setName(id, it) },
            onSlowmode = { store.setSlowmode(id, it) },
            onBitrate = { store.setBitrate(id, it) },
            onReset = { store.resetEdits(id) },
            onSave = { store.save(id) },
            onFlag = { store.flag(id) },
            onAskDelete = { store.askDeleteEdited(id) },
            onConfirmDelete = { store.confirmDeleteEdited(id) },
            onCancelDelete = { store.cancelDeleteEdited(id) },
            onRetry = model.store::retry,
            onMembers = { model.navigator.openChannelSettings(route.communityId, id, ChannelPage.Members) },
            onWebhooks = { model.navigator.openChannelSettings(route.communityId, id, ChannelPage.Webhooks) },
            onPermissions = { model.navigator.openChannelSettings(route.communityId, id, ChannelPage.Permissions) },
        )
    }
    ChannelEditScreen(state.editForm(id), actions, onBack = { model.back() })
}

/** Settings > Private channels: the private channels, each opening its Members. */
@Composable
internal fun PrivateChannelsHost(model: AppModel, communityId: String, onRetry: () -> Unit, onBack: () -> Unit) {
    val store = rememberCommunityChannels(model, communityId)
    val state by store.model.collectOnMain()
    PrivateChannelsScreen(
        PrivateChannelsModel(state.channels),
        onOpen = { model.navigator.openChannelSettings(communityId, it, ChannelPage.Members) },
        onRetry = onRetry,
        onBack = onBack,
    )
}

/**
 * The page's channel from the community's list (its name and kind), and whether the page must
 * close: the channel is gone, no longer [allowed] (private, text), or the right was taken away.
 */
@Composable
private fun channelFor(
    model: AppModel,
    route: Route.ChannelSettings,
    allowed: (ChannelAdminItem, ChannelRights) -> Boolean,
    right: (ChannelRights) -> Boolean,
): ChannelAdminItem {
    val channels = rememberCommunityChannels(model, route.communityId)
    val state by channels.model.collectOnMain()
    val rights = ChannelRights.of(state.rights)
    val channel = state.channel(route.channelId)
    val closed = state.gone(route.channelId) ||
        (state.rights != null && !right(rights)) ||
        (channel != null && state.rights != null && !allowed(channel, rights))
    LaunchedEffect(closed) {
        if (closed) model.navigator.closeChannelSettings(route.channelId, route.page)
    }
    // Until the list has loaded: a nameless text channel (the screens title the page without it).
    return channel ?: ChannelAdminItem(route.channelId, "", ChannelType.Text, isPrivate = true, slowmodeSeconds = 0, managePermissions = null)
}

/** A private channel's Members. */
@Composable
private fun ChannelMembersHost(model: AppModel, route: Route.ChannelSettings) {
    val channel = channelFor(model, route, ::canManageMembers) { it.addMembers || it.removeMembers }
    val channels = rememberCommunityChannels(model, route.communityId)
    val channelsState by channels.model.collectOnMain()
    val rights = ChannelRights.of(channelsState.rights)
    val store = remember(route.channelId) { model.store.channelMembers(route.communityId, route.channelId) }
    val state by store.model.collectOnMain()
    val actions = remember(store) {
        ChannelMembersActions(
            onQuery = store::setQuery,
            onAdd = store::add,
            onAskRemove = store::askRemove,
            onConfirmRemove = store::confirmRemove,
            onCancelRemove = store::cancelRemove,
            onRetry = model.store::retry,
        )
    }
    ChannelMembersScreen(
        state.page(channel).copy(canAdd = rights.addMembers, canRemove = rights.removeMembers),
        actions,
        onBack = { model.back() },
    )
}

/**
 * A channel's Permissions, and the advanced page over it (one store, so one draft). They close when
 * the channel goes or core says the user lost its MANAGE_CHANNEL_PERMISSIONS (not while core hasn't
 * read the channel's rights yet).
 */
@Composable
private fun ChannelPermissionsHost(model: AppModel, route: Route.ChannelSettings) {
    val channel = channelFor(model, route, { channel, _ -> channel.managePermissions != false }) { true }
    val store = remember(route.channelId) { model.store.permissionsPage(route.communityId, route.channelId) }
    val state by store.model.collectOnMain()
    val actions = remember(store) {
        ChannelPermissionsActions(
            onChoose = store::pick,
            onPoster = store::poster,
            onAttach = store::setAttach,
            onPrivate = store::setPrivate,
            onViewRole = store::setViewRole,
            onAdvanced = { model.navigator.openChannelSettings(route.communityId, route.channelId, ChannelPage.AdvancedPermissions) },
            onTarget = store::setTarget,
            onOverride = store::setOverride,
            onClear = store::clearTarget,
            onAllowAbove = store::allowAbove,
            onUseTheirs = store::useTheirs,
            onReset = store::reset,
            onSave = store::save,
            onFlag = store::flag,
            onRetry = {
                store.retry()
                model.store.retry()
            },
        )
    }
    if (route.page == ChannelPage.AdvancedPermissions) {
        AdvancedPermissionsScreen(state.page(channel), actions, onBack = { model.back() })
    } else {
        ChannelPermissionsScreen(state.page(channel), actions, onBack = { model.back() })
    }
}

/** A text channel's Webhooks; a new one's URL stays in [WebhooksStore], in memory only. */
@Composable
private fun WebhooksHost(model: AppModel, route: Route.ChannelSettings) {
    val channel = channelFor(model, route, ::canManageWebhooks) { it.webhooks }
    val store = remember(route.channelId) { model.store.webhooks(route.channelId) }
    val state by store.model.collectOnMain()
    val context = LocalContext.current
    val actions = remember(store, context) {
        WebhooksActions(
            onName = store::setName,
            onAvatarUrl = store::setAvatarUrl,
            onCreate = store::create,
            onCopy = { url ->
                copyToClipboard(context, "webhook URL", url, WebhookText.COPIED, sensitive = true)
                store.copied()
            },
            onDone = store::done,
            onLeave = { if (store.leave()) model.back() },
            onConfirmClose = { if (store.confirmClose()) model.back() },
            onCancelClose = store::cancelClose,
            onAskDelete = store::askDelete,
            onConfirmDelete = store::confirmDelete,
            onCancelDelete = store::cancelDelete,
            onRetry = model.store::retry,
        )
    }
    SecureWindow(state.secret != null)
    WebhooksScreen(state.page(channel), actions, onBack = { model.back() })
}

/**
 * While [secure] (a webhook's URL on screen), the window is FLAG_SECURE: no screenshots, and a
 * blank Recents thumbnail. The flag goes when the URL does, or with the page.
 */
@Composable
internal fun SecureWindow(secure: Boolean) {
    val window = LocalContext.current.findActivity()?.window
    DisposableEffect(window, secure) {
        if (secure && window != null) {
            window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
            onDispose { window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE) }
        } else {
            onDispose {}
        }
    }
}
