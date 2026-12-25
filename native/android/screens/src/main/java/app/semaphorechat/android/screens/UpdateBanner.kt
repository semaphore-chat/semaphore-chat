// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.platform.testTag
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.ConfirmDialog
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.KitText
import app.semaphorechat.android.kit.Card
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant

/**
 * The update as a non-blocking row over the screens: "Update available (0.12.0)" with Update, the
 * download's progress, "Open settings" while Android's install permission is missing, or the
 * failure with Try again. Nothing here starts work; the host wires the buttons to
 * `UpdateController`. [onClose] puts a close button on the row while nothing is under way.
 */
@Composable
fun UpdateBanner(
    state: UpdateState,
    onInstall: (UpdateInfo) -> Unit,
    onOpenSettings: () -> Unit,
    onRetry: () -> Unit,
    modifier: Modifier = Modifier,
    onClose: (() -> Unit)? = null,
) {
    if (state is UpdateState.Idle || state is UpdateState.Checking || state is UpdateState.UpToDate) return
    val update = state.offered
    Card(modifier = modifier.fillMaxWidth().testTag(UpdateBannerTags.BANNER).semantics {
        liveRegion = LiveRegionMode.Polite
    }) {
        Row(verticalAlignment = androidx.compose.ui.Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
            Icon(Icons.Download, size = IconSize.Md)
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
                Text(
                    when (state) {
                        is UpdateState.Available -> UpdateText.available(state.update.version)
                        is UpdateState.Downloading -> UpdateText.downloading(state.received, state.total)
                        is UpdateState.Verifying -> UpdateText.VERIFYING
                        is UpdateState.Installing -> UpdateText.INSTALLING
                        is UpdateState.NeedsPermission -> UpdateText.available(state.update.version)
                        is UpdateState.Failed -> UpdateText.FAILED
                        else -> ""
                    },
                    variant = TextVariant.BodyStrong,
                )
                if (state is UpdateState.Downloading) {
                    UpdateProgressBar(if (state.total > 0) state.received.toFloat() / state.total else 0f)
                }
                if (state is UpdateState.NeedsPermission) {
                    Text(UpdateText.INSTALL_PERMISSION, variant = TextVariant.Meta, tone = TextTone.Secondary)
                }
                if (state is UpdateState.Failed) {
                    Text(state.message, variant = TextVariant.Meta, tone = TextTone.Secondary)
                }
            }
            if (onClose != null && state.closable) {
                IconButton(Icons.X, label = KitText.DISMISS, onClick = onClose, size = ButtonSize.Sm)
            }
        }
        when (state) {
            is UpdateState.Available -> Button(
                UpdateText.UPDATE,
                onClick = { onInstall(state.update) },
                variant = ButtonVariant.Primary,
                fullWidth = true,
                modifier = Modifier.testTag(UpdateBannerTags.ACTION),
            )
            is UpdateState.NeedsPermission -> Button(
                UpdateText.OPEN_SETTINGS,
                onClick = onOpenSettings,
                variant = ButtonVariant.Primary,
                fullWidth = true,
                modifier = Modifier.testTag(UpdateBannerTags.ACTION),
            )
            is UpdateState.Failed -> Button(
                UpdateText.RETRY,
                onClick = onRetry,
                variant = ButtonVariant.Soft,
                fullWidth = true,
                modifier = Modifier.testTag(UpdateBannerTags.ACTION),
            )
            else -> Unit
        }
        if (state is UpdateState.Failed && update == null) {
            Text(UpdateText.CHECK_RELEASE_PAGE, variant = TextVariant.Meta, tone = TextTone.Dim)
        }
    }
}

/** The release [UpdateState] is about, if it names one. */
val UpdateState.offered: UpdateInfo?
    get() = when (this) {
        is UpdateState.Available -> update
        is UpdateState.Downloading -> update
        is UpdateState.Verifying -> update
        is UpdateState.Installing -> update
        is UpdateState.NeedsPermission -> update
        is UpdateState.Failed -> update
        UpdateState.Idle, UpdateState.Checking, UpdateState.UpToDate -> null
    }

/** A row waiting for the user can be closed; a download or install under way cannot. */
private val UpdateState.closable: Boolean
    get() = this is UpdateState.Available || this is UpdateState.NeedsPermission || this is UpdateState.Failed

/**
 * Whether the update row shows: never during a call (installing ends it), and not for a version
 * the user closed ([dismissed]) unless its download or install is under way.
 */
fun updateRowShown(state: UpdateState, dismissed: String?, inCall: Boolean): Boolean =
    !inCall && !(state.closable && dismissed != null && state.offered?.version == dismissed)

object UpdateBannerTags {
    const val BANNER = "update-banner"
    const val ACTION = "update-banner-action"
}

/** Asked before an install ends the process while an upload is still running. */
@Composable
fun UpdateUploadDialog(open: Boolean, onInstall: () -> Unit, onCancel: () -> Unit) {
    ConfirmDialog(
        open = open,
        title = UpdateText.INSTALL_TITLE,
        description = UpdateText.UPLOAD_RUNNING,
        confirmLabel = UpdateText.INSTALL,
        onConfirm = onInstall,
        onCancel = onCancel,
    )
}
