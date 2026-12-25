// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit.chat

import android.view.accessibility.AccessibilityManager
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculateCentroid
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.input.pointer.util.VelocityTracker
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.isTraversalGroup
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.layout.onSizeChanged
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.ButtonSize
import app.semaphorechat.android.kit.ButtonVariant
import app.semaphorechat.android.kit.Button
import app.semaphorechat.android.kit.IconButton
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.KitSurface
import app.semaphorechat.android.kit.LocalKitStill
import app.semaphorechat.android.kit.LocalKitSurface
import app.semaphorechat.android.kit.Slider
import app.semaphorechat.android.kit.Spinner
import app.semaphorechat.android.kit.SpinnerSize
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.TextTone
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.collectOnMain
import androidx.compose.material3.LocalContentColor
import kotlin.math.abs
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch

/** The viewer's words (the web kit's `MediaViewer`), shared with the tests. */
object MediaViewerText {
    const val CLOSE = "Close"
    const val SHARE = "Share"
    const val SAVE = "Save"
    const val NEXT = "Next picture"
    const val PREVIOUS = "Previous picture"
    const val FAILED = "Couldn't load the picture"
    const val VIDEO_FAILED = "Couldn't play the video"
    const val PLAY = "Play"
    const val PAUSE = "Pause"
    const val MUTE = "Mute"
    const val UNMUTE = "Unmute"
    const val POSITION = "Position"
    fun loading(name: String) = "Loading ${displayName(name)}"
    fun count(index: Int, total: Int) = "${index + 1} of $total"
}

/** A picture or video in the viewer: a message's attachment. */
data class MediaItem(
    val fileId: String,
    val name: String,
    val mimeType: String,
    val video: Boolean,
    /** The server has a small copy: the tile drew it, and the viewer shows it while the file loads. */
    val thumbnail: Boolean,
    /** What the message says the file is, so a file too big to decode is never fetched. */
    val sizeBytes: Long? = null,
)

/**
 * Where the viewer gets a picture at full screen size: the app's loader over core's `file`, or
 * the stories' fixtures. A GIF or WebP comes back [RemotePicture.Animated] so it plays.
 */
fun interface ViewerPictures {
    fun picture(fileId: String, mimeType: String, sizeBytes: Long?): StateFlow<RemotePicture>
}

private val NO_PICTURES = ViewerPictures { _, _, _ -> MutableStateFlow(RemotePicture.Failed) }

/** The viewer's full-size pictures, provided around it. Without one it shows the tile's picture. */
val LocalViewerPictures = staticCompositionLocalOf { NO_PICTURES }

/**
 * A video's playback as the viewer draws it: the app's player reports it, the stories fake it.
 * [rendered] is true once the first frame is on the surface (the still shows until then).
 */
data class VideoFace(
    val ready: Boolean = false,
    val rendered: Boolean = false,
    val playing: Boolean = false,
    val positionMs: Long = 0,
    val durationMs: Long = 0,
    val muted: Boolean = false,
    val failed: Boolean = false,
    /** Said in place of [MediaViewerText.VIDEO_FAILED] when the reason is known. */
    val refusal: String? = null,
    val width: Int = 0,
    val height: Int = 0,
    /** The speed's label ("1.5x"), worded by core; empty: no speed button. */
    val speedLabel: String = "",
)

/** How a pager page asks for a video: the app's player (playing only while [active]), or a still. */
typealias VideoPage = @Composable BoxScope.(item: MediaItem, active: Boolean, chrome: Boolean) -> Unit

/** What a video page is without a player: its still, and Play. */
private val STILL_VIDEO: VideoPage = { item, _, chrome ->
    VideoView(item, VideoFace(), chrome, onPlayPause = {}, onSeek = {}, onMute = {}) {}
}

/** The bars' fill over a picture: the ground, letting a little of the picture through. */
private const val BAR_ALPHA = 0.85f

/**
 * A message's pictures and videos, one at a time, filling the screen (the web kit's
 * `MediaViewer`, design/guide components.md, with its touch variant): the name and "2 of 5" at
 * the top with Close, Share and Save. A sideways swipe steps (accessibility actions do too; there
 * are no Previous and Next buttons on a phone), a pinch or a double tap zooms a picture, a drag
 * pans it, and a drag up or down on a fitted one closes it, as do Close and Back. A tap hides and
 * shows the bars (they stay while a screen reader is on). Until the full picture is in, the
 * tile's one shows with a spinner; one that fails says so.
 *
 * Draw it last inside the screen's root, so it covers the rest and takes Back first.
 */
@Composable
fun MediaViewer(
    items: List<MediaItem>,
    index: Int,
    onIndexChange: (Int) -> Unit,
    onClose: () -> Unit,
    onShare: () -> Unit,
    onSave: () -> Unit,
    modifier: Modifier = Modifier,
    /** The save is on its way: Save spins. */
    saving: Boolean = false,
    video: VideoPage = STILL_VIDEO,
) {
    if (items.isEmpty()) return
    BackHandler(onBack = onClose)
    val palette = Kit.palette
    val still = LocalKitStill.current || !animationsOn()
    val start = index.coerceIn(0, items.lastIndex)
    val pager = rememberPagerState(initialPage = start) { items.size }
    val scope = rememberCoroutineScope()
    val currentIndex by rememberUpdatedState(onIndexChange)
    LaunchedEffect(pager) {
        androidx.compose.runtime.snapshotFlow { pager.settledPage }.collect { currentIndex(it) }
    }
    val reader = screenReaderOn()
    var chromeShown by remember { mutableStateOf(true) }
    val chrome = chromeShown || reader
    var zoomed by remember { mutableStateOf(false) }
    val dismiss = remember { Animatable(0f) }
    var height by remember { mutableStateOf(0f) }
    var width by remember { mutableStateOf(0f) }
    val close by rememberUpdatedState(onClose)
    // Let go far enough to close, and sliding away: the slide ends in close().
    var closing by remember { mutableStateOf(false) }
    // A rotation cancels a drag before its end runs: the picture would stay displaced, paging off.
    // It cancels a slide away too, which still closes.
    LaunchedEffect(width, height) {
        val leaving = closing
        closing = false
        dismiss.snapTo(0f)
        if (leaving) close()
    }
    val shown = items[pager.settledPage.coerceIn(0, items.lastIndex)]
    val progress = ZoomRules.dismissProgress(dismiss.value, height)

    fun step(to: Int) {
        if (to in items.indices) scope.launch { if (still) pager.scrollToPage(to) else pager.animateScrollToPage(to) }
    }

    val endDismiss: (Float, Float) -> Unit = { dragY, velocity ->
        scope.launch {
            if (ZoomRules.dismisses(dragY, velocity, height)) {
                if (!still) {
                    val target = if (dragY < 0f) -height else height
                    closing = true
                    dismiss.animateTo(target, tween(Tokens.Motion.FastMs.toInt()))
                    closing = false
                }
                close()
            } else if (still) {
                dismiss.snapTo(0f)
            } else {
                dismiss.animateTo(0f, tween(Tokens.Motion.FastMs.toInt()))
            }
        }
    }

    Box(
        modifier
            .fillMaxSize()
            .testTag("media-viewer")
            .background(palette.ground.copy(alpha = 1f - progress * 0.6f))
            // Hit, so nothing under the viewer is: it consumes nothing itself.
            .pointerInput(Unit) { awaitEachGesture { awaitFirstDown(requireUnconsumed = false) } }
            .semantics {
                paneTitle = displayName(shown.name)
                isTraversalGroup = true
            }
            .onSizeChanged {
                height = it.height.toFloat()
                width = it.width.toFloat()
            },
    ) {
        CompositionLocalProvider(LocalKitSurface provides KitSurface.Ground, LocalContentColor provides palette.text) {
            HorizontalPager(
                state = pager,
                modifier = Modifier.fillMaxSize().graphicsLayer { translationY = dismiss.value },
                userScrollEnabled = !zoomed && dismiss.value == 0f,
                key = { items[it].fileId + "#" + it },
            ) { page ->
                val item = items[page]
                val active = page == pager.settledPage
                val actions = buildList {
                    if (page < items.lastIndex) add(CustomAccessibilityAction(MediaViewerText.NEXT) { step(page + 1); true })
                    if (page > 0) add(CustomAccessibilityAction(MediaViewerText.PREVIOUS) { step(page - 1); true })
                }
                Box(
                    Modifier.fillMaxSize().semantics { customActions = actions },
                    contentAlignment = Alignment.Center,
                ) {
                    val onTap = { chromeShown = !chromeShown }
                    val onDrag: (Float) -> Unit = { dy ->
                        closing = false
                        scope.launch { dismiss.snapTo(dy) }
                    }
                    if (item.video) {
                        Gestures(
                            zoom = remember { mutableStateOf(Zoom()) },
                            contentWidth = 0f,
                            contentHeight = 0f,
                            zoomable = false,
                            onTap = onTap,
                            onDismissDrag = onDrag,
                            onDismissEnd = endDismiss,
                        ) { video(item, active, chrome) }
                    } else {
                        PicturePage(item, active, onTap, onDrag, endDismiss, onZoomed = { if (active) zoomed = it })
                    }
                }
            }
            AnimatedVisibility(
                visible = chrome,
                enter = if (still) fadeIn(tween(0)) else fadeIn(tween(Tokens.Motion.FastMs.toInt())),
                exit = if (still) fadeOut(tween(0)) else fadeOut(tween(Tokens.Motion.FastMs.toInt())),
                modifier = Modifier.align(Alignment.TopCenter),
            ) {
                TopBar(
                    name = shown.name,
                    count = if (items.size > 1) MediaViewerText.count(pager.settledPage, items.size) else null,
                    onClose = onClose,
                    onShare = onShare,
                    onSave = onSave,
                    saving = saving,
                )
            }
        }
    }
}

@Composable
private fun TopBar(name: String, count: String?, onClose: () -> Unit, onShare: () -> Unit, onSave: () -> Unit, saving: Boolean) {
    val palette = Kit.palette
    Row(
        Modifier
            .fillMaxWidth()
            .background(palette.ground.copy(alpha = BAR_ALPHA))
            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
            .padding(horizontal = Tokens.Space.Xs, vertical = Tokens.Space.Xs),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        IconButton(Icons.X, label = MediaViewerText.CLOSE, onClick = onClose)
        Column(Modifier.weight(1f)) {
            Text(displayName(name), variant = TextVariant.BodyStrong, truncate = true, heading = true)
            if (count != null) Text(count, variant = TextVariant.Meta, tone = TextTone.Secondary)
        }
        IconButton(Icons.Share2, label = MediaViewerText.SHARE, onClick = onShare)
        IconButton(Icons.Download, label = MediaViewerText.SAVE, onClick = onSave, loading = saving)
    }
}

/**
 * A picture: the full one when it is in (playing when it animates), else the tile's with a
 * spinner, or the failure. Zoomed with [Gestures].
 */
@Composable
private fun BoxScope.PicturePage(
    item: MediaItem,
    active: Boolean,
    onTap: () -> Unit,
    onDismissDrag: (Float) -> Unit,
    onDismissEnd: (Float, Float) -> Unit,
    onZoomed: (Boolean) -> Unit,
) {
    val tiles = LocalAttachmentImages.current
    val pictures = LocalViewerPictures.current
    val preview by remember(tiles, item) { tiles.image(item.fileId, item.thumbnail, item.sizeBytes) }.collectOnMain()
    val full by remember(pictures, item) { pictures.picture(item.fileId, item.mimeType, item.sizeBytes) }.collectOnMain()
    val zoom = remember { mutableStateOf(Zoom()) }
    LaunchedEffect(active) { if (!active) zoom.value = Zoom() }
    LaunchedEffect(zoom.value.zoomed, active) { if (active) onZoomed(zoom.value.zoomed) }
    val sized: ImageBitmap? = when (val f = full) {
        is RemotePicture.Still -> f.image
        is RemotePicture.Animated -> f.first
        else -> (preview as? ImageLoad.Ready)?.image
    }
    // Read through the configuration: a fold onto another density recomposes it.
    val configuration = LocalConfiguration.current
    val context = LocalContext.current
    val maxSide = remember(configuration) {
        context.resources.displayMetrics.let { maxOf(it.widthPixels, it.heightPixels) }.coerceAtLeast(1)
    }
    Gestures(
        zoom = zoom,
        contentWidth = sized?.width?.toFloat() ?: 0f,
        contentHeight = sized?.height?.toFloat() ?: 0f,
        zoomable = sized != null,
        onTap = onTap,
        onDismissDrag = onDismissDrag,
        onDismissEnd = onDismissEnd,
    ) {
        val layer = Modifier.fillMaxSize().graphicsLayer {
            scaleX = zoom.value.scale
            scaleY = zoom.value.scale
            translationX = zoom.value.x
            translationY = zoom.value.y
        }
        val description = Modifier.semantics { contentDescription = displayName(item.name) }
        when (val f = full) {
            is RemotePicture.Still -> Image(f.image, null, layer.then(description), contentScale = ContentScale.Fit)
            is RemotePicture.Animated -> AnimatedPicture(f, maxSide, layer.then(description))
            else -> {
                (preview as? ImageLoad.Ready)?.let { Image(it.image, null, layer.then(description), contentScale = ContentScale.Fit) }
                if (f == RemotePicture.Loading) {
                    Spinner(Modifier.align(Alignment.Center), size = SpinnerSize.Lg, label = MediaViewerText.loading(item.name))
                } else {
                    Text(
                        MediaViewerText.FAILED,
                        modifier = Modifier.align(if (preview is ImageLoad.Ready) Alignment.BottomCenter else Alignment.Center)
                            .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom))
                            .padding(Tokens.Space.Xl),
                        tone = TextTone.Secondary,
                    )
                }
            }
        }
    }
}

/**
 * The viewer's touch: a pinch zooms about the fingers, a drag pans a zoomed picture, a vertical
 * drag on a fitted one is handed to [onDismissDrag] (and [onDismissEnd] with its speed when let
 * go), a sideways one is left to the pager. A tap is [onTap], a double tap zooms in or back out.
 */
@Composable
private fun BoxScope.Gestures(
    zoom: MutableState<Zoom>,
    contentWidth: Float,
    contentHeight: Float,
    zoomable: Boolean,
    onTap: () -> Unit,
    onDismissDrag: (Float) -> Unit,
    onDismissEnd: (Float, Float) -> Unit,
    content: @Composable BoxScope.() -> Unit,
) {
    BoxWithConstraints(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        val viewW = constraints.maxWidth.toFloat()
        val viewH = constraints.maxHeight.toFloat()
        val (fitW, fitH) = ZoomRules.fit(contentWidth, contentHeight, viewW, viewH)
        // The view or the fit changed (a rotation, a fold): bring a zoom made for the old one back
        // inside the picture's overhang. Written here, in the measure pass, so no frame draws it
        // out of place; a fit of 0 is a picture still loading.
        if (fitW > 0f) {
            val clamped = ZoomRules.clamp(zoom.value, fitW, fitH, viewW, viewH)
            if (clamped != zoom.value) zoom.value = clamped
        }
        val tap by rememberUpdatedState(onTap)
        val drag by rememberUpdatedState(onDismissDrag)
        val end by rememberUpdatedState(onDismissEnd)
        Box(
            Modifier
                .fillMaxSize()
                .pointerInput(zoomable, fitW, fitH, viewW, viewH) {
                    detectTapGestures(
                        onTap = { tap() },
                        onDoubleTap = if (zoomable) {
                            { at ->
                                zoom.value = ZoomRules.doubleTap(zoom.value, at.x - viewW / 2f, at.y - viewH / 2f, fitW, fitH, viewW, viewH)
                            }
                        } else {
                            null
                        },
                    )
                }
                .pointerInput(zoomable, fitW, fitH, viewW, viewH) {
                    val slop = viewConfiguration.touchSlop
                    awaitEachGesture {
                        val down = awaitFirstDown(requireUnconsumed = false)
                        val tracker = VelocityTracker()
                        tracker.addPosition(down.uptimeMillis, down.position)
                        // 0: not decided yet, 1: zoom and pan, 2: dismiss, 3: someone else's (the pager's).
                        var mode = 0
                        var moved = Offset.Zero
                        var dismissY = 0f
                        while (true) {
                            val event = awaitPointerEvent()
                            val pressed = event.changes.count { it.pressed }
                            if (pressed == 0) break
                            if (mode == 0 && event.changes.any { it.isConsumed }) mode = 3
                            if (mode == 3) continue
                            val pan = event.calculatePan()
                            if (mode == 0) {
                                if (zoomable && pressed >= 2) {
                                    mode = 1
                                } else {
                                    moved += pan
                                    if (moved.getDistance() > slop) {
                                        mode = when {
                                            zoom.value.zoomed -> 1
                                            abs(moved.y) > abs(moved.x) -> 2
                                            else -> 3
                                        }
                                    }
                                }
                            }
                            when (mode) {
                                1 -> {
                                    val centroid = event.calculateCentroid(useCurrent = true)
                                    val factor = if (zoomable) event.calculateZoom() else 1f
                                    zoom.value = ZoomRules.transform(
                                        zoom.value,
                                        centroid.x - viewW / 2f,
                                        centroid.y - viewH / 2f,
                                        pan.x,
                                        pan.y,
                                        factor,
                                        fitW,
                                        fitH,
                                        viewW,
                                        viewH,
                                    )
                                    event.changes.forEach { if (it.positionChanged()) it.consume() }
                                }
                                2 -> {
                                    dismissY += pan.y
                                    event.changes.firstOrNull()?.let { tracker.addPosition(it.uptimeMillis, it.position) }
                                    drag(dismissY)
                                    event.changes.forEach { if (it.positionChanged()) it.consume() }
                                }
                            }
                        }
                        if (mode == 2) end(dismissY, tracker.calculateVelocity().y)
                    }
                },
            contentAlignment = Alignment.Center,
            content = content,
        )
    }
}

/**
 * A video in the viewer: the [surface] the player draws on, sized to the video, with the still
 * over it until the first frame, a spinner until it is ready, and the controls along the bottom
 * while the bars show (Play or Pause, the position, Mute).
 */
@Composable
fun BoxScope.VideoView(
    item: MediaItem,
    face: VideoFace,
    chrome: Boolean,
    onPlayPause: () -> Unit,
    onSeek: (Long) -> Unit,
    onMute: () -> Unit,
    /** The next playback speed; null: no button. */
    onSpeed: (() -> Unit)? = null,
    surface: @Composable (Modifier) -> Unit,
) {
    val tiles = LocalAttachmentImages.current
    val still by remember(tiles, item) {
        if (item.thumbnail) tiles.image(item.fileId, true, item.sizeBytes) else MutableStateFlow(ImageLoad.Failed)
    }.collectOnMain()
    val image = (still as? ImageLoad.Ready)?.image
    val width = if (face.width > 0) face.width.toFloat() else image?.width?.toFloat() ?: 16f
    val height = if (face.height > 0) face.height.toFloat() else image?.height?.toFloat() ?: 9f
    BoxWithConstraints(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        val (fitW, fitH) = ZoomRules.fit(width, height, constraints.maxWidth.toFloat(), constraints.maxHeight.toFloat())
        val density = LocalDensity.current
        Box(
            with(density) { Modifier.size(fitW.toDp(), fitH.toDp()) }
                .semantics { contentDescription = displayName(item.name) },
        ) {
            surface(Modifier.fillMaxSize())
            // The still until the first frame; gone when it can't play, so the failure reads on the ground.
            if (!face.rendered && !face.failed && image != null) Image(image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
        }
    }
    when {
        face.failed -> Text(face.refusal ?: MediaViewerText.VIDEO_FAILED, Modifier.align(Alignment.Center).padding(Tokens.Space.Xl), tone = TextTone.Secondary)
        !face.ready && face.playing -> Spinner(Modifier.align(Alignment.Center), size = SpinnerSize.Lg, label = MediaViewerText.loading(item.name))
    }
    if (chrome && !face.failed) {
        val palette = Kit.palette
        Row(
            Modifier
                .align(Alignment.BottomCenter)
                .fillMaxWidth()
                .background(palette.ground.copy(alpha = BAR_ALPHA))
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal))
                .padding(horizontal = Tokens.Space.Xs, vertical = Tokens.Space.Xs),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
        ) {
            IconButton(
                if (face.playing) Icons.Pause else Icons.Play,
                label = if (face.playing) MediaViewerText.PAUSE else MediaViewerText.PLAY,
                onClick = onPlayPause,
            )
            Text(playTime(face.positionMs), variant = TextVariant.Meta, tone = TextTone.Secondary)
            Box(Modifier.weight(1f)) {
                Slider(
                    label = MediaViewerText.POSITION,
                    value = face.positionMs.coerceIn(0, face.durationMs.coerceAtLeast(0)).toFloat(),
                    onValueChange = { onSeek(it.toLong()) },
                    max = face.durationMs.coerceAtLeast(1).toFloat(),
                    step = 1f,
                    formatValue = { playTime(it.toLong()) },
                    labelHidden = true,
                    enabled = face.ready,
                )
            }
            Text(playTime(face.durationMs), variant = TextVariant.Meta, tone = TextTone.Secondary)
            if (onSpeed != null && face.speedLabel.isNotEmpty()) {
                Button(
                    face.speedLabel,
                    onClick = onSpeed,
                    variant = ButtonVariant.Text,
                    size = ButtonSize.Sm,
                    modifier = Modifier.semantics { contentDescription = AudioText.speed(face.speedLabel) },
                )
            }
            IconButton(
                if (face.muted) Icons.VolumeX else Icons.Volume2,
                label = if (face.muted) MediaViewerText.UNMUTE else MediaViewerText.MUTE,
                onClick = onMute,
                size = ButtonSize.Md,
            )
        }
    }
}

/** A position or a length as `m:ss`, or `h:mm:ss` past an hour. */
fun playTime(ms: Long): String {
    val seconds = (ms.coerceAtLeast(0) / 1000)
    val h = seconds / 3600
    val m = (seconds % 3600) / 60
    val s = seconds % 60
    return if (h > 0) "%d:%02d:%02d".format(h, m, s) else "%d:%02d".format(m, s)
}

/** Whether a screen reader is exploring by touch: the bars then stay, so its user can reach them. */
@Composable
private fun screenReaderOn(): Boolean {
    val context = LocalContext.current
    return remember(context) {
        context.getSystemService(AccessibilityManager::class.java)?.isTouchExplorationEnabled == true
    }
}
