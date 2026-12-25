// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconButtonVariant
import app.semaphorechat.android.kit.Kit

/**
 * One stream large (the web's focused layout): someone's screen share, or a camera (your own
 * included, mirrored), with the whole picture visible. Everyone else is in a strip under it that
 * scrolls sideways, or beside it where the space is much wider than it is tall. The large tile's demand
 * is [VideoTileRequest.focused], at its real size; the strip's watched cameras are demanded small.
 *
 * A press of the large tile, or [onBack], goes back to the grid, and its corner has that button:
 * the grid icon; on a share also [onFullscreen]'s fullscreen button and [onStopWatching]'s Stop
 * watching when there are. A long press of the large tile calls [onOpenPerson] with their id. In
 * the strip a press of a share ([onOpenShare]) or of a camera ([onOpenCamera], which Watch calls
 * too) shows that one large instead; a press of an avatar, or a long press of anyone, opens options.
 */
@Composable
fun FocusedStream(
    stream: CallTile,
    people: List<VoiceParticipant>,
    onBack: () -> Unit,
    modifier: Modifier = Modifier,
    onVideoTiles: (List<VideoTileRequest>) -> Unit = {},
    onOpenPerson: ((String) -> Unit)? = null,
    onFullscreen: (() -> Unit)? = null,
    onStopWatching: (() -> Unit)? = null,
    /** Another share in the strip, or someone's Live mark, was pressed: show theirs large. */
    onOpenShare: ((String) -> Unit)? = null,
    /** A camera in the strip was pressed, or its Watch: show it large. */
    onOpenCamera: ((String) -> Unit)? = null,
    /** Mutes (true) or unmutes the large share's sound; no button without it, or on a camera. */
    onMuteStream: ((Boolean) -> Unit)? = null,
    /** Filters the strip as the grid ([callTiles]); the large one shows whatever it says. */
    onlySharing: Boolean = false,
    /** On the large stream's box alone, without the strip: where the app finds its bounds. */
    largeModifier: Modifier = Modifier,
) {
    val person = stream.person
    val share = stream is CallTile.Screen
    // The large one is not repeated in the strip: the same track would be drawn and demanded twice.
    val strip = callTiles(people, onlySharing).filter { it.key != stream.key }
    val gap = Tokens.Space.Sm
    val stripTile = 88.dp
    val stripTiles = remember {
        movableContentOf { tiles: List<CallTile>, openShare: ((String) -> Unit)?, openCamera: ((String) -> Unit)?, openPerson: ((String) -> Unit)? ->
            // The other shares lead the strip, so a press moves between them.
            tiles.forEach { tile ->
                key(tile.key) {
                    if (tile is CallTile.Screen) {
                        CallTileView(tile, GridBucket.Crowd, Modifier.size(stripTile), openShare, openPerson)
                    } else {
                        // No Live mark down here: it would cover the avatar, and the shares lead the strip.
                        val unmarked = CallTile.Person(tile.person.copy(screenTrack = null))
                        val watch = openCamera?.let { open -> { id: String, _: StreamKind -> open(id) } }
                        CallTileView(unmarked, GridBucket.Crowd, Modifier.size(stripTile), null, openPerson, watch, openCamera)
                    }
                }
            }
        }
    }
    BoxWithConstraints(modifier = modifier.fillMaxSize()) {
        val density = LocalDensity.current
        // Only where the space is clearly wide (a phone on its side): a squarish one keeps the strip under.
        val beside = maxWidth > maxHeight * 1.5f
        val taken = if (strip.isEmpty()) 0.dp else stripTile + gap
        val width = if (beside) maxWidth - taken else maxWidth
        val height = if (beside) maxHeight else maxHeight - taken
        val widthPx = with(density) { width.roundToPx() }
        val heightPx = with(density) { height.roundToPx() }
        val stripPx = with(density) { stripTile.roundToPx() }
        val demands = listOfNotNull(tileDemand(stream, widthPx, heightPx, focused = true)) +
            strip.mapNotNull { tileDemand(it, stripPx, stripPx) }
        LaunchedEffect(demands) { onVideoTiles(demands) }
        // The large tile keeps its place in the tree when the strip moves, so its video stays.
        Box(largeModifier.size(width, height)) {
            key(stream.key) {
                when (stream) {
                    is CallTile.Screen -> ScreenShareTile(
                        person,
                        Modifier.fillMaxSize(),
                        focused = true,
                        // Real buttons take the corner the tile's own icon would use.
                        showActionIcon = false,
                        onClick = onBack,
                        onLongClick = onOpenPerson?.let { open -> { open(person.id) } },
                    )
                    is CallTile.Person -> LargeCamera(person, onBack, onOpenPerson)
                }
            }
            Row(
                modifier = Modifier.align(Alignment.TopEnd).padding(Tokens.Space.Xs),
                horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                onMuteStream?.takeIf { share && person.shareAudio }?.let { mute ->
                    StreamMuteButton(person, mute, IconButtonVariant.Soft)
                }
                onStopWatching?.takeIf { share }?.let { stop ->
                    IconButton(
                        icon = Icons.EyeOff,
                        label = WatchText.STOP_WATCHING_STREAM,
                        onClick = stop,
                        variant = IconButtonVariant.Soft,
                    )
                }
                onFullscreen?.takeIf { share }?.let { fullscreen ->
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
        if (strip.isNotEmpty()) {
            if (beside) {
                Column(
                    modifier = Modifier.align(Alignment.TopEnd).width(stripTile).fillMaxHeight()
                        .verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(gap, Alignment.CenterVertically),
                ) {
                    stripTiles(strip, onOpenShare, onOpenCamera, onOpenPerson)
                }
            } else {
                Row(
                    modifier = Modifier.align(Alignment.BottomStart).fillMaxWidth()
                        .horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(gap, Alignment.CenterHorizontally),
                ) {
                    stripTiles(strip, onOpenShare, onOpenCamera, onOpenPerson)
                }
            }
        }
    }
}

/** A camera filling the large view, whole: its video, or the avatar until the first one is in. */
@Composable
private fun LargeCamera(person: VoiceParticipant, onBack: () -> Unit, onOpenPerson: ((String) -> Unit)?) {
    PersonPress(
        person,
        Modifier.fillMaxSize(),
        onOpenPerson,
        onView = onBack,
        viewLabel = shareTileAction(focused = true),
    ) { inner ->
        // The grid button sits in the top corner the mute marks have.
        val inset = Kit.density.hitArea + Tokens.Space.Xs
        Box(inner) {
            VideoTile(
                person,
                GridBucket.Solo,
                person.video,
                Modifier.fillMaxSize(),
                mirror = person.self,
                fit = true,
                badgesEndInset = inset,
            )
            TileMarks(
                person.copy(screenTrack = null),
                GridBucket.Solo,
                Modifier.align(Alignment.TopStart),
                badgesEndInset = inset,
            )
        }
    }
}

/** The speaker button of a share with sound: crossed out while it plays at 0% here. */
@Composable
fun StreamMuteButton(
    sharer: VoiceParticipant,
    onMute: (Boolean) -> Unit,
    variant: IconButtonVariant = IconButtonVariant.Ghost,
) {
    val muted = sharer.streamVolumePercent == 0
    IconButton(
        icon = if (muted) Icons.VolumeX else Icons.Volume2,
        label = if (muted) UNMUTE_STREAM else MUTE_STREAM,
        onClick = { onMute(!muted) },
        variant = variant,
    )
}

/** The focused share's own words. */
object FocusedShareText {
    const val FULLSCREEN = "Fullscreen"
}
