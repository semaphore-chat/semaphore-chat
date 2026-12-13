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
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.MemberActionsSheet
import app.semaphorechat.android.screens.ModerationDialog
import app.semaphorechat.android.screens.ModerationDialogActions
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
 * or before the profile's [name] is known). Each action opens its dialog ([ModerationDialogHost]).
 */
@Composable
fun profileModerationSlot(
    model: AppModel,
    communityId: String?,
    userId: String,
    name: String?,
    format: ChatFormat,
): (@Composable ColumnScope.() -> Unit)? {
    if (communityId == null) return null
    val store = model.store.moderation
    val key = remember(communityId, userId) { TargetKey(communityId, userId) }
    WatchTarget(store, key)
    val targets by store.targets.collectOnMain()
    val group = memberModeration(targets[key], format)
    if (name == null) return null
    return { ProfileModeration(group) { action -> store.open(dialogFor(action), key, name) } }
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
    MemberActionsSheet(
        open = true,
        name = open.name,
        model = memberModeration(targets[open.key], format),
        onProfile = {
            store.closeMenu()
            onProfile(open.key.userId)
        },
        onAction = { action -> store.open(dialogFor(action), open.key, open.name) },
        onClose = store::closeMenu,
        onRetry = model.store::retry,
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
