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
import androidx.core.app.NotificationCompat
import androidx.core.content.pm.ShortcutManagerCompat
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
import uniffi.semaphore.Conversation
import uniffi.semaphore.MessageLink
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.NotifySound
import uniffi.semaphore.OsNotification
import uniffi.semaphore.PushPayload
import uniffi.semaphore.parsePush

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
        app.getSharedPreferences("friend-request-alerts", Context.MODE_PRIVATE).edit().clear().commit()
        // A signed-in session owns the registration, as PushController sets it.
        PrefsPushStore(app).owner = PushOwner("https://chat.example.test", "me")
        manager.cancelAll()
        ShortcutManagerCompat.removeAllDynamicShortcuts(app)
        AndroidNotifier.createChannels(app)
    }

    private fun payload(
        type: String = "USER_MENTION",
        channelId: String? = channel,
        groupId: String? = null,
        title: String = "Priya mentioned you in #general",
        body: String = "are you around?",
        messageId: String = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d15",
        sentAt: Long? = null,
    ) = """
        {"title":"$title","body":"$body","tag":"ignored",
         "data":{"notificationId":"0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d13",
                 "channelId":${channelId?.let { "\"$it\"" } ?: "null"},
                 "communityId":"0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d14",
                 "directMessageGroupId":${groupId?.let { "\"$it\"" } ?: "null"},
                 "type":"$type",
                 "messageId":"$messageId"${sentAt?.let { ",\"sentAt\":$it" } ?: ""}}}
    """.trimIndent().toByteArray()

    private fun readPayload(
        scope: String,
        channelId: String? = null,
        groupId: String? = null,
        readUpTo: Long? = null,
    ): ByteArray {
        val data = buildList {
            add("\"type\":\"NOTIFICATIONS_READ\"")
            add("\"v\":1")
            add("\"scope\":\"$scope\"")
            channelId?.let { add("\"channelId\":\"$it\"") }
            groupId?.let { add("\"directMessageGroupId\":\"$it\"") }
            readUpTo?.let { add("\"readUpTo\":$it") }
        }
        return """{"title":"","body":"","data":{${data.joinToString(",")}}}""".toByteArray()
    }

    private fun messageId(n: Int) = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d%02x".format(n)

    private fun service() = Robolectric.buildService(SemaphorePushService::class.java).create().get()

    private fun posted(tag: String) = manager.activeNotifications.firstOrNull { it.tag == tag }?.notification

    private fun style(tag: String) =
        checkNotNull(NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(checkNotNull(posted(tag)) { "not posted: $tag" }))

    private fun coreMessage(channelId: String, messageId: String?, body: String) = OsNotification(
        id = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d13",
        tag = "channel:$channelId",
        kind = NotificationKind.MENTION,
        title = "Priya mentioned you in #general",
        body = body,
        link = MessageLink("0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d14", Conversation.Channel(channelId), messageId),
        parentMessageId = null,
        sound = NotifySound.MENTION,
    )

    @Test
    fun withThisPhonesNotificationsOffAMessagePushStillArrivingShowsNothing() {
        PrefsPushStore(app).phoneOff = true
        service().onMessage(PushMessage(payload(), true), INSTANCE_DEFAULT)
        assertEquals(0, manager.activeNotifications.size)
        PrefsPushStore(app).phoneOff = false
        service().onMessage(PushMessage(payload(), true), INSTANCE_DEFAULT)
        assertTrue(posted("channel:$channel") != null)
    }

    private fun callPush(type: String, extra: String) = """
        {"title":"Priya","body":"","tag":"call",
         "data":{"type":"$type","dmGroupId":"$group",$extra}}
    """.trimIndent().toByteArray()

    private fun offScreen(onScreen: Boolean = false) = service().apply { appOnScreen = { onScreen } }

    @Test
    fun switchedOffAndOffScreenAFriendRequestShowsNothing() {
        val request = """{"title":"Priya","body":"Sent you a friend request","tag":"friend-request:$group",
            "data":{"type":"FRIEND_REQUEST","v":1,"friendshipId":"$group","senderId":"$channel",
                    "senderName":"Priya","sentAt":9}}""".toByteArray()
        assertTrue(parsePush(request) is PushPayload.FriendRequest)
        PrefsPushStore(app).phoneOff = true
        offScreen().onMessage(PushMessage(request, true), INSTANCE_DEFAULT)
        assertEquals(0, manager.activeNotifications.size)
        PrefsPushStore(app).phoneOff = false
        offScreen().onMessage(PushMessage(request, true), INSTANCE_DEFAULT)
        assertEquals(1, manager.activeNotifications.size)
    }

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
    fun theSameMessageFromTheSocketAndAPushIsListedOnceInEitherOrder() {
        val service = service()
        // Socket first, then the push for the same message.
        AndroidNotifier(app).show(coreMessage(channel, messageId(51), "Ada L: hello"))
        service.onMessage(PushMessage(payload(messageId = messageId(51), body = "Ada L: hello"), true), INSTANCE_DEFAULT)
        assertEquals(listOf("Ada L: hello"), style("channel:$channel").messages.map { it.text.toString() })

        // Push first, then the socket for the same message.
        val other = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d17"
        service.onMessage(PushMessage(payload(channelId = other, messageId = messageId(52), body = "Ada L: hi"), true), INSTANCE_DEFAULT)
        AndroidNotifier(app).show(coreMessage(other, messageId(52), "Ada L: hi"))
        assertEquals(listOf("Ada L: hi"), style("channel:$other").messages.map { it.text.toString() })
    }

    @Test
    fun twoDifferentMessagesInOneConversationAreListedTwice() {
        val service = service()
        service.onMessage(PushMessage(payload(messageId = messageId(53), body = "Ada L: one"), true), INSTANCE_DEFAULT)
        AndroidNotifier(app).show(coreMessage(channel, messageId(54), "Ada L: two"))
        assertEquals(
            listOf("Ada L: one", "Ada L: two"),
            style("channel:$channel").messages.map { it.text.toString() },
        )
    }

    @Test
    fun aMessageWithNoIdStillPosts() {
        val notifier = AndroidNotifier(app)
        notifier.show(coreMessage(channel, null, "Ada L: first"))
        notifier.show(coreMessage(channel, null, "Ada L: second"))
        assertEquals(
            listOf("Ada L: first", "Ada L: second"),
            style("channel:$channel").messages.map { it.text.toString() },
        )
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
    fun aReadPushWithdrawsThatConversationsNotificationOnly() {
        val service = service()
        service.onMessage(PushMessage(payload(body = "Ada L: old"), true), INSTANCE_DEFAULT)
        service.onMessage(
            PushMessage(payload(type = "DIRECT_MESSAGE", channelId = null, groupId = group, title = "Priya", body = "hi"), true),
            INSTANCE_DEFAULT,
        )
        val before = manager.activeNotifications.map { it.tag }.toSet()
        assertEquals(setOf("channel:$channel", "dm:$group", AndroidNotifier.SUMMARY_TAG), before)
        service.onMessage(PushMessage(readPayload("channel", channelId = channel), true), INSTANCE_DEFAULT)
        assertNull("the channel's notification goes", posted("channel:$channel"))
        assertTrue("the DM stays", posted("dm:$group") != null)
        assertTrue("the summary stays while a message is left", posted(AndroidNotifier.SUMMARY_TAG) != null)
        assertEquals(setOf("dm:$group", AndroidNotifier.SUMMARY_TAG), manager.activeNotifications.map { it.tag }.toSet())
    }

    @Test
    fun aReadPushForAllWithdrawsEverythingButKeepsTheShortcuts() {
        val service = service()
        service.onMessage(PushMessage(payload(body = "Ada L: hello"), true), INSTANCE_DEFAULT)
        service.onMessage(
            PushMessage(payload(type = "DIRECT_MESSAGE", channelId = null, groupId = group, title = "Priya", body = "hi"), true),
            INSTANCE_DEFAULT,
        )
        val shortcuts = ShortcutManagerCompat.getDynamicShortcuts(app).map { it.id }.toSet()
        assertTrue(shortcuts.containsAll(listOf("channel:$channel", "dm:$group")))
        service.onMessage(PushMessage(readPayload("all"), true), INSTANCE_DEFAULT)
        assertTrue("no message notification and no summary", manager.activeNotifications.isEmpty())
        val after = ShortcutManagerCompat.getDynamicShortcuts(app).map { it.id }.toSet()
        assertTrue("the shortcuts stay", after.containsAll(listOf("channel:$channel", "dm:$group")))
    }

    @Test
    fun aReadPushForAConversationWithNothingShowingDoesNothing() {
        val service = service()
        service.onMessage(PushMessage(readPayload("channel", channelId = channel), true), INSTANCE_DEFAULT)
        assertTrue(manager.activeNotifications.isEmpty())
        service.onMessage(
            PushMessage(payload(type = "DIRECT_MESSAGE", channelId = null, groupId = group, title = "Priya", body = "hi"), true),
            INSTANCE_DEFAULT,
        )
        val before = manager.activeNotifications.map { it.tag to it.id }.toSet()
        service.onMessage(PushMessage(readPayload("channel", channelId = channel), true), INSTANCE_DEFAULT)
        assertEquals(before, manager.activeNotifications.map { it.tag to it.id }.toSet())
    }

    @Test
    fun aReadPushLeavesCallNotificationsAlone() {
        val service = service()
        val now = System.currentTimeMillis()
        fun ring(dm: String) = IncomingCallNotification.show(
            app,
            Ring(dm, "Priya", "u-priya", "Priya", false, now, now + 30_000),
            30_000,
            inCall = false,
        )
        ring(group)
        service.onMessage(
            PushMessage(payload(type = "DIRECT_MESSAGE", channelId = null, groupId = group, title = "Priya", body = "hi"), true),
            INSTANCE_DEFAULT,
        )
        service.onMessage(PushMessage(readPayload("directMessage", groupId = group), true), INSTANCE_DEFAULT)
        assertNull("the message notification goes", posted("dm:$group"))
        assertTrue("its call ring stays", posted(IncomingCallNotification.tag(group)) != null)

        val other = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d22"
        ring(other)
        service.onMessage(PushMessage(payload(body = "Ada L: hello"), true), INSTANCE_DEFAULT)
        service.onMessage(PushMessage(readPayload("all"), true), INSTANCE_DEFAULT)
        assertNull("the channel notification goes", posted("channel:$channel"))
        assertTrue("the call rings stay", posted(IncomingCallNotification.tag(group)) != null)
        assertTrue("the other call ring stays", posted(IncomingCallNotification.tag(other)) != null)
    }

    @Test
    fun aReadPushCutoffKeepsNewerMessagesSilentlyAndASecondPushStillWorks() {
        val service = service()
        val tag = "channel:$channel"
        service.onMessage(PushMessage(payload(messageId = messageId(31), body = "Ada L: old", sentAt = 1_000L), true), INSTANCE_DEFAULT)
        service.onMessage(PushMessage(payload(messageId = messageId(32), body = "Ada L: equal", sentAt = 2_000L), true), INSTANCE_DEFAULT)
        service.onMessage(PushMessage(payload(messageId = messageId(33), body = "Ada L: newer", sentAt = 3_000L), true), INSTANCE_DEFAULT)
        service.onMessage(PushMessage(payload(messageId = messageId(34), body = "Ada L: unknown"), true), INSTANCE_DEFAULT)

        service.onMessage(PushMessage(readPayload("channel", channelId = channel, readUpTo = 2_000L), true), INSTANCE_DEFAULT)
        val kept = style(tag).messages
        assertEquals(listOf("Ada L: newer"), kept.map { it.text.toString() })
        assertEquals(messageId(33), kept.single().extras.getString(TapExtras.MESSAGE))
        assertEquals(3_000L, kept.single().extras.getLong(TapExtras.SENT_AT))
        assertEquals("reposted silently", Notification.GROUP_ALERT_SUMMARY, posted(tag)!!.groupAlertBehavior)

        // The repost kept its sent time, so a second read push removes it too.
        service.onMessage(PushMessage(readPayload("channel", channelId = channel, readUpTo = 3_000L), true), INSTANCE_DEFAULT)
        assertNull(posted(tag))
        assertNull("the summary goes with the last", posted(AndroidNotifier.SUMMARY_TAG))
    }

    @Test
    fun aReadPushCutoffForAllKeepsNewerMessagesAndDropsOlderEqualAndUnknownOnes() {
        val service = service()
        val tag = "channel:$channel"
        val dm = "dm:$group"
        service.onMessage(PushMessage(payload(messageId = messageId(41), body = "Ada L: old", sentAt = 1_000L), true), INSTANCE_DEFAULT)
        service.onMessage(PushMessage(payload(messageId = messageId(42), body = "Ada L: newer", sentAt = 3_000L), true), INSTANCE_DEFAULT)
        service.onMessage(
            PushMessage(
                payload(
                    type = "DIRECT_MESSAGE",
                    channelId = null,
                    groupId = group,
                    title = "Priya",
                    body = "equal",
                    messageId = messageId(43),
                    sentAt = 2_000L,
                ),
                true,
            ),
            INSTANCE_DEFAULT,
        )
        service.onMessage(
            PushMessage(
                payload(
                    type = "DIRECT_MESSAGE",
                    channelId = null,
                    groupId = group,
                    title = "Priya",
                    body = "unknown",
                    messageId = messageId(44),
                ),
                true,
            ),
            INSTANCE_DEFAULT,
        )
        service.onMessage(PushMessage(readPayload("all", readUpTo = 2_000L), true), INSTANCE_DEFAULT)
        assertEquals(listOf("Ada L: newer"), style(tag).messages.map { it.text.toString() })
        assertEquals("silently", Notification.GROUP_ALERT_SUMMARY, posted(tag)!!.groupAlertBehavior)
        assertNull("older, equal and unknown messages go", posted(dm))
        assertTrue("the summary stays while one is left", posted(AndroidNotifier.SUMMARY_TAG) != null)

        service.onMessage(PushMessage(readPayload("all", readUpTo = 3_000L), true), INSTANCE_DEFAULT)
        assertNull(posted(tag))
        assertNull(posted(AndroidNotifier.SUMMARY_TAG))
    }

    @Test
    fun thePlaySoundCacheDefaultsOnAndFollowsCoreSValue() {
        val store = PrefsPushStore(app)
        assertTrue(store.playSound)
        store.playSound = false
        assertFalse(PrefsPushStore(app).playSound)
        assertFalse("survives a second instance", PrefsPushStore(app).playSound)
    }

    private val friendship = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d21"
    private val friendTag = "friend-request:$friendship"

    private fun friendPush(type: String = "FRIEND_REQUEST", v: Int = 1) = PushMessage(
        """{"title":"x","body":"y","data":{"type":"$type","v":$v,"friendshipId":"$friendship",
            "senderId":"0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d22","senderName":"Ada","sentAt":5}}""".toByteArray(),
        true,
    )

    private fun deliver(message: PushMessage, onScreen: Boolean = false) =
        service().also { it.appOnScreen = { onScreen } }.onMessage(message, INSTANCE_DEFAULT)

    @Test
    fun aFriendRequestPushInADeadProcessPostsAndItsWithdrawalRemovesIt() {
        deliver(friendPush())
        val shown = checkNotNull(posted(friendTag)) { "not posted" }
        assertEquals(NotifyChannels.FRIEND_REQUESTS, shown.channelId)
        assertEquals("Ada", shown.extras.getCharSequence(Notification.EXTRA_TITLE).toString())
        assertEquals("Sent you a friend request", shown.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        deliver(friendPush())
        assertEquals("delivered twice, shown once", 1, manager.activeNotifications.size)
        deliver(friendPush(type = "FRIEND_REQUEST_WITHDRAWN"))
        assertNull(posted(friendTag))
    }

    @Test
    fun aWithdrawalThatArrivesFirstOrWithNothingShownLeavesNothing() {
        deliver(friendPush(type = "FRIEND_REQUEST_WITHDRAWN"))
        deliver(friendPush())
        assertTrue(manager.activeNotifications.isEmpty())
    }

    @Test
    fun thePushAfterTheSocketsDeliveryAddsNothing() {
        // What CoreStore hands the notifier from core's event, then the push of the same request.
        val alert = (fromPushPayloadOf(friendPush()) as PushPayload.FriendRequest).request
        AndroidNotifier(app).friendRequest(alert)
        deliver(friendPush())
        assertEquals(1, manager.activeNotifications.size)
    }

    private fun fromPushPayloadOf(message: PushMessage) = parsePush(message.content)

    @Test
    fun noneWithTheAppOnScreenSignedOutOrFromANewerSchema() {
        deliver(friendPush(), onScreen = true)
        assertTrue(manager.activeNotifications.isEmpty())
        deliver(friendPush(v = 2))
        assertTrue(manager.activeNotifications.isEmpty())
        PrefsPushStore(app).owner = null
        deliver(friendPush())
        assertTrue(manager.activeNotifications.isEmpty())
    }
}
