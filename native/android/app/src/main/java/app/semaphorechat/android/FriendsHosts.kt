// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.LifecycleResumeEffect
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.AddFriendActions
import app.semaphorechat.android.screens.AddFriendSheet
import app.semaphorechat.android.screens.FriendConfirm
import app.semaphorechat.android.screens.FriendConfirmDialog
import app.semaphorechat.android.screens.FriendsActions
import app.semaphorechat.android.screens.FriendsData
import app.semaphorechat.android.screens.FriendsScreen
import app.semaphorechat.android.screens.FriendsTab
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.ProfileFriendActions
import app.semaphorechat.android.screens.ProfileFriendButtons
import app.semaphorechat.android.screens.ProfileFriendModel
import uniffi.semaphore.SessionState
import app.semaphorechat.android.screens.busyFor
import app.semaphorechat.android.screens.personIn
import app.semaphorechat.android.screens.relationOf

/** The Friends screen over its store. Message opens the 1:1 with that friend (made first if there is none). */
@Composable
fun FriendsHost(model: AppModel, onAddFriend: () -> Unit, onOpenProfile: (String) -> Unit) {
    val store = model.store.friends
    LaunchedEffect(Unit) { model.store.watchFriends() }
    val friends by store.model.collectOnMain()
    val context = LocalContext.current
    FriendRequestsSeenEffect(friends.tab) { AndroidNotifier(context, server = { SemaphoreHost.current()?.serverId }).friendRequestsSeen() }
    val messaging = remember { model.messagePersonStore() }
    val actions = remember(store) {
        FriendsActions(
            onBack = { model.back() },
            onTab = store::setTab,
            onQuery = store::setQuery,
            onRetry = model.store::retry,
            onAddFriend = onAddFriend,
            onOpenProfile = onOpenProfile,
            onMessage = { userId -> messaging.message(userId) { dmId -> model.createdDm(dmId) } },
            onAccept = { store.accept(it) },
            onDecline = { store.decline(it) },
            onCancel = { store.cancel(it) },
            onUnblock = { store.unblock(it) },
            onDismissError = store::dismissError,
        )
    }
    FriendsScreen(friends, actions)
}

/** Calls [seen] each time the app is resumed with the Pending tab showing, and when it is picked. */
@Composable
internal fun FriendRequestsSeenEffect(tab: FriendsTab, seen: () -> Unit) {
    if (tab == FriendsTab.Pending) LifecycleResumeEffect(Unit) {
        seen()
        onPauseOrDispose {}
    }
}

/** Add friend's sheet, over the Friends screen. */
@Composable
fun AddFriendHost(model: AppModel, onClose: () -> Unit) {
    val store = model.store.friends
    val add by store.add.collectOnMain()
    val friends by store.model.collectOnMain()
    val session by model.store.session.collectOnMain()
    val actions = remember(store) {
        AddFriendActions(
            onQuery = store::setAddQuery,
            onRetry = store::retryAdd,
            onAdd = store::send,
            onAccept = { store.accept(it) },
            onClose = {
                store.closeAdd()
                onClose()
            },
        )
    }
    AddFriendSheet(
        open = true,
        model = add,
        data = (friends.data as? Load.Ready)?.value ?: FriendsData(),
        meId = (session as? SessionState.SignedIn)?.me?.id,
        actions = actions,
    )
}

/** The confirm before Remove friend or Block, over whatever asked. */
@Composable
fun FriendConfirmHost(model: AppModel) {
    val store = model.store.friends
    val state by store.confirm.collectOnMain()
    FriendConfirmDialog(
        confirm = state.confirm,
        busy = state.working,
        error = state.error,
        onConfirm = store::confirm,
        onCancel = store::cancelConfirm,
    )
}

/**
 * The friend and block actions in someone's profile sheet (its action slot), for [userId] named
 * [name]: what they are depends on the friends lists, read from here on.
 */
@Composable
fun profileFriendSlot(model: AppModel, userId: String, name: String?): @Composable ColumnScope.() -> Unit {
    val store = model.store.friends
    LaunchedEffect(Unit) { model.store.watchFriends() }
    LaunchedEffect(userId) { store.clearProfileError(userId) }
    val friends by store.model.collectOnMain()
    val add by store.add.collectOnMain()
    val profileError by store.profileError.collectOnMain()
    val session by model.store.session.collectOnMain()
    val data = (friends.data as? Load.Ready)?.value
    val meId = (session as? SessionState.SignedIn)?.me?.id
    val slot = ProfileFriendModel(
        relation = data?.let { relationOf(userId, meId, it) },
        busy = userId in add.sending || (data?.let { busyFor(userId, it) } ?: false),
        // Only a refusal asked here, about this person.
        error = profileError?.takeIf { it.userId == userId }?.text,
    )
    // The confirm names them: the profile's name, else the friends lists' (a slow profile read).
    // Neither yet: no actions, rather than a "Block ?".
    val shown = name ?: data?.let { personIn(userId, it) }?.name
    val actions = remember(store, userId, shown) {
        ProfileFriendActions(
            onAdd = { store.send(userId, fromProfile = true) },
            onAccept = { store.accept(it, profile = userId) },
            onDecline = { store.decline(it, profile = userId) },
            onCancel = { store.cancel(it, profile = userId) },
            onRemove = { store.ask(FriendConfirm.Remove(it, shown.orEmpty())) },
            onBlock = { store.ask(FriendConfirm.Block(userId, shown.orEmpty())) },
            onUnblock = { store.unblock(userId, fromProfile = true) },
        )
    }
    if (shown == null) return {}
    return { ProfileFriendButtons(slot, actions) }
}
