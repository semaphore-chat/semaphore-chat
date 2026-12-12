// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.media.AudioAttributes
import android.media.AudioManager
import android.media.MediaDataSource
import android.media.MediaPlayer
import android.view.Surface
import kotlinx.coroutines.runBlocking

/** Pieces of a video kept in memory while it plays: the moov box at the end and the part playing. */
const val VIDEO_CHUNKS = 8

/**
 * A sent video's bytes for the platform player, read through core's `file_range` (the session's
 * auth) as the player asks: nothing is written to disk. Pieces of [chunk] bytes are fetched and
 * the last [keep] kept, so seeking back and the index at a file's end cost no second fetch.
 * [readAt] runs on the player's own thread, so blocking it on the fetch is what the platform
 * expects. A failed fetch or a closed source reads as the end (-1), which the player reports as
 * an error, never a crash.
 */
class RangeDataSource(
    private val ranges: FileRanges,
    private val fileId: String,
    private val chunk: Long = OPEN_CHUNK,
    private val keep: Int = VIDEO_CHUNKS,
) : MediaDataSource() {
    private val lock = Any()

    /** Fetched pieces by their start, oldest first. */
    private val pieces = object : LinkedHashMap<Long, ByteArray>(keep, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Long, ByteArray>?) = size > keep
    }

    /** The file's size, once the server said it; null before the first read. */
    private var total: Long? = null

    @Volatile
    private var closed = false

    /** How many fetches went to the server (the tests count them). */
    @Volatile
    var fetches = 0
        private set

    override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
        if (closed || position < 0) return -1
        if (size <= 0) return 0
        val start = position - position % chunk
        val piece = piece(start) ?: return -1
        val known = synchronized(lock) { total }
        if (known != null && position >= known) return -1
        val at = (position - start).toInt()
        if (at >= piece.size) return -1
        val count = minOf(size, piece.size - at)
        System.arraycopy(piece, at, buffer, offset, count)
        return count
    }

    override fun getSize(): Long {
        if (closed) return -1
        synchronized(lock) { total }?.let { return it }
        // The first piece says the size, and is the first thing the player reads anyway.
        piece(0)
        return synchronized(lock) { total } ?: -1
    }

    override fun close() {
        closed = true
        synchronized(lock) { pieces.clear() }
    }

    /** The piece starting at [start], fetched if it isn't kept; null when the fetch fails or the source closed. */
    private fun piece(start: Long): ByteArray? {
        synchronized(lock) { pieces[start] }?.let { return it }
        if (closed) return null
        val range = try {
            fetches++
            runBlocking { ranges.read(fileId, start, start + chunk - 1) }
        } catch (_: Throwable) {
            return null
        }
        synchronized(lock) {
            if (closed) return null
            range.size?.let { total = it.toLong() }
            if (range.bytes.isEmpty()) return null
            pieces[start] = range.bytes
        }
        return range.bytes
    }
}

/** What a player tells the viewer. */
interface PlayerListener {
    fun prepared(durationMs: Long)
    fun videoSize(width: Int, height: Int)
    fun firstFrame()
    fun completed()
    fun failed()
}

/**
 * A player for one video, as the viewer drives it: the platform's [MediaPlayer] in the app, a fake
 * in the tests. [release] frees it (and its decoder) and is safe to call twice.
 */
interface VideoEngine {
    fun open(listener: PlayerListener)
    fun setSurface(surface: Surface?)
    fun play()
    fun pause()
    fun seekTo(ms: Long)
    fun setMuted(muted: Boolean)
    val positionMs: Long
    fun release()
}

/** Makes the player for a file. */
fun interface VideoEngines {
    fun create(fileId: String): VideoEngine
}

/** The platform player over a [RangeDataSource]: media audio, prepared off the main thread. */
class MediaPlayerEngine(private val source: MediaDataSource) : VideoEngine {
    private val player = MediaPlayer()
    private var released = false

    override fun open(listener: PlayerListener) {
        player.setAudioAttributes(
            AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MOVIE).build(),
        )
        player.setOnPreparedListener { listener.prepared(it.duration.toLong().coerceAtLeast(0)) }
        player.setOnVideoSizeChangedListener { _, w, h -> if (w > 0 && h > 0) listener.videoSize(w, h) }
        player.setOnInfoListener { _, what, _ ->
            if (what == MediaPlayer.MEDIA_INFO_VIDEO_RENDERING_START) listener.firstFrame()
            false
        }
        player.setOnCompletionListener { listener.completed() }
        player.setOnErrorListener { _, _, _ ->
            listener.failed()
            true
        }
        try {
            player.setDataSource(source)
            player.prepareAsync()
        } catch (_: RuntimeException) {
            listener.failed()
        }
    }

    override fun setSurface(surface: Surface?) {
        if (!released) runCatching { player.setSurface(surface) }
    }

    override fun play() {
        if (!released) runCatching { player.start() }
    }

    override fun pause() {
        if (!released) runCatching { player.pause() }
    }

    override fun seekTo(ms: Long) {
        if (released) return
        runCatching { player.seekTo(ms, MediaPlayer.SEEK_PREVIOUS_SYNC) }
    }

    override fun setMuted(muted: Boolean) {
        val volume = if (muted) 0f else 1f
        if (!released) runCatching { player.setVolume(volume, volume) }
    }

    override val positionMs: Long
        get() = if (released) 0 else runCatching { player.currentPosition.toLong() }.getOrDefault(0)

    override fun release() {
        if (released) return
        released = true
        runCatching { player.release() }
        runCatching { source.close() }
    }
}

/**
 * Whether a call is up on this phone (ours over LiveKit, or a phone call): the audio mode is the
 * call's. A video opened then starts muted.
 */
fun inCall(audio: AudioManager?): Boolean =
    audio?.mode == AudioManager.MODE_IN_COMMUNICATION || audio?.mode == AudioManager.MODE_IN_CALL
