// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import androidx.core.app.NotificationCompat
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config

/**
 * The "Answering" notification must be able to open its screen with a full-screen intent: its own
 * high-importance, quiet channel and no silent group (the emulator's SystemUI refused the
 * full-screen intent of a `setSilent` one: NO_FSI_SUPPRESSIVE_GROUP_ALERT_BEHAVIOR).
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class AnsweringNotificationRobolectricTest {
    private val app = ApplicationProvider.getApplicationContext<Application>()
    private val ring = Ring("dm-1", "Priya", "u", "Priya", false, 0, 30_000)

    @Test
    fun hasAFullScreenIntentOnItsOwnHighChannelWithNoGroupAlerting() {
        val notification = IncomingCallNotification.answeringNotification(app, ring, video = false)
        assertNotNull(notification.fullScreenIntent)
        assertEquals(NotifyChannels.ANSWERING, notification.channelId)
        assertNull(notification.group)
        assertEquals(0, notification.flags and Notification.FLAG_GROUP_SUMMARY)
        assertEquals("alerts as any notification would", NotificationCompat.GROUP_ALERT_ALL, NotificationCompat.getGroupAlertBehavior(notification))
        assertEquals(Notification.CATEGORY_CALL, notification.category)
    }

    @Test
    fun theChannelIsHighAndMakesNoSoundOrBuzz() {
        AndroidNotifier.createChannels(app)
        val channel = app.getSystemService(NotificationManager::class.java).getNotificationChannel(NotifyChannels.ANSWERING)
        assertEquals(NotificationManager.IMPORTANCE_HIGH, channel.importance)
        assertNull(channel.sound)
        assertTrue(!channel.shouldVibrate())
    }
}
