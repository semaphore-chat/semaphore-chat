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
import app.semaphorechat.android.screens.MemberRolesActions
import app.semaphorechat.android.screens.MemberRolesScreen
import app.semaphorechat.android.screens.RoleMembersActions
import app.semaphorechat.android.screens.RoleMembersScreen
import app.semaphorechat.android.screens.Route

/** A community's role assignment store while one of its Manage roles or role Members pages is on the stack (CoreStore keeps it). */
@Composable
private fun rememberRoleAssign(model: AppModel, communityId: String): RoleAssignStore =
    remember(communityId) { model.store.roleAssign(communityId) }

/**
 * Route.MemberRoles: a member's Manage roles. It leaves the stack once the user can't change
 * roles here (UPDATE_MEMBER gone, a role they took from themselves included), or the member is
 * gone (kicked, banned, left).
 */
@Composable
fun MemberRolesHost(model: AppModel, route: Route.MemberRoles) {
    val store = rememberRoleAssign(model, route.communityId)
    // Before the first frame, so the page reads its member at once.
    remember(store, route.userId) { store.openMember(route.userId) }
    val state by store.model.collectOnMain()
    val lost = state.rights?.assignRoles == false
    val gone = state.memberGone(route.userId)
    LaunchedEffect(lost, gone) {
        if (lost || gone) model.navigator.closeMemberRoles(route.communityId, if (lost) null else route.userId)
    }
    LaunchedEffect(route) {
        model.store.moderation.removed.collect { key ->
            if (key.communityId == route.communityId && key.userId == route.userId) model.navigator.closeMemberRoles(route.communityId, route.userId)
        }
    }
    val actions = remember(store, route.userId) {
        MemberRolesActions(
            onToggle = { roleId, give -> store.change(route.userId, roleId, give) },
            onRetry = model.store::retry,
        )
    }
    MemberRolesScreen(state.memberPage(route.userId), actions, onBack = { model.back() })
}

/**
 * Route.RoleMembers: a role's Members. It leaves the stack once the role is gone, and with the
 * other Roles pages once the user can't change roles at all.
 */
@Composable
fun RoleMembersHost(model: AppModel, route: Route.RoleMembers) {
    val store = rememberRoleAssign(model, route.communityId)
    remember(store, route.roleId) { store.openRole(route.roleId) }
    val state by store.model.collectOnMain()
    val rights = state.rights
    val sectionClosed = rights != null && !CommunitySection.Roles.visible(rights)
    val gone = state.roleGone(route.roleId)
    LaunchedEffect(sectionClosed, gone) {
        when {
            sectionClosed -> model.navigator.closeCommunitySettings(route.communityId, CommunitySection.Roles)
            gone -> model.navigator.closeRoleMembers(route.communityId, route.roleId)
        }
    }
    val actions = remember(store, route.roleId) {
        RoleMembersActions(
            onQuery = { store.setQuery(route.roleId, it) },
            onAdd = { store.change(it.id, route.roleId, give = true) },
            onRemove = { store.change(it.id, route.roleId, give = false) },
            onRetry = model.store::retry,
        )
    }
    RoleMembersScreen(state.rolePage(route.roleId), actions, onBack = { model.back() })
}
