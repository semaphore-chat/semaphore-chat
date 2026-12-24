// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.media.MediaPlayer
import android.media.PlaybackParams
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Setting a paused player's parameters starts it, so its speed waits for the next play. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = android.app.Application::class)
class PlayerSpeedTest {
    private class Player(var playing: Boolean) : MediaPlayer() {
        val speeds = mutableListOf<Float>()
        override fun isPlaying() = playing
        override fun getPlaybackParams() = PlaybackParams()
        override fun setPlaybackParams(params: PlaybackParams) {
            speeds += params.speed
        }
    }

    @Test
    fun theSpeedIsNotSetOnAPausedPlayer() {
        val player = Player(playing = false)
        player.setSpeedWhilePlaying(2f)
        assertEquals(emptyList<Float>(), player.speeds)
        player.playing = true
        player.setSpeedWhilePlaying(2f)
        assertEquals(listOf(2f), player.speeds)
        player.release()
    }
}
