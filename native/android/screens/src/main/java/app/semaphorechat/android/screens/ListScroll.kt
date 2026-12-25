// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.snapshotFlow
import kotlinx.coroutines.flow.first

/**
 * Scrolls to [index] and returns once the list is laid out there. `scrollToItem` measures the list
 * at once, which Compose refuses while it is measuring: a Compose test rule starts effects right
 * there (#1717). This leaves it to the list's next measure, before anything more is drawn. A list
 * that is being scrolled still goes through `scrollToItem`, which gives way to a finger.
 */
internal suspend fun LazyListState.goTo(index: Int, offset: Int = 0) {
    if (isScrollInProgress) return scrollToItem(index, offset)
    val before = layoutInfo
    requestScrollToItem(index, offset)
    snapshotFlow { layoutInfo }.first { it !== before }
}
