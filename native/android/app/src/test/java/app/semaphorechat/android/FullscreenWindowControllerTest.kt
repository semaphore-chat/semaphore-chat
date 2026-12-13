// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.content.pm.ActivityInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** A fullscreen share's window (#994): landscape and bars hidden on enter, all of it back on exit. */
class FullscreenWindowControllerTest {
    private class FakeWindow(
        override var requestedOrientation: Int = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED,
    ) : FullscreenWindowHost {
        var barsHidden = false
        var screenOn: Boolean? = null

        override fun hideSystemBars() {
            barsHidden = true
        }

        override fun showSystemBars() {
            barsHidden = false
        }

        override fun keepScreenOn(on: Boolean) {
            screenOn = on
        }
    }

    @Test
    fun enteringTurnsLandscapeHidesTheBarsAndKeepsTheScreenOn() {
        val host = FakeWindow(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED)
        FullscreenWindowController(host).enter()

        assertEquals(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE, host.requestedOrientation)
        assertTrue("the system bars are hidden", host.barsHidden)
        assertEquals(true, host.screenOn)
    }

    @Test
    fun exitingRestoresThePriorOrientationAndShowsTheBars() {
        val host = FakeWindow(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT)
        val controller = FullscreenWindowController(host)

        controller.enter()
        controller.exit()

        assertEquals(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, host.requestedOrientation)
        assertFalse("the system bars are back", host.barsHidden)
        assertEquals(false, host.screenOn)
    }

    @Test
    fun aRepeatedEnterKeepsThePriorOrientationForTheExit() {
        // The process-wide orientation survives the recreation the landscape switch causes: the
        // second controller enters on the new activity and must still exit to the old orientation.
        val prior = FullscreenOrientation()
        val first = FakeWindow(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED)
        FullscreenWindowController(first, prior).enter()

        val second = FakeWindow(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE)
        val controller = FullscreenWindowController(second, prior)
        controller.enter()
        assertEquals(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE, second.requestedOrientation)
        assertTrue("the new activity's bars are hidden again", second.barsHidden)
        assertEquals(true, second.screenOn)

        controller.exit()
        assertEquals(ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED, second.requestedOrientation)
        assertFalse(second.barsHidden)
        assertEquals(false, second.screenOn)
        assertNull("the prior orientation is spent", prior.value)
    }

    @Test
    fun anExitWithoutAnEnterChangesNothing() {
        val host = FakeWindow(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT)
        host.screenOn = true
        FullscreenWindowController(host).exit()

        assertEquals(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, host.requestedOrientation)
        assertFalse(host.barsHidden)
        assertEquals(true, host.screenOn)
    }
}
