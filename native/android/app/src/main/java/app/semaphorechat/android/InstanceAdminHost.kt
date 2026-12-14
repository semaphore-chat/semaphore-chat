// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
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
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.DashboardActions
import app.semaphorechat.android.screens.InstanceAdminListScreen
import app.semaphorechat.android.screens.InstanceAdminSection
import app.semaphorechat.android.screens.InstanceAdminText
import app.semaphorechat.android.screens.InstanceDashboardScreen
import app.semaphorechat.android.screens.InstanceInvitesScreen
import app.semaphorechat.android.screens.InstanceRights
import app.semaphorechat.android.screens.InstanceSettingsScreen
import app.semaphorechat.android.screens.InstanceUserScreen
import app.semaphorechat.android.screens.InstanceUsersScreen
import app.semaphorechat.android.screens.InviteExpiryChoice
import app.semaphorechat.android.screens.InvitesActions
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SettingsActions
import app.semaphorechat.android.screens.UserActions
import app.semaphorechat.android.screens.UserPanel
import app.semaphorechat.android.screens.UsersActions
import app.semaphorechat.android.screens.UsersRoleFilter
import app.semaphorechat.android.screens.UsersStatusFilter
import app.semaphorechat.android.screens.sections

/**
 * Route.InstanceAdmin (#1191): the section list, a section's page, or one user's page. Every page
 * is read only while it is shown; a page the user may no longer open leaves the stack, and with
 * nothing left the admin closes (Settings is Back's place).
 */
@Composable
fun InstanceAdminHost(model: AppModel, route: Route.InstanceAdmin, openWeb: (String) -> Unit = {}) {
    val store = model.store.instanceAdmin
    val state by store.model.collectOnMain()
    val rights = state.rights
    val sections = rights?.sections()
    DisposableEffect(route.section) {
        route.section?.let(store::open)
        onDispose { route.section?.let(store::close) }
    }
    LaunchedEffect(route.userId) { route.userId?.let(store::openUser) }
    DisposableEffect(route.userId) {
        onDispose { if (route.userId != null) store.closeUser() }
    }
    // The user this page deleted: their page goes, Back's place is the users list.
    LaunchedEffect(state.deletedUserId, route.userId) {
        if (route.userId != null && state.deletedUserId == route.userId) {
            model.navigator.popIf { it is Route.InstanceAdmin && it.userId == route.userId }
        }
    }
    // A right went (the owner role, an instance role): a page it no longer opens leaves the stack.
    LaunchedEffect(sections, route) {
        when {
            sections == null -> Unit
            rights?.showAdmin != true -> model.navigator.closeInstanceAdmin()
            route.section != null && route.section !in sections -> model.navigator.closeInstanceAdmin(route.section)
        }
    }
    val safeRights = rights ?: InstanceRights()
    when {
        route.userId != null -> InstanceUserScreen(
            page = state.user,
            rights = safeRights,
            actions = remember(store) {
                UserActions(
                    onAsk = store::askPanel,
                    onUnban = store::unban,
                    onCancel = store::cancelPanel,
                    onConfirm = store::confirm,
                    onPassword = store::setPassword,
                    onToggleRole = store::toggleRole,
                    onRetry = store::retry,
                )
            },
            onBack = model::back,
        )
        route.section == null -> InstanceAdminListScreen(
            rights = rights,
            onOpen = { model.navigator.openInstanceAdminSection(it) },
            onBack = model::back,
        )
        route.section == InstanceAdminSection.Dashboard -> InstanceDashboardScreen(
            dashboard = state.dashboard,
            rights = safeRights,
            actions = remember(store) {
                DashboardActions(
                    onOpen = { model.navigator.openInstanceAdminSection(it) },
                    onOpenUrl = openWeb,
                    onRetry = store::retry,
                )
            },
            onBack = model::back,
        )
        route.section == InstanceAdminSection.Users -> InstanceUsersScreen(
            page = state.users,
            actions = remember(store) {
                UsersActions(
                    onSearch = store::setSearch,
                    onStatus = store::setStatus,
                    onRole = store::setRole,
                    onOpen = { model.navigator.openInstanceAdminUser(it) },
                    onMore = store::loadMore,
                    onRetry = store::retry,
                )
            },
            onBack = model::back,
        )
        route.section == InstanceAdminSection.Invites -> InvitesHost(model, route, state, safeRights)
        route.section == InstanceAdminSection.Settings -> InstanceSettingsScreen(
            settings = state.settings,
            rights = safeRights,
            actions = remember(store) {
                SettingsActions(
                    onChange = store::changeField,
                    onRegistration = store::setRegistration,
                    onSave = store::saveSettings,
                    onRetry = store::retry,
                )
            },
            onBack = model::back,
        )
    }
}

@Composable
private fun InvitesHost(
    model: AppModel,
    route: Route.InstanceAdmin,
    state: InstanceAdminState,
    rights: InstanceRights,
) {
    val store = model.store.instanceAdmin
    val context = LocalContext.current
    val actions = remember(store, context) {
        InvitesActions(
            onCreate = store::openCreate,
            onCloseCreate = store::closeCreate,
            onMaxUses = store::setCreateMaxUses,
            onExpiry = { choice: InviteExpiryChoice -> store.setCreateExpiry(choice) },
            onCommunity = store::toggleCommunity,
            onSubmit = store::submitCreate,
            onCopy = { code, link ->
                copyToClipboard(context, "invite link", link, InstanceAdminText.COPIED)
                store.markCopied(code)
            },
            onAskDelete = store::askDelete,
            onConfirmDelete = store::confirmDelete,
            onCancelDelete = store::cancelDelete,
            onRetry = store::retry,
        )
    }
    InstanceInvitesScreen(state.invites, rights, actions, onBack = model::back)
}
