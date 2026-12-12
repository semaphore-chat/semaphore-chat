// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The viewer's zoom arithmetic: fit, limits, the point under the fingers, double tap, dismiss, decode step. */
class ZoomRulesTest {
    private val eps = 0.001f

    @Test
    fun aPictureFitsInsideTheBoxKeepingItsShape() {
        assertEquals(1000f to 500f, ZoomRules.fit(2000f, 1000f, 1000f, 2000f))
        assertEquals(500f to 2000f, ZoomRules.fit(1000f, 4000f, 1000f, 2000f))
        // A small picture is enlarged to fit, as the web viewer's is not past the screen.
        assertEquals(1000f to 1000f, ZoomRules.fit(10f, 10f, 1000f, 2000f))
        assertEquals(0f to 0f, ZoomRules.fit(0f, 10f, 1000f, 2000f))
        assertEquals(0f to 0f, ZoomRules.fit(10f, 10f, 0f, 2000f))
    }

    @Test
    fun aFittedPictureCannotMoveAndAZoomedOneMovesByItsOverhang() {
        assertEquals(0f to 0f, ZoomRules.maxPan(1f, 1000f, 500f, 1000f, 2000f))
        assertEquals(500f to 0f, ZoomRules.maxPan(2f, 1000f, 500f, 1000f, 2000f))
        assertEquals(1500f to 500f, ZoomRules.maxPan(4f, 1000f, 1500f, 1000f, 5000f))
    }

    @Test
    fun clampKeepsScaleAndOffsetInRange() {
        assertEquals(Zoom(1f, 0f, 0f), ZoomRules.clamp(Zoom(0.2f, 300f, 300f), 1000f, 500f, 1000f, 2000f))
        assertEquals(ZoomRules.MAX_SCALE, ZoomRules.clamp(Zoom(40f), 1000f, 500f, 1000f, 2000f).scale)
        assertEquals(Zoom(2f, 500f, 0f), ZoomRules.clamp(Zoom(2f, 900f, 900f), 1000f, 500f, 1000f, 2000f))
        assertEquals(Zoom(2f, -500f, 0f), ZoomRules.clamp(Zoom(2f, -900f, -900f), 1000f, 500f, 1000f, 2000f))
    }

    @Test
    fun aPinchKeepsThePointUnderTheFingers() {
        // Fingers 200 px right and 100 px below the centre of a picture filling a square box.
        val zoomed = ZoomRules.transform(Zoom(), 200f, 100f, 0f, 0f, 2f, 1000f, 1000f, 1000f, 1000f)
        assertEquals(2f, zoomed.scale, eps)
        // The picture's point at (200, 100) is now drawn at 2·(200, 100) + offset: still (200, 100).
        assertEquals(200f, 200f * zoomed.scale + zoomed.x, eps)
        assertEquals(100f, 100f * zoomed.scale + zoomed.y, eps)
    }

    @Test
    fun aPinchStopsAtTheLimitsAndAPanMovesTheZoomedPicture() {
        val most = ZoomRules.transform(Zoom(3f), 0f, 0f, 0f, 0f, 10f, 1000f, 1000f, 1000f, 1000f)
        assertEquals(ZoomRules.MAX_SCALE, most.scale, eps)
        val least = ZoomRules.transform(Zoom(2f), 0f, 0f, 0f, 0f, 0.1f, 1000f, 1000f, 1000f, 1000f)
        assertEquals(Zoom(1f, 0f, 0f), least)
        val panned = ZoomRules.transform(Zoom(2f), 0f, 0f, -120f, 40f, 1f, 1000f, 1000f, 1000f, 1000f)
        assertEquals(Zoom(2f, -120f, 40f), panned)
        // Never past the picture's edge.
        val edge = ZoomRules.transform(Zoom(2f), 0f, 0f, -5000f, 0f, 1f, 1000f, 1000f, 1000f, 1000f)
        assertEquals(-500f, edge.x, eps)
    }

    @Test
    fun aVeryTallPictureZoomedPansAlongItsLength() {
        // A strip fitted to the box's height is narrow: zoomed in, it moves up and down far more than sideways.
        val (w, h) = ZoomRules.fit(120f, 2400f, 1080f, 2000f)
        val zoomed = ZoomRules.clamp(Zoom(4f, 9999f, 9999f), w, h, 1080f, 2000f)
        assertEquals(0f, zoomed.x, eps)
        assertEquals((h * 4f - 2000f) / 2f, zoomed.y, eps)
    }

    @Test
    fun aDoubleTapZoomsInAtThePointAndAnotherZoomsBackOut() {
        val zoomed = ZoomRules.doubleTap(Zoom(), 100f, -50f, 1000f, 1000f, 1000f, 1000f)
        assertEquals(ZoomRules.DOUBLE_TAP_SCALE, zoomed.scale, eps)
        assertEquals(100f, 100f * zoomed.scale + zoomed.x, eps)
        assertEquals(-50f, -50f * zoomed.scale + zoomed.y, eps)
        assertTrue(zoomed.zoomed)
        assertEquals(Zoom(), ZoomRules.doubleTap(zoomed, 0f, 0f, 1000f, 1000f, 1000f, 1000f))
        assertFalse(Zoom().zoomed)
    }

    @Test
    fun aDragFarEnoughOrAFlingClosesTheViewer() {
        assertEquals(0f, ZoomRules.dismissProgress(0f, 2000f), eps)
        assertEquals(0.5f, ZoomRules.dismissProgress(200f, 2000f), eps)
        assertEquals(1f, ZoomRules.dismissProgress(-4000f, 2000f), eps)
        assertEquals(0f, ZoomRules.dismissProgress(100f, 0f), eps)
        assertTrue(ZoomRules.dismisses(400f, 0f, 2000f))
        assertTrue(ZoomRules.dismisses(-400f, 0f, 2000f))
        assertFalse(ZoomRules.dismisses(100f, 0f, 2000f))
        assertTrue(ZoomRules.dismisses(100f, 3000f, 2000f))
        // A fling back towards the start does not close it.
        assertFalse(ZoomRules.dismisses(100f, -3000f, 2000f))
    }

    @Test
    fun theViewerDecodesNoLargerThanTheScreen() {
        assertEquals(1, viewerSampleSize(1080, 2400, 2400))
        assertEquals(2, viewerSampleSize(4000, 3000, 2400))
        assertEquals(4, viewerSampleSize(8000, 8000, 2400))
        assertEquals(1, viewerSampleSize(10, 10, 2400))
        assertEquals(1, viewerSampleSize(10, 10, 0))
        // The tiles' step stops short and would leave this one at 4000 pixels.
        assertEquals(1, sampleSize(4000, 3000, 2400))
    }

    @Test
    fun playTimesReadAsMinutesAndHours() {
        assertEquals("0:00", playTime(0))
        assertEquals("0:00", playTime(-5))
        assertEquals("1:05", playTime(65_400))
        assertEquals("1:02:05", playTime(3_725_000))
        assertEquals("2 of 5", MediaViewerText.count(1, 5))
    }
}
