// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.kit.voice.VideoTileRequest
import org.junit.Assert.assertEquals
import org.junit.Test

class TileDemandsTest {
    private val sent = mutableListOf<List<VideoTileRequest>>()
    private val demands = TileDemands { sent += it }
    private val page = listOf(VideoTileRequest("screen", 1000, 600, focused = true))
    private val small = listOf(VideoTileRequest("screen", 240, 135))

    @Test
    fun theWindowWinsWhileItIsUp() {
        demands.page(page)
        demands.window(small)
        // The hidden page lets go of its tiles: the window's stand.
        demands.page(emptyList())
        assertEquals(listOf(page, small), sent)
    }

    @Test
    fun thePagesListReturnsAfterTheWindow() {
        demands.page(page)
        demands.window(small)
        demands.window(null)
        assertEquals(listOf(page, small, page), sent)
    }

    @Test
    fun anEmptyWindowListStillWins() {
        demands.page(page)
        demands.window(emptyList())
        assertEquals(listOf(page, emptyList<VideoTileRequest>()), sent)
    }

    @Test
    fun anEqualListIsNotSentTwice() {
        demands.page(page)
        demands.page(page.toList())
        demands.window(page.toList())
        demands.window(null)
        assertEquals(listOf(page), sent)
    }
}
