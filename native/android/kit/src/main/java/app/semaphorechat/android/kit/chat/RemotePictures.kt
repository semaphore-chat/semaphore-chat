// Semaphore Chat's Android Compose kit. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.kit.chat

import android.database.ContentObserver
import android.graphics.ImageDecoder
import android.graphics.drawable.Drawable
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicText
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.design.Icons
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.Icon
import app.semaphorechat.android.kit.IconSize
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.TextVariant
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.kitTextStyle
import app.semaphorechat.android.kit.standOutFill
import com.google.accompanist.drawablepainter.rememberDrawablePainter
import java.nio.ByteBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.withContext

/** Which cap a picture from another site is fetched under (`semaphore_net::third_party`'s kinds). */
enum class RemoteKind { LinkImage, Gif }

/** A picture from another site: on its way, ready, or one that won't be drawn. */
sealed interface RemotePicture {
    data object Loading : RemotePicture
    data object Failed : RemotePicture

    /** A still picture, decoded at the size it is drawn at. */
    data class Still(val image: ImageBitmap) : RemotePicture

    /**
     * A GIF or WebP that may animate: its file, decoded frame by frame as it plays (Android's own
     * decoder keeps a frame or two, not the whole animation), and its first frame for when it
     * can't play (before Android 9, or with animations turned off).
     */
    class Animated(val bytes: ByteArray, val first: ImageBitmap) : RemotePicture
}

/**
 * Where link cards and GIF embeds get their pictures: the app's loader over the mobile library's
 * one gate (`MobileHost.thirdPartyImage`), or the stories' fixtures.
 */
fun interface RemotePictures {
    fun picture(url: String, kind: RemoteKind): StateFlow<RemotePicture>
}

/**
 * The pictures from other sites, provided around the chat **only while the Privacy setting allows
 * them**. Null (the default) means off: cards keep their words, GIFs show as their link, and
 * nothing is asked for.
 */
val LocalRemotePictures = staticCompositionLocalOf<RemotePictures?> { null }

/** The kit's link-card and GIF texts, shared with the tests. */
object RemoteText {
    const val GIF = "GIF"
    fun open(site: String) = "Open $site"
}

/** The tags the tests find the pictures by: present only while a picture is asked for. */
object RemoteTags {
    const val CARD = "link-card"
    const val CARD_IMAGE = "link-card-image"
    const val GIF = "gif-embed"
}

/** A GIF's largest box (desktop's `GIF_MAX`, 400×300, scaled for a phone's row). */
val GIF_MAX_WIDTH: Dp = 300.dp
val GIF_MAX_HEIGHT: Dp = 225.dp

/** The picture's shape in a link card: the 1.91:1 link-preview pictures are made for. */
private const val BANNER_RATIO = 1.91f

/**
 * A link's preview under a message (the web kit's `LinkCard`, desktop's `kit::chat::LinkCard`):
 * the site, the page's title (two lines) and summary (two lines), and its picture in a 1.91:1
 * box. The picture is drawn only when [imageUrl] is given and pictures from other sites are on
 * ([LocalRemotePictures]); off, the card keeps its words and nothing is asked for. A picture that
 * fails leaves its box out. A tap opens the link ([onOpen]).
 */
@Composable
fun LinkCard(
    site: String,
    title: String?,
    description: String?,
    imageUrl: String?,
    onOpen: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val palette = Kit.palette
    val shape = RoundedCornerShape(Tokens.Radius.Md)
    val pictures = LocalRemotePictures.current
    Column(
        modifier
            .testTag(RemoteTags.CARD)
            .widthIn(max = Tokens.Space.Md * 25)
            .fillMaxWidth()
            .clip(shape)
            .background(palette.standOutFill(Kit.surface))
            .border(Tokens.Border.Hairline, palette.hairline, shape)
            .clickable(role = Role.Button, onClickLabel = RemoteText.open(site), onClick = onOpen)
            .padding(horizontal = Tokens.Space.Md, vertical = Tokens.Space.Sm),
        verticalArrangement = Arrangement.spacedBy(Tokens.Space.Xs),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Tokens.Space.Xs)) {
            Icon(Icons.Link, size = IconSize.Sm, colour = palette.textSecondary)
            BasicText(
                displayName(site),
                style = kitTextStyle(TextVariant.Small).copy(color = palette.textSecondary),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
        title?.takeIf { it.isNotBlank() }?.let {
            BasicText(
                displayName(it),
                style = kitTextStyle(TextVariant.BodyStrong).copy(color = palette.accentText),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        description?.takeIf { it.isNotBlank() }?.let {
            BasicText(
                displayName(it),
                style = kitTextStyle(TextVariant.Meta).copy(color = palette.textSecondary),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
        if (pictures != null && imageUrl != null) {
            val flow = remember(pictures, imageUrl) { pictures.picture(imageUrl, RemoteKind.LinkImage) }
            val picture by flow.collectOnMain()
            if (picture != RemotePicture.Failed) {
                Box(
                    Modifier
                        .testTag(RemoteTags.CARD_IMAGE)
                        .fillMaxWidth()
                        .aspectRatio(BANNER_RATIO)
                        .clip(RoundedCornerShape(Tokens.Radius.Sm))
                        .background(palette.hairline),
                ) {
                    when (val ready = picture) {
                        is RemotePicture.Still -> Image(ready.image, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                        is RemotePicture.Animated -> Image(ready.first, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
                        else -> Unit
                    }
                }
            }
        }
    }
}

/**
 * A message that is one GIF link, drawn as the GIF (the web's `GifEmbed`): in its own shape
 * within [GIF_MAX_WIDTH]×[GIF_MAX_HEIGHT], animated where Android can and animations are on.
 * While pictures from other sites are off, or when the GIF won't load, [fallback] is drawn
 * instead (the message's words: the link). A tap opens the link ([onOpen]).
 */
@Composable
fun GifEmbed(url: String, onOpen: () -> Unit, modifier: Modifier = Modifier, fallback: @Composable () -> Unit) {
    val pictures = LocalRemotePictures.current
    if (pictures == null) {
        fallback()
        return
    }
    val flow = remember(pictures, url) { pictures.picture(url, RemoteKind.Gif) }
    val picture by flow.collectOnMain()
    val shape = RoundedCornerShape(Tokens.Radius.Md)
    val frame = Modifier
        .testTag(RemoteTags.GIF)
        .clip(shape)
        .clickable(role = Role.Button, onClickLabel = RemoteText.open(RemoteText.GIF), onClick = onOpen)
        .semantics { contentDescription = RemoteText.GIF }
    when (val ready = picture) {
        RemotePicture.Failed -> fallback()
        RemotePicture.Loading -> Box(modifier.then(frame).size(GIF_MAX_WIDTH, GIF_MAX_HEIGHT).background(Kit.palette.standOutFill(Kit.surface)))
        is RemotePicture.Still -> Image(ready.image, null, modifier.then(frame).gifBox(ready.image), contentScale = ContentScale.Fit)
        is RemotePicture.Animated -> AnimatedGif(ready, modifier.then(frame).gifBox(ready.first))
    }
}

/** A picture's own shape, scaled down to fit the GIF box, never up (desktop's `gif_box`). */
private fun Modifier.gifBox(image: ImageBitmap): Modifier {
    val (width, height) = gifBox(image.width.toFloat(), image.height.toFloat())
    return this.size(width.dp, height.dp)
}

/** [GIF_MAX_WIDTH]×[GIF_MAX_HEIGHT] in dp for a [width]×[height] picture: its shape, never larger than it is. */
fun gifBox(width: Float, height: Float): Pair<Float, Float> {
    val maxW = GIF_MAX_WIDTH.value
    val maxH = GIF_MAX_HEIGHT.value
    if (!width.isFinite() || !height.isFinite() || width <= 0f || height <= 0f) return maxW to maxH
    val scale = minOf(maxW / width, maxH / height, 1f)
    return maxOf(width * scale, 1f) to maxOf(height * scale, 1f)
}

/**
 * The GIF playing: Android's animated decoder (Android 9 and up) decodes one frame at a time as
 * it draws, so a long GIF costs a frame or two of memory, not all of them. It plays only while the
 * row is on screen (the painter starts it when remembered and stops it when forgotten). With
 * animations off in the system settings, or before Android 9, the first frame stands.
 */
@Composable
private fun AnimatedGif(picture: RemotePicture.Animated, modifier: Modifier) {
    // Decoded no bigger than the GIF box needs: a big GIF's frames at a quarter of the pixels.
    val maxSide = with(LocalDensity.current) { GIF_MAX_WIDTH.roundToPx() }
    AnimatedPicture(picture, maxSide, modifier)
}

/**
 * [picture] playing, decoded frame by frame at most [maxSide] on its longer side (the GIF embed's
 * box, or the viewer's screen); its first frame when it can't play.
 */
@Composable
internal fun AnimatedPicture(picture: RemotePicture.Animated, maxSide: Int, modifier: Modifier, contentScale: ContentScale = ContentScale.Fit) {
    val animate = animationsOn() && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P
    val drawable by produceState<Drawable?>(null, picture, animate, maxSide) {
        value = null
        if (animate && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            withContext(UiDispatcher) {
                value = withContext(Dispatchers.Default) {
                    runCatching {
                        ImageDecoder.decodeDrawable(ImageDecoder.createSource(ByteBuffer.wrap(picture.bytes))) { decoder, info, _ ->
                            decoder.setTargetSampleSize(sampleSize(info.size.width, info.size.height, maxSide))
                        }
                    }.getOrNull()
                }
            }
        }
    }
    val playing = drawable
    if (playing == null) {
        Image(picture.first, null, modifier, contentScale = contentScale)
    } else {
        Image(rememberDrawablePainter(playing), null, modifier, contentScale = contentScale)
    }
}

/** Whether the system's animations are on (the animator duration scale isn't 0), following changes to it. */
@Composable
internal fun animationsOn(): Boolean {
    val resolver = LocalContext.current.contentResolver
    val read = { Settings.Global.getFloat(resolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) != 0f }
    var on by remember(resolver) { mutableStateOf(read()) }
    DisposableEffect(resolver) {
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) {
                on = read()
            }
        }
        resolver.registerContentObserver(Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE), false, observer)
        onDispose { resolver.unregisterContentObserver(observer) }
    }
    return on
}

/** The power-of-two step that brings a [width]×[height] picture within [maxSide] on its longer side. */
fun sampleSize(width: Int, height: Int, maxSide: Int): Int {
    var sample = 1
    while (maxOf(width, height) / (sample * 2) >= maxSide) sample *= 2
    return sample
}
