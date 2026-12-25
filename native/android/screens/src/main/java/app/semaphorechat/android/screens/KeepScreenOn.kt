// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.ui.platform.LocalView

/**
 * Keeps the screen on while [on] and composed: a call page showing video, which nobody touches.
 * It sets the view's own flag, so it leaves alone the window flag a fullscreen share uses.
 */
@Composable
fun KeepScreenOn(on: Boolean) {
    if (!on) return
    val view = LocalView.current
    DisposableEffect(view) {
        view.keepScreenOn = true
        onDispose { view.keepScreenOn = false }
    }
}
