// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.onLongClick
import androidx.compose.ui.semantics.role
import androidx.compose.ui.platform.testTag as testTagModifier
import androidx.compose.ui.semantics.testTag
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.sizeIn
import app.semaphorechat.android.kit.Pill
import app.semaphorechat.android.kit.PillTone
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.IconButtonVariant
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.KitSurface
import app.semaphorechat.android.kit.LocalKitSurface
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.focusRing
import app.semaphorechat.android.kit.kitTextStyle
import app.semaphorechat.android.kit.standOutFill
import androidx.compose.material3.Icon

/** The mark on a tile of someone whose replay keeps the call's voices: quiet, as on the web. */
@Composable
internal fun ReplayMark(person: VoiceParticipant) {
    if (person.replay == null) return
    Icon(Icons.History, contentDescription = null, tint = Kit.palette.textSecondary, modifier = Modifier.size(Tokens.Icon.Sm))
}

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
    /** Under the name: the Watch button of a camera not watched yet. */
    action: (@Composable () -> Unit)? = null,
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
            mutedForYou = person.mutedForYou,
            ring = false,
            picture = person.picture,
            // The badges hang past the avatar's corner; keep them inside the tile.
            modifier = Modifier.padding(end = Tokens.Space.Xs, bottom = Tokens.Space.Xs),
        )
        Row(
            modifier = Modifier.padding(top = Tokens.Space.Xs),
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                person.shownName(),
                variant = if (compact) TextVariant.Small else TextVariant.Meta,
                tone = TextTone.Default,
                truncate = true,
                modifier = Modifier.weight(1f, fill = false),
            )
            // Their replay keeps voices: the sentence is in the tile's description and their sheet.
            ReplayMark(person)
        }
        if (action != null) {
            Box(Modifier.padding(top = Tokens.Space.Xs)) { action() }
        }
    }
}

/** One tile of the call's grid: a person, or the screen they share. */
sealed interface CallTile {
    val person: VoiceParticipant
    val key: String

    data class Person(override val person: VoiceParticipant) : CallTile {
        override val key: String get() = "person:${person.id}"
    }

    data class Screen(override val person: VoiceParticipant) : CallTile {
        override val key: String get() = "screen:${person.id}"
    }
}

/**
 * The grid's tiles: the screen shares first, as Discord puts streams on top, so a new one is seen
 * without scrolling; then everyone. Never your own share: the phone does not share.
 */
fun callTiles(people: List<VoiceParticipant>, onlySharing: Boolean = false): List<CallTile> {
    val tiles = people.filter { it.live }.map { CallTile.Screen(it) } + people.map { CallTile.Person(it) }
    if (!onlySharing) return tiles
    // "Only show people sharing", desktop's rule (`filter_tiles`): a tile with nothing but an
    // avatar goes, a camera or share not watched yet stays, and when nothing is left everyone shows.
    return tiles.filter { it !is CallTile.Person || it.person.cameraTrack != null }.ifEmpty { tiles }
}

/**
 * The room's people as tiles ([gridBucket]): 1 to 12 and more at phone width. The tiles split the
 * height between them, within the bucket's limits; the last row is centred; a room too big for
 * the height scrolls rather than cutting tiles off.
 *
 * Streams are opt-in (Discord's Watch): someone else's camera draws as their avatar with a Watch
 * button until watched, then as a [VideoTile]; someone sharing their screen has a [ScreenShareTile],
 * before the people, that says Watch stream until watched, and a Live mark on their own tile,
 * whose press calls [onOpenShare] too. [onWatch] is a Watch press (their id and the
 * stream). The watched tiles on screen are reported through [onVideoTiles] (physical pixels), so
 * core receives those and pauses the other watched ones. A
 * press of someone's share calls [onOpenShare] with their id (the screen watches it first if it
 * isn't). As on Discord, a press of a tile showing a camera calls [onOpenCamera] (it is shown
 * large); a press of a tile with only an avatar, or a long press of any tile, calls [onOpenPerson]
 * with their id (their options sheet).
 */
@Composable
fun ParticipantGrid(
    people: List<VoiceParticipant>,
    modifier: Modifier = Modifier,
    onVideoTiles: (List<VideoTileRequest>) -> Unit = {},
    onOpenShare: ((String) -> Unit)? = null,
    onOpenPerson: ((String) -> Unit)? = null,
    onWatch: ((String, StreamKind) -> Unit)? = null,
    onOpenCamera: ((String) -> Unit)? = null,
    /** Leaves out the tiles of people with no camera or share ([callTiles]). */
    onlySharing: Boolean = false,
) {
    val tiles = callTiles(people, onlySharing)
    val bucket = gridBucket(tiles.size)
    val gap = Tokens.Space.Sm
    val cols = bucket.columns
    val rows = tiles.chunked(cols)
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
                row.mapNotNull { tile -> tileDemand(tile, tileWidthPx, tileHeightPx) }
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
                    row.forEach { tile ->
                        key(tile.key) {
                            CallTileView(tile, bucket, Modifier.width(tileWidth).height(tileHeight), onOpenShare, onOpenPerson, onWatch, onOpenCamera)
                        }
                    }
                }
            }
        }
    }
}

/**
 * The demand a tile on screen makes: a watched camera's (or our own), a watched share's of someone
 * else; none for an avatar or a stream not watched. Core receives whatever a tile
 * demands, so an unwatched stream must never be demanded: nothing downloads before Watch.
 */
fun tileDemand(tile: CallTile, widthPx: Int, heightPx: Int, focused: Boolean = false): VideoTileRequest? = when (tile) {
    is CallTile.Person -> tile.person.cameraTrack
        ?.takeIf { tile.person.self || tile.person.cameraWatched }
        ?.let { VideoTileRequest(it, widthPx, heightPx, focused) }
    is CallTile.Screen -> tile.person.screenTrack
        ?.takeIf { tile.person.screenWatched }
        ?.let { VideoTileRequest(it, widthPx, heightPx, focused) }
}

@Composable
internal fun CallTileView(
    tile: CallTile,
    bucket: GridBucket,
    modifier: Modifier,
    onOpenShare: ((String) -> Unit)?,
    onOpenPerson: ((String) -> Unit)?,
    onWatch: ((String, StreamKind) -> Unit)? = null,
    onOpenCamera: ((String) -> Unit)? = null,
) {
    val person = tile.person
    when (tile) {
        is CallTile.Person -> {
            val watch = onWatch?.takeIf { person.offersCameraWatch() }?.let { watch -> { watch(person.id, StreamKind.Camera) } }
            val openShare = onOpenShare?.takeIf { person.live }?.let { open -> { open(person.id) } }
            // Only a picture can be made large; an avatar's press stays its options.
            val view = onOpenCamera?.takeIf { person.video != null }?.let { open -> { open(person.id) } }
            PersonPress(person, modifier, onOpenPerson, watch, openShare, view) { inner ->
                Box(inner) {
                    // The store hands in frames only for a camera we watch (or our own): before
                    // Watch, the avatar.
                    if (person.video != null) {
                        VideoTile(person, bucket, person.video, Modifier.fillMaxSize(), mirror = person.self)
                    } else {
                        // Watch, under the name: words where they fit, the eye alone in a crowd.
                        val action: (@Composable () -> Unit)? = watch?.let { press ->
                            {
                                if (bucket == GridBucket.Crowd) {
                                    IconButton(
                                        icon = Icons.Eye,
                                        label = WatchText.watchCamera(person.name),
                                        onClick = press,
                                        variant = IconButtonVariant.Primary,
                                        size = ButtonSize.Sm,
                                    )
                                } else {
                                    Button(
                                        WatchText.WATCH,
                                        onClick = press,
                                        variant = ButtonVariant.Primary,
                                        size = ButtonSize.Sm,
                                        startIcon = Icons.Eye,
                                    )
                                }
                            }
                        }
                        ParticipantTile(person, bucket, Modifier.fillMaxSize(), action)
                    }
                    TileMarks(person, bucket, Modifier.align(Alignment.TopStart), openShare)
                }
            }
        }
        is CallTile.Screen -> {
            val watching = person.screenWatched
            ScreenShareTile(
                person,
                modifier,
                compact = bucket == GridBucket.Crowd,
                // Watch stream and opening it large are one press (the screen watches it first).
                clickLabel = if (watching) shareTileAction(focused = false) else WatchText.watchScreen(person.name),
                onClick = onOpenShare?.let { open -> { open(person.id) } },
                onLongClick = onOpenPerson?.let { open -> { open(person.id) } },
            )
        }
    }
}

/** The Live mark on a sharer's tile; with [onClick] a press of it opens their share large. */
@Composable
private fun LiveMark(onClick: (() -> Unit)?) {
    Box(
        modifier = if (onClick == null) {
            Modifier.testTagModifier(LIVE_MARK_TAG)
        } else {
            // A finger needs more than the chip: the press reaches the touch height around it.
            Modifier
                .testTagModifier(LIVE_MARK_TAG)
                .clickable(onClickLabel = shareTileAction(focused = false), role = Role.Button, onClick = onClick)
                .sizeIn(minWidth = Kit.density.hitArea, minHeight = Kit.density.hitArea)
        },
    ) {
        // A person's tile is a fill, and so is a pill on the call view: drawn as on a fill, the chip
        // is the surface colour of the marks beside it, over the tile and over a camera.
        CompositionLocalProvider(LocalKitSurface provides KitSurface.Fill) {
            Pill(LIVE_MARK, tone = PillTone.Danger, small = true)
        }
    }
}

/** The Live mark, for tests. */
const val LIVE_MARK_TAG = "live-mark"

/** The chip of a playing sound, for tests. */
const val TILE_SOUND_TAG = "tile-sound"

/**
 * The tile's top-start row (desktop's): a poor or lost connection, then the sound they are playing,
 * cut with an ellipsis before it reaches a video tile's mute marks in the other corner; where that
 * leaves no readable part of the name, its emoji alone ([TileSound.chipText]). A sharer's Live chip
 * leads the row, or goes under it where the mute marks leave it too little. Silent: the tile's
 * description says both.
 */
@Composable
internal fun TileMarks(
    person: VoiceParticipant,
    bucket: GridBucket,
    modifier: Modifier = Modifier,
    onOpenShare: (() -> Unit)? = null,
    /** As [VideoTile]'s `badgesEndInset`: the room a button takes beyond the mute marks. */
    badgesEndInset: Dp = 0.dp,
) {
    val marks = if (person.video == null) 0 else person.badges().size
    val clear = if (marks == 0) {
        0.dp
    } else {
        videoBadgeSize(bucket) * marks + Tokens.Space.Xs * (marks + 2)
    }
    BoxWithConstraints(modifier.padding(Tokens.Space.Sm)) {
        // Beside the mute marks where the chip fits whole, else on a line of its own under them.
        val liveBelow = person.live && marks > 0 && run {
            val live = rememberTextMeasurer().measure(LIVE_MARK, kitTextStyle(TextVariant.Tag), softWrap = false, maxLines = 1).size.width
            maxWidth - clear - badgesEndInset < with(LocalDensity.current) { live.toDp() } + Tokens.Space.Sm * 2
        }
        Column(verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            Row(
                modifier = Modifier
                    .padding(end = clear + badgesEndInset)
                    // The marks' line stays, so the Live chip under it is clear of them.
                    .heightIn(min = if (liveBelow) videoBadgeSize(bucket) else 0.dp),
                horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
                // The Live mark's touch area is taller than the marks beside it: keep them level with it.
                verticalAlignment = if (person.live && !liveBelow && onOpenShare != null) Alignment.Top else Alignment.CenterVertically,
            ) {
                if (person.live && !liveBelow) LiveMark(onOpenShare)
                TileQuality(person.quality)
                person.sound?.let { sound ->
                    val measurer = rememberTextMeasurer()
                    val style = kitTextStyle(TextVariant.Small)
                    BoxWithConstraints(Modifier.weight(1f, fill = false)) {
                        val room = with(LocalDensity.current) { (maxWidth - Tokens.Space.Xs * 2).roundToPx() }
                        val text = sound.chipText(room) { measurer.measure(it, style, softWrap = false, maxLines = 1).size.width }
                        Box(
                            Modifier
                                .clearAndSetSemantics { testTag = TILE_SOUND_TAG }
                                .clip(RoundedCornerShape(Tokens.Radius.Sm))
                                .background(Kit.palette.surface)
                                .padding(horizontal = Tokens.Space.Xs, vertical = Tokens.Space.TwoXs),
                        ) {
                            Text(text, variant = TextVariant.Small, tone = TextTone.Default, truncate = true)
                        }
                    }
                }
            }
            if (liveBelow) LiveMark(onOpenShare)
        }
    }
}

/**
 * A person's tile that takes a finger: a press calls [onView] (their camera, large, or back from
 * it) and a long press opens their options ([onOpen] with their id); without [onView] both open the
 * options. One button for TalkBack that still says the whole tile. With neither it is the tile alone.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun PersonPress(
    person: VoiceParticipant,
    modifier: Modifier,
    onOpen: ((String) -> Unit)?,
    onWatch: (() -> Unit)? = null,
    onOpenShare: (() -> Unit)? = null,
    onView: (() -> Unit)? = null,
    viewLabel: String = shareTileAction(focused = false),
    tile: @Composable (Modifier) -> Unit,
) {
    if (onOpen == null && onView == null) {
        tile(modifier)
        return
    }
    val interaction = remember { MutableInteractionSource() }
    val shape = RoundedCornerShape(Tokens.Radius.Card)
    val open = onOpen?.let { open -> { open(person.id) } }
    val press = onView ?: open ?: return
    val label = if (onView != null) viewLabel else TILE_OPTIONS_ACTION
    Box(
        // No clip of its own: the tile inside rounds itself, and a second clip would change its
        // corners' edge pixels.
        modifier
            .focusRing(interaction, shape)
            .combinedClickable(interaction, indication = null, role = Role.Button, onLongClick = open, onClick = press)
            .clearAndSetSemantics {
                contentDescription = person.description()
                role = Role.Button
                onClick(label = label) { press(); true }
                if (open != null) onLongClick(label = TILE_OPTIONS_ACTION) { open(); true }
                // The tile is one node for TalkBack, so its Watch button and Live mark are actions on it.
                val actions = listOfNotNull(
                    onWatch?.let { watch -> CustomAccessibilityAction(WatchText.watchCamera(person.name)) { watch(); true } },
                    onOpenShare?.let { open -> CustomAccessibilityAction(WatchText.watchScreen(person.name)) { open(); true } },
                )
                if (actions.isNotEmpty()) customActions = actions
            },
    ) {
        tile(Modifier.fillMaxSize())
    }
}
