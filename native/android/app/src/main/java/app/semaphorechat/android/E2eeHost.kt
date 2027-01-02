// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import app.semaphorechat.android.kit.LocalSheetWatch
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.E2eeActions
import app.semaphorechat.android.screens.E2eeDialog
import app.semaphorechat.android.screens.E2eeSecret
import app.semaphorechat.android.screens.E2eeStartStage
import app.semaphorechat.android.screens.E2eeNotices
import app.semaphorechat.android.screens.E2eeQuestionDialog
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SettingsSection
import kotlinx.coroutines.delay

/** How long a notice that is no warning stays while the app is on screen. */
internal const val E2EE_NOTICE_MS = 8_000L

internal fun e2eeActions(store: E2eeStore, onCopyKey: (E2eeSecret) -> Unit = {}) = E2eeActions(
    onCopyKey = onCopyKey,
    onAnswer = store::answer,
    onSendOlder = store::sendOlder,
    onRemove = store::remove,
    onWay = store::way,
    onRetry = store::retry,
    onOlderSeen = { store.olderSeen() },
    onClose = store::close,
    onRecover = store::submitKey,
    onChoose = store::choose,
    onRemoveAndRecover = store::removeAndRecover,
    onStartOver = store::submitPassword,
    onSetUp = store::setUpAgain,
    onUseServerDevices = store::useServerDevices,
    onYes = store::yes,
    onNo = store::no,
    onCloseQuestion = { device, revision -> store.closeQuestion(device, revision) },
    onOlder = store::setOlder,
    onRecovery = store::recovery,
    onMakeKey = store::makeKey,
    onWroteKey = store::wroteKey,
    onBackToKey = store::backToKey,
    onConfirmKey = store::confirmKey,
    onRemoveKey = store::removeKey,
)

/** To the clipboard, marked sensitive: Android's preview and keyboards don't show it. */
internal fun copyRecoveryKey(context: Context, key: E2eeSecret, copied: String) =
    copyToClipboard(context, "recovery key", key.reveal(), copied, sensitive = true)

/**
 * Whether the question may be up. It waits for any open sheet, dialog, shared screen or picture,
 * and for a call's pages. By itself it also waits out a call and a ring; the person's own "Answer"
 * does not.
 */
internal fun e2eeQuestionShown(route: Route, asked: Boolean, inCall: Boolean, ringing: Boolean, covered: Boolean): Boolean =
    route !is Route.Voice && route !is Route.DmCall && !covered && (asked || (!inCall && !ringing))

/** "New sign-in. Is this you?", over whatever screen is open. Nothing while the server has encrypted chats off. */
@Composable
fun E2eeQuestionHost(model: AppModel, route: Route, inCall: Boolean, ringing: Boolean) =
    E2eeQuestionHost(model.store.e2ee, route, inCall, ringing)

@Composable
internal fun E2eeQuestionHost(store: E2eeStore, route: Route, inCall: Boolean, ringing: Boolean) {
    val ui by store.ui.collectOnMain()
    val watch = LocalSheetWatch.current
    val asking = ui.asking ?: return
    // Not drawn while it waits, so it takes no focus, keyboard or Back.
    val covered = watch != null && (watch.covering || watch.dialogs > 0 || watch.fullscreen > 0)
    if (!e2eeQuestionShown(route, ui.asked, inCall, ringing, covered)) return
    E2eeQuestionDialog(asking, ui.guardMs, remember(store) { e2eeActions(store) })
}

/** No screenshot, and a blank Recents thumbnail, while a recovery key or a password may be on screen. */
@Composable
internal fun E2eeSecureWindow(dialog: E2eeDialog?) = SecureWindow(
    dialog is E2eeDialog.Recover ||
        // Already while the key is made, so the flag is there when it is first drawn.
        dialog == E2eeDialog.KeyMaking || dialog is E2eeDialog.KeyShown || dialog is E2eeDialog.KeyCheck ||
        (dialog as? E2eeDialog.StartOver)?.stage is E2eeStartStage.Password,
)

/** Core's notices and how a tap went, among the app-wide rows. */
@Composable
internal fun E2eeNoticeRows(model: AppModel) {
    val store = model.store.e2ee
    val ui by store.ui.collectOnMain()
    val owner = LocalLifecycleOwner.current
    ui.notices.filter { !it.danger }.forEach { notice ->
        key(notice.key) {
            LaunchedEffect(notice.key, owner) {
                owner.lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
                    delay(E2EE_NOTICE_MS)
                    store.dismiss(notice.key)
                }
            }
        }
    }
    E2eeNotices(
        ui.notices,
        ui.said,
        onSee = { key ->
            store.dismiss(key)
            model.openSettings()
            model.openSettingsSection(SettingsSection.Sessions)
        },
        onDismiss = store::dismiss,
        onSaidClose = store::closeSaid,
    )
}
