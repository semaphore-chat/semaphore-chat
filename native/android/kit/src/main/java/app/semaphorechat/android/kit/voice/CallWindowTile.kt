// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Density
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.kitTextStyle
import app.semaphorechat.android.kit.standOutFill

/**
 * What the call's small window (Android's picture-in-picture) shows: one picture, whole, with no
 * name and no corners, or an avatar with a line under it. [tile] is the share or camera to draw,
 * your own camera mirrored. With no [line] and a picture, that is all. Otherwise (the call has a
 * status to say, or nothing is playing) the avatar of [fallback], else of [tile]'s person, shows
 * over [line], which is never cut short, else over their name; with nobody, the line or [name]
 * alone. [micOff] puts the crossed-out mic in a corner.
 */
@Composable
fun CallWindowTile(
    tile: CallTile?,
    fallback: VoiceParticipant?,
    line: String?,
    micOff: Boolean,
    modifier: Modifier = Modifier,
    name: String? = null,
) {
    val palette = Kit.palette
    val share = tile is CallTile.Screen
    val video = tile?.let { if (share) it.person.screenVideo else it.person.video }.takeIf { line == null }
    val person = fallback ?: tile?.person
    val said = line
        ?: tile?.person?.let { if (share) it.screenName() else it.shownName() }.takeIf { video != null }
        ?: person?.shownName()
        ?: name
    Box(
        modifier = modifier
            .fillMaxSize()
            .background(palette.standOutFill(Kit.surface))
            .clearAndSetSemantics {
                contentDescription = listOfNotNull(said, "Muted".takeIf { micOff }).joinToString(", ")
            },
        contentAlignment = Alignment.Center,
    ) {
        if (video != null) {
            // Visible until the first frame arrives, and in a story with no track.
            Icon(
                if (share) Icons.ScreenShare else Icons.Video,
                contentDescription = null,
                tint = palette.text,
                modifier = Modifier.size(Tokens.Icon.Xl).alpha(Tokens.State.Disabled),
            )
            PictureView(video, fit = true, mirror = !share && tile?.person?.self == true)
        } else {
            Column(
                modifier = Modifier.padding(Tokens.Space.Sm),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
            ) {
                person?.let {
                    SpeakingAvatar(it.name, colourId = it.id, size = AvatarSize.Lg, picture = it.picture)
                }
                if (line != null) {
                    WholeLine(line)
                } else {
                    (person?.shownName() ?: name)?.let { Text(it, variant = TextVariant.Meta, truncate = true) }
                }
            }
        }
        if (micOff) {
            Box(Modifier.align(Alignment.TopEnd).padding(Tokens.Space.Xs)) {
                VoiceBadgeChip(VoiceBadge.Muted, videoBadgeSize(GridBucket.Solo))
            }
        }
    }
}

/**
 * A status in the window, whole: it wraps between words, and where large text makes one word wider
 * than the window, the text is only as large as that word allows.
 */
@Composable
private fun WholeLine(line: String) {
    BoxWithConstraints {
        val density = LocalDensity.current
        val style = kitTextStyle(TextVariant.Meta)
        val measurer = rememberTextMeasurer()
        val widest = line.split(' ').maxOf { measurer.measure(it, style, softWrap = false, maxLines = 1).size.width }
        // From the size as drawn: Android's large text is not linear in the font size.
        val drawn = with(density) { style.fontSize.toPx() } / (style.fontSize.value * density.density)
        val fit = constraints.maxWidth.toFloat() / widest.coerceAtLeast(1)
        val scale = if (fit < 1f) Density(density.density, drawn * fit * FIT_SLACK) else density
        CompositionLocalProvider(LocalDensity provides scale) {
            Text(line, variant = TextVariant.Meta, centred = true)
        }
    }
}

/** Room for rounding, so the widest word does not break. */
private const val FIT_SLACK = 0.97f
