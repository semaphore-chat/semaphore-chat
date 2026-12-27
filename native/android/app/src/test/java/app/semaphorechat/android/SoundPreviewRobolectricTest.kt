// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.media.MediaDataSource
import android.media.MediaPlayer
import android.os.Looper
import app.semaphorechat.android.screens.SoundText
import org.junit.Assert.assertEquals
import org.junit.After
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/**
 * [AndroidSoundPreviewer] decides to start on the main thread: a Stop from another thread that
 * lands between the store's check and [AndroidSoundPreviewer.play] leaves no player and no focus.
 */
@RunWith(NativeSharingTestRunner::class)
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

    /** A player whose preparing ends when the test says so. */
    private class Player : MediaPlayer() {
        var prepared: MediaPlayer.OnPreparedListener? = null
        var started = false
        var volume: Float? = null
        override fun setOnPreparedListener(listener: MediaPlayer.OnPreparedListener?) {
            prepared = listener
        }
        override fun setDataSource(dataSource: MediaDataSource?) = Unit
        override fun prepareAsync() = Unit
        override fun setVolume(leftVolume: Float, rightVolume: Float) {
            volume = leftVolume
        }
        override fun start() {
            started = true
        }
        fun finishPreparing() = prepared!!.onPrepared(this)
    }

    private val app = RuntimeEnvironment.getApplication()
    private val player = Player()
    private var starts = 0
    private val ends = mutableListOf<String?>()

    @Before
    fun quiet() = PhoneRings.clear()

    @After
    fun over() = PhoneRings.clear()

    private fun idle() = shadowOf(Looper.getMainLooper()).idle()

    private fun playing(volume: Float = 1f): AndroidSoundPreviewer {
        val previewer = AndroidSoundPreviewer(app, Audio(), volume = { volume }, newPlayer = { player })
        previewer.play(byteArrayOf(1), { true }, onStart = { starts++ }) { ends += it }
        idle()
        return previewer
    }

    @Test
    fun theStartIsToldOnceThePlayerHasPreparedAndTheVolumeIsSet() {
        playing(volume = 0.3f)
        assertEquals(0, starts)
        player.finishPreparing()
        assertTrue(player.started)
        assertEquals(1, starts)
        assertEquals(0.3f, player.volume)
    }

    @Test
    fun aRingInTheAppStopsARunningPreview() {
        val previewer = playing()
        player.finishPreparing()
        val ringer = Ringer(app)
        ringer.start(inCall = false)
        idle()
        assertFalse(previewer.active)
        assertEquals(listOf<String?>(null), ends)
        ringer.stop()
        assertFalse(PhoneRings.ringing())
    }

    @Test
    fun aCallNotificationsRingStopsAPreviewThatIsStillPreparing() {
        val previewer = playing()
        ActiveRings.shown("dm-1")
        idle()
        assertFalse(previewer.active)
        assertEquals(listOf<String?>(null), ends)
        ActiveRings.gone("dm-1")
        assertFalse(PhoneRings.ringing())
    }

    @Test
    fun aPlayDuringARingSaysWhatACallSaysAndMakesNoPlayer() {
        ActiveRings.shown("dm-1")
        val previewer = playing()
        assertFalse(previewer.active)
        assertEquals(listOf<String?>(SoundText.IN_CALL), ends)
        ActiveRings.gone("dm-1")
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
