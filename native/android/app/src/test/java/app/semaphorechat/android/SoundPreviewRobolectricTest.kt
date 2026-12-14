// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.os.Looper
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/**
 * [AndroidSoundPreviewer] decides to start on the main thread: a Stop from another thread that
 * lands between the store's check and [AndroidSoundPreviewer.play] leaves no player and no focus.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class SoundPreviewRobolectricTest {
    private class Audio : PlaybackAudio {
        var acquired = 0
        override fun acquire(onInterrupt: () -> Unit): Boolean {
            acquired++
            return true
        }
        override fun abandon() = Unit
        override fun inCall() = false
    }

    @Test
    fun aStopBeforeThePlayReachesTheMainThreadPlaysNothing() {
        val audio = Audio()
        val previewer = AndroidSoundPreviewer(RuntimeEnvironment.getApplication(), audio)
        // The store's order in the race: its check passed, Stop bumped its number and stopped the
        // previewer, then the play it had decided on arrives.
        val wanted = false
        previewer.stop()
        var ended = false
        previewer.play(byteArrayOf(1, 2, 3), { wanted }) { ended = true }
        shadowOf(Looper.getMainLooper()).idle()
        assertFalse("no player", previewer.active)
        assertEquals("no focus asked", 0, audio.acquired)
        assertFalse("no end reported for a play that never was", ended)
    }
}
