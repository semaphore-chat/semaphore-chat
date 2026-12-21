// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.content.ComponentName
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * MainActivity survives the configuration changes a rotation, a fold or a moved split-screen
 * divider make, and a fullscreen share still restores the orientation it found.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class MainActivityConfigChangesRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun mainActivityHandlesOnlyOrientationAndWindowSizeChanges() {
        val app = RuntimeEnvironment.getApplication()
        val info = app.packageManager.getActivityInfo(ComponentName(app, MainActivity::class.java), 0)
        val expected = ActivityInfo.CONFIG_ORIENTATION or
            ActivityInfo.CONFIG_SCREEN_SIZE or
            ActivityInfo.CONFIG_SMALLEST_SCREEN_SIZE or
            ActivityInfo.CONFIG_SCREEN_LAYOUT
        // Robolectric's PackageManager also reports the MNC/MCC bits on an activity that declares
        // configChanges; the four declared flags are the rest.
        val declared = info.configChanges and (ActivityInfo.CONFIG_MCC or ActivityInfo.CONFIG_MNC).inv()
        assertEquals("MainActivity's configChanges", expected, declared)
        assertEquals(0, info.configChanges and ActivityInfo.CONFIG_UI_MODE)
        assertEquals(0, info.configChanges and ActivityInfo.CONFIG_DENSITY)
    }

    @Test
    fun fullscreenAsksForLandscapeKeepsThePriorOrientationAcrossTheChangeAndRestoresIt() {
        val activity = rule.activity
        activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        val window = ActivityFullscreenWindow(activity)
        try {
            window.enter()
            assertEquals(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE, activity.requestedOrientation)
            assertTrue(
                "the screen is kept on",
                activity.window.attributes.flags and WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON != 0,
            )

            // The landscape switch is a configuration change MainActivity handles itself, as its
            // configChanges declares: the activity and window survive it, and a repeated enter
            // keeps the orientation that was there before fullscreen.
            val changed = Configuration(activity.resources.configuration).apply {
                orientation = Configuration.ORIENTATION_LANDSCAPE
                val swap = screenWidthDp
                screenWidthDp = screenHeightDp
                screenHeightDp = swap
            }
            activity.resources.updateConfiguration(changed, activity.resources.displayMetrics)
            val onConfigurationChanged = android.app.Activity::class.java
                .getDeclaredMethod("onConfigurationChanged", Configuration::class.java)
            onConfigurationChanged.isAccessible = true
            onConfigurationChanged.invoke(activity, changed)
            window.enter()
            assertEquals(ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE, activity.requestedOrientation)
            assertFalse("not being recreated", activity.isChangingConfigurations)

            window.exit()
            assertEquals(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, activity.requestedOrientation)
            assertTrue(
                "the screen may sleep again",
                activity.window.attributes.flags and WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON == 0,
            )
        } finally {
            window.exit()
        }
    }
}
