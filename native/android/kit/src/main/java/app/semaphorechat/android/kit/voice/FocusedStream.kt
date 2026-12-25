// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconButtonVariant

/**
 * Someone's screen share, large (the web's focused layout): the share fills the space above, and
 * everyone in the call sits in a strip under it that scrolls sideways. The share's demand is
 * [VideoTileRequest.focused], at its real size; the strip's cameras are demanded too. A press of
 * the share, or [onBack], goes back to the grid, and the share's corner has that button: the grid
 * icon, beside [onFullscreen]'s fullscreen button and [onStopWatching]'s Stop watching when there
 * are. The strip draws only the cameras we watch; the others are avatars (their options sheet
 * offers Watch camera). A long press of the share, or
 * a press of someone in the strip, calls [onOpenPerson] with their id.
 */
@Composable
fun FocusedShare(
    sharer: VoiceParticipant,
    people: List<VoiceParticipant>,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    onVideoTiles: (List<VideoTileRequest>) -> Unit = {},
    onOpenPerson: ((String) -> Unit)? = null,
    onFullscreen: (() -> Unit)? = null,
    onStopWatching: (() -> Unit)? = null,
    /** Another share in the strip, or someone's Live mark, was pressed: show theirs large. */
    onOpenShare: ((String) -> Unit)? = null,
) {
    val others = people.filter { it.live && it.id != sharer.id }
    val gap = Tokens.Space.Sm
    val stripTile = 88.dp
    BoxWithConstraints(modifier = modifier.fillMaxSize()) {
        val density = LocalDensity.current
        val shareHeight = maxHeight - stripTile - gap
        val shareWidthPx = with(density) { maxWidth.roundToPx() }
        val shareHeightPx = with(density) { shareHeight.roundToPx() }
        val stripPx = with(density) { stripTile.roundToPx() }
        val demands = listOfNotNull(tileDemand(CallTile.Screen(sharer), shareWidthPx, shareHeightPx, focused = true)) +
            (others.map { CallTile.Screen(it) } + people.map { CallTile.Person(it) })
                .mapNotNull { tileDemand(it, stripPx, stripPx) }
        LaunchedEffect(demands) { onVideoTiles(demands) }
        Column(verticalArrangement = Arrangement.spacedBy(gap)) {
            ScreenShareTile(
                sharer,
                Modifier.fillMaxWidth().height(shareHeight),
                focused = true,
                // Real buttons take the corner the tile's own icon would use.
                showActionIcon = false,
                onClick = onBack,
                onLongClick = onOpenPerson?.let { open -> { open(sharer.id) } },
            )
            Row(
                modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                horizontalArrangement = Arrangement.spacedBy(gap, Alignment.CenterHorizontally),
            ) {
                // The other shares lead the strip, so a press moves between them.
                others.forEach { other ->
                    key("screen:" + other.id) {
                        CallTileView(CallTile.Screen(other), GridBucket.Crowd, Modifier.size(stripTile), onOpenShare, onOpenPerson)
                    }
                }
                people.forEach { person ->
                    key(person.id) {
                        // No Live mark down here: it would cover the avatar, and the shares lead the strip.
                        val unmarked = person.copy(screenTrack = null)
                        CallTileView(CallTile.Person(unmarked), GridBucket.Crowd, Modifier.size(stripTile), null, onOpenPerson)
                    }
                }
            }
        }
        Row(
            modifier = Modifier.align(Alignment.TopEnd).padding(Tokens.Space.Xs),
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            onStopWatching?.let { stop ->
                IconButton(
                    icon = Icons.EyeOff,
                    label = WatchText.STOP_WATCHING_STREAM,
                    onClick = stop,
                    variant = IconButtonVariant.Soft,
                )
            }
            onFullscreen?.let { fullscreen ->
                IconButton(
                    icon = Icons.Maximize,
                    label = FocusedShareText.FULLSCREEN,
                    onClick = fullscreen,
                    variant = IconButtonVariant.Soft,
                )
            }
            IconButton(
                icon = Icons.LayoutGrid,
                label = shareTileAction(focused = true),
                onClick = onBack,
                variant = IconButtonVariant.Soft,
            )
        }
    }
}

/** The focused share's own words. */
object FocusedShareText {
    const val FULLSCREEN = "Fullscreen"
}
