// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.layout

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Island
import app.semaphorechat.android.kit.OverlayFrame
import app.semaphorechat.android.kit.SurfacePadding

/**
 * The settings screen (the web/desktop `SettingsLayout`, design/guide/layouts.md "Settings with
 * side navigation"): sections on the left, the section on the right.
 *
 * - Wide and Compact: a nav island (`layout.leftColumn` wide, named [navLabel]) beside the
 *   content island (named [contentLabel]), with the call slot under the nav island. Android
 *   leaves out the template's dock at every width: settings are a screen over the app.
 * - Phone: one pane ([phonePane]: [PhonePane.Left] for the nav, [PhonePane.Centre] for the
 *   content), then the call slot. The hidden pane stays composed but is not measured or placed,
 *   so a half-edited form survives; it is invisible to screen readers and cannot take focus.
 *
 * Focus follows a hidden pane as in [ThreeIslands]: it goes to the shown pane, unless something in
 * it took focus itself. A hidden pane never keeps focus, even when something inside it asks for
 * it. A pane container is not a tab stop.
 *
 * Render inside a `KitRoot`.
 */
@Composable
fun SettingsLayout(
    nav: @Composable () -> Unit,
    navLabel: String,
    content: @Composable () -> Unit,
    contentLabel: String,
    callSlot: (@Composable () -> Unit)? = null,
    phonePane: PhonePane = PhonePane.Left,
    modifier: Modifier = Modifier,
    /**
     * A phone showing the content draws it bare, as [ThreeIslands]' centre: the section draws its
     * own frame, as it does as the whole window. The content keeps its composition position.
     */
    phoneContentBare: Boolean = false,
    /** Whether the shown pane is a named landmark on a phone too (false keeps a phone's semantics as they were). */
    phonePaneTitles: Boolean = true,
) {
    // Over the whole frame: a page's sheets and dialogs cover both panes, the call slot and the
    // gutters, not the island of the pane that asked.
    OverlayFrame {
        SettingsPanes(nav, navLabel, content, contentLabel, callSlot, phonePane, modifier, phoneContentBare, phonePaneTitles)
    }
}

@Composable
private fun SettingsPanes(
    nav: @Composable () -> Unit,
    navLabel: String,
    content: @Composable () -> Unit,
    contentLabel: String,
    callSlot: (@Composable () -> Unit)? = null,
    phonePane: PhonePane = PhonePane.Left,
    modifier: Modifier = Modifier,
    phoneContentBare: Boolean = false,
    phonePaneTitles: Boolean = true,
) {
    val phone = LocalWidthRange.current == WidthRange.Phone
    val bare = phone && phoneContentBare && phonePane == PhonePane.Centre
    val inPane by rememberUpdatedState(!bare)
    val beside by rememberUpdatedState(!phone)
    val contentBody by rememberUpdatedState(content)
    val movableContent = remember {
        movableContentOf {
            CompositionLocalProvider(LocalInPane provides inPane, LocalDetailBeside provides beside) { contentBody() }
        }
    }
    val navShown = !phone || phonePane == PhonePane.Left
    val contentShown = !phone || phonePane == PhonePane.Centre
    val target = if (phone && phonePane == PhonePane.Left) 0 else 1
    val focus = rememberPaneFocus(listOf(navShown, contentShown), target)
    Layout(
        modifier = modifier.fillMaxSize().then(
            if (bare) Modifier else Modifier.safeDrawingPadding().padding(Tokens.Layout.Gutter),
        ),
        content = {
            PaneHost(shown = navShown, label = if (phone && !phonePaneTitles) null else navLabel, focus = focus, index = 0) {
                Island(modifier = Modifier.fillMaxSize(), padding = SurfacePadding.Md) {
                    // A Box: a page's siblings (its dialogs) stack, not queue in the island's column.
                    Box(Modifier.fillMaxSize()) { CompositionLocalProvider(LocalInPane provides true) { nav() } }
                }
            }
            Slot(callSlot)
            PaneHost(shown = contentShown, label = if (phone && !phonePaneTitles) null else contentLabel, focus = focus, index = 1) {
                if (bare) {
                    movableContent()
                } else {
                    Island(modifier = Modifier.fillMaxSize(), padding = SurfacePadding.None) { Box(Modifier.fillMaxSize()) { movableContent() } }
                }
            }
        },
    ) { measurables, constraints ->
        val navMeasurable = measurables[0]
        val callMeasurable = measurables[1]
        val contentMeasurable = measurables[2]
        val gutter = Tokens.Layout.Gutter.roundToPx()
        val navWidth = Tokens.Layout.LeftColumn.roundToPx()
        val totalWidth = if (constraints.hasBoundedWidth) constraints.maxWidth else constraints.minWidth
        val totalHeight = if (constraints.hasBoundedHeight) constraints.maxHeight else constraints.minHeight
        if (phone) {
            val gap = if (callSlot != null) gutter else 0
            val call = callSlot?.let {
                val maxHeight = (totalHeight - gap).coerceAtLeast(0)
                callMeasurable.measure(
                    Constraints(minWidth = totalWidth, maxWidth = totalWidth, minHeight = 0, maxHeight = maxHeight),
                )
            }
            val paneHeight = (totalHeight - (call?.height ?: 0) - gap).coerceAtLeast(0)
            val shown = if (phonePane == PhonePane.Left) navMeasurable else contentMeasurable
            val pane = shown.measure(
                Constraints(minWidth = totalWidth, maxWidth = totalWidth, minHeight = paneHeight, maxHeight = paneHeight),
            )
            layout(totalWidth, totalHeight) {
                pane.placeRelative(0, 0)
                if (call != null) call.placeRelative(0, paneHeight + gutter)
            }
        } else {
            val gap = if (callSlot != null) gutter else 0
            val call = callSlot?.let {
                val maxHeight = (totalHeight - gap).coerceAtLeast(0)
                callMeasurable.measure(
                    Constraints(minWidth = navWidth, maxWidth = navWidth, minHeight = 0, maxHeight = maxHeight),
                )
            }
            val navHeight = (totalHeight - (call?.height ?: 0) - gap).coerceAtLeast(0)
            val navPane = navMeasurable.measure(
                Constraints(minWidth = navWidth, maxWidth = navWidth, minHeight = navHeight, maxHeight = navHeight),
            )
            val contentWidth = (totalWidth - navWidth - gutter).coerceAtLeast(0)
            val contentPane = contentMeasurable.measure(
                Constraints(minWidth = contentWidth, maxWidth = contentWidth, minHeight = totalHeight, maxHeight = totalHeight),
            )
            layout(totalWidth, totalHeight) {
                navPane.placeRelative(0, 0)
                if (call != null) call.placeRelative(0, navHeight + gutter)
                contentPane.placeRelative(navWidth + gutter, 0)
            }
        }
    }
}
