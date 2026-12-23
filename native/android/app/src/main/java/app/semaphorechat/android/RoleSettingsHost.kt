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
import app.semaphorechat.android.screens.CommunitySection
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.RoleEditActions
import app.semaphorechat.android.screens.RoleEditScreen
import app.semaphorechat.android.screens.RolesPageActions
import app.semaphorechat.android.screens.RolesScreen
import app.semaphorechat.android.screens.Route

/** A community's roles settings store while one of its roles pages is on the stack (CoreStore keeps it). */
@Composable
fun rememberCommunityRoles(model: AppModel, communityId: String): CommunityRolesStore =
    remember(communityId) { model.store.communityRoles(communityId) }

/** Settings > Roles. */
@Composable
internal fun RolesHost(model: AppModel, communityId: String, onRetry: () -> Unit, onBack: () -> Unit) {
    val store = rememberCommunityRoles(model, communityId)
    val state by store.model.collectOnMain()
    val actions = remember(store) {
        RolesPageActions(
            onCreate = { model.navigator.openRoleSettings(communityId, null) },
            onOpen = store::openRow,
            onMove = store::move,
            onEdit = { model.navigator.openRoleSettings(communityId, it) },
            onMembers = { model.navigator.openRoleMembers(communityId, it) },
            onAskDelete = store::askDelete,
            onConfirmDelete = store::confirmDelete,
            onCancelDelete = store::cancelDelete,
            onAskReset = store::askReset,
            onConfirmReset = store::confirmReset,
            onCancelReset = store::cancelReset,
            onRetry = onRetry,
        )
    }
    RolesScreen(state.page(), actions, onBack)
}

/**
 * Route.RoleSettings: a role's editor, or Create role. The page leaves the stack once the role is
 * gone (deleted here or elsewhere) or made (Create role); the Roles pages all go once the user
 * can't change roles at all, and Create role once they can't create one.
 */
@Composable
fun RoleSettingsHost(model: AppModel, route: Route.RoleSettings) {
    val store = rememberCommunityRoles(model, route.communityId)
    val state by store.model.collectOnMain()
    val id = route.roleId
    // Before the first frame, so an edit is never typed into no draft; the same role keeps its own.
    remember(store, id) { store.openEditor(id) }
    val rights = state.rights
    val sectionClosed = rights != null && !CommunitySection.Roles.visible(rights)
    val gone = id != null && state.gone(id)
    val created = state.edit?.takeIf { it.roleId == null }?.created.takeIf { id == null }
    val cantCreate = id == null && created == null && (state.roles as? Load.Ready)?.value?.canCreate == false
    LaunchedEffect(sectionClosed, gone, created, cantCreate) {
        when {
            sectionClosed -> model.navigator.closeCommunitySettings(route.communityId, CommunitySection.Roles)
            gone || cantCreate -> model.navigator.closeRoleSettings(route.communityId, id)
            created != null -> {
                model.navigator.closeRoleSettings(route.communityId, null)
                store.consumeCreated(created)
            }
        }
    }
    val actions = remember(store, id) {
        RoleEditActions(
            onName = { store.setName(id, it) },
            onAction = { action, on -> store.setAction(id, action, on) },
            onColour = { store.setColour(id, it) },
            onHoist = { store.setHoist(id, it) },
            onColourInvalid = { store.setColourInvalid(id, it) },
            onUseTheirs = { store.useTheirs(id) },
            onReset = { store.resetEdits(id) },
            onSave = { store.save(id) },
            onFlag = { store.flag(id) },
            onMembers = { id?.let { model.navigator.openRoleMembers(route.communityId, it) } },
            onAskDelete = { id?.let(store::askDeleteEdited) },
            onConfirmDelete = { id?.let(store::confirmDeleteEdited) },
            onCancelDelete = { id?.let(store::cancelDeleteEdited) },
            onRetry = model.store::retry,
        )
    }
    RoleEditScreen(state.editForm(id), actions, onBack = { model.back() })
}
