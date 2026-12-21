// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import androidx.core.app.NotificationCompat
import androidx.test.core.app.ApplicationProvider
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Shadows.shadowOf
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
        val notification = IncomingCallNotification.answeringNotification(app, ring)
        assertNotNull(notification.fullScreenIntent)
        assertEquals(NotifyChannels.ANSWERING, notification.channelId)
        assertNull(notification.group)
        assertEquals(0, notification.flags and Notification.FLAG_GROUP_SUMMARY)
        assertEquals("alerts as any notification would", NotificationCompat.GROUP_ALERT_ALL, NotificationCompat.getGroupAlertBehavior(notification))
        assertEquals(Notification.CATEGORY_CALL, notification.category)
    }

    @Test
    fun theChannelIsHighAndMakesNoSoundOrBuzz() {
        IncomingCallNotification.createAnsweringChannel(app)
        val channel = app.getSystemService(NotificationManager::class.java).getNotificationChannel(NotifyChannels.ANSWERING)
        assertEquals(NotificationManager.IMPORTANCE_HIGH, channel.importance)
        assertNull(channel.sound)
        assertTrue(!channel.shouldVibrate())
    }

    private val manager = app.getSystemService(NotificationManager::class.java)

    // On SDK 30: 34 asks the notification service about full-screen intents, which Robolectric does not fake.
    private fun allowed() {
        shadowOf(manager).setNotificationsEnabled(true)
        shadowOf(app).grantPermissions(android.Manifest.permission.USE_FULL_SCREEN_INTENT)
        AndroidNotifier.createChannels(app)
        IncomingCallNotification.createAnsweringChannel(app)
    }

    @Test
    @Config(sdk = [30])
    fun itIsPostedAndWithdrawn() {
        allowed()
        assertTrue(IncomingCallNotification.canShowAnswering(app))
        assertTrue(IncomingCallNotification.showAnswering(app, ring))
        assertEquals(listOf("answering:dm-1"), manager.activeNotifications.map { it.tag })
        IncomingCallNotification.withdrawAnswering(app, "dm-1")
        assertTrue(manager.activeNotifications.isEmpty())
    }

    @Test
    @Config(sdk = [30])
    fun withNotificationsOffItSaysItCannotShow() {
        allowed()
        shadowOf(manager).setNotificationsEnabled(false)
        assertFalse(IncomingCallNotification.canShowAnswering(app))
        assertFalse(IncomingCallNotification.showAnswering(app, ring))
        assertTrue(manager.activeNotifications.isEmpty())
    }

    @Test
    @Config(sdk = [30])
    fun withEitherChannelOffItSaysItCannotShow() {
        for (id in listOf(NotifyChannels.ANSWERING, NotifyChannels.INCOMING_CALLS)) {
            allowed()
            assertTrue(IncomingCallNotification.canShowAnswering(app))
            // As the phone's settings do: an app can't lower a channel itself once it is made.
            val channel = manager.getNotificationChannel(id)
            channel.importance = NotificationManager.IMPORTANCE_NONE
            assertFalse(id, IncomingCallNotification.showAnswering(app, ring))
            channel.importance = NotificationManager.IMPORTANCE_HIGH
        }
    }

    @Test
    @Config(sdk = [30])
    fun withFullScreenIntentsRefusedItSaysItCannotShow() {
        allowed()
        shadowOf(app).denyPermissions(android.Manifest.permission.USE_FULL_SCREEN_INTENT)
        assertFalse(IncomingCallNotification.canShowAnswering(app))
    }
}
