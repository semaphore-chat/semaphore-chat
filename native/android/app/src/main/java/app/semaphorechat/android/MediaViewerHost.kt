// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.graphics.SurfaceTexture
import android.view.Surface
import android.view.TextureView
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.Lifecycle
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.chat.MediaItem
import app.semaphorechat.android.kit.chat.MediaViewer
import app.semaphorechat.android.kit.chat.VideoFace
import app.semaphorechat.android.kit.chat.VideoView
import kotlinx.coroutines.delay

/** How often the position under a playing video moves. */
private const val POSITION_TICK_MS = 250L

/**
 * The image and video viewer over a message's media ([items], opened at [start]): the kit's
 * [MediaViewer] with the app's player on video pages. A video plays only on the page showing and
 * while the app is in the foreground; leaving it any way (closing the viewer, another page, the
 * app going to the background, the session ending and taking the screen with it) releases its
 * player. [startMuted] is asked when a video starts (a call is up).
 */
@Composable
fun MediaViewerHost(
    items: List<MediaItem>,
    start: Int,
    onClose: () -> Unit,
    engines: VideoEngines,
    onShare: (MediaItem) -> Unit,
    onSave: (MediaItem) -> Unit,
    saving: Boolean = false,
    startMuted: () -> Boolean = { false },
) {
    var index by remember { mutableIntStateOf(start.coerceIn(0, (items.size - 1).coerceAtLeast(0))) }
    MediaViewer(
        items = items,
        index = index,
        onIndexChange = { index = it },
        onClose = onClose,
        onShare = { items.getOrNull(index)?.let(onShare) },
        onSave = { items.getOrNull(index)?.let(onSave) },
        saving = saving,
        video = { item, active, chrome -> PlayerPage(item, active, chrome, engines, startMuted) },
    )
}

/** A video page: a live player while [active] and the app is started, else its still. */
@Composable
private fun BoxScope.PlayerPage(item: MediaItem, active: Boolean, chrome: Boolean, engines: VideoEngines, startMuted: () -> Boolean) {
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    val started = lifecycle.currentStateFlow.collectOnMain().value.isAtLeast(Lifecycle.State.STARTED)
    // Where it was when the app went to the background: it comes back there, paused.
    var resumeAt by remember(item.fileId) { mutableLongStateOf(0L) }
    var autoplay by remember(item.fileId) { mutableStateOf(true) }
    if (active && started) {
        key(item.fileId) {
            LivePlayer(item, chrome, engines, startMuted, resumeAt, autoplay) { position ->
                resumeAt = position
                autoplay = false
            }
        }
    } else {
        VideoView(item, VideoFace(), chrome, onPlayPause = {}, onSeek = {}, onMute = {}) {}
    }
}

/** One player for [item], released when this leaves the composition ([onLeave] gets where it was). */
@Composable
private fun BoxScope.LivePlayer(
    item: MediaItem,
    chrome: Boolean,
    engines: VideoEngines,
    startMuted: () -> Boolean,
    resumeAt: Long,
    autoplay: Boolean,
    onLeave: (Long) -> Unit,
) {
    var face by remember { mutableStateOf(VideoFace(playing = autoplay, muted = startMuted(), positionMs = resumeAt)) }
    val engine = remember { engines.create(item.fileId) }
    val leave by rememberUpdatedState(onLeave)
    DisposableEffect(engine) {
        engine.open(
            object : PlayerListener {
                override fun prepared(durationMs: Long) {
                    face = face.copy(ready = true, durationMs = durationMs)
                    engine.setMuted(face.muted)
                    if (resumeAt > 0) engine.seekTo(resumeAt)
                    if (face.playing) engine.play()
                }

                override fun videoSize(width: Int, height: Int) {
                    face = face.copy(width = width, height = height)
                }

                override fun firstFrame() {
                    face = face.copy(rendered = true)
                }

                override fun completed() {
                    face = face.copy(playing = false, positionMs = face.durationMs)
                }

                override fun failed() {
                    face = face.copy(failed = true, playing = false)
                }
            },
        )
        onDispose {
            leave(engine.positionMs)
            engine.release()
        }
    }
    LaunchedEffect(face.playing, face.ready) {
        while (face.playing && face.ready) {
            face = face.copy(positionMs = engine.positionMs)
            delay(POSITION_TICK_MS)
        }
    }
    VideoView(
        item,
        face,
        chrome,
        onPlayPause = {
            if (face.playing) {
                engine.pause()
                face = face.copy(playing = false)
            } else {
                if (face.ready && face.durationMs > 0 && face.positionMs >= face.durationMs) {
                    engine.seekTo(0)
                    face = face.copy(positionMs = 0)
                }
                if (face.ready) engine.play()
                face = face.copy(playing = true)
            }
        },
        onSeek = { ms ->
            engine.seekTo(ms)
            face = face.copy(positionMs = ms)
        },
        onMute = {
            face = face.copy(muted = !face.muted)
            engine.setMuted(face.muted)
        },
    ) { modifier ->
        AndroidView(
            factory = { context ->
                TextureView(context).apply {
                    surfaceTextureListener = object : TextureView.SurfaceTextureListener {
                        private var surface: Surface? = null

                        override fun onSurfaceTextureAvailable(texture: SurfaceTexture, width: Int, height: Int) {
                            surface = Surface(texture).also(engine::setSurface)
                        }

                        override fun onSurfaceTextureSizeChanged(texture: SurfaceTexture, width: Int, height: Int) = Unit

                        override fun onSurfaceTextureDestroyed(texture: SurfaceTexture): Boolean {
                            engine.setSurface(null)
                            surface?.release()
                            surface = null
                            return true
                        }

                        override fun onSurfaceTextureUpdated(texture: SurfaceTexture) = Unit
                    }
                }
            },
            modifier = modifier,
        )
    }
}
