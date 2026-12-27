// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.media.AudioAttributes
import android.media.MediaDataSource
import android.media.MediaMetadataRetriever
import android.media.MediaPlayer
import android.os.Handler
import android.os.Looper
import app.semaphorechat.android.screens.SoundText
import java.util.concurrent.atomic.AtomicInteger

/** A clip in memory, for the platform's player and its length reader. */
class BytesDataSource(private val bytes: ByteArray) : MediaDataSource() {
    override fun readAt(position: Long, buffer: ByteArray, offset: Int, size: Int): Int {
        if (position >= bytes.size) return -1
        val count = minOf(size.toLong(), bytes.size - position).toInt()
        System.arraycopy(bytes, position.toInt(), buffer, offset, count)
        return count
    }

    override fun getSize(): Long = bytes.size.toLong()

    override fun close() = Unit
}

/** A clip's length in ms, or null when the platform can't read it (the server judges then). */
fun audioDurationMs(bytes: ByteArray): Long? {
    val retriever = MediaMetadataRetriever()
    return try {
        retriever.setDataSource(BytesDataSource(bytes))
        retriever.extractMetadata(MediaMetadataRetriever.METADATA_KEY_DURATION)?.toLongOrNull()?.takeIf { it > 0 }
    } catch (_: RuntimeException) {
        null
    } finally {
        runCatching { retriever.release() }
    }
}

/**
 * A soundboard preview's sound: media, a sound effect. It plays at the media volume and doesn't
 * follow the ringer: a preview is a deliberate tap, like playing a video, not an alert (#1210's
 * rule is for alerts).
 */
val PREVIEW_AUDIO: AudioAttributes =
    AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build()

/**
 * [SoundPreviewer] over a [MediaPlayer], on the main thread: transient audio focus while it plays
 * (another app or a call taking it, or headphones coming out, stops it), and nothing during a
 * call, where it would play over the people talking, or while one rings ([PhoneRings]: the
 * ringtone takes no focus).
 */
class AndroidSoundPreviewer(
    context: Context,
    private val audio: PlaybackAudio = AndroidPlaybackAudio(context.applicationContext, PREVIEW_AUDIO),
    /** The player's own volume, 0 to 1, asked at each play. */
    internal val volume: () -> Float = { 1f },
    private val newPlayer: () -> MediaPlayer = ::MediaPlayer,
) : SoundPreviewer {
    private val main = Handler(Looper.getMainLooper())
    private var player: MediaPlayer? = null
    private var onEnd: ((String?) -> Unit)? = null
    private var rings: AutoCloseable? = null
    /** Each play's number: a stop or a newer play makes an older one's callbacks do nothing. */
    private val turn = AtomicInteger()

    override fun play(bytes: ByteArray, stillWanted: () -> Boolean, onStart: () -> Unit, onEnd: (error: String?) -> Unit) {
        val mine = turn.incrementAndGet()
        main.post {
            // The store's answer, on the thread that starts the player: a Stop that came in
            // between the store's own check and this play leaves nothing playing.
            if (mine != turn.get() || !stillWanted()) return@post
            release()
            this.onEnd = onEnd
            // Watched before asked, so that a ring can't start in between.
            rings = PhoneRings.watch { main.post { end(mine, null) } }
            if (audio.inCall() || PhoneRings.ringing()) {
                end(mine, SoundText.IN_CALL)
                return@post
            }
            if (!audio.acquire { end(mine, null) }) {
                end(mine, SoundText.PLAY_FAILED)
                return@post
            }
            val made = newPlayer()
            player = made
            made.setAudioAttributes(PREVIEW_AUDIO)
            volume().let { made.setVolume(it, it) }
            made.setOnPreparedListener {
                if (mine == turn.get() && stillWanted()) {
                    it.start()
                    onStart()
                } else {
                    end(mine, null)
                }
            }
            made.setOnCompletionListener { end(mine, null) }
            made.setOnErrorListener { _, _, _ ->
                end(mine, SoundText.PLAY_FAILED)
                true
            }
            try {
                made.setDataSource(BytesDataSource(bytes))
                made.prepareAsync()
            } catch (_: RuntimeException) {
                end(mine, SoundText.PLAY_FAILED)
            }
        }
    }

    override fun stop() {
        turn.incrementAndGet()
        main.post {
            onEnd = null
            release()
        }
    }

    /** The play numbered [mine] ended: its player goes, and the store hears once. */
    private fun end(mine: Int, error: String?) {
        if (mine != turn.get()) return
        val callback = onEnd
        onEnd = null
        release()
        callback?.invoke(error)
    }

    private fun release() {
        rings?.close()
        rings = null
        player?.let { runCatching { it.release() } }
        player = null
        audio.abandon()
    }

    /** Whether a player is made and not yet released (the device test checks). */
    internal val active: Boolean get() = player != null
}
