// Semaphore Chat's Android app. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.kit.UiEffect
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.MembersPageActions
import app.semaphorechat.android.screens.MembersSettingsScreen
import app.semaphorechat.android.screens.MentionGroupActions
import app.semaphorechat.android.screens.MentionGroupRights
import app.semaphorechat.android.screens.MentionGroupScreen
import app.semaphorechat.android.screens.MentionGroupsPageActions
import app.semaphorechat.android.screens.MentionGroupsScreen
import app.semaphorechat.android.screens.Route

/**
 * Settings > Members. A member's row opens their actions (as the members sheet's long press
 * does): kick, timeout and ban as core allows them, and their profile over this page.
 */
@Composable
internal fun MembersHost(model: AppModel, communityId: String, onRetry: () -> Unit, onBack: () -> Unit) {
    val store = remember(communityId) { model.store.membersAdmin(communityId) }
    val state by store.model.collectOnMain()
    val moderation = model.store.moderation
    var profile by rememberSaveable { mutableStateOf<String?>(null) }
    // The page went: the member's actions it opened go with it.
    DisposableEffect(moderation) { onDispose { moderation.closeMenu() } }
    UiEffect(moderation) { moderation.removed.collect { key -> if (key.userId == profile) profile = null } }
    val actions = remember(store) {
        MembersPageActions(
            onFilter = store::setFilter,
            onSearch = store::setSearch,
            onAdd = store::add,
            onOpen = { member -> moderation.openMenu(TargetKey(communityId, member.person.id), member.person.name) },
            onDismissError = store::dismissError,
            onRetry = onRetry,
        )
    }
    MembersSettingsScreen(state.page(), actions, onBack)
    val format = rememberChatFormat(LocalContext.current)
    val shown = profile
    if (shown == null) {
        MemberActionsHost(model, communityId, format, onProfile = { profile = it })
    } else {
        ProfileSheetHost(model, shown, communityId = communityId, dmOnline = null, format = format, onClose = { profile = null })
    }
}

/** Settings > Mention groups: the list; a row or Create group opens the editor over it. */
@Composable
internal fun MentionGroupsHost(model: AppModel, communityId: String, onRetry: () -> Unit, onBack: () -> Unit) {
    val store = remember(communityId) { model.store.mentionGroups(communityId) }
    val state by store.model.collectOnMain()
    val actions = remember(store) {
        MentionGroupsPageActions(
            onCreate = { model.navigator.openMentionGroupSettings(communityId, null) },
            onOpen = { model.navigator.openMentionGroupSettings(communityId, it.id) },
            onRetry = onRetry,
        )
    }
    MentionGroupsScreen(state.page(), actions, onBack)
}

/**
 * Route.MentionGroupSettings: a group's editor, or New mention group. It leaves the stack once
 * saved or deleted, once the group is gone (deleted elsewhere), or once the user may no longer
 * create (a new group) or change (an existing one) groups.
 */
@Composable
fun MentionGroupSettingsHost(model: AppModel, route: Route.MentionGroupSettings) {
    val store = remember(route.communityId) { model.store.mentionGroups(route.communityId) }
    val state by store.model.collectOnMain()
    val id = route.groupId
    // Before the first frame, so a keystroke never lands in no draft; the same group keeps its own.
    remember(store, id) { store.openEditor(id) }
    val rights = MentionGroupRights.of(state.rights)
    val done = state.editor?.takeIf { it.groupId == id }?.done == true
    val gone = id != null && state.gone(id)
    val closed = state.rights != null && if (id == null) !rights.create else !rights.open
    LaunchedEffect(done, gone, closed) {
        if (done || gone || closed) {
            model.navigator.closeMentionGroupSettings(route.communityId, id)
            store.closed(id)
        }
    }
    val actions = remember(store, id) {
        MentionGroupActions(
            onName = { store.setName(id, it) },
            onQuery = { store.setQuery(id, it) },
            onToggle = { store.toggle(id, it) },
            onAll = { store.selectAll(id, it) },
            onSave = { store.save(id) },
            onReset = { store.reset(id) },
            onFlag = { store.flag(id) },
            onAskDelete = { id?.let(store::askDelete) },
            onConfirmDelete = { id?.let(store::confirmDelete) },
            onCancelDelete = { id?.let(store::cancelDelete) },
            onRetry = model.store::retry,
        )
    }
    MentionGroupScreen(state.form(id), actions, onBack = { model.back() })
}
