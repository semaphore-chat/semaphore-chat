// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import android.view.accessibility.AccessibilityManager
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.changedToUpIgnoreConsumed
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.util.fastFirstOrNull

/** What a screen reader says its double tap does on a press-and-hold button: it toggles. */
internal fun holdClickLabel(held: Boolean): String = if (held) KitText.STOP_TALKING else KitText.START_TALKING

/**
 * Press-and-hold, for push to talk: [onHold] gets true when the first finger goes down and false
 * when that finger lifts, wherever it is by then: sliding off the button keeps the hold, and no
 * scroll or swipe behind it takes the finger over. A cancelled gesture, the button being disabled
 * or leaving the screen releases too.
 *
 * A short vibration marks the open and the close, as [held] says them: a press the caller does not
 * take (a rejoining call) is silent. It goes through Compose's [LocalHapticFeedback], so the
 * phone's touch feedback setting decides. None while a screen reader explores by touch: it has its
 * own feedback and says the state.
 */
@Composable
internal fun Modifier.holdGesture(enabled: Boolean, held: Boolean, onHold: (Boolean) -> Unit): Modifier {
    val latestHold = rememberUpdatedState(onHold)
    val haptics = rememberUpdatedState(LocalHapticFeedback.current)
    val context = LocalContext.current
    val accessibility = context.getSystemService(AccessibilityManager::class.java)
    val was = remember { booleanArrayOf(held) }
    LaunchedEffect(held) {
        if (was[0] == held) return@LaunchedEffect
        was[0] = held
        if (accessibility?.isTouchExplorationEnabled != true) {
            haptics.value.performHapticFeedback(HapticFeedbackType.VirtualKey)
        }
    }
    // The bar leaving the screen is a release too: the mic must not stay open behind it.
    DisposableEffect(Unit) { onDispose { latestHold.value(false) } }
    return pointerInput(enabled) {
        if (!enabled) return@pointerInput
        awaitEachGesture {
            val finger = awaitFirstDown(requireUnconsumed = false)
            finger.consume()
            latestHold.value(true)
            try {
                do {
                    val change = awaitPointerEvent().changes.fastFirstOrNull { it.id == finger.id }
                    // A cancel arrives as a consumed "up", so consumption is not looked at.
                    val lifted = change == null || change.changedToUpIgnoreConsumed() || !change.pressed
                    change?.consume()
                } while (!lifted)
            } finally {
                latestHold.value(false)
            }
        }
    }
}
