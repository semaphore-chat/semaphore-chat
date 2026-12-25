// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.screens.CallModerationGroup
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.MemberActionsSheet
import app.semaphorechat.android.screens.MemberModerationModel
import app.semaphorechat.android.screens.ModerationDialog
import app.semaphorechat.android.screens.ModerationDialogActions
import app.semaphorechat.android.screens.ModerationDialogKind
import app.semaphorechat.android.screens.ModerationPageActions
import app.semaphorechat.android.screens.ModerationSettingsScreen
import app.semaphorechat.android.screens.ProfileModeration
import app.semaphorechat.android.screens.dialogFor
import app.semaphorechat.android.screens.memberModeration

/** Reads what the user may do to [key] while composed; the timeout timer stops with it. */
@Composable
private fun WatchTarget(store: ModerationStore, key: TargetKey) {
    DisposableEffect(store, key) {
        store.watch(key)
        onDispose { store.unwatch(key) }
    }
}

/**
 * The profile sheet's moderation group for [userId] in [communityId] (none outside a community,
 * or before the profile's [name] is known). Each action opens its dialog ([ModerationDialogHost]);
 * Manage roles (with UPDATE_MEMBER) closes the sheet ([onClose]) and opens the member's roles.
 */
@Composable
fun profileModerationSlot(
    model: AppModel,
    communityId: String?,
    userId: String,
    name: String?,
    format: ChatFormat,
    onClose: () -> Unit = {},
): (@Composable ColumnScope.() -> Unit)? {
    if (communityId == null) return null
    val store = model.store.moderation
    val key = remember(communityId, userId) { TargetKey(communityId, userId) }
    val group = rememberModeration(model, key, format)
    if (name == null) return null
    return {
        ProfileModeration(
            group,
            onAction = { action -> store.open(dialogFor(action), key, name) },
            onManageRoles = {
                onClose()
                model.navigator.openMemberRoles(communityId, userId)
            },
        )
    }
}

/**
 * The community moderation group at the end of someone's sheet in a call: [communityId] is the
 * call's own, never the one whose list is open; null (a DM call) has none. Manage roles closes
 * the sheet ([onClose]).
 */
fun callModerationExtras(
    model: AppModel,
    communityId: String?,
    format: ChatFormat,
    onClose: () -> Unit,
): (@Composable ColumnScope.(VoiceParticipant) -> Unit)? {
    if (communityId == null) return null
    return { person ->
        val key = remember(communityId, person.id) { TargetKey(communityId, person.id) }
        val group = rememberModeration(model, key, format)
        CallModerationGroup(
            group,
            onRetry = model.store::retry,
            onManageRoles = {
                onClose()
                model.navigator.openMemberRoles(communityId, person.id)
            },
            onAction = { action -> model.store.moderation.open(dialogFor(action), key, person.name) },
        )
    }
}

/** What the user may do to [key], read while composed, with Manage roles if they may assign them. */
@Composable
private fun rememberModeration(model: AppModel, key: TargetKey, format: ChatFormat): MemberModerationModel {
    val store = model.store.moderation
    WatchTarget(store, key)
    val targets by store.targets.collectOnMain()
    val admin = rememberCommunityAdmin(model, key.communityId)
    val rights by admin.model.collectOnMain()
    return memberModeration(targets[key], format, assignRoles = rights.rights?.assignRoles == true)
}

/**
 * The long-press sheet on a member's row, while it is open for [communityId]: View profile
 * ([onProfile], with their id) and the moderation rows. Draw it in place of the members sheet.
 */
@Composable
fun MemberActionsHost(model: AppModel, communityId: String, format: ChatFormat, onProfile: (String) -> Unit) {
    val store = model.store.moderation
    val menu by store.menu.collectOnMain()
    val open = menu?.takeIf { it.key.communityId == communityId } ?: return
    WatchTarget(store, open.key)
    val targets by store.targets.collectOnMain()
    val admin = rememberCommunityAdmin(model, communityId)
    val rights by admin.model.collectOnMain()
    MemberActionsSheet(
        open = true,
        name = open.name,
        model = memberModeration(targets[open.key], format, assignRoles = rights.rights?.assignRoles == true),
        onProfile = {
            store.closeMenu()
            onProfile(open.key.userId)
        },
        onAction = { action -> store.open(dialogFor(action), open.key, open.name) },
        onClose = store::closeMenu,
        onRetry = model.store::retry,
        onManageRoles = {
            store.closeMenu()
            model.navigator.openMemberRoles(open.key.communityId, open.key.userId)
        },
    )
}

/** The moderation dialog, over whatever opened it. Draw it after the sheets. */
@Composable
fun ModerationDialogHost(model: AppModel) {
    val store = model.store.moderation
    val dialog by store.dialog.collectOnMain()
    val actions = remember(store) {
        ModerationDialogActions(
            onReason = store::setReason,
            onPermanent = store::setPermanent,
            onSeconds = store::setSeconds,
            onConfirm = store::confirm,
            onCancel = store::cancel,
        )
    }
    ModerationDialog(dialog?.model, actions)
}

/**
 * Settings > Moderation (#1190, part 2), over its store (which lives while the page is on the
 * stack). Unban and Remove open the moderation dialog ([ModerationDialogHost], drawn over every
 * screen): it holds the member, asks for a reason and stays busy until the server answers.
 */
@Composable
fun ModerationSettingsHost(model: AppModel, communityId: String, onBack: () -> Unit) {
    val store = remember(communityId) { model.store.moderationSettings(communityId) }
    DisposableEffect(store) {
        store.open()
        onDispose {}
    }
    val page by store.model.collectOnMain()
    val moderation = model.store.moderation
    val actions = remember(store) {
        ModerationPageActions(
            onTab = store::select,
            onUnban = { moderation.open(ModerationDialogKind.Unban, TargetKey(communityId, it.user.id), it.user.name) },
            onRemoveTimeout = { moderation.open(ModerationDialogKind.RemoveTimeout, TargetKey(communityId, it.user.id), it.user.name) },
            onFilter = store::setFilter,
            onMore = store::more,
            // Core retries what failed; the refresh after it reads the list again.
            onRetry = model.store::retry,
        )
    }
    ModerationSettingsScreen(page, actions, onBack)
}
