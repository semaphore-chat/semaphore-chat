// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints

/**
 * Keeps [content] composed at its last size, and undrawn, while [frozen]: the app behind the
 * call's small window stays as it was (page, sheets, scroll, fullscreen) instead of laying out
 * for a window 200 dp wide.
 */
@Composable
internal fun FrozenWhile(frozen: Boolean, content: @Composable () -> Unit) {
    // Not state: only the measure pass reads and writes it.
    val last = remember { arrayOfNulls<Constraints>(1) }
    // Out of the semantics tree too: nothing there can be seen or reached.
    val hidden = if (frozen) Modifier.clearAndSetSemantics {} else Modifier
    Layout(content, hidden) { measurables, constraints ->
        if (!frozen) last[0] = constraints
        // Empty when the activity was recreated in the window; nothing is drawn then anyway.
        val size = last[0] ?: constraints
        val placeables = measurables.map { it.measure(size) }
        layout(constraints.maxWidth, constraints.maxHeight) {
            if (!frozen) placeables.forEach { it.place(0, 0) }
        }
    }
}
