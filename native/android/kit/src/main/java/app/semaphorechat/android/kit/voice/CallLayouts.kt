// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Tokens
import kotlin.math.roundToInt

/** A call control's narrowest width, and the room its longest caption ("Deafened") takes as text. */
private val ButtonRoom = 64.dp
/** In captions' font sizes: scaled from the font size itself, as Android scales a large sp less. */
private const val CAPTION_EMS = 4.5f

/**
 * The row of call controls: spread evenly in one row, or (a narrow window with large system text)
 * two to a row, each in the middle of its half. Which one goes by the width and the text size, not
 * by what the captions say now, so the buttons never move when one is pressed. Each child is one
 * [CallControlButton].
 * Needs a bounded width.
 */
@Composable
fun CallControlRow(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    Layout(content, modifier) { measurables, constraints ->
        val width = constraints.maxWidth
        val buttons = measurables.map { it.measure(Constraints(maxWidth = width)) }
        val widths = IntArray(buttons.size) { buttons[it].width }
        val gap = Tokens.Space.Xs.roundToPx()
        val room = maxOf(ButtonRoom.roundToPx(), (Tokens.Text.Small.size.toPx() * CAPTION_EMS).roundToInt())
        val between = gap * (buttons.size - 1)
        if (room * buttons.size + between <= width && widths.sum() + between <= width) {
            val x = IntArray(buttons.size)
            with(Arrangement.SpaceEvenly) { arrange(width, widths, layoutDirection, x) }
            layout(width, buttons.maxOfOrNull { it.height } ?: 0) {
                // [arrange] has mirrored the positions for right to left already.
                buttons.forEachIndexed { i, button -> button.place(x[i], 0) }
            }
        } else {
            val cell = width / 2
            val rows = buttons.chunked(2)
            val rowGap = Tokens.Space.Md.roundToPx()
            val heights = rows.map { row -> row.maxOf { it.height } }
            layout(width, heights.sum() + rowGap * (rows.size - 1)) {
                var y = 0
                rows.forEachIndexed { r, row ->
                    row.forEachIndexed { i, button -> button.placeRelative(i * cell + (cell - button.width) / 2, y) }
                    y += heights[r] + rowGap
                }
            }
        }
    }
}

/**
 * A call page's header: the room's [name] with its [status] under it, and the [actions] beside
 * both. With large system text, a status too long for the room beside the actions goes under them
 * instead, across the whole width.
 * Needs a bounded width.
 */
@Composable
fun CallHeaderLayout(
    name: @Composable () -> Unit,
    status: @Composable () -> Unit,
    actions: @Composable () -> Unit,
    modifier: Modifier = Modifier,
) {
    Layout(listOf(name, status, actions), modifier) { (names, statuses, others), constraints ->
        val width = constraints.maxWidth
        val buttons = others.first().measure(Constraints(maxWidth = width))
        val beside = (width - buttons.width).coerceAtLeast(0)
        val fits = fontScale <= 1f || statuses.first().maxIntrinsicWidth(Constraints.Infinity) <= beside
        val title = names.first().measure(Constraints(maxWidth = beside))
        val line = statuses.first().measure(Constraints(maxWidth = if (fits) beside else width))
        val gap = Tokens.Space.TwoXs.roundToPx()
        val text = title.height + gap + line.height
        val top = maxOf(if (fits) text else title.height, buttons.height)
        layout(width, if (fits) top else top + gap + line.height) {
            val textY = Alignment.CenterVertically.align(if (fits) text else title.height, top)
            title.placeRelative(0, textY)
            line.placeRelative(0, if (fits) textY + title.height + gap else top + gap)
            buttons.placeRelative(width - buttons.width, Alignment.CenterVertically.align(buttons.height, top))
        }
    }
}
