// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import java.nio.ByteBuffer
import livekit.org.webrtc.VideoFrame
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** The Y plane copied out of a camera frame. */
class LumaTest {
    /** A planar frame whose Y plane is [y]; only what [luma] reads of it. */
    private class Planes(private val wide: Int, private val high: Int, private val stride: Int, private val y: ByteArray) :
        VideoFrame.I420Buffer {
        var released = 0

        override fun getWidth() = wide
        override fun getHeight() = high
        override fun getStrideY() = stride
        override fun getDataY(): ByteBuffer = ByteBuffer.wrap(y)
        override fun toI420(): VideoFrame.I420Buffer = this
        override fun release() {
            released++
        }

        override fun getDataU(): ByteBuffer = error("not read")
        override fun getDataV(): ByteBuffer = error("not read")
        override fun getStrideU(): Int = error("not read")
        override fun getStrideV(): Int = error("not read")
        override fun retain() = Unit
        override fun cropAndScale(x: Int, y: Int, w: Int, h: Int, toW: Int, toH: Int): VideoFrame.Buffer = error("not read")
    }

    private fun bytes(count: Int) = ByteArray(count) { (it + 1).toByte() }

    @Test
    fun rowsKeepTheirPadding() {
        val planes = Planes(wide = 6, high = 4, stride = 8, y = bytes(32))
        val frame = luma(planes)!!
        assertEquals(listOf(6, 4, 8), listOf(frame.width, frame.height, frame.stride))
        assertArrayEquals(bytes(32), frame.data)
        assertEquals(1, planes.released)
    }

    @Test
    fun theLastRowMayEndAtItsWidthAndSizesMayBeOdd() {
        // Three rows of five, eight apart, the last without its padding.
        val frame = luma(Planes(wide = 5, high = 3, stride = 8, y = bytes(21)))!!
        assertArrayEquals(bytes(21) + ByteArray(3), frame.data)
    }

    @Test
    fun aFrameThatCannotBeConvertedIsNull() {
        val broken = object : VideoFrame.Buffer by Planes(2, 2, 2, bytes(4)) {
            override fun toI420(): VideoFrame.I420Buffer? = null
        }
        assertNull(luma(broken))
        val throwing = object : VideoFrame.Buffer by Planes(2, 2, 2, bytes(4)) {
            override fun toI420(): VideoFrame.I420Buffer = error("no")
        }
        assertNull(luma(throwing))
        // A plane that cannot be read is let go of all the same.
        val planes = object : VideoFrame.I420Buffer by Planes(2, 2, 2, bytes(4)) {
            var released = 0

            override fun toI420(): VideoFrame.I420Buffer = this
            override fun getDataY(): ByteBuffer = error("no")
            override fun release() {
                released++
            }
        }
        assertNull(luma(planes))
        assertEquals(1, planes.released)
    }
}
