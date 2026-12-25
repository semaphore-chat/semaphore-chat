// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import app.semaphorechat.android.kit.voice.VideoTileRequest

/**
 * The call page's tiles and the small window's, into one list for [send]: the window's win while it
 * is up, and the page's go out again when it closes, since the page won't report an unchanged list.
 * A list equal to the last one sent is not sent again. Main thread only.
 */
class TileDemands(private val send: (List<VideoTileRequest>) -> Unit) {
    private var page: List<VideoTileRequest> = emptyList()
    private var window: List<VideoTileRequest>? = null
    private var sent: List<VideoTileRequest>? = null

    fun page(tiles: List<VideoTileRequest>) {
        page = tiles
        flush()
    }

    /** The window's tiles; null when the window is gone. */
    fun window(tiles: List<VideoTileRequest>?) {
        window = tiles
        flush()
    }

    private fun flush() {
        val next = window ?: page
        if (next == sent) return
        sent = next
        send(next)
    }
}
