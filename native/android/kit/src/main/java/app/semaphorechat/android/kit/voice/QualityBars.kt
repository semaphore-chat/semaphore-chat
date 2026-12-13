// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.KitPalette

/**
 * How someone's connection to the call is, as core says (LiveKit's connection quality), or
 * [Reconnecting] for your own while the call reconnects.
 */
enum class CallQuality { Unknown, Excellent, Good, Poor, Lost, Reconnecting }

/** Bars lit out of three, as desktop's `QualityLevel::bars`: a lost connection keeps one, in red. */
fun CallQuality.bars(): Int = when (this) {
    CallQuality.Excellent -> 3
    CallQuality.Good -> 2
    CallQuality.Poor, CallQuality.Lost, CallQuality.Reconnecting -> 1
    CallQuality.Unknown -> 0
}

/** Worth showing on a tile? Only trouble is: every healthy tile saying so is noise (desktop's rule). */
fun CallQuality.isTrouble(): Boolean = this == CallQuality.Poor || this == CallQuality.Lost

/** What the bars say, desktop's titles: "Good connection", "Poor connection", ... */
fun CallQuality.label(): String = when (this) {
    CallQuality.Excellent, CallQuality.Good -> "Good connection"
    CallQuality.Poor -> "Poor connection"
    CallQuality.Lost -> "Bad connection"
    CallQuality.Reconnecting -> "Reconnecting"
    CallQuality.Unknown -> "Checking connection"
}

/** The lit bars' colour: positive, warning, danger, or dim while unknown. */
fun KitPalette.qualityColour(quality: CallQuality): Color = when (quality) {
    CallQuality.Excellent, CallQuality.Good -> positive
    CallQuality.Poor, CallQuality.Reconnecting -> warning
    CallQuality.Lost -> danger
    CallQuality.Unknown -> textDim
}

/**
 * Three rising bars, [CallQuality.bars] of them lit in the quality's colour, the rest hairline (the
 * web's and desktop's signal). Says its [label] to accessibility as one thing.
 */
@Composable
fun QualityBars(quality: CallQuality, modifier: Modifier = Modifier, announce: Boolean = true) {
    val palette = Kit.palette
    val lit = palette.qualityColour(quality)
    val label = quality.label()
    Row(
        modifier = modifier
            .height(Tokens.Icon.Xs)
            .clearAndSetSemantics { if (announce) contentDescription = label },
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.TwoXs),
        verticalAlignment = Alignment.Bottom,
    ) {
        BAR_HEIGHTS.forEachIndexed { index, part ->
            Box(
                Modifier
                    .width(Tokens.Space.Xs)
                    .height(Tokens.Icon.Xs * part)
                    .clip(BAR_SHAPE)
                    .background(if (index < quality.bars()) lit else palette.hairline),
            )
        }
    }
}

/**
 * The bars on a tile: on the tile's own surface, so they read over a camera's picture too. Only
 * drawn for trouble ([isTrouble]); nothing otherwise. Silent: the tile's description says it.
 */
@Composable
fun TileQuality(quality: CallQuality, modifier: Modifier = Modifier) {
    if (!quality.isTrouble()) return
    Box(
        modifier
            .clip(RoundedCornerShape(Tokens.Radius.Sm))
            .background(Kit.palette.surface)
            .padding(Tokens.Space.Xs),
    ) {
        QualityBars(quality, announce = false)
    }
}

/** The bars' heights, as parts of the tallest: the web's 6, 10 and 14. */
private val BAR_HEIGHTS = listOf(3f / 7f, 5f / 7f, 1f)

private val BAR_SHAPE = RoundedCornerShape(percent = 25)
