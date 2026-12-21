// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.layout

import androidx.compose.foundation.focusable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Constraints
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.SurfacePadding

/** Which pane a phone shows. */
enum class PhonePane { Left, Centre }

/**
 * Whether the pane is beside its list (Compact and Wide), so a screen header can hide its Back
 * arrow. False on a phone and outside the template.
 */
val LocalDetailBeside = staticCompositionLocalOf { false }

/**
 * The chat screen (the web/desktop `ThreeIslands`, design/guide/layouts.md "Three islands"):
 *
 * - Wide and Compact: a left column (the dock above the left island, the call slot under it)
 *   beside the centre island, gutters `layout.gutter`.
 * - Phone: the shown pane fills the frame, then the call slot, then the dock as the bottom bar.
 *   The hidden pane stays composed but is not measured or placed, so its remembered state
 *   (scroll, fields) survives and nothing in it can be reached or focused. When the pane holding
 *   focus is hidden, focus moves to the pane now shown.
 *
 * The left island is a navigation landmark named [leftLabel], the centre the main named
 * [centreLabel]. Each content is placed inside an [Island]: the left padded (`md`), the centre
 * with no padding of its own. Render inside a `KitRoot`.
 */
@Composable
fun ThreeIslands(
    left: @Composable () -> Unit,
    leftLabel: String,
    centre: @Composable () -> Unit,
    centreLabel: String,
    dock: (@Composable () -> Unit)? = null,
    callSlot: (@Composable () -> Unit)? = null,
    phonePane: PhonePane = PhonePane.Centre,
    modifier: Modifier = Modifier,
) {
    val phone = LocalWidthRange.current == WidthRange.Phone
    val leftShown = !phone || phonePane == PhonePane.Left
    val centreShown = !phone || phonePane == PhonePane.Centre
    val target = if (phone && phonePane == PhonePane.Left) 0 else 1
    val focus = rememberPaneFocus(listOf(leftShown, centreShown), target)
    Layout(
        modifier = modifier.fillMaxSize().safeDrawingPadding().padding(Tokens.Layout.Gutter),
        content = {
            Slot(dock)
            PaneHost(shown = leftShown, label = leftLabel, focus = focus, index = 0) {
                Island(modifier = Modifier.fillMaxSize(), padding = SurfacePadding.Md) { left() }
            }
            Slot(callSlot)
            PaneHost(shown = centreShown, label = centreLabel, focus = focus, index = 1) {
                CompositionLocalProvider(LocalDetailBeside provides !phone) {
                    Island(modifier = Modifier.fillMaxSize(), padding = SurfacePadding.None) { centre() }
                }
            }
        },
    ) { measurables, constraints ->
        val dockMeasurable = measurables[0]
        val leftMeasurable = measurables[1]
        val callMeasurable = measurables[2]
        val centreMeasurable = measurables[3]
        val gutter = Tokens.Layout.Gutter.roundToPx()
        val dockHeight = Tokens.Layout.Dock.roundToPx()
        val leftWidth = Tokens.Layout.LeftColumn.roundToPx()
        val totalWidth = if (constraints.hasBoundedWidth) constraints.maxWidth else constraints.minWidth
        val totalHeight = if (constraints.hasBoundedHeight) constraints.maxHeight else constraints.minHeight
        if (phone) {
            val call = callSlot?.let {
                callMeasurable.measure(
                    Constraints(minWidth = totalWidth, maxWidth = totalWidth, minHeight = 0, maxHeight = totalHeight),
                )
            }
            val dockBar = dock?.let {
                dockMeasurable.measure(
                    Constraints(minWidth = totalWidth, maxWidth = totalWidth, minHeight = dockHeight, maxHeight = dockHeight),
                )
            }
            val gaps = gutter * ((if (call != null) 1 else 0) + (if (dockBar != null) 1 else 0))
            val paneHeight = (totalHeight - (call?.height ?: 0) - (dockBar?.height ?: 0) - gaps).coerceAtLeast(0)
            val shown = if (phonePane == PhonePane.Left) leftMeasurable else centreMeasurable
            val pane = shown.measure(
                Constraints(minWidth = totalWidth, maxWidth = totalWidth, minHeight = paneHeight, maxHeight = paneHeight),
            )
            layout(totalWidth, totalHeight) {
                pane.placeRelative(0, 0)
                var y = paneHeight
                if (call != null) {
                    y += gutter
                    call.placeRelative(0, y)
                    y += call.height
                }
                if (dockBar != null) {
                    y += gutter
                    dockBar.placeRelative(0, y)
                }
            }
        } else {
            val call = callSlot?.let {
                callMeasurable.measure(
                    Constraints(minWidth = leftWidth, maxWidth = leftWidth, minHeight = 0, maxHeight = totalHeight),
                )
            }
            val dockBar = dock?.let {
                dockMeasurable.measure(
                    Constraints(minWidth = leftWidth, maxWidth = leftWidth, minHeight = dockHeight, maxHeight = dockHeight),
                )
            }
            val gaps = gutter * ((if (dockBar != null) 1 else 0) + (if (call != null) 1 else 0))
            val leftHeight = (totalHeight - (dockBar?.height ?: 0) - (call?.height ?: 0) - gaps).coerceAtLeast(0)
            val leftPane = leftMeasurable.measure(
                Constraints(minWidth = leftWidth, maxWidth = leftWidth, minHeight = leftHeight, maxHeight = leftHeight),
            )
            val centreWidth = (totalWidth - leftWidth - gutter).coerceAtLeast(0)
            val centrePane = centreMeasurable.measure(
                Constraints(minWidth = centreWidth, maxWidth = centreWidth, minHeight = totalHeight, maxHeight = totalHeight),
            )
            layout(totalWidth, totalHeight) {
                var y = 0
                if (dockBar != null) {
                    dockBar.placeRelative(0, 0)
                    y += dockBar.height + gutter
                }
                leftPane.placeRelative(0, y)
                y += leftHeight
                if (call != null) {
                    y += gutter
                    call.placeRelative(0, y)
                }
                centrePane.placeRelative(leftWidth + gutter, 0)
            }
        }
    }
}

/** An optional slot; when absent it composes nothing and its measurable is never measured. */
@Composable
internal fun Slot(content: (@Composable () -> Unit)?) {
    Box(Modifier.fillMaxWidth(), propagateMinConstraints = true) { content?.invoke() }
}

/** Focus tracking for the panes: focus moves when the pane holding it stops being shown. */
@Stable
internal class PaneFocus(count: Int) {
    val requesters = List(count) { FocusRequester() }
    val hasFocus = BooleanArray(count)
    var moveTo by mutableStateOf<Int?>(null)
    var onFocus: (Int, Boolean) -> Unit = { _, _ -> }
}

@Composable
internal fun rememberPaneFocus(shown: List<Boolean>, target: Int): PaneFocus {
    val state = remember { PaneFocus(shown.size) }
    val holder = shown.indices.firstOrNull { state.hasFocus[it] }
    val shownKey = shown.joinToString(separator = "") { if (it) "1" else "0" }
    LaunchedEffect(shownKey, target) {
        if (holder != null && !shown[holder]) {
            withFrameNanos { }
            runCatching { state.requesters[target].requestFocus() }
        }
    }
    LaunchedEffect(state.moveTo) {
        val to = state.moveTo ?: return@LaunchedEffect
        withFrameNanos { }
        runCatching { state.requesters[to].requestFocus() }
        state.moveTo = null
    }
    state.onFocus = { index, focused ->
        state.hasFocus[index] = focused
        if (focused && !shown[index]) state.moveTo = target
    }
    return state
}

/**
 * One pane: shown, or kept composed but not measured or placed, invisible to screen readers,
 * unable to take touch or focus. Its content is always invoked at the same composition position,
 * so `remember` state and lazy-list scroll survive phone/compact switches.
 */
@Composable
internal fun PaneHost(
    shown: Boolean,
    label: String,
    focus: PaneFocus,
    index: Int,
    content: @Composable () -> Unit,
) {
    val interaction = remember { MutableInteractionSource() }
    val semantics = if (shown) {
        Modifier.semantics { paneTitle = label }
    } else {
        Modifier.clearAndSetSemantics { }
    }
    Layout(
        modifier = Modifier
            .then(semantics)
            .focusRequester(focus.requesters[index])
            .focusProperties { canFocus = shown }
            .onFocusChanged { focus.onFocus(index, it.hasFocus) }
            .focusable(enabled = shown, interactionSource = interaction),
        content = { Box(Modifier.fillMaxSize()) { content() } },
    ) { measurables, constraints ->
        if (!shown) {
            layout(0, 0) { }
        } else {
            val placeable = measurables.single().measure(constraints)
            layout(placeable.width, placeable.height) { placeable.placeRelative(0, 0) }
        }
    }
}
