// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.EntranceSoundSheet

/**
 * The "Entrance sound" sheet of the server on screen, opened from the community menu or the call's
 * soundboard. Its preview stops when the app goes to the background or the sheet leaves the screen.
 * The sheet closes when the server on screen changes ([model] replaced).
 */
@Composable
fun EntranceSoundHost(model: AppModel) {
    // Another server's model in this one's place: its sheet doesn't wait for a way back.
    val now = rememberUpdatedState(model)
    DisposableEffect(model) { onDispose { if (now.value !== model) model.store.closeEntranceSound() } }
    val open by model.store.entranceSound.collectOnMain()
    val store = open ?: return
    val page by store.model.collectOnMain()
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { store.stopPreview() }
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
