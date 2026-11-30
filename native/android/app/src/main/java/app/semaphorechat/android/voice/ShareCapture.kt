// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import kotlin.math.max
import kotlin.math.min
import kotlin.math.pow
import kotlin.math.roundToLong
import uniffi.semaphore.ShareResolution

/**
 * How big a screen share is captured and how fast it is sent: the box core's `ShareResolution`
 * names ([longSide] by [shortSide], or the screen's own size when both are 0), the frame rate, and
 * the bitrate for a frame of a given size.
 *
 * The request comes from core as the desktop and web clients send it (1080p, 30 fps by default);
 * nothing here invents a mobile default.
 */
data class ShareCapture(val longSide: Int, val shortSide: Int, val fps: Int) {
    /**
     * The frame a [width] by [height] screen is sent at: scaled down (never up) to fit the box with
     * its shape kept, even sides as encoders want. Its own size for a `Native` share.
     */
    fun frame(width: Int, height: Int): Pair<Int, Int> {
        val w = width.coerceAtLeast(2)
        val h = height.coerceAtLeast(2)
        if (longSide == 0 || shortSide == 0) return even(w.toDouble()) to even(h.toDouble())
        val (boxW, boxH) = if (w >= h) longSide to shortSide else shortSide to longSide
        val scale = min(1.0, min(boxW.toDouble() / w, boxH.toDouble() / h))
        return even(w * scale) to even(h * scale)
    }

    companion object {
        /** 15, 30 or 60, as the desktop's settings offer; anything else reads as 30. */
        private val FPS = setOf(15, 30, 60)

        fun of(resolution: ShareResolution, fps: UInt): ShareCapture {
            val rate = fps.toInt().takeIf { it in FPS } ?: 30
            return when (resolution) {
                ShareResolution.NATIVE -> ShareCapture(0, 0, rate)
                ShareResolution.P2160 -> ShareCapture(3840, 2160, rate)
                ShareResolution.P1440 -> ShareCapture(2560, 1440, rate)
                ShareResolution.P1080 -> ShareCapture(1920, 1080, rate)
                ShareResolution.P720 -> ShareCapture(1280, 720, rate)
                ShareResolution.P480 -> ShareCapture(854, 480, rate)
            }
        }

        private fun even(n: Double): Int = max(2, (n / 2.0).toInt() * 2)
    }
}

/**
 * The desktop engine's screen-share bitrate (`screen_share_bitrate`,
 * `native/crates/semaphore-media-livekit/src/video/publish.rs`): 7.65 × (pixels a second)^0.75,
 * rounded to 100 kb/s and held between 150 kb/s and 50 Mb/s, so a share looks the same from either.
 */
fun screenShareBitrate(width: Int, height: Int, fps: Int): Int {
    val pixelsPerSecond = width.coerceAtLeast(1).toDouble() * height.coerceAtLeast(1) * fps.coerceAtLeast(1)
    val raw = 7.65 * pixelsPerSecond.pow(0.75)
    val rounded = (raw / 100_000.0).roundToLong() * 100_000
    return rounded.coerceIn(150_000L, 50_000_000L).toInt()
}
