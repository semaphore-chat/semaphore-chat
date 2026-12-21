// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.layout

import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Island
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
) {
    val phone = LocalWidthRange.current == WidthRange.Phone
    val navShown = !phone || phonePane == PhonePane.Left
    val contentShown = !phone || phonePane == PhonePane.Centre
    val target = if (phone && phonePane == PhonePane.Left) 0 else 1
    val focus = rememberPaneFocus(listOf(navShown, contentShown), target)
    Layout(
        modifier = modifier.fillMaxSize().safeDrawingPadding().padding(Tokens.Layout.Gutter),
        content = {
            PaneHost(shown = navShown, label = navLabel, focus = focus, index = 0) {
                Island(modifier = Modifier.fillMaxSize(), padding = SurfacePadding.Md) { nav() }
            }
            Slot(callSlot)
            PaneHost(shown = contentShown, label = contentLabel, focus = focus, index = 1) {
                CompositionLocalProvider(LocalDetailBeside provides !phone) {
                    Island(modifier = Modifier.fillMaxSize(), padding = SurfacePadding.None) { content() }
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
