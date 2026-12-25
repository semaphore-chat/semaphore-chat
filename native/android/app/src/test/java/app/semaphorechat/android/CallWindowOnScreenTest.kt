// Semaphore Chat's Android client. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android

import android.app.Application
import android.app.NotificationManager
import android.content.Context
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import org.unifiedpush.android.connector.data.PushMessage

/** In the small window the app is visible but not readable: a ring goes to the notification. */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class CallWindowOnScreenTest {
    private val activity = Any()

    /** What the ring was last told: true is the banner in the app, false the notification. */
    private val ring = mutableListOf<Boolean>()
    private val before = SemaphoreHost.ringOnScreen

    private fun open() {
        SemaphoreHost.ringOnScreen = { ring += it }
        SemaphoreHost.foregrounded(activity)
    }

    @After
    fun closeAgain() {
        SemaphoreHost.smallWindow(false)
        SemaphoreHost.backgroundedNow(activity, recreating = false)
        SemaphoreHost.ringOnScreen = before
    }

    @Test
    fun aRingGoesToTheNotificationInTheWindowAndBackToTheBannerAtFullSize() {
        open()
        assertTrue(ring.last())
        SemaphoreHost.smallWindow(true)
        assertFalse(ring.last())
        assertTrue("still in front for everything else", SemaphoreHost.inForeground)
        assertFalse(SemaphoreHost.readable)
        SemaphoreHost.smallWindow(false)
        assertTrue(ring.last())
        assertTrue(SemaphoreHost.readable)
    }

    @Test
    fun aFriendRequestPushInTheWindowMakesANotification() {
        val app = RuntimeEnvironment.getApplication()
        val manager = app.getSystemService(NotificationManager::class.java)
        shadowOf(manager).setNotificationsEnabled(true)
        app.getSharedPreferences(PrefsPushStore.PREFS, Context.MODE_PRIVATE).edit().clear().commit()
        app.getSharedPreferences("friend-request-alerts", Context.MODE_PRIVATE).edit().clear().commit()
        PrefsPushStore(app).owner = PushOwner("https://chat.example.test", "me")
        manager.cancelAll()
        AndroidNotifier.createChannels(app)
        val id = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d21"
        val push = PushMessage(
            """{"title":"x","body":"y","data":{"type":"FRIEND_REQUEST","v":1,"friendshipId":"$id",
                "senderId":"0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d22","senderName":"Ada","sentAt":5}}""".toByteArray(),
            true,
        )
        fun deliver() = Robolectric.buildService(SemaphorePushService::class.java).create().get().onMessage(push, INSTANCE_DEFAULT)
        open()
        deliver()
        assertEquals("on screen: the app shows it", 0, manager.activeNotifications.size)
        SemaphoreHost.smallWindow(true)
        deliver()
        assertEquals(1, manager.activeNotifications.size)
    }

    @Test
    fun startingAgainInsideTheWindowDoesNotRingInTheApp() {
        open()
        SemaphoreHost.smallWindow(true)
        SemaphoreHost.backgroundedNow(activity, recreating = false)
        ring.clear()
        SemaphoreHost.foregrounded(activity)
        SemaphoreHost.smallWindow(true)
        assertEquals(listOf(false, false), ring)
    }
}
