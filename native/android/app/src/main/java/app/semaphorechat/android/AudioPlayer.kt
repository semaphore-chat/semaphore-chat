// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.media.AudioAttributes
import android.media.MediaDataSource
import android.media.MediaPlayer
import app.semaphorechat.android.kit.chat.AudioPhase
import app.semaphorechat.android.kit.chat.AudioPlayback
import app.semaphorechat.android.kit.chat.AudioText
import java.util.concurrent.Executors
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/** A chat audio attachment's sound: media, and a song (music), not a ringtone or an alert. */
val CHAT_AUDIO: AudioAttributes =
    AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build()

/** The speeds the players offer and their labels, from core. */
class PlaybackSpeeds(val values: List<Float>, val label: (Float) -> String) {
    /** The speed after [speed], round again after the fastest. */
    fun next(speed: Float): Float = values[(values.indexOf(speed) + 1) % values.size]

    companion object {
        fun core() = PlaybackSpeeds(uniffi.semaphore.playbackSpeeds()) { uniffi.semaphore.speedLabel(it) }
    }
}

/** Sets the speed of a player that is playing: on a paused one the platform would start it. */
internal fun MediaPlayer.setSpeedWhilePlaying(speed: Float) {
    runCatching { if (isPlaying) playbackParams = playbackParams.setSpeed(speed) }
}

/** How often a playing row's position is read, in ms (about four times a second). */
const val AUDIO_TICK_MS = 250L

/** What an [AudioEngine] tells its controller. */
interface AudioListener {
    fun prepared(durationMs: Long)
    fun completed()
    fun failed()
}

/**
 * One audio attachment's player as the controller drives it: the platform's [MediaPlayer] in the
 * app, a fake in the tests. [release] frees it and is safe to call twice.
 */
interface AudioEngine {
    fun open(listener: AudioListener)
    fun play()
    fun pause()
    fun seekTo(ms: Long)
    /** Takes effect now if playing, else at the next [play]. */
    fun setSpeed(speed: Float)
    val positionMs: Long

    /** Why it failed, when that can be worded. */
    val refusal: String? get() = null
    fun release()
}

/** Makes the player for a file. */
fun interface AudioEngines {
    fun create(fileId: String): AudioEngine
}

/** Where players are released: off the main thread, one at a time. */
private val audioReleaser = Executors.newSingleThreadExecutor { r -> Thread(r, "audio-release").apply { isDaemon = true } }

/**
 * The platform player over a [RangeDataSource]: media audio prepared off the main thread, and
 * released off it too ([release] closes the source first, so the release never waits on a fetch).
 */
class MediaPlayerAudio(private val source: MediaDataSource) : AudioEngine {
    private val player = MediaPlayer()
    private var released = false
    private var speed = 1f

    override fun open(listener: AudioListener) {
        player.setAudioAttributes(CHAT_AUDIO)
        player.setOnPreparedListener { listener.prepared(it.duration.toLong().coerceAtLeast(0)) }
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

    override fun play() {
        if (released) return
        runCatching { player.start() }
        player.setSpeedWhilePlaying(speed)
    }

    override fun setSpeed(speed: Float) {
        this.speed = speed
        if (!released) player.setSpeedWhilePlaying(speed)
    }

    override fun pause() {
        if (!released) runCatching { player.pause() }
    }

    override fun seekTo(ms: Long) {
        if (released) return
        // The platform's position is an Int of ms (about 24 days): every sound fits.
        runCatching { player.seekTo(ms.coerceAtLeast(0).toInt()) }
    }

    override val refusal: String?
        get() = (source as? RangeDataSource)?.refusal

    override val positionMs: Long
        get() = if (released) 0 else runCatching { player.currentPosition.toLong() }.getOrDefault(0)

    override fun release() {
        if (released) return
        released = true
        // The source first: a read the player's thread is blocked in returns at once.
        runCatching { source.close() }
        audioReleaser.execute { runCatching { player.release() } }
    }
}

/**
 * One chat audio attachment at a time (#1176), for the rows of the conversation on screen: Play
 * starts a file (stopping whatever played), Pause keeps its place, Play resumes it, and its end
 * offers Play again. Transient audio focus is taken while it plays (`AUDIOFOCUS_GAIN_TRANSIENT`,
 * media volume): another app, a call or unplugged headphones pauses it, and a refusal doesn't
 * start it. [stop] lets the player go, for a call that the reader joined or the screen leaving.
 *
 * Everything runs on the main thread: the row's taps, the player's callbacks, and the ticker that
 * reads the position about four times a second while playing.
 */
class AudioPlayer(
    private val engines: AudioEngines,
    private val audio: PlaybackAudio,
    private val scope: CoroutineScope,
    private val speeds: PlaybackSpeeds,
) {
    /** The speed picked, for this conversation's sounds. */
    private var speed = 1f
    private val state = MutableStateFlow(AudioPlayback())
    val model: StateFlow<AudioPlayback> = state.asStateFlow()

    private var engine: AudioEngine? = null
    private var ticker: Job? = null

    /** Whether this player holds audio focus (it asks while a sound plays or is loaded). */
    private var focused = false

    /** Each start's number: a player let go between frames has its late callbacks dropped. */
    private var turn = 0

    /** The row tapped: starts its file, pauses it, resumes it or plays it again. */
    fun toggle(fileId: String) {
        val current = state.value
        if (current.fileId != fileId) {
            start(fileId)
            return
        }
        when (current.phase) {
            AudioPhase.Playing -> pause()
            AudioPhase.Paused -> resume()
            AudioPhase.Idle, AudioPhase.Ended, AudioPhase.Failed -> start(fileId)
            AudioPhase.Loading -> Unit
        }
    }

    /** The seek bar moved: the position in ms, only for the file that is playing or paused. */
    fun seek(fileId: String, ms: Long) {
        val current = state.value
        if (current.fileId != fileId) return
        if (current.phase != AudioPhase.Playing && current.phase != AudioPhase.Paused) return
        val target = ms.coerceIn(0, current.durationMs.coerceAtLeast(0))
        engine?.seekTo(target)
        state.value = current.copy(positionMs = target)
    }

    /** The speed button: the next speed, for the file that is playing or paused. */
    fun nextSpeed(fileId: String) {
        val current = state.value
        if (current.fileId != fileId || engine == null) return
        speed = speeds.next(speed)
        engine?.setSpeed(speed)
        state.value = current.copy(speedLabel = speeds.label(speed))
    }

    /** Stops what plays and lets the player go (a call joined, the conversation left). */
    fun stop() {
        release(clear = true)
    }

    private fun start(fileId: String) {
        release(clear = false)
        if (audio.inCall()) {
            state.value = AudioPlayback(fileId = fileId, phase = AudioPhase.Failed, error = AudioText.IN_CALL)
            return
        }
        val mine = ++turn
        state.value = AudioPlayback(fileId = fileId, phase = AudioPhase.Loading, speedLabel = speeds.label(speed))
        if (!focus(mine)) {
            state.value = AudioPlayback(fileId = fileId, phase = AudioPhase.Failed, error = AudioText.FAILED)
            return
        }
        val listener = object : AudioListener {
            override fun prepared(durationMs: Long) = prepared(mine, durationMs)
            override fun completed() = completed(mine)
            override fun failed() = failed(mine)
        }
        val made = try {
            engines.create(fileId)
        } catch (_: RuntimeException) {
            fail(mine)
            return
        }
        engine = made
        made.setSpeed(speed)
        // A source that fails as it opens says so through the listener.
        made.open(listener)
    }

    private fun prepared(mine: Int, durationMs: Long) {
        if (mine != turn) return
        state.value = state.value.copy(
            phase = AudioPhase.Playing,
            positionMs = 0,
            durationMs = durationMs.coerceAtLeast(0),
            error = null,
        )
        engine?.play()
        tick(mine)
    }

    private fun pause() {
        engine?.pause()
        stopTick()
        // Nothing plays, so another app may have the sound: the next Play asks again.
        letFocusGo()
        state.value = state.value.copy(
            phase = AudioPhase.Paused,
            positionMs = engine?.positionMs?.coerceAtLeast(0) ?: state.value.positionMs,
        )
    }

    private fun resume() {
        val mine = turn
        // Focus again: the pause may have been a focus loss, and the system took it back.
        if (!focus(mine)) {
            state.value = state.value.copy(phase = AudioPhase.Failed, error = AudioText.FAILED)
            return
        }
        state.value = state.value.copy(phase = AudioPhase.Playing, error = null)
        engine?.play()
        tick(mine)
    }

    /** Another app, a call or unplugged headphones took the sound: playing pauses, loading lets go. */
    private fun interrupted(mine: Int) {
        if (mine != turn) return
        when (state.value.phase) {
            AudioPhase.Playing -> pause()
            AudioPhase.Loading -> release(clear = true)
            else -> Unit
        }
    }

    private fun completed(mine: Int) {
        if (mine != turn) return
        // The row offers Play again, which makes a new player.
        release(clear = false)
        state.value = state.value.copy(phase = AudioPhase.Ended, positionMs = 0, error = null)
    }

    private fun failed(mine: Int) {
        if (mine != turn) return
        fail(mine)
    }

    private fun fail(mine: Int) {
        if (mine != turn) return
        val fileId = state.value.fileId
        val error = engine?.refusal ?: AudioText.FAILED
        release(clear = false)
        state.value = AudioPlayback(fileId = fileId, phase = AudioPhase.Failed, error = error)
    }

    private fun tick(mine: Int) {
        stopTick()
        ticker = scope.launch {
            while (isActive) {
                delay(AUDIO_TICK_MS)
                if (mine != turn) return@launch
                val current = state.value
                if (current.phase != AudioPhase.Playing) return@launch
                state.value = current.copy(positionMs = engine?.positionMs?.coerceAtLeast(0) ?: current.positionMs)
            }
        }
    }

    private fun stopTick() {
        ticker?.cancel()
        ticker = null
    }

    /** Lets the player and its focus go; [clear] also puts the row back to idle. */
    private fun release(clear: Boolean) {
        turn++
        stopTick()
        engine?.release()
        engine = null
        letFocusGo()
        if (clear) state.value = AudioPlayback()
    }

    /** Asks for transient focus from [mine] on; a refusal leaves the row failed. */
    private fun focus(mine: Int): Boolean {
        if (audio.acquire { interrupted(mine) }) {
            focused = true
            return true
        }
        return false
    }

    /** Gives back focus only if this player took it. */
    private fun letFocusGo() {
        if (!focused) return
        focused = false
        audio.abandon()
    }
}
