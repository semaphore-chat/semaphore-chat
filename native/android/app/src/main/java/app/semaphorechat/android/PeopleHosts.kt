// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.chat.LocalAttachmentImages
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.DmDetailsActions
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.DmDetailsSheet
import app.semaphorechat.android.screens.LeaveGroupDialog
import app.semaphorechat.android.screens.MemberItem
import app.semaphorechat.android.screens.MembersSheet
import app.semaphorechat.android.screens.PeoplePickerActions
import app.semaphorechat.android.screens.PeoplePickerSheet
import app.semaphorechat.android.screens.ProfileSheet
import app.semaphorechat.android.screens.ProfileSheetActions
import app.semaphorechat.android.screens.ProfileState
import app.semaphorechat.android.screens.profileModel
import kotlinx.coroutines.launch

/** Which of a conversation's sheets is open. Kept across a rotation (an enum saves as it is). */
enum class DmSheet { None, Details, AddPeople }

/** The picker's sheet over its store: made fresh when it opens, closed with it. Draw it after the screens. */
@Composable
fun PeoplePickerHost(store: PeoplePickerStore, onClose: () -> Unit, onDone: (String) -> Unit) {
    DisposableEffect(store) { onDispose { store.close() } }
    val picker by store.model.collectOnMain()
    val ui = rememberCoroutineScope()
    val actions = remember(store) {
        PeoplePickerActions(
            onQuery = store::setQuery,
            onToggle = store::toggle,
            onGroupName = store::setGroupName,
            onRetry = store::retry,
            // The callback runs on the store's Default scope: hop to the UI before writing its state.
            onSubmit = { store.submit { id -> ui.launch(UiDispatcher) { onDone(id) } } },
            // A create that reached the server must not be cancelled by closing the sheet.
            onClose = { if (!store.model.value.submitting) onClose() },
        )
    }
    PeoplePickerSheet(open = true, mode = store.mode, model = picker, actions = actions)
}

/** The inbox's "New message": the sheet while [open], and on a create the conversation over the inbox. */
@Composable
fun NewMessageHost(model: AppModel, open: Boolean, onClose: () -> Unit) {
    if (!open) return
    val store = remember { model.newMessagePicker() }
    PeoplePickerHost(
        store,
        onClose = onClose,
        onDone = { id ->
            onClose()
            model.createdDm(id)
        },
    )
}

/**
 * A conversation's details, Add people and the leave confirm, for the conversation [dmId] on top.
 * Details and Add people take turns (one sheet at a time); the confirm draws over the details.
 */
@Composable
fun DmSheetsHost(
    model: AppModel,
    dmId: String,
    sheet: DmSheet,
    onSheet: (DmSheet) -> Unit,
    onOpenPerson: (String) -> Unit = {},
    /** The details are in the Wide window's side panel, whatever [sheet] says; Close is [onClosePanel]. */
    inPanel: Boolean = false,
    onClosePanel: () -> Unit = {},
) {
    val listState = rememberLazyListState()
    val dms by model.store.inbox.dms.collectOnMain()
    val watched = remember(dmId) { model.store.watchDmPresence(dmId) }
    DisposableEffect(watched) { onDispose { model.store.forgetDmPresence(dmId) } }
    val presence by watched.collectOnMain()
    val details = remember(dms, presence, dmId) { model.details(dmId)?.let { withPresence(it, presence) } }
    val leave = remember(dmId) { model.leaveStore() }
    val phase by leave.phase.collectOnMain()
    val ui = rememberCoroutineScope()
    // What Add people was opened from, shown again when it closes: in the panel by the device's
    // memory there was no Details sheet, and a narrower window must not find one.
    var beforePicker by rememberSaveable(dmId) { mutableStateOf(DmSheet.Details) }
    if (details != null && (inPanel || sheet == DmSheet.Details)) {
        DmDetailsSheet(
            open = true,
            model = details,
            actions = DmDetailsActions(
                onAddPeople = {
                    beforePicker = sheet
                    onSheet(DmSheet.AddPeople)
                },
                onLeave = leave::ask,
                onClose = if (inPanel) onClosePanel else ({ onSheet(DmSheet.None) }),
                onOpenPerson = onOpenPerson,
                onSearch = {
                    onSheet(DmSheet.None)
                    model.openSearch(dmId = dmId)
                },
            ),
            inPanel = inPanel,
            listState = listState,
        )
    }
    if (sheet == DmSheet.AddPeople) {
        val store = remember(dmId) { model.addPeoplePicker(dmId) }
        PeoplePickerHost(store, onClose = { onSheet(beforePicker) }, onDone = { onSheet(beforePicker) })
    }
    if (details != null) {
        LeaveGroupDialog(
            phase = phase,
            name = details.name,
            onConfirm = {
                leave.confirm(dmId) {
                    // The callback runs on the store's Default scope; the sheet's state is the UI's.
                    model.leftDm(dmId)
                    ui.launch(UiDispatcher) { onSheet(DmSheet.None) }
                }
            },
            onCancel = leave::cancel,
        )
    }
}

/**
 * A community's members sheet, over its home or one of its channels ([channelId]: then a private
 * channel lists its own members, [CoreStore.watchChannelMembers]), kept current while open. For
 * someone who may kick, time out, ban or change roles there, a long press on a row opens the member's actions
 * ([MemberActionsHost]).
 */
@Composable
fun MembersSheetHost(
    model: AppModel,
    communityId: String,
    channelId: String? = null,
    onOpen: (String) -> Unit = {},
    /** In the Wide window's side panel, not a sheet. */
    inPanel: Boolean = false,
    onClose: () -> Unit,
) {
    val listState = rememberLazyListState()
    // Opening the sheet reads again (this host leaves the composition when it closes).
    val watched = remember(communityId, channelId) {
        if (channelId == null) model.store.watchMembers(communityId) else model.store.watchChannelMembers(communityId, channelId)
    }
    val members by watched.collectOnMain()
    if (channelId != null) DisposableEffect(watched) { onDispose { model.store.forgetChannelMembers(channelId, watched) } }
    val admin = rememberCommunityAdmin(model, communityId)
    val rights by admin.model.collectOnMain()
    val moderation = model.store.moderation
    val onLongPress: ((MemberItem) -> Unit)? = if (rights.rights?.let { it.moderate || it.assignRoles } == true) {
        { member -> moderation.openMenu(TargetKey(communityId, member.id), member.name) }
    } else {
        null
    }
    MembersSheet(
        open = true,
        model = members,
        onRetry = model.store::retry,
        onClose = onClose,
        onOpen = onOpen,
        onLongPress = onLongPress,
        inPanel = inPanel,
        listState = listState,
    )
}

/**
 * A person's profile sheet, kept current while open. In a community ([communityId]) their row in
 * its members gives presence, role and "Member since"; in a 1:1 [dmOnline] gives presence. Message
 * closes the sheet once the conversation is there and opens it; Edit profile opens Settings.
 */
@Composable
fun ProfileSheetHost(
    model: AppModel,
    userId: String,
    communityId: String?,
    dmOnline: Boolean?,
    format: ChatFormat,
    dmIdle: Boolean = false,
    onClose: () -> Unit,
    /** The 1:1 with this person is the conversation under the sheet: Message only closes it. */
    inTheirDm: Boolean = false,
    /** Your own profile's Edit profile, after the sheet closes. */
    onEditProfile: () -> Unit = model::editProfile,
) {
    val editProfile by rememberUpdatedState(onEditProfile)
    val profile by remember(userId) { model.store.watchProfile(userId) }.collectOnMain()
    // Closed: its profile is not re-read for the rest of the session.
    DisposableEffect(userId) { onDispose { model.store.forgetProfile(userId) } }
    val member = communityId?.let { id ->
        val members by remember(id) { model.store.watchMembers(id) }.collectOnMain()
        (members.members as? Load.Ready)?.value?.firstOrNull { it.id == userId }
    }
    val messaging = remember(userId) { model.messagePersonStore() }
    val phase by messaging.phase.collectOnMain()
    val actions = remember(userId, inTheirDm) {
        ProfileSheetActions(
            onMessage = {
                // The open runs on the app's scope, not the sheet's: a sheet swiped away meanwhile
                // still opens the conversation once it exists (the navigator is safe off the main
                // thread). Opening it moves the route, which closes the sheet.
                messaging.open(userId, inTheirDm, onClose) { dmId -> model.createdDm(dmId) }
            },
            onEdit = {
                onClose()
                editProfile()
            },
            onRetry = model.store::retry,
            onClose = onClose,
        )
    }
    // The banner is a full picture, through the attachments' loader (the chat provides it only
    // around itself).
    val images = remember { SemaphoreHost.current()?.images }
    val name = (profile as? ProfileState.Ready)?.card?.name
    val friendSlot = profileFriendSlot(model, userId, name)
    // Moderation in a community (#1190): after the friend buttons, as Discord's profile has it.
    val moderationSlot = profileModerationSlot(model, communityId, userId, name, format, onClose)
    val more: @Composable ColumnScope.() -> Unit = {
        friendSlot()
        moderationSlot?.invoke(this)
    }
    val sheet = @Composable {
        ProfileSheet(
            open = true,
            model = profileModel(profile, member, dmOnline, phase, format, dmIdle),
            actions = actions,
            moreActions = more,
        )
    }
    if (images != null) CompositionLocalProvider(LocalAttachmentImages provides images) { sheet() } else sheet()
}
