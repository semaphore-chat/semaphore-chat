// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens

/** One choice of a [ThemeGrid]: [line] is read after the [name]; [palette] is what it is drawn in. */
data class ThemeOption(val key: String, val name: String, val line: String, val palette: KitPalette)

/** A tile is at least this wide (the web's and desktop's), times the font scale. */
private val MIN_TILE = 132.dp

/** A font this much larger than the default puts two tiles in a row where three would break names. */
private const val LARGE_FONT = 1.3f

/**
 * How many tiles fit a row of [width]: three on a phone (two with a large font), more where there
 * is room.
 */
internal fun themeColumns(width: Dp, fontScale: Float): Int {
    val gap = Tokens.Space.Md
    val fit = ((width + gap) / (MIN_TILE * fontScale.coerceAtLeast(1f) + gap)).toInt()
    return fit.coerceAtLeast(if (fontScale > LARGE_FONT) 2 else 3)
}

/**
 * The named themes and the custom look as tiles to pick one from, one radio group named [label].
 * A tile is a small drawing of the app in that theme's colors with its name below; the chosen one
 * has a ring in `text`, a gap, and a check, so it is never color alone. [selected] is null when
 * the choice is none of these.
 */
@Composable
fun ThemeGrid(
    label: String,
    selected: String?,
    onSelect: (String) -> Unit,
    options: List<ThemeOption>,
    modifier: Modifier = Modifier,
) {
    val fontScale = LocalDensity.current.fontScale
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val columns = themeColumns(maxWidth, fontScale)
        Column(
            Modifier.selectableGroup().semantics { contentDescription = label },
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
        ) {
            options.chunked(columns).forEach { row ->
                Row(horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Md)) {
                    row.forEach { option ->
                        Tile(option, selected == option.key) { onSelect(option.key) }
                    }
                    repeat(columns - row.size) { Spacer(Modifier.weight(1f)) }
                }
            }
        }
    }
}

/** The check on the chosen tile, for tests. */
internal const val THEME_CHECK_TAG = "theme-check"

@Composable
private fun RowScope.Tile(option: ThemeOption, selected: Boolean, onSelect: () -> Unit) {
    val palette = Kit.palette
    val shape = RoundedCornerShape(Tokens.Radius.Card)
    val interaction = remember { MutableInteractionSource() }
    val spoken = "${option.name}. ${option.line}"
    Column(
        Modifier
            .weight(1f)
            .focusRing(interaction, shape)
            .clip(shape)
            .selectable(
                selected = selected,
                interactionSource = interaction,
                indication = null,
                role = Role.RadioButton,
                onClick = onSelect,
            )
            .semantics { contentDescription = spoken }
            .border(Tokens.Border.Selected, if (selected) palette.text else Color.Transparent, shape)
            .padding(Tokens.Space.Xs),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        // The check lies on the drawing, so a pick takes no room from the name.
        Box(contentAlignment = Alignment.TopEnd) {
            Drawing(option.palette)
            if (selected) {
                Box(Modifier.testTag(THEME_CHECK_TAG).padding(Tokens.Space.Xs).clip(CircleShape).background(palette.text).padding(Tokens.Space.TwoXs)) {
                    Icon(Icons.Check, size = IconSize.Sm, colour = palette.surface)
                }
            }
        }
        // Inset like the drawing's contents, so the name keeps clear of the ring.
        Box(Modifier.fillMaxWidth().padding(horizontal = Tokens.Space.Xs).clearAndSetSemantics { }) {
            Text(option.name, variant = TextVariant.Meta)
        }
    }
}

/** The app in small: the frame, two islands, the accent bar, lines of text and the composer. */
@Composable
private fun Drawing(theme: KitPalette) {
    Row(
        Modifier
            .fillMaxWidth()
            .aspectRatio(4f / 3f)
            .clip(RoundedCornerShape(Tokens.Radius.Sm))
            .frameBackground(theme)
            .padding(Tokens.Space.Xs),
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        MiniIsland(theme, Modifier.weight(0.3f)) {
            Bar(theme.accent, 1f, Tokens.Space.Sm)
            Bar(theme.textDim, 0.8f)
            Bar(theme.textDim, 0.6f)
        }
        MiniIsland(theme, Modifier.weight(0.7f)) {
            Bar(theme.text, 0.5f)
            Bar(theme.textSecondary, 0.9f)
            Bar(theme.textSecondary, 0.7f)
            Spacer(Modifier.weight(1f))
            Box(
                Modifier.fillMaxWidth().height(Tokens.Space.Md).clip(CircleShape).background(theme.fill),
                contentAlignment = Alignment.CenterEnd,
            ) {
                Box(Modifier.padding(end = Tokens.Space.TwoXs).size(Tokens.Space.Sm).clip(CircleShape).background(theme.accent))
            }
        }
    }
}

@Composable
private fun MiniIsland(theme: KitPalette, modifier: Modifier, content: @Composable ColumnScope.() -> Unit) {
    val shape = RoundedCornerShape(Tokens.Radius.Sm)
    Column(
        modifier
            .fillMaxHeight()
            .clip(shape)
            .background(theme.surface)
            .islandEdge(theme, shape)
            .padding(Tokens.Space.Xs),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
        content = content,
    )
}

@Composable
private fun Bar(color: Color, width: Float, height: Dp = Tokens.Space.Xs) {
    Box(Modifier.fillMaxWidth(width).height(height).clip(CircleShape).background(color))
}
