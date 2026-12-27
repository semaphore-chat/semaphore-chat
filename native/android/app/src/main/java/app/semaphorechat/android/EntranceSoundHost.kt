// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.lifecycle.Lifecycle
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.EntranceSoundSheet

/**
 * The "Entrance sound" sheet of the server on screen, opened from the community menu or the call's
 * soundboard. Its preview stops when the app goes to the background or the sheet leaves the screen.
 */
@Composable
fun EntranceSoundHost(model: AppModel) {
    val open by model.store.entranceSound.collectOnMain()
    val store = open ?: return
    val page by store.model.collectOnMain()
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    val started = lifecycle.currentStateFlow.collectOnMain().value.isAtLeast(Lifecycle.State.STARTED)
    LaunchedEffect(started) { if (!started) store.stopPreview() }
    DisposableEffect(store) { onDispose { store.stopPreview() } }
    EntranceSoundSheet(
        page,
        onPick = store::pick,
        onPreview = store::togglePreview,
        // Core retries what failed; the refresh after it reads the view again.
        onRetry = model.store::retry,
        onClose = model.store::closeEntranceSound,
    )
}
