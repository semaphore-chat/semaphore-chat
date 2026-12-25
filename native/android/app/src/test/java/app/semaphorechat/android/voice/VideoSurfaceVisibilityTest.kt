// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.voice

import android.app.Activity
import android.app.Application
import android.os.Looper
import android.view.View
import android.widget.FrameLayout
import app.semaphorechat.android.kit.voice.PictureSize
import io.livekit.android.room.track.Track
import io.livekit.android.room.track.video.ViewVisibility
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/**
 * What LiveKit's adaptive stream is told of a picture's view. The SDK looks 2 s after a layout of
 * the window, and pauses the stream of a view that has no size yet: a new picture started late, and
 * in the call's small window sometimes not at all.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], application = Application::class)
class VideoSurfaceVisibilityTest {
    private val activity = Robolectric.buildActivity(Activity::class.java).setup().get()
    private val view = View(activity)
    private val visibility = ViewVisibility(view)
    /** The view's size at each look. Robolectric never shows a window, so not whether it is visible. */
    private val seen = mutableListOf<Track.Dimensions>()

    /** The view in the window, not laid out yet, after everything the window had to do. */
    private fun attach() {
        val parent = FrameLayout(activity)
        activity.setContentView(parent)
        shadowOf(Looper.getMainLooper()).idle()
        parent.addView(view)
        visibility.addObserver { _, _ -> seen += visibility.size() }
    }

    @Test
    fun aViewIsReportedAsSoonAsItIsLaidOut() {
        val stop = visibility.followLayout(view)
        attach()
        // No time passes, so the SDK's own look can't be what is seen.
        view.layout(0, 0, 90, 160)
        assertEquals(listOf(Track.Dimensions(90, 160)), seen)
        view.layout(0, 0, 90, 160)
        assertEquals("the same size says nothing", 1, seen.size)
        view.layout(0, 0, 45, 80)
        assertEquals(Track.Dimensions(45, 80), seen.last())
        view.layout(0, 0, 45, 0)
        assertEquals("a size with nothing to draw isn't asked for", 2, seen.size)
        stop()
        view.layout(0, 0, 90, 160)
        assertEquals("detached", 2, seen.size)
    }

    @Test
    fun theServersBlackFramesAreNotThePicturesShape() {
        assertTrue(PictureSize(8, 8).blank())
        assertFalse(PictureSize(360, 640).blank())
        // A picture may be tiny in one direction only.
        assertFalse(PictureSize(320, 8).blank())
    }
}
