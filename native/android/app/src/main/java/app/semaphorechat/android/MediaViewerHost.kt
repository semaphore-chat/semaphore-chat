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
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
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
 * player. While a video plays aloud it holds transient audio focus ([audio]); losing it (another
 * app, a call), headphones coming out, or a call starting mid-video pauses it. A video opened
 * during a call starts muted and keeps playing muted.
 */
@Composable
fun MediaViewerHost(
    items: List<MediaItem>,
    start: Int,
    onClose: () -> Unit,
    engines: VideoEngines,
    onShare: (MediaItem) -> Unit,
    onSave: (MediaItem) -> Unit,
    /** The files being saved: Save spins on theirs. */
    saving: Set<String> = emptySet(),
    audio: PlaybackAudio,
    /** Videos' speeds; null: no speed button. */
    speeds: PlaybackSpeeds? = null,
) {
    // Kept from one video to the next, and across a rotation.
    var speed by rememberSaveable { mutableFloatStateOf(1f) }
    var index by rememberSaveable { mutableIntStateOf(start.coerceIn(0, (items.size - 1).coerceAtLeast(0))) }
    MediaViewer(
        items = items,
        index = index,
        onIndexChange = { index = it },
        onClose = onClose,
        onShare = { items.getOrNull(index)?.let(onShare) },
        onSave = { items.getOrNull(index)?.let(onSave) },
        saving = items.getOrNull(index)?.fileId in saving,
        video = { item, active, chrome ->
            PlayerPage(item, active, chrome, engines, audio, speeds?.label?.invoke(speed).orEmpty(), speed) {
                speeds?.let { speed = it.next(speed) }
            }
        },
    )
}

/** A video page: a live player while [active] and the app is started, else its still. */
@Composable
private fun BoxScope.PlayerPage(
    item: MediaItem,
    active: Boolean,
    chrome: Boolean,
    engines: VideoEngines,
    audio: PlaybackAudio,
    speedLabel: String,
    speed: Float,
    onSpeed: () -> Unit,
) {
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    val started = lifecycle.currentStateFlow.collectOnMain().value.isAtLeast(Lifecycle.State.STARTED)
    // Where it was when the app went to the background: it comes back there, paused.
    var resumeAt by remember(item.fileId) { mutableLongStateOf(0L) }
    var autoplay by remember(item.fileId) { mutableStateOf(true) }
    if (active && started) {
        key(item.fileId) {
            LivePlayer(item, chrome, engines, audio, resumeAt, autoplay, speedLabel, speed, onSpeed) { position ->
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
    audio: PlaybackAudio,
    resumeAt: Long,
    autoplay: Boolean,
    speedLabel: String,
    speed: Float,
    onSpeed: () -> Unit,
    onLeave: (Long) -> Unit,
) {
    var face by remember { mutableStateOf(VideoFace(playing = autoplay, muted = audio.inCall(), positionMs = resumeAt)) }
    val engine = remember { engines.create(item.fileId) }
    val leave by rememberUpdatedState(onLeave)
    LaunchedEffect(engine, speed) { engine.setSpeed(speed) }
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
                    face = face.copy(failed = true, refusal = engine.refusal, playing = false)
                }
            },
        )
        onDispose {
            leave(engine.positionMs)
            engine.release()
        }
    }
    val pause = {
        engine.pause()
        face = face.copy(playing = false)
    }
    // Aloud: hold transient focus; losing it, or the headphones coming out, pauses. Muted (a
    // video opened during a call) asks for nothing, so the call keeps its audio.
    val aloud = face.playing && !face.muted
    LaunchedEffect(aloud) {
        if (aloud) {
            if (!audio.acquire { pause() }) pause()
        } else {
            audio.abandon()
        }
    }
    DisposableEffect(audio) { onDispose { audio.abandon() } }
    LaunchedEffect(face.playing, face.ready) {
        // A call that starts while it plays aloud pauses it (one already up when it opened muted it).
        var wasInCall = audio.inCall()
        while (face.playing && face.ready) {
            face = face.copy(positionMs = engine.positionMs)
            val now = audio.inCall()
            if (now && !wasInCall && !face.muted) pause()
            wasInCall = now
            delay(POSITION_TICK_MS)
        }
    }
    VideoView(
        item,
        face.copy(speedLabel = speedLabel),
        chrome,
        onSpeed = onSpeed.takeIf { speedLabel.isNotEmpty() },
        onPlayPause = {
            if (face.playing) {
                pause()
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

/**
 * What the chat keeps for the viewer across a rotation or any other recreation: the media open
 * and where it opened ([open]), and the item a save picker was opened for ([pendingSave], Android
 * 8 and 9: its answer comes back to the new activity).
 */
class MediaViewerState(open: Pair<List<MediaItem>, Int>? = null, pendingSave: MediaItem? = null) {
    var open by mutableStateOf(open)
    var pendingSave by mutableStateOf(pendingSave)

    companion object {
        /** Each item as plain values a Bundle holds. */
        private fun pack(item: MediaItem): List<Any> =
            listOf(item.fileId, item.name, item.mimeType, item.video, item.thumbnail, item.sizeBytes ?: -1L)

        @Suppress("UNCHECKED_CAST")
        private fun unpack(values: List<Any>): MediaItem = MediaItem(
            fileId = values[0] as String,
            name = values[1] as String,
            mimeType = values[2] as String,
            video = values[3] as Boolean,
            thumbnail = values[4] as Boolean,
            sizeBytes = (values[5] as Long).takeIf { it >= 0 },
        )

        val Saver: androidx.compose.runtime.saveable.Saver<MediaViewerState, Any> = androidx.compose.runtime.saveable.listSaver(
            save = { state ->
                listOf(
                    state.open?.first?.map(::pack) ?: emptyList<List<Any>>(),
                    state.open?.second ?: -1,
                    state.pendingSave?.let(::pack) ?: emptyList<Any>(),
                )
            },
            restore = { saved ->
                @Suppress("UNCHECKED_CAST")
                val items = (saved[0] as List<List<Any>>).map(::unpack)
                val index = saved[1] as Int
                @Suppress("UNCHECKED_CAST")
                val pending = (saved[2] as List<Any>).takeIf { it.isNotEmpty() }?.let(::unpack)
                MediaViewerState(if (index >= 0 && items.isNotEmpty()) items to index else null, pending)
            },
        )
    }
}

/** The viewer's state, kept across recreation. */
@Composable
fun rememberMediaViewerState(): MediaViewerState = rememberSaveable(saver = MediaViewerState.Saver) { MediaViewerState() }
