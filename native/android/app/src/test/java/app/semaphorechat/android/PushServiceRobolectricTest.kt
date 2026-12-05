// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import org.unifiedpush.android.connector.data.PushMessage

/**
 * [SemaphorePushService.onMessage] against Android's own NotificationManager (Robolectric): the
 * decrypted payload goes through the real `from_push_payload`, the plan picks the conversation's
 * channel and the private/public versions, and a message that was not decrypted (or is not a
 * payload) posts nothing. A user with sound off gets the same notification silently.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class PushServiceRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()
    private val manager = app.getSystemService(NotificationManager::class.java)
    private val channel = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d11"
    private val group = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d12"

    @Before
    fun freshState() {
        shadowOf(manager).setNotificationsEnabled(true)
        app.getSharedPreferences(PrefsPushStore.PREFS, Context.MODE_PRIVATE).edit().clear().commit()
        // A signed-in session owns the registration, as PushController sets it.
        PrefsPushStore(app).owner = PushOwner("https://chat.example.test", "me")
        manager.cancelAll()
    }

    private fun payload(
        type: String = "USER_MENTION",
        channelId: String? = channel,
        groupId: String? = null,
        title: String = "Priya mentioned you in #general",
        body: String = "are you around?",
    ) = """
        {"title":"$title","body":"$body","tag":"ignored",
         "data":{"notificationId":"0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d13",
                 "channelId":${channelId?.let { "\"$it\"" } ?: "null"},
                 "communityId":"0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d14",
                 "directMessageGroupId":${groupId?.let { "\"$it\"" } ?: "null"},
                 "type":"$type",
                 "messageId":"0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d15"}}
    """.trimIndent().toByteArray()

    private fun service() = Robolectric.buildService(SemaphorePushService::class.java).create().get()

    private fun posted(tag: String) = manager.activeNotifications.firstOrNull { it.tag == tag }?.notification

    @Test
    fun aMentionPushPostsOnTheMentionsChannelPrivatelyWithItsPublicVersion() {
        service().onMessage(PushMessage(payload(), true), INSTANCE_DEFAULT)
        val shown = checkNotNull(posted("channel:$channel")) { "not posted" }
        assertEquals(NotifyChannels.MENTIONS, shown.channelId)
        assertEquals(Notification.VISIBILITY_PRIVATE, shown.visibility)
        assertEquals("Priya mentioned you in #general", shown.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("are you around?", shown.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        val public = checkNotNull(shown.publicVersion) { "no public version" }
        assertEquals("Semaphore", public.extras.getString(Notification.EXTRA_TITLE))
        assertEquals("New mention", public.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        // One summary for the group, as a socket notification gets.
        assertTrue(posted(AndroidNotifier.SUMMARY_TAG) != null)
    }

    @Test
    fun aDirectMessagePushUsesTheDirectMessageChannelAndTag() {
        service().onMessage(
            PushMessage(payload(type = "DIRECT_MESSAGE", channelId = null, groupId = group), true),
            INSTANCE_DEFAULT,
        )
        val shown = checkNotNull(posted("dm:$group")) { "not posted" }
        assertEquals(NotifyChannels.DIRECT_MESSAGES, shown.channelId)
        assertEquals("New message", checkNotNull(shown.publicVersion).extras.getCharSequence(Notification.EXTRA_TEXT).toString())
    }

    @Test
    fun aPushWithNoOwnerPostsNothing() {
        PrefsPushStore(app).owner = null
        service().onMessage(PushMessage(payload(), true), INSTANCE_DEFAULT)
        assertTrue("a push after the session ended is dropped", manager.activeNotifications.isEmpty())
    }

    @Test
    fun aPushThatWasNotDecryptedOrIsNotAPayloadPostsNothing() {
        service().onMessage(PushMessage(payload(), false), INSTANCE_DEFAULT)
        assertTrue("an undecrypted message is dropped, not shown in plain", manager.activeNotifications.isEmpty())

        service().onMessage(PushMessage("not a payload".toByteArray(), true), INSTANCE_DEFAULT)
        assertTrue("a decrypted message this build does not understand is dropped", manager.activeNotifications.isEmpty())
    }

    @Test
    fun theBackendsTestPushPostsTheTestNotificationAndRecordsItsArrival() = kotlinx.coroutines.runBlocking {
        val since = System.currentTimeMillis()
        val test = """{"title":"Test Push Notification","body":"Push notifications are working!","tag":"test-1","data":{"type":"TEST"}}"""
        service().onMessage(PushMessage(test.toByteArray(), true), INSTANCE_DEFAULT)
        val shown = checkNotNull(posted(TestNotification.TAG)) { "the test push was dropped" }
        assertEquals(NotifyChannels.MENTIONS, shown.channelId)
        assertEquals("Test Push Notification", shown.extras.getString(Notification.EXTRA_TITLE))
        assertTrue("the troubleshooter sees it arrive", PushTestProbe.await(since, 1_000))
    }

    @Test
    fun theLocalTestNotificationIsRefusedWhenNotificationsAreOff() {
        assertTrue(TestNotification.post(app))
        assertTrue(posted(TestNotification.TAG) != null)
        manager.cancelAll()
        shadowOf(manager).setNotificationsEnabled(false)
        assertFalse(TestNotification.post(app))
        assertTrue(manager.activeNotifications.isEmpty())
    }

    @Test
    fun soundOffPostsTheSameNotificationSilently() {
        val store = PrefsPushStore(app)
        store.playSound = false
        service().onMessage(PushMessage(payload(), true), INSTANCE_DEFAULT)
        val silent = checkNotNull(posted("channel:$channel")) { "not posted" }
        // NotificationCompat's silence on API 26+: a non-alerting member of its group, whatever
        // the channel's sound is.
        assertEquals(Notification.GROUP_ALERT_SUMMARY, silent.groupAlertBehavior)
        assertNull("no sound", silent.sound)

        store.playSound = true
        service().onMessage(
            PushMessage(payload(channelId = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d16"), true),
            INSTANCE_DEFAULT,
        )
        val loud = checkNotNull(posted("channel:0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d16")) { "not posted" }
        assertEquals("the channel's own alerting", Notification.GROUP_ALERT_ALL, loud.groupAlertBehavior)
    }

    @Test
    fun thePlaySoundCacheDefaultsOnAndFollowsCoreSValue() {
        val store = PrefsPushStore(app)
        assertTrue(store.playSound)
        store.playSound = false
        assertFalse(PrefsPushStore(app).playSound)
        assertFalse("survives a second instance", PrefsPushStore(app).playSound)
    }
}
