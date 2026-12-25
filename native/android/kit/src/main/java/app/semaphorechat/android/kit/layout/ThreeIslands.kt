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
import app.semaphorechat.android.kit.IslandFrame
import app.semaphorechat.android.kit.SurfacePadding

/** Which pane a phone shows. */
enum class PhonePane { Left, Centre }

/**
 * Whether the pane is beside its list (Compact and Wide), so a screen header can hide its Back
 * arrow. False on a phone and outside the template.
 */
val LocalDetailBeside = staticCompositionLocalOf { false }

/**
 * Whether the content is inside one of [ThreeIslands]'s panes: the template has drawn the island
 * and the safe-area and gutter padding, so a screen leaves its own frame out. False on a phone's
 * centre pane that asked to be bare, and outside the template (a screen drawn alone).
 */
val LocalInPane = staticCompositionLocalOf { false }

/**
 * The chat screen (the web/desktop `ThreeIslands`, design/guide/layouts.md "Three islands"):
 *
 * - Wide and Compact: a left column (the dock above the left island, the call slot under it)
 *   beside the centre island, gutters `layout.gutter`.
 * - Wide only: [right], when there is one, is a third island (`layout.rightColumn`) beside the
 *   centre, the complementary landmark named [rightLabel]. Below Wide it is not composed: the
 *   screen shows that content as a Sheet of its own.
 * - Phone: the shown pane fills the frame, then the call slot, then the dock as the bottom bar.
 *   The hidden pane stays composed but is not measured or placed, so its remembered state
 *   (scroll, fields) survives and nothing in it can be reached or focused.
 *
 * Focus follows a hidden pane like the web's `useFollowFocus`: when the pane holding focus is
 * hidden, or content in a hidden pane asks for focus (a field in a lazily composed row, say),
 * focus goes to the shown pane, unless something in it took focus itself. It goes to the pane and
 * not to a field in it: a field would open the keyboard on every switch. A pane container is not a
 * tab stop: it can take focus only while this layout moves focus to it (or while it holds it), so
 * a hardware keyboard's Next goes to real content.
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
    /**
     * A phone showing the centre draws it bare: no island, no gutter, no dock and no call slot,
     * so each screen draws its own frame, as it does when it is the whole window. The centre keeps
     * its composition position, so a width change does not reset it.
     */
    phoneCentreBare: Boolean = false,
    /**
     * Whether the shown pane is a named landmark on a phone too. False keeps a phone's semantics
     * as they were before the two-pane template (its list or detail is the whole screen).
     */
    phonePaneTitles: Boolean = true,
    right: (@Composable () -> Unit)? = null,
    rightLabel: String = "",
) {
    val rightShown = right != null && LocalWidthRange.current == WidthRange.Wide
    val phone = LocalWidthRange.current == WidthRange.Phone
    val bare = phone && phoneCentreBare && phonePane == PhonePane.Centre
    val leftShown = !phone || phonePane == PhonePane.Left
    val centreShown = !phone || phonePane == PhonePane.Centre
    val target = if (phone && phonePane == PhonePane.Left) 0 else 1
    val focus = rememberPaneFocus(listOf(leftShown, centreShown, rightShown), target)
    Layout(
        modifier = modifier.fillMaxSize().then(
            if (bare) Modifier else Modifier.safeDrawingPadding().padding(Tokens.Layout.Gutter),
        ),
        content = {
            Slot(dock)
            PaneHost(shown = leftShown, label = if (phone && !phonePaneTitles) null else leftLabel, focus = focus, index = 0) {
                Island(modifier = Modifier.fillMaxSize(), padding = SurfacePadding.Md) {
                    // A Box: a pane's siblings (its dialogs) stack, not queue in the island's column.
                    Box(Modifier.fillMaxSize()) { CompositionLocalProvider(LocalInPane provides true) { left() } }
                }
            }
            Slot(callSlot)
            PaneHost(shown = centreShown, label = if (phone && !phonePaneTitles) null else centreLabel, focus = focus, index = 1) {
                IslandFrame(framed = !bare, modifier = Modifier.fillMaxSize(), padding = SurfacePadding.None) {
                    CompositionLocalProvider(LocalInPane provides !bare, LocalDetailBeside provides !phone) {
                        Box(Modifier.fillMaxSize()) { centre() }
                    }
                }
            }
            // Last, so it is after the centre in reading and focus order.
            if (right != null && rightShown) {
                PaneHost(shown = true, label = rightLabel, focus = focus, index = 2) {
                    Island(modifier = Modifier.fillMaxSize(), padding = SurfacePadding.None) {
                        Box(Modifier.fillMaxSize()) { CompositionLocalProvider(LocalInPane provides true) { right() } }
                    }
                }
            } else {
                Slot(null)
            }
        },
    ) { measurables, constraints ->
        val dockMeasurable = measurables[0]
        val leftMeasurable = measurables[1]
        val callMeasurable = measurables[2]
        val centreMeasurable = measurables[3]
        val rightMeasurable = measurables[4]
        val gutter = Tokens.Layout.Gutter.roundToPx()
        val dockHeight = Tokens.Layout.Dock.roundToPx()
        val leftWidth = Tokens.Layout.LeftColumn.roundToPx()
        val totalWidth = if (constraints.hasBoundedWidth) constraints.maxWidth else constraints.minWidth
        val totalHeight = if (constraints.hasBoundedHeight) constraints.maxHeight else constraints.minHeight
        if (phone) {
            val dockBar = dock?.takeIf { !bare }?.let {
                val height = minOf(dockHeight, totalHeight)
                dockMeasurable.measure(
                    Constraints(minWidth = totalWidth, maxWidth = totalWidth, minHeight = height, maxHeight = height),
                )
            }
            val gaps = gutter * ((if (callSlot != null && !bare) 1 else 0) + (if (dockBar != null) 1 else 0))
            val call = callSlot?.takeIf { !bare }?.let {
                val maxHeight = (totalHeight - (dockBar?.height ?: 0) - gaps).coerceAtLeast(0)
                callMeasurable.measure(
                    Constraints(minWidth = totalWidth, maxWidth = totalWidth, minHeight = 0, maxHeight = maxHeight),
                )
            }
            val paneHeight = (totalHeight - (dockBar?.height ?: 0) - (call?.height ?: 0) - gaps).coerceAtLeast(0)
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
            val dockBar = dock?.let {
                val height = minOf(dockHeight, totalHeight)
                dockMeasurable.measure(
                    Constraints(minWidth = leftWidth, maxWidth = leftWidth, minHeight = height, maxHeight = height),
                )
            }
            val gaps = gutter * ((if (dockBar != null) 1 else 0) + (if (callSlot != null) 1 else 0))
            val call = callSlot?.let {
                val maxHeight = (totalHeight - (dockBar?.height ?: 0) - gaps).coerceAtLeast(0)
                callMeasurable.measure(
                    Constraints(minWidth = leftWidth, maxWidth = leftWidth, minHeight = 0, maxHeight = maxHeight),
                )
            }
            val leftHeight = (totalHeight - (dockBar?.height ?: 0) - (call?.height ?: 0) - gaps).coerceAtLeast(0)
            val leftPane = leftMeasurable.measure(
                Constraints(minWidth = leftWidth, maxWidth = leftWidth, minHeight = leftHeight, maxHeight = leftHeight),
            )
            val rightWidth = if (rightShown) Tokens.Layout.RightColumn.roundToPx() else 0
            val rightSpace = if (rightShown) rightWidth + gutter else 0
            val centreWidth = (totalWidth - leftWidth - gutter - rightSpace).coerceAtLeast(0)
            val centrePane = centreMeasurable.measure(
                Constraints(minWidth = centreWidth, maxWidth = centreWidth, minHeight = totalHeight, maxHeight = totalHeight),
            )
            val rightPane = if (rightShown) {
                rightMeasurable.measure(
                    Constraints(minWidth = rightWidth, maxWidth = rightWidth, minHeight = totalHeight, maxHeight = totalHeight),
                )
            } else {
                null
            }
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
                rightPane?.placeRelative(totalWidth - rightWidth, 0)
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
    val hasFocus = List(count) { mutableStateOf(false) }
    /** True while this layout is moving focus to the pane, until the pane loses focus. */
    val moving = List(count) { mutableStateOf(false) }
    var moveTo by mutableStateOf<Int?>(null)
    var onFocus: (Int, Boolean) -> Unit = { _, _ -> }
}

@Composable
internal fun rememberPaneFocus(shown: List<Boolean>, target: Int): PaneFocus {
    val state = remember { PaneFocus(shown.size) }
    val holder = shown.indices.firstOrNull { state.hasFocus[it].value }
    val shownKey = shown.joinToString(separator = "") { if (it) "1" else "0" }
    fun requestPane(to: Int) {
        if (to !in shown.indices || !shown[to] || state.hasFocus[to].value) return
        state.moving[to].value = true
        val focused = runCatching { state.requesters[to].requestFocus() }.getOrDefault(false)
        if (!focused) state.moving[to].value = false
    }
    LaunchedEffect(shownKey, target) {
        if (holder != null && !shown[holder]) {
            withFrameNanos { }
            requestPane(target)
        }
    }
    LaunchedEffect(state.moveTo) {
        val to = state.moveTo ?: return@LaunchedEffect
        withFrameNanos { }
        requestPane(to)
        state.moveTo = null
    }
    state.onFocus = { index, focused ->
        state.hasFocus[index].value = focused
        if (!focused) state.moving[index].value = false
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
    label: String?,
    focus: PaneFocus,
    index: Int,
    content: @Composable () -> Unit,
) {
    val interaction = remember { MutableInteractionSource() }
    val semantics = when {
        !shown -> Modifier.clearAndSetSemantics { }
        label != null -> Modifier.semantics { paneTitle = label }
        else -> Modifier
    }
    Layout(
        modifier = Modifier
            .then(semantics)
            .focusRequester(focus.requesters[index])
            // Kept while it holds focus, though hidden: dropped before the shown pane has taken it,
            // focus would be nowhere for a frame, and Android may then give it to the first field.
            .focusProperties { canFocus = focus.moving[index].value || focus.hasFocus[index].value }
            .onFocusChanged { focus.onFocus(index, it.hasFocus) }
            .focusable(enabled = shown || focus.hasFocus[index].value, interactionSource = interaction),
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
