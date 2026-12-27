// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.voice

import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.layout.layout
import android.annotation.SuppressLint
import android.content.Context
import android.os.Handler
import android.os.Looper
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.key
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.standOutFill
import io.livekit.android.renderer.TextureViewRenderer
import livekit.org.webrtc.RendererCommon
import kotlin.math.min
import kotlin.math.roundToInt

/** Test tag of the pill of mute marks on a video tile. */
const val VIDEO_BADGES_TAG = "video-badges"

/** A picture's size in pixels, upright (after the frames' rotation). */
data class PictureSize(val width: Int, val height: Int)

/** True where the tiles draw no picture, only their placeholder, so no stream is kept at their size. */
val LocalPicturesOff = compositionLocalOf { false }

/**
 * A video track a [VideoTile] draws. The app implements it over LiveKit's
 * `LocalVideoTrack`/`RemoteVideoTrack`; a story hands in its own, so the layout, the mirror and the
 * avatar fallback render without a room.
 */
interface VideoSurface {
    /** The frames' size once a renderer has reported one; Compose state in the app's version. */
    val size: PictureSize?

    /** A renderer saw frames of [size]. Called on the main thread. No default: a wrapper must pass both on. */
    fun sized(size: PictureSize)

    /** Initialises [renderer] and attaches it to the track's frames. Called once per tile. */
    fun attach(renderer: TextureViewRenderer)

    /** Detaches the renderer and releases it. Called when the tile leaves. */
    fun detach(renderer: TextureViewRenderer)
}

/** A [TextureViewRenderer] that also reports the frames' upright size, on the main thread. */
// Made in code only, never from a layout file.
@SuppressLint("ViewConstructor")
internal class PictureRenderer(context: Context, private val onSize: (PictureSize) -> Unit) : TextureViewRenderer(context) {
    private val main = Handler(Looper.getMainLooper())

    // Called on the render thread.
    override fun onFrameResolutionChanged(videoWidth: Int, videoHeight: Int, rotation: Int) {
        super.onFrameResolutionChanged(videoWidth, videoHeight, rotation)
        val sideways = rotation % 180 != 0
        val size = PictureSize(if (sideways) videoHeight else videoWidth, if (sideways) videoWidth else videoHeight)
        main.post { onSize(size) }
    }
}

/**
 * [video]'s frames. [fit] shows the whole picture, letterboxed: the renderer crops to whatever exact
 * size it is given, whatever its scaling type, so a fitted one is left to size itself to the
 * picture's shape within the box. Otherwise it fills the box and crops.
 */
@Composable
internal fun BoxScope.PictureView(video: VideoSurface, fit: Boolean, mirror: Boolean = false) {
    val context = LocalContext.current
    // Keyed by the track: a new track gets a new renderer and a new view node, since the old
    // renderer was released by detach and an AndroidView keeps the view its factory made.
    key(video) {
        val renderer = remember { PictureRenderer(context, video::sized) }
        DisposableEffect(renderer) {
            video.attach(renderer)
            onDispose { video.detach(renderer) }
        }
        AndroidView(
            factory = { renderer },
            modifier = if (fit) Modifier.align(Alignment.Center) else Modifier.fillMaxSize(),
            update = {
                it.setMirror(mirror)
                if (fit) it.setScalingType(RendererCommon.ScalingType.SCALE_ASPECT_FIT)
            },
        )
    }
}

/** A mute mark's size on a video tile. */
internal fun videoBadgeSize(bucket: GridBucket): Dp = if (bucket == GridBucket.Crowd) 16.dp else 20.dp

/**
 * What the camera sees while the app looks for something in it: the full width given, 3:4 where
 * that is at most half the screen high and shorter where not (a phone on its side keeps the buttons
 * under it near), cropped to fit, never mirrored, with a camera mark until [video]'s first frame. It says nothing to TalkBack: the
 * screen's own words say what to point at.
 */
@Composable
fun Viewfinder(video: VideoSurface?, modifier: Modifier = Modifier) {
    val palette = Kit.palette
    val halfHigh = with(LocalDensity.current) { (LocalWindowInfo.current.containerSize.height / 2).toDp() }
    Box(
        modifier = modifier
            .fillMaxWidth()
            .layout { measurable, constraints ->
                val width = constraints.maxWidth
                val height = min((width / VIEWFINDER_RATIO).roundToInt(), halfHigh.roundToPx())
                val placeable = measurable.measure(Constraints.fixed(width, height))
                layout(width, height) { placeable.place(0, 0) }
            }
            .clip(RoundedCornerShape(Tokens.Radius.Card))
            .background(palette.standOutFill(Kit.surface))
            .clearAndSetSemantics { },
    ) {
        Icon(
            Icons.Video,
            contentDescription = null,
            tint = palette.text,
            modifier = Modifier.align(Alignment.Center).size(Tokens.Icon.Xl).alpha(Tokens.State.Disabled),
        )
        if (video != null && !LocalPicturesOff.current) PictureView(video, fit = false)
    }
}

private const val VIEWFINDER_RATIO = 3f / 4f

/**
 * One person's tile with their video (the web's video `MediaTile`): the camera filling the tile,
 * their name on a strip along the bottom, the mute marks on a pill in the top corner, and the
 * speaking ring over the video. [mirror] flips your own camera,
 * as a mirror does. With no [video], or while [paused], it is the avatar tile instead. [fit] shows
 * the whole picture, letterboxed (the large view), where a grid tile fills itself and crops.
 * [badgesEndInset] keeps the mute marks clear of a button laid over the top corner.
 */
@Composable
fun VideoTile(
    person: VoiceParticipant,
    bucket: GridBucket,
    video: VideoSurface?,
    modifier: Modifier = Modifier,
    mirror: Boolean = false,
    paused: Boolean = false,
    fit: Boolean = false,
    badgesEndInset: Dp = 0.dp,
) {
    if (video == null || paused) {
        ParticipantTile(person, bucket, modifier)
        return
    }
    val palette = Kit.palette
    val shape = RoundedCornerShape(Tokens.Radius.Card)
    Box(
        modifier = modifier
            .clip(shape)
            .background(palette.standOutFill(Kit.surface))
            .clearAndSetSemantics { contentDescription = person.description() },
    ) {
        // Visible until the first frame arrives, and in a story with no track.
        Icon(
            Icons.Video,
            contentDescription = null,
            tint = palette.text,
            modifier = Modifier
                .align(Alignment.Center)
                .size(Tokens.Icon.Xl)
                .alpha(Tokens.State.Disabled),
        )
        if (!LocalPicturesOff.current) PictureView(video, fit, mirror)
        val badges = person.badges()
        if (badges.isNotEmpty()) {
            // An opaque pill (the name strip's fill) so the marks read over any video.
            Row(
                modifier = Modifier
                    .testTag(VIDEO_BADGES_TAG)
                    .align(Alignment.TopEnd)
                    .padding(Tokens.Space.Xs)
                    .padding(end = badgesEndInset)
                    .clip(CircleShape)
                    .background(palette.standOutFill(Kit.surface))
                    .padding(Tokens.Space.Xs),
                horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
            ) {
                badges.forEach { VoiceBadgeChip(it, videoBadgeSize(bucket)) }
            }
        }
        Row(
            modifier = Modifier
                .align(Alignment.BottomStart)
                .fillMaxWidth()
                .background(palette.standOutFill(Kit.surface))
                .padding(horizontal = Tokens.Space.Sm, vertical = Tokens.Space.Xs),
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                person.shownName(),
                variant = if (bucket == GridBucket.Crowd) TextVariant.Small else TextVariant.Meta,
                tone = TextTone.Default,
                truncate = true,
                modifier = Modifier.weight(1f, fill = false),
            )
            ReplayMark(person)
        }
        // Last, so it is over the video and the name strip too: a border on the box itself would sit under it.
        Box(
            modifier = Modifier
                .matchParentSize()
                .border(Tokens.Border.Selected, if (person.speaking) palette.positive else Color.Transparent, shape),
        )
    }
}
