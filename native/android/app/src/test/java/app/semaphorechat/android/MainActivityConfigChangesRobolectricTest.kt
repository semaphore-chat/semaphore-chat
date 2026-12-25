// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.content.ComponentName
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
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
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config

/**
 * MainActivity declares the configuration changes a rotation, a fold (also onto a screen of
 * another colour mode) or a moved split-screen divider make, and a fullscreen share
 * keeps and restores the orientation it found. The activity really surviving them is
 * DeviceUnfoldTest's; this class only reads the manifest and drives the fullscreen controller.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class MainActivityConfigChangesRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun mainActivityHandlesOnlyOrientationWindowSizeAndColorModeChanges() {
        val app = RuntimeEnvironment.getApplication()
        val info = app.packageManager.getActivityInfo(ComponentName(app, MainActivity::class.java), 0)
        val expected = ActivityInfo.CONFIG_ORIENTATION or
            ActivityInfo.CONFIG_SCREEN_SIZE or
            ActivityInfo.CONFIG_SMALLEST_SCREEN_SIZE or
            ActivityInfo.CONFIG_SCREEN_LAYOUT or
            ActivityInfo.CONFIG_COLOR_MODE
        // Robolectric's PackageManager also reports the MNC/MCC bits on an activity that declares
        // configChanges; the five declared flags are the rest.
        val declared = info.configChanges and (ActivityInfo.CONFIG_MCC or ActivityInfo.CONFIG_MNC).inv()
        assertEquals("MainActivity's configChanges", expected, declared)
        assertEquals(0, info.configChanges and ActivityInfo.CONFIG_UI_MODE)
    }

    @Test
    fun onlyMainActivityCanBeThePictureInPictureWindow() {
        val app = RuntimeEnvironment.getApplication()
        val activities = app.packageManager.getPackageInfo(app.packageName, PackageManager.GET_ACTIVITIES).activities
        // ActivityInfo.FLAG_SUPPORTS_PICTURE_IN_PICTURE, which is hidden.
        val pictureInPicture = checkNotNull(activities).filter { it.flags and 0x400000 != 0 }.map { it.name }
        assertEquals(listOf(MainActivity::class.java.name), pictureInPicture)
    }

    @Test
    fun startedAsTheSmallWindowTheAppStaysUnreadable() {
        val controller = Robolectric.buildActivity(MainActivity::class.java).create()
        try {
            controller.get().enterPictureInPictureMode()
            controller.start()
            assertFalse(SemaphoreHost.readable)
        } finally {
            SemaphoreHost.smallWindow(false)
            controller.stop().destroy()
        }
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

            // After the landscape switch (delivered to onConfigurationChanged, as for an activity
            // that handles it) a repeated enter keeps the orientation from before fullscreen,
            // not the landscape it set itself. This plain activity is not MainActivity: it does
            // not prove MainActivity is not recreated.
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
