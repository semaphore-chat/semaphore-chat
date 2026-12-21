// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import io.livekit.android.audio.AudioHandler

/**
 * LiveKit's [AudioHandler] around the SDK's [AudioSwitchHandler], so a DM call held by Telecom
 * can keep LiveKit's mode, focus and Bluetooth handling out while Telecom owns them. In
 * [Mode.SWITCH] it delegates to the inner handler; in [Mode.TELECOM] it starts nothing.
 *
 * The wrapper remembers whether the inner handler was really started: a stop after a mode change
 * still stops it (no audio mode or focus left behind), and a stop of something never started does
 * nothing.
 */
class SwitchableAudioHandler(private val inner: AudioHandler) : AudioHandler {
    enum class Mode { SWITCH, TELECOM }

    @Volatile
    var mode: Mode = Mode.SWITCH
        private set

    @Volatile
    private var started = false

    @Synchronized
    fun setMode(mode: Mode) {
        this.mode = mode
    }

    @Synchronized
    override fun start() {
        if (mode != Mode.SWITCH || started) return
        inner.start()
        started = true
    }

    @Synchronized
    override fun stop() {
        if (!started) return
        inner.stop()
        started = false
    }
}
