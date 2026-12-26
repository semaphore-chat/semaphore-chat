// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.os.Build
import android.widget.Toast
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.CommunitiesActions
import app.semaphorechat.android.screens.CommunityActions
import app.semaphorechat.android.screens.DashboardActions
import app.semaphorechat.android.screens.InstanceAdminListScreen
import app.semaphorechat.android.screens.InstanceAdminSection
import app.semaphorechat.android.screens.InstanceAdminText
import app.semaphorechat.android.screens.InstanceCommunitiesScreen
import app.semaphorechat.android.screens.InstanceCommunityScreen
import app.semaphorechat.android.screens.InstanceDashboardScreen
import app.semaphorechat.android.screens.InstanceInvitesScreen
import app.semaphorechat.android.screens.InstanceRights
import app.semaphorechat.android.screens.InstanceRoleEditorScreen
import app.semaphorechat.android.screens.InstanceRolesScreen
import app.semaphorechat.android.screens.InstanceSettingsScreen
import app.semaphorechat.android.screens.InstanceSignInScreen
import app.semaphorechat.android.screens.InstanceStorageScreen
import app.semaphorechat.android.screens.InstanceUserScreen
import app.semaphorechat.android.screens.InstanceUsersScreen
import app.semaphorechat.android.screens.InviteExpiryChoice
import app.semaphorechat.android.screens.InvitesActions
import app.semaphorechat.android.screens.RoleActions
import app.semaphorechat.android.screens.RolesActions
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SettingsGuard
import app.semaphorechat.android.screens.UserPageModel
import app.semaphorechat.android.screens.SettingsActions
import app.semaphorechat.android.screens.StorageActions
import app.semaphorechat.android.screens.StorageFilter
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
fun InstanceAdminHost(
    model: AppModel,
    route: Route.InstanceAdmin,
    openWeb: (String) -> Unit = {},
    /** The section open beside the list (Compact and Wide): its row is the selected one. */
    selected: InstanceAdminSection? = null,
    /** Asked before the list leaves the open page: a page with unsaved changes flags them and stays. */
    guard: SettingsGuard? = null,
) {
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
    LaunchedEffect(route.communityId) { route.communityId?.let(store::openCommunity) }
    DisposableEffect(route.communityId) {
        onDispose { if (route.communityId != null) store.closeCommunity() }
    }
    val editorRoute = route.section == InstanceAdminSection.Roles && (route.roleId != null || route.newRole)
    LaunchedEffect(route.section, route.roleId, route.newRole) {
        if (route.section != InstanceAdminSection.Roles) return@LaunchedEffect
        if (editorRoute) store.openRole(route.roleId, route.newRole) else store.closeRole()
    }
    DisposableEffect(route.roleId, route.newRole) {
        onDispose {
            // A recreation disposes the page while its route stays on the stack: the draft stays with it.
            // Back (or any other pop) took the route away: the draft goes.
            if (editorRoute && route !in model.navigator.stack.value) store.closeRole()
        }
    }
    // The user this page deleted: their page goes, Back's place is the users list.
    LaunchedEffect(state.deletedUserId, route.userId) {
        if (route.userId != null && state.deletedUserId == route.userId) {
            model.navigator.popIf { it is Route.InstanceAdmin && it.userId == route.userId }
        }
    }
    // The community this page deleted: its page goes, Back's place is the communities list.
    LaunchedEffect(state.deletedCommunityId, route.communityId) {
        val communityId = route.communityId
        if (communityId != null && state.deletedCommunityId == communityId) {
            model.navigator.closeInstanceAdminCommunity(communityId)
        }
    }
    // A saved role closes its editor, and the list is Back's place. The store's own value, not the
    // collected one: that can still be from before the effect above opened the editor.
    LaunchedEffect(editorRoute, state.roles.editor, state.roles.editorLoading) {
        val roles = store.model.value.roles
        if (editorRoute && !roles.editorLoading && roles.editor == null) {
            model.navigator.closeInstanceAdminRole()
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
    val openSection = remember(store, model) {
        { section: InstanceAdminSection ->
            if (section == InstanceAdminSection.Users) store.startUsers()
            model.navigator.openInstanceAdminSection(section)
        }
    }
    when {
        route.userId != null -> {
            val context = LocalContext.current
            SecureWindow(resetPasswordOnScreen(state.user))
            InstanceUserScreen(
                page = state.user,
                rights = safeRights,
                actions = remember(store, context) {
                    UserActions(
                        onAsk = store::askPanel,
                        onUnban = store::unban,
                        onCancel = store::cancelPanel,
                        onConfirm = store::confirm,
                        onPassword = store::setPassword,
                        onPasswordVisible = store::setPasswordVisible,
                        onGeneratePassword = store::generatePassword,
                        onCopyPassword = {
                            copyToClipboard(context, "password", store.model.value.user.password, InstanceAdminText.COPIED, sensitive = true)
                        },
                        onQuota = store::setUserQuotaText,
                        onToggleRole = store::toggleRole,
                        onRetry = store::retry,
                    )
                },
                onBack = model::back,
            )
        }
        route.communityId != null -> InstanceCommunityScreen(
            community = state.community,
            rights = safeRights,
            confirm = state.confirmDeleteCommunity == route.communityId,
            deleting = state.deletingCommunity,
            error = state.communityError,
            phrase = state.deletePhrase,
            actions = remember(store) {
                CommunityActions(
                    onAskDelete = { id -> store.askDeleteCommunity(id) },
                    onPhrase = store::setDeletePhrase,
                    onConfirm = store::confirmDeleteCommunity,
                    onCancel = store::cancelDeleteCommunity,
                    onRetry = store::retry,
                )
            },
            onBack = model::back,
        )
        editorRoute -> InstanceRoleEditorScreen(
            page = state.roles,
            rights = safeRights,
            actions = remember(store) {
                RoleActions(
                    onName = store::setRoleName,
                    onAction = store::toggleRoleAction,
                    onGroup = store::toggleRoleGroup,
                    onSave = store::saveRole,
                    onReset = store::resetRole,
                    onFlag = store::flagRole,
                    onUsers = store::openRoleUsers,
                    onCloseUsers = store::closeRoleUsers,
                    onAskDelete = store::askDeleteRole,
                    onConfirmDelete = store::confirmDeleteRole,
                    onCancelDelete = store::cancelDeleteRole,
                    onRetry = store::retry,
                )
            },
            onBack = model::back,
        )
        route.section == null -> InstanceAdminListScreen(
            rights = rights,
            onOpen = { section ->
                if (guard?.blocked() != true) {
                    if (section == InstanceAdminSection.Users) store.startUsers()
                    model.navigator.openSectionFromList(Route.InstanceAdmin(section))
                }
            },
            onBack = { if (guard?.blocked() != true) model.back() },
            selected = selected,
        )
        route.section == InstanceAdminSection.Dashboard -> InstanceDashboardScreen(
            dashboard = state.dashboard,
            rights = safeRights,
            actions = remember(store) {
                DashboardActions(
                    onOpen = openSection,
                    onOpenBanned = {
                        store.openBannedUsers()
                        model.navigator.openInstanceAdminSection(InstanceAdminSection.Users)
                    },
                    onOpenStorage = { percent ->
                        store.openStorage(percent)
                        model.navigator.openInstanceAdminSection(InstanceAdminSection.Storage)
                    },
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
        route.section == InstanceAdminSection.Communities -> InstanceCommunitiesScreen(
            page = state.communities,
            actions = remember(store) {
                CommunitiesActions(
                    onSearch = store::setCommunitySearch,
                    onMore = store::loadMoreCommunities,
                    onOpen = { model.navigator.openInstanceAdminCommunity(it) },
                    onRetry = store::retry,
                )
            },
            onBack = model::back,
        )
        route.section == InstanceAdminSection.Roles -> InstanceRolesScreen(
            page = state.roles,
            rights = safeRights,
            actions = remember(store) {
                RolesActions(
                    onCreate = { model.navigator.openInstanceAdminRole(null) },
                    onEdit = { model.navigator.openInstanceAdminRole(it) },
                    onAskDelete = store::askDeleteRole,
                    onConfirmDelete = store::confirmDeleteRole,
                    onCancelDelete = store::cancelDeleteRole,
                    onCloseUsers = store::closeRoleUsers,
                    onRetry = store::retry,
                )
            },
            onBack = model::back,
        )
        route.section == InstanceAdminSection.Storage -> InstanceStorageScreen(
            page = state.storage,
            rights = safeRights,
            actions = remember(store) {
                StorageActions(
                    onFilter = store::setStorageFilter,
                    onMore = store::loadMoreStorage,
                    onActions = store::openStorageActions,
                    onCloseActions = store::closeStorageActions,
                    onQuota = store::askQuota,
                    onQuotaText = store::setQuotaText,
                    onQuotaSave = store::saveQuota,
                    onQuotaCancel = store::cancelQuota,
                    onRecalculate = store::recalculate,
                    onRetry = store::retry,
                )
            },
            onBack = model::back,
        )
        route.section == InstanceAdminSection.SignIn -> InstanceSignInScreen(
            model = state.signIn,
            onOpen = openWeb,
            onRetry = model.store::retry,
            onCodeSignIn = store::setCodeSignIn,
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
                    onReset = store::resetSettings,
                    onFlag = store::flagSettings,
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
    LaunchedEffect(state.invites.createdLink) {
        val link = state.invites.createdLink ?: return@LaunchedEffect
        copyToClipboard(context, "invite link", link, InstanceAdminText.INVITE_CREATED_COPIED)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            Toast.makeText(context, InstanceAdminText.INVITE_CREATED_COPIED, Toast.LENGTH_SHORT).show()
        }
        store.consumeCreatedLink()
    }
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

/** Someone else's new password, readable on screen: the window keeps out of screenshots and Recents. */
internal fun resetPasswordOnScreen(page: UserPageModel): Boolean = page.passwordVisible && page.password.isNotEmpty()
