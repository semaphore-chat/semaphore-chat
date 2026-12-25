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
import android.app.Service
import androidx.core.app.NotificationCompat
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import uniffi.semaphore.FriendRequestAlert
import uniffi.semaphore.UserView

/**
 * A friend request's notification (#1251) against Android's own NotificationManager
 * (Robolectric): its silent channel, what the lock screen shows, one alert however often it is
 * delivered, withdrawal before and after it shows, and whose it is.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class FriendRequestNotifierRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()
    private val manager = app.getSystemService(NotificationManager::class.java)
    private val me = PushOwner("https://chat.example.test", "me-id")

    private fun id(n: Int) = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d%02d".format(n)

    private fun alert(n: Int = 1) = FriendRequestAlert(
        friendshipId = id(n),
        tag = "friend-request:${id(n)}",
        title = "Ada Lovelace",
        body = "Sent you a friend request",
        sender = UserView(id(50), "ada", "Ada Lovelace", null),
        sentAtMs = 5,
    )

    private fun notifier(owner: PushOwner? = me) = AndroidNotifier(app, owner = { owner })

    private fun posted(n: Int = 1) = manager.activeNotifications.firstOrNull { it.tag == "friend-request:${id(n)}" }?.notification

    @Before
    fun freshState() {
        shadowOf(manager).setNotificationsEnabled(true)
        manager.cancelAll()
    }

    @Test
    fun theChannelHasNoSoundAndVibratesAsTheRingerSays() {
        notifier()
        val channel = manager.getNotificationChannel(NotifyChannels.FRIEND_REQUESTS)
        assertEquals("Friend requests", channel.name)
        assertEquals(NotificationManager.IMPORTANCE_DEFAULT, channel.importance)
        assertNull("never a sound", channel.sound)
        assertTrue(channel.shouldVibrate())
        assertEquals(Notification.VISIBILITY_PRIVATE, channel.lockscreenVisibility)
    }

    @Test
    fun itNamesTheSenderOnlyOnAnUnlockedPhoneAndAlertsOnce() {
        notifier().friendRequest(alert())
        val shown = checkNotNull(posted())
        assertEquals(NotifyChannels.FRIEND_REQUESTS, shown.channelId)
        assertEquals("Ada Lovelace", shown.extras.getCharSequence(Notification.EXTRA_TITLE).toString())
        assertEquals("Sent you a friend request", shown.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertEquals(Notification.CATEGORY_SOCIAL, shown.category)
        assertEquals(Notification.VISIBILITY_PRIVATE, shown.visibility)
        val public = checkNotNull(shown.publicVersion)
        assertEquals("Semaphore", public.extras.getCharSequence(Notification.EXTRA_TITLE).toString())
        assertEquals("New friend request", public.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertTrue(shown.flags and Notification.FLAG_ONLY_ALERT_ONCE != 0)
        assertTrue(shown.flags and Notification.FLAG_AUTO_CANCEL != 0)
        assertNull("outside the messages' group", NotificationCompat.getGroup(shown))
        val tap = shadowOf(shown.contentIntent).savedIntent.extras
        assertEquals(FriendsTap("me-id"), TapExtras.friendsTapOf(tap))
        assertNull("not a message tap", TapExtras.tapOf(tap))
    }

    @Test
    fun acceptAndDeclineCarryTheRequestAndItsOwner() {
        notifier().friendRequest(alert())
        val actions = checkNotNull(posted()).actions
        assertEquals(listOf("Accept", "Decline"), actions.map { it.title.toString() })
        val parsed = actions.map { action ->
            val intent = shadowOf(action.actionIntent).savedIntent
            NotificationActions.parseFriend(intent.action, intent.extras)
        }
        assertEquals(listOf(FriendAction(id(1), true, me), FriendAction(id(1), false, me)), parsed)
    }

    @Test
    fun withNoKnownAccountThereAreNoActionsAndTheTapNamesNobody() {
        notifier(owner = null).friendRequest(alert())
        val shown = checkNotNull(posted())
        assertTrue(shown.actions.isNullOrEmpty())
        assertEquals(FriendsTap(null), TapExtras.friendsTapOf(shadowOf(shown.contentIntent).savedIntent.extras))
    }

    @Test
    fun aSecondDeliveryPostsNothingEvenAfterItWasDismissed() {
        notifier().friendRequest(alert())
        val first = checkNotNull(posted())
        // The socket and the push each have their own notifier.
        notifier().friendRequest(alert())
        assertEquals(1, manager.activeNotifications.size)
        assertEquals(first.`when`, checkNotNull(posted()).`when`)
        manager.cancel(alert().tag, 0)
        notifier().friendRequest(alert())
        assertNull("a dismissed alert does not come back", posted())
        notifier().friendRequest(alert(2))
        assertNotNull("another request still does", posted(2))
    }

    @Test
    fun withdrawingTakesItDownAndALateDeliveryStaysDown() {
        notifier().friendRequest(alert())
        notifier().withdraw(alert().tag)
        assertNull(posted())
        notifier().friendRequest(alert())
        assertNull(posted())
    }

    @Test
    fun aWithdrawalThatComesFirstStopsTheAlert() {
        notifier().withdraw(alert().tag)
        notifier().friendRequest(alert())
        assertTrue(manager.activeNotifications.isEmpty())
    }

    @Test
    fun readingEverythingLeavesItAndTheSessionsEndTakesIt() {
        val notifier = notifier()
        notifier.friendRequest(alert())
        notifier.withdrawAll()
        notifier.withdrawRead(null, Long.MAX_VALUE)
        assertNotNull("a request is not a message", posted())
        notifier.clearAll()
        assertNull(posted())
    }

    @Test
    fun anotherAccountsSignInTakesItDown() {
        val owners = object : NotificationOwnerStore {
            override var owner: PushOwner? = me
        }
        val notifications = SessionNotifications(notifier(), owners)
        notifier().friendRequest(alert())
        assertEquals(false, notifications.signedIn(me.server, me.userId))
        assertNotNull(posted())
        assertEquals(true, notifications.signedIn(me.server, "someone-else"))
        assertNull(posted())
    }

    @Test
    fun withNotificationsOffNothingPostsAndItIsNotCountedAsShown() {
        shadowOf(manager).setNotificationsEnabled(false)
        notifier().friendRequest(alert())
        assertTrue(manager.activeNotifications.isEmpty())
        shadowOf(manager).setNotificationsEnabled(true)
        notifier().friendRequest(alert())
        assertNotNull("allowed again: the next delivery shows", posted())
    }

    @Test
    fun aRefusedAnswerIsSaidOnTheNotification() {
        val notifier = notifier()
        notifier.friendRequest(alert())
        val accept = FriendAction(id(1), true, me)
        notifier.friendRequestFailed(accept, "Something went wrong")
        val shown = checkNotNull(posted())
        assertEquals("Something went wrong", shown.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertEquals(2, shown.actions.size)
        notifier.withdraw(alert().tag)
        notifier.friendRequestFailed(accept, "Something went wrong")
        assertNull("nothing to update, nothing posted", posted())
    }

    @Test
    fun aTapTakesTheButtonsSilentlyAndAFailureBringsThemBack() {
        val notifier = notifier()
        notifier.friendRequest(alert())
        notifier.friendRequestSending(FriendAction(id(1), true, me))
        val sending = checkNotNull(posted())
        assertTrue("no buttons while it is sent", sending.actions.isNullOrEmpty())
        assertEquals("Sent you a friend request", sending.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertEquals("silently", Notification.GROUP_ALERT_SUMMARY, sending.groupAlertBehavior)
        notifier.friendRequestFailed(FriendAction(id(1), true, me), "Something went wrong")
        val back = checkNotNull(posted()).actions
        assertEquals(listOf("Accept", "Decline"), back.map { it.title.toString() })
        val parsed = back.map { action ->
            val intent = shadowOf(action.actionIntent).savedIntent
            NotificationActions.parseFriend(intent.action, intent.extras)
        }
        assertEquals(listOf(FriendAction(id(1), true, me), FriendAction(id(1), false, me)), parsed)
    }

    @Test
    fun theRequestsOnScreenTakeEveryRequestsAlertAndNothingElse() {
        val notifier = notifier()
        notifier.friendRequest(alert(1))
        notifier.friendRequest(alert(2))
        TestNotification.post(app)
        notifier().friendRequestsSeen()
        assertNull(posted(1))
        assertNull(posted(2))
        assertEquals(listOf(TestNotification.TAG), manager.activeNotifications.map { it.tag })
        notifier.friendRequest(alert(1))
        assertNull("and a redelivery stays down", posted(1))
    }

    @Test
    fun theRedeliveredTapRestoresTheButtonsAndSendsNothing() {
        notifier().friendRequest(alert())
        notifier().friendRequestSending(FriendAction(id(1), true, me))
        val intent = NotificationActions.friendIntent(app, id(1), true, me)
        val service = Robolectric.buildService(NotificationActionService::class.java).create().get()
        service.onStartCommand(intent, Service.START_FLAG_REDELIVERY, 1)
        assertEquals(2, checkNotNull(posted()).actions?.size)
        assertEquals(SHARE_NOT_CONNECTED, checkNotNull(posted()).extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertTrue(shadowOf(service).isStoppedBySelf)
    }

    @Test
    fun onlyTheLatestRequestsAreRemembered() {
        repeat(FriendRequestLedger.KEPT + 5) { FriendRequestLedger.add(app, "friend-request:$it") }
        val kept = FriendRequestLedger.all(app)
        assertEquals(FriendRequestLedger.KEPT, kept.size)
        assertEquals("friend-request:5", kept.first())
        assertFalse("friend-request:4" in kept)
    }

    @Test
    fun anActionIntentWithoutASoundIdIsRefused() {
        val intent = NotificationActions.friendIntent(app, "not-an-id", true, me)
        assertNull(NotificationActions.parseFriend(intent.action, intent.extras))
        assertNull(NotificationActions.parseFriend("something.else", intent.extras))
        assertNull(NotificationActions.parseFriend(intent.action, null))
    }
}
