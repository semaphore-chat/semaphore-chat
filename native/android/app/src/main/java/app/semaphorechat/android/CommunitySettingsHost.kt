// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.CommunitySection
import app.semaphorechat.android.screens.SettingsGuard
import app.semaphorechat.android.screens.CommunitySettingsListScreen
import app.semaphorechat.android.screens.CustomLinkActions
import app.semaphorechat.android.screens.InviteRowModel
import app.semaphorechat.android.screens.InviteSheet
import app.semaphorechat.android.screens.InviteSheetActions
import app.semaphorechat.android.screens.InviteText
import app.semaphorechat.android.screens.InvitesPageActions
import app.semaphorechat.android.screens.InvitesPageModel
import app.semaphorechat.android.screens.InvitesScreen
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.OverviewActions
import app.semaphorechat.android.screens.OverviewScreen
import app.semaphorechat.android.screens.Picture
import app.semaphorechat.android.screens.PictureRules
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.inviteRow
import app.semaphorechat.android.screens.sections
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** A community's store while [communityId] is shown: its rights, invites and Invite people. */
@Composable
fun rememberCommunityAdmin(model: AppModel, communityId: String): CommunityAdminStore {
    val store = remember(communityId) { model.store.communityAdmin(communityId) }
    DisposableEffect(store) { onDispose { model.store.closeCommunityAdmin(store) } }
    return store
}

/** The system share sheet for an invite link, titled "Invite people to {community}". */
internal fun shareInvite(context: Context, community: String, link: String) {
    val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, InviteText.shareText(community, link))
    try {
        context.startActivity(Intent.createChooser(send, InviteText.shareTitle(community)))
    } catch (_: ActivityNotFoundException) {
        copyToClipboard(context, "invite link", link, InviteText.COPIED)
    }
}

/** Invite people over whatever opened it (the community menu, or the Invites page). Draw it after the screens. */
@Composable
fun InviteSheetHost(store: CommunityAdminStore, community: String) {
    val state by store.model.collectOnMain()
    val sheet = state.sheet ?: return
    val context = LocalContext.current
    val actions = remember(store, community) {
        InviteSheetActions(
            onOptions = store::setOptions,
            onCreateNew = store::createNew,
            onCopy = { copyToClipboard(context, "invite link", it, InviteText.COPIED) },
            onShare = { shareInvite(context, community, it) },
            onRetry = store::retrySheet,
        )
    }
    InviteSheet(open = true, model = sheet, actions = actions, onClose = store::closeSheet)
}

/**
 * Route.CommunitySettings: the list, or a section's page. A page the user can no longer open
 * leaves the stack; with no section left the settings close (a community gone: AppModel's).
 */
@Composable
fun CommunitySettingsHost(
    model: AppModel,
    route: Route.CommunitySettings,
    /** One store for the list and the page beside it; null reads its own. */
    store: CommunityAdminStore = rememberCommunityAdmin(model, route.communityId),
    /** The section open beside the list (Compact and Wide): its row is the selected one. */
    selected: CommunitySection? = null,
    /** Asked before the list leaves the open page: a page with unsaved changes flags them and stays. */
    guard: SettingsGuard? = null,
) {
    val state by store.model.collectOnMain()
    val communities by model.store.communities.collectOnMain()
    val community = (communities as? Load.Ready)?.value?.firstOrNull { it.id == route.communityId }
    val name = community?.name.orEmpty()
    val sections = state.rights?.sections()
    // A community that goes away is AppModel.onCommunities' to leave (a Ready list without it,
    // which takes these pages with it), not this screen's: a frame without the row closes nothing.
    LaunchedEffect(sections, route) {
        when {
            sections == null -> Unit
            sections.isEmpty() -> model.navigator.closeCommunitySettings(route.communityId)
            route.section != null && route.section !in sections ->
                model.navigator.closeCommunitySettings(route.communityId, route.section)
        }
    }
    when (route.section) {
        null -> CommunitySettingsListScreen(
            community = name,
            sections = sections,
            onOpen = { if (guard?.blocked() != true) model.navigator.openSectionFromList(Route.CommunitySettings(route.communityId, it)) },
            onBack = { if (guard?.blocked() != true) model.back() },
            selected = selected,
        )
        CommunitySection.Overview -> OverviewHost(model.store.communityOverview(route.communityId), onRetry = model.store::retry, onBack = { model.back() })
        CommunitySection.Invites -> InvitesHost(store, model.store.customLink(route.communityId), state, name, onRetry = model.store::retry, onBack = { model.back() })
        CommunitySection.Channels -> ChannelsHost(model, route.communityId, onRetry = model.store::retry, onBack = { model.back() })
        CommunitySection.PrivateChannels -> PrivateChannelsHost(model, route.communityId, onRetry = model.store::retry, onBack = { model.back() })
        CommunitySection.Roles -> RolesHost(model, route.communityId, onRetry = model.store::retry, onBack = { model.back() })
        CommunitySection.CustomEmoji -> CustomEmojiHost(model, route.communityId, onRetry = model.store::retry, onBack = { model.back() })
        CommunitySection.Soundboard -> SoundboardHost(model, route.communityId, onRetry = model.store::retry, onBack = { model.back() })
        CommunitySection.Members -> MembersHost(model, route.communityId, onRetry = model.store::retry, onBack = { model.back() })
        CommunitySection.MentionGroups -> MentionGroupsHost(model, route.communityId, onRetry = model.store::retry, onBack = { model.back() })
        CommunitySection.Moderation -> ModerationSettingsHost(model, route.communityId, onBack = { model.back() })
    }
    // The list beside a page has no invite sheet of its own: the page's host draws it.
    if (route.section != null) InviteSheetHost(store, name)
}

/** Settings > Overview, with the system's image picker behind Change icon and Change banner. */
@Composable
private fun OverviewHost(store: CommunityOverviewStore, onRetry: () -> Unit, onBack: () -> Unit) {
    DisposableEffect(store) {
        store.open()
        onDispose { store.hide() }
    }
    val form by store.form.collectOnMain()
    val context = LocalContext.current
    val ui = rememberCoroutineScope()
    // Saved: the picker's answer can come back to a recreated activity.
    var picking by rememberSaveable { mutableStateOf(Picture.Avatar) }
    // The system's photo picker: no storage permission, one content URI, read only on Save.
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri: Uri? ->
        if (uri != null) {
            val picture = picking
            ui.launch(UiDispatcher) {
                val file = withContext(Dispatchers.IO) { runCatching { pickedFile(context.contentResolver, uri, PictureRules.MAX_BYTES) }.getOrNull() }
                if (file != null) store.pick(picture, file) else store.pickFailed(picture)
            }
        }
    }
    val actions = remember(store) {
        OverviewActions(
            onChange = store::change,
            onPick = {
                picking = it
                pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
            },
            onRemove = store::remove,
            onReset = store::discard,
            onSave = store::save,
            onRetry = onRetry,
            onFlag = store::flag,
            onAskDelete = store::askDelete,
            onTyped = store::type,
            onConfirmDelete = store::confirmDelete,
            onCancelDelete = store::cancelDelete,
        )
    }
    OverviewScreen(form, actions, onBack)
}

@Composable
private fun InvitesHost(
    store: CommunityAdminStore,
    customLink: CustomLinkStore,
    state: CommunityAdminState,
    community: String,
    onRetry: () -> Unit,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    DisposableEffect(customLink) {
        customLink.open()
        onDispose { customLink.hide() }
    }
    val link by customLink.model.collectOnMain()
    LaunchedEffect(link.notice) {
        link.notice?.let {
            Toast.makeText(context.applicationContext, it, Toast.LENGTH_SHORT).show()
            customLink.noticeShown()
        }
    }
    var open by remember { mutableStateOf<InviteRowModel?>(null) }
    var confirm by rememberSaveable { mutableStateOf<String?>(null) }
    val ui = rememberCoroutineScope()
    val now = System.currentTimeMillis()
    val rows = when (val invites = state.invites) {
        is Load.Ready -> Load.Ready(invites.value.map { inviteRow(it, communityInviteStatus(it, now), store.link(it.code), now) })
        is Load.Failed -> invites
        Load.Loading -> Load.Loading
    }
    val confirmRow = confirm?.let { code -> (rows as? Load.Ready)?.value?.firstOrNull { it.code == code } }
    val actions = remember(store, customLink, community) {
        InvitesPageActions(
            onCreate = { store.openSheet(community) },
            onOpen = { open = it },
            onCopy = { copyToClipboard(context, "invite link", it, InviteText.COPIED) },
            onShare = { shareInvite(context, community, it) },
            onAskDelete = {
                store.dismissDeleteError()
                confirm = it.code
            },
            onConfirmDelete = {
                confirm?.let { code -> store.delete(code) { ui.launch(UiDispatcher) { confirm = null } } }
            },
            onCancelDelete = {
                store.dismissDeleteError()
                confirm = null
            },
            // Core retries what failed; the refresh after it reads the list again.
            onRetry = onRetry,
            custom = CustomLinkActions(
                onEdit = customLink::edit,
                onType = customLink::type,
                onSave = customLink::save,
                onCloseSheet = customLink::closeSheet,
                onAskTurnOff = customLink::askTurnOff,
                onConfirmTurnOff = customLink::confirmTurnOff,
                onCancelTurnOff = customLink::cancelTurnOff,
                onCopy = { copyToClipboard(context, "invite link", it, InviteText.COPIED) },
                onShare = { shareInvite(context, community, it) },
                onRetry = onRetry,
            ),
        )
    }
    InvitesScreen(
        InvitesPageModel(
            invites = rows,
            open = open,
            confirmDelete = confirmRow,
            deleting = state.deleting != null,
            deleteError = state.deleteError,
            custom = link.model,
        ),
        actions,
        onBack = onBack,
    )
}
