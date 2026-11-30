// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.Dp
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.standOutFill

/**
 * One person's tile (the web's avatar `MediaTile`): their avatar centred, their name under it
 * (one line, cut with an ellipsis; "You" for yourself), a [Tokens.Border.Selected] ring in the
 * positive colour while they speak, and the mute marks on the avatar. [bucket] picks the avatar
 * size. Says the whole state as one thing.
 */
@Composable
fun ParticipantTile(
    person: VoiceParticipant,
    bucket: GridBucket,
    modifier: Modifier = Modifier,
) {
    val palette = Kit.palette
    val shape = RoundedCornerShape(Tokens.Radius.Card)
    val compact = bucket == GridBucket.Crowd
    Column(
        modifier = modifier
            .clip(shape)
            .background(palette.standOutFill(Kit.surface))
            .border(Tokens.Border.Selected, if (person.speaking) palette.positive else Color.Transparent, shape)
            .clearAndSetSemantics { contentDescription = person.description() }
            .padding(if (compact) Tokens.Space.Xs else Tokens.Space.Sm),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        SpeakingAvatar(
            name = person.name,
            colourId = person.id,
            size = bucket.avatar,
            speaking = person.speaking,
            muted = person.muted,
            deafened = person.deafened,
            serverMuted = person.serverMuted,
            ring = false,
            // The badges hang past the avatar's corner; keep them inside the tile.
            modifier = Modifier.padding(end = Tokens.Space.Xs, bottom = Tokens.Space.Xs),
        )
        Text(
            person.shownName(),
            variant = if (compact) TextVariant.Small else TextVariant.Meta,
            tone = TextTone.Default,
            truncate = true,
            modifier = Modifier.padding(top = Tokens.Space.Xs),
        )
    }
}

/**
 * The room's people as tiles ([gridBucket]): 1 to 12 and more at phone width. The tiles split the
 * height between them, within the bucket's limits; the last row is centred; a room too big for
 * the height scrolls rather than cutting tiles off.
 *
 * A person with a camera draws as a [VideoTile]; the tiles on screen are reported through
 * [onVideoTiles] (physical pixels), so core subscribes those tracks and pauses the rest.
 */
@Composable
fun ParticipantGrid(
    people: List<VoiceParticipant>,
    modifier: Modifier = Modifier,
    onVideoTiles: (List<VideoTileRequest>) -> Unit = {},
) {
    val bucket = gridBucket(people.size)
    val gap = Tokens.Space.Sm
    val cols = bucket.columns
    val rows = people.chunked(cols)
    BoxWithConstraints(modifier = modifier.fillMaxSize()) {
        val tileWidth: Dp = (maxWidth - gap * (cols - 1)) / cols
        val ideal = (maxHeight - gap * (rows.size - 1)) / rows.size.coerceAtLeast(1)
        val tileHeight = ideal.coerceIn(bucket.minTile, bucket.maxTile)
        val needed = tileHeight * rows.size + gap * (rows.size - 1)
        val scroll = needed > maxHeight
        val scrollState = rememberScrollState()
        val density = LocalDensity.current
        val tileWidthPx = with(density) { tileWidth.roundToPx() }
        val tileHeightPx = with(density) { tileHeight.roundToPx() }
        val gapPx = with(density) { gap.roundToPx() }
        val viewportPx = with(density) { maxHeight.roundToPx() }
        val offset = if (scroll) scrollState.value else 0
        val demands = rows.flatMapIndexed { rowIndex, row ->
            val top = rowIndex * (tileHeightPx + gapPx) - offset
            val visible = top < viewportPx && top + tileHeightPx > 0
            if (!visible) {
                emptyList()
            } else {
                row.mapNotNull { person ->
                    person.cameraTrack?.let { sid ->
                        VideoTileRequest(sid, tileWidthPx, tileHeightPx)
                    }
                }
            }
        }
        LaunchedEffect(demands) { onVideoTiles(demands) }
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .then(if (scroll) Modifier.verticalScroll(scrollState) else Modifier.fillMaxSize()),
            verticalArrangement = Arrangement.spacedBy(gap, Alignment.CenterVertically),
        ) {
            rows.forEach { row ->
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(gap, Alignment.CenterHorizontally),
                ) {
                    row.forEach { person ->
                        key(person.id) {
                            val tile = Modifier.width(tileWidth).height(tileHeight)
                            if (person.video != null) {
                                VideoTile(person, bucket, person.video, tile, mirror = person.self)
                            } else {
                                ParticipantTile(person, bucket, tile)
                            }
                        }
                    }
                }
            }
        }
    }
}
