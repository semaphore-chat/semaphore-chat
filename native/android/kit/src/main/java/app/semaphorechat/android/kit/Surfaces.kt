// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Shape
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.widthRangeOf

/**
 * The app frame behind everything: the theme's frame color, or its two as a gradient from top to
 * bottom (blended in sRGB, as the contrast check assumes). Without a theme it is the ground.
 */
fun Modifier.frameBackground(palette: KitPalette): Modifier =
    if (palette.frame == palette.frameEnd) {
        background(palette.frame)
    } else {
        background(Brush.verticalGradient(listOf(palette.frame, palette.frameEnd)))
    }

/** The outline of an island-like surface, in the themes that have one. */
fun Modifier.islandEdge(palette: KitPalette, shape: Shape): Modifier =
    if (palette.edged) border(Tokens.Border.Hairline, palette.edge, shape) else this

/**
 * A screen's root: the frame, which the islands sit on. Only `text` and `focus` read on it, so a
 * page that draws anything else straight on the root paints the ground first.
 */
@Composable
fun KitRoot(modifier: Modifier = Modifier, content: @Composable () -> Unit) {
    val palette = Kit.palette
    BoxWithConstraints(modifier = modifier.fillMaxSize().frameBackground(palette)) {
        val range = widthRangeOf(maxWidth, maxHeight)
        CompositionLocalProvider(
            LocalKitSurface provides KitSurface.Ground,
            LocalContentColor provides palette.text,
            LocalWidthRange provides range,
            content = content,
        )
    }
}

/** The web kit's surface padding choices. */
enum class SurfacePadding(val value: Dp) { None(Tokens.Space.None), Md(Tokens.Space.Md), Lg(Tokens.Space.Lg) }

/**
 * The Lounge's big surface (the web kit's `Island`): a rounded panel on the ground, in the
 * surface colour, with the island shadow and no border. What is inside is drawn on `surface`.
 */
@Composable
fun Island(
    modifier: Modifier = Modifier,
    padding: SurfacePadding = SurfacePadding.Lg,
    content: @Composable ColumnScope.() -> Unit,
) = IslandFrame(framed = true, modifier = modifier, padding = padding, content = content)

/**
 * An [Island], or with [framed] false only its column: no surface, shape, shadow or colours of its
 * own. One call site and one layout node either way, so [content] keeps its composition (state,
 * focus, views) when [framed] changes, as it does when a phone unfolds.
 */
@Composable
fun IslandFrame(
    framed: Boolean,
    modifier: Modifier = Modifier,
    padding: SurfacePadding = SurfacePadding.Lg,
    content: @Composable ColumnScope.() -> Unit,
) {
    val palette = Kit.palette
    val shape = RoundedCornerShape(Tokens.Radius.Island)
    val shadow = Tokens.Shadow.Island
    val alpha = if (palette.dark) shadow.alpha else shadow.alphaLight
    val frame = if (framed) {
        // As wide as its parent, like the web's block-level island; a caller's width comes first.
        Modifier
            .fillMaxWidth()
            .shadow(
                elevation = shadow.blur / 2,
                shape = shape,
                ambientColor = Color.Black.copy(alpha = alpha),
                spotColor = Color.Black.copy(alpha = alpha),
            )
            .clip(shape)
            .background(palette.surface)
            .islandEdge(palette, shape)
    } else {
        Modifier
    }
    Column(modifier = modifier.then(frame).padding(padding.value)) {
        CompositionLocalProvider(
            LocalKitSurface provides if (framed) KitSurface.Surface else Kit.surface,
            LocalContentColor provides if (framed) palette.text else LocalContentColor.current,
        ) { content() }
    }
}

/**
 * A grouped block inside an island (the web kit's `Card`): the fill colour that stands out
 * from what it sits on, the card radius, and an accent border when [selected]. With [onClick]
 * the whole card is one button. What is inside is drawn on `fill`.
 */
@Composable
fun Card(
    modifier: Modifier = Modifier,
    padding: SurfacePadding = SurfacePadding.Md,
    selected: Boolean = false,
    onClick: (() -> Unit)? = null,
    interactionSource: MutableInteractionSource? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val palette = Kit.palette
    val on = Kit.surface
    val shape = RoundedCornerShape(Tokens.Radius.Card)
    val fill = palette.standOutFill(on)
    val interaction = interactionSource ?: remember { MutableInteractionSource() }
    val background = if (onClick != null) pressedColour(interaction, fill, Tokens.State.Pressed) else fill
    val clickable = if (onClick != null) {
        Modifier
            .semantics { this.selected = selected }
            .clickable(interaction, indication = null, role = Role.Button, onClick = onClick)
    } else {
        Modifier
    }
    Column(
        modifier = modifier
            .fillMaxWidth()
            .then(clickable)
            .then(if (onClick != null) Modifier.heightIn(min = Kit.density.hitArea) else Modifier)
            .focusRing(interaction, shape)
            .clip(shape)
            .background(background)
            // Always there (transparent when unselected), so selecting never resizes the card.
            .border(Tokens.Border.Selected, if (selected) palette.accent else Color.Transparent, shape)
            .padding(padding.value),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Md),
    ) {
        CompositionLocalProvider(
            LocalKitSurface provides if (on == KitSurface.Fill) KitSurface.Surface else KitSurface.Fill,
            LocalContentColor provides palette.text,
        ) { content() }
    }
}
