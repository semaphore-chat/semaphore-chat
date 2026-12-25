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
import android.content.ContextWrapper
import android.content.Intent
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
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
import uniffi.semaphore.CallCancelReason
import uniffi.semaphore.PushedCallCancel

/**
 * A DM call's pushes (#1001) in a process with no core, against Android's NotificationManager: the
 * ring is the call notification (call category, Answer and Decline, the full-screen ring, the
 * ringing channel, insistent, timing out at the ring's end), a cancel takes it down (and leaves
 * "Missed call" when the call ended), and a payload from a newer schema shows nothing.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class CallPushRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()
    private val manager = app.getSystemService(NotificationManager::class.java)
    private val dm = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d21"

    @Before
    fun freshState() {
        shadowOf(manager).setNotificationsEnabled(true)
        app.getSharedPreferences(PrefsPushStore.PREFS, Context.MODE_PRIVATE).edit().clear().commit()
        PrefsPushStore(app).owner = PushOwner("https://chat.example.test", "me")
        manager.cancelAll()
        RingTokens.clear()
        CancelledRings.clear()
    }

    /** Whether an Answer to [dm]'s call that started at [startedAt] joins nothing, with no core. */
    private fun cancelled(startedAt: Long) =
        CancelledRings.cancelled(Ring(dm, "Priya", "u-priya", "Priya", false, startedAt, startedAt + RING_MS, null), null, System.currentTimeMillis())

    private fun ring(v: Int = 1, startedAt: Long = System.currentTimeMillis(), group: Boolean = false) = """
        {"title":"Priya is calling","body":"Incoming voice call","tag":"dm-call:$dm",
         "data":{"type":"DM_CALL_RING","v":$v,"directMessageGroupId":"$dm",
                 "callerId":"u-priya","callerName":"Priya","isGroup":$group,
                 "startedAt":$startedAt,"expiresAt":${startedAt + RING_MS},"declineToken":"tok-1"}}
    """.trimIndent().toByteArray()

    private fun cancel(reason: String, startedAt: Long? = null) = """
        {"title":"Missed call from Priya","body":"Voice call","tag":"dm-call:$dm",
         "data":{"type":"DM_CALL_CANCEL","v":1,"directMessageGroupId":"$dm",
                 "reason":"$reason","callerName":"Priya"${startedAt?.let { ""","startedAt":$it""" }.orEmpty()}}}
    """.trimIndent().toByteArray()

    private fun service() = Robolectric.buildService(SemaphorePushService::class.java).create().get()

    private fun posted(tag: String) = manager.activeNotifications.firstOrNull { it.tag == tag }?.notification

    /** A decline's withdraw runs beside it, and may only get to it once the DM rings again. */
    @Test
    fun aLateWithdrawOfADeclineLeavesANewerRingOfTheDm() {
        val now = System.currentTimeMillis()
        val declined = Ring(dm, "Priya", "u-priya", "Priya", false, now, now + RING_MS, null)
        val newer = declined.copy(startedAtMs = now + 1)
        for (ringsAgain in listOf(false, true)) {
            IncomingCallNotification.show(app, declined, RING_MS, inCall = false)
            val asked = CountDownLatch(1)
            val release = CountDownLatch(1)
            val slow = object : ContextWrapper(app) {
                override fun getSystemService(name: String): Any? {
                    if (name == NOTIFICATION_SERVICE) {
                        asked.countDown()
                        release.await(10, TimeUnit.SECONDS)
                    }
                    return super.getSystemService(name)
                }
            }
            val decline = thread { runBlocking { RingDecline.decline(slow, dm, null) } }
            assertTrue(asked.await(10, TimeUnit.SECONDS))
            if (ringsAgain) IncomingCallNotification.show(app, newer, RING_MS, inCall = false)
            release.countDown()
            decline.join(10_000)
            assertEquals(ringsAgain, posted(IncomingCallNotification.tag(dm)) != null)
        }
    }

    @Test
    fun theSameRingIsNotPostedAgainSoItKeepsRinging() {
        service().onMessage(PushMessage(ring(), true), INSTANCE_DEFAULT)
        val first = checkNotNull(posted(IncomingCallNotification.tag(dm))) { "not posted" }
        val held = checkNotNull(LastPushedRing.held)
        // The session a notification action signed in hands the same ring to core, which shows it.
        IncomingCallNotification.show(app, held.copy(declineToken = null), RING_MS, inCall = false)
        assertSame(first, posted(IncomingCallNotification.tag(dm)))
        // Another channel, or another call of this DM, is posted.
        IncomingCallNotification.show(app, held, RING_MS, inCall = true)
        assertEquals(NotifyChannels.CALL_WAITING, posted(IncomingCallNotification.tag(dm))?.channelId)
        val waiting = posted(IncomingCallNotification.tag(dm))
        IncomingCallNotification.show(app, held.copy(startedAtMs = held.startedAtMs + 1), RING_MS, inCall = true)
        assertNotSame(waiting, posted(IncomingCallNotification.tag(dm)))
    }

    @Test
    fun aRestoreThatCameBackSignedOutStopsThePushedRing() {
        service().onMessage(PushMessage(ring(), true), INSTANCE_DEFAULT)
        assertNotNull(posted(IncomingCallNotification.tag(dm)))
        restoredSignedOut(
            endPush = {},
            withdrawRing = { IncomingCallNotification.withdraw(app, it) },
            SessionNotifications(AndroidNotifier(app), PrefsNotificationOwner(app)),
        )()
        assertNull(posted(IncomingCallNotification.tag(dm)))
        assertNull("no later account is handed it", LastPushedRing.held)
        assertNull(RingTokens.get(dm))
    }

    @Test
    fun switchedOffAndOffScreenNeitherARingNorAMissedCallShows() {
        PrefsPushStore(app).phoneOff = true
        val away = service().apply { appOnScreen = { false } }
        away.onMessage(PushMessage(ring(), true), INSTANCE_DEFAULT)
        assertTrue("no ring", manager.activeNotifications.isEmpty())
        away.onMessage(PushMessage(cancel("ended"), true), INSTANCE_DEFAULT)
        assertTrue("no missed call", manager.activeNotifications.isEmpty())
        // With the app on screen it rings as ever.
        val open = service().apply { appOnScreen = { true } }
        open.onMessage(PushMessage(ring(startedAt = System.currentTimeMillis() + 1), true), INSTANCE_DEFAULT)
        assertNotNull(posted(IncomingCallNotification.tag(dm)))
    }

    @Test
    fun aRingPushIsTheCallNotificationWithAnswerDeclineAndTheFullScreenRing() {
        service().onMessage(PushMessage(ring(), true), INSTANCE_DEFAULT)
        val shown = checkNotNull(posted(IncomingCallNotification.tag(dm))) { "not posted" }
        assertEquals(NotifyChannels.INCOMING_CALLS, shown.channelId)
        assertEquals(Notification.CATEGORY_CALL, shown.category)
        assertTrue("call style", IncomingCallNotification.isCallStyle(shown))
        assertNotNull("the full-screen ring", shown.fullScreenIntent)
        assertTrue("rings until it goes", shown.flags and Notification.FLAG_INSISTENT != 0)
        assertTrue("Decline is the way to dismiss it", shown.flags and Notification.FLAG_ONGOING_EVENT != 0)
        assertEquals(Notification.VISIBILITY_PUBLIC, shown.visibility)
        assertTrue("times out at the ring's end", shown.timeoutAfter in 1..RING_MS)
        // The call style titles it with the caller (bidi-isolated, so a right-to-left name can't
        // reorder the line); the text says what kind of call.
        val title = shown.extras.getCharSequence(Notification.EXTRA_TITLE).toString()
        assertEquals("Priya", title.filter { it.code !in 0x200E..0x200F && it.code !in 0x2066..0x2069 && it.code !in 0x202A..0x202E })
        assertEquals("Incoming voice call", shown.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertEquals("tok-1", RingTokens.get(dm))
        assertTrue(dm in ActiveRings.shown.value)
    }

    @Test
    fun theRingingChannelUsesTheRingtoneAndTheQuietOneDoesNot() {
        AndroidNotifier.createChannels(app)
        val ringing = manager.getNotificationChannel(NotifyChannels.INCOMING_CALLS)
        assertEquals(NotificationManager.IMPORTANCE_HIGH, ringing.importance)
        assertNotNull(ringing.sound)
        assertEquals(android.media.AudioAttributes.USAGE_NOTIFICATION_RINGTONE, ringing.audioAttributes.usage)
        val quiet = manager.getNotificationChannel(NotifyChannels.CALL_WAITING)
        assertNull("no ringtone into another call", quiet.sound)
        assertTrue(quiet.shouldVibrate())
    }

    @Test
    fun aRingThatIsOverOrFromANewerSchemaShowsNothing() {
        service().onMessage(PushMessage(ring(startedAt = System.currentTimeMillis() - 2 * RING_MS), true), INSTANCE_DEFAULT)
        service().onMessage(PushMessage(ring(v = 2), true), INSTANCE_DEFAULT)
        assertTrue(manager.activeNotifications.isEmpty())
    }

    @Test
    fun aCallEndedCancelReplacesTheRingWithAMissedCall() {
        service().onMessage(PushMessage(ring(), true), INSTANCE_DEFAULT)
        service().onMessage(PushMessage(cancel("ended"), true), INSTANCE_DEFAULT)
        assertNull("the ring stops", posted(IncomingCallNotification.tag(dm)))
        val missed = checkNotNull(posted(IncomingCallNotification.missedTag(dm))) { "no missed call" }
        assertEquals(NotifyChannels.DIRECT_MESSAGES, missed.channelId)
        assertTrue(missed.extras.getString(Notification.EXTRA_TITLE).orEmpty().contains("Missed call from"))
        assertNull("its token goes", RingTokens.get(dm))
        assertTrue(dm !in ActiveRings.shown.value)
    }

    @Test
    fun anAnsweredOrDeclinedCancelOnlyStopsTheRing() {
        for (reason in listOf("answered", "declined", "some-new-reason")) {
            service().onMessage(PushMessage(ring(), true), INSTANCE_DEFAULT)
            service().onMessage(PushMessage(cancel(reason), true), INSTANCE_DEFAULT)
            assertTrue(reason, manager.activeNotifications.isEmpty())
        }
    }

    @Test
    fun aLateCancelOfAnEarlierCallLeavesTheNewRing() {
        val start = System.currentTimeMillis()
        service().onMessage(PushMessage(ring(startedAt = start), true), INSTANCE_DEFAULT)
        service().onMessage(PushMessage(cancel("ended", start - 5_000), true), INSTANCE_DEFAULT)
        assertNotNull("still ringing", posted(IncomingCallNotification.tag(dm)))
        assertEquals("tok-1", RingTokens.get(dm))
        assertNotNull(LastPushedRing.held)
        assertNotNull("the earlier call was missed", posted(IncomingCallNotification.missedTag(dm)))
        assertFalse("the ringing call has not ended", cancelled(start))
        // The notification alone still knows its call once the held ring is taken.
        LastPushedRing.take()
        service().onMessage(PushMessage(cancel("answered", start - 5_000), true), INSTANCE_DEFAULT)
        assertNotNull(posted(IncomingCallNotification.tag(dm)))
        service().onMessage(PushMessage(cancel("answered", start), true), INSTANCE_DEFAULT)
        assertNull("its own cancel stops it", posted(IncomingCallNotification.tag(dm)))
        assertTrue("a late Answer joins nothing", cancelled(start))
    }

    @Test
    fun aLateCancelOfTheFirstCallAfterAnswerOnTheSecondLeavesThatAnswer() {
        val start = System.currentTimeMillis()
        service().onMessage(PushMessage(ring(startedAt = start), true), INSTANCE_DEFAULT)
        // What the tap on Answer does (CallIntentActivity): no ring shows any more.
        IncomingCallNotification.withdraw(app, dm)
        service().onMessage(PushMessage(cancel("ended", start - 5_000), true), INSTANCE_DEFAULT)
        assertFalse("the answered call was not cancelled", cancelled(start))
        assertTrue("the one before it was", cancelled(start - 5_000))
        service().onMessage(PushMessage(cancel("ended", start), true), INSTANCE_DEFAULT)
        service().onMessage(PushMessage(cancel("ended", start - 5_000), true), INSTANCE_DEFAULT)
        assertTrue("cancels out of order keep the later call", cancelled(start))
        service().onMessage(PushMessage(ring(startedAt = start - 5_000), true), INSTANCE_DEFAULT)
        assertTrue("and so does a late ring", cancelled(start))
    }

    @Test
    fun aCancelThatNamesNoCallIsAboutTheOneBeforeTheNextRing() {
        val start = System.currentTimeMillis()
        service().onMessage(PushMessage(ring(startedAt = start), true), INSTANCE_DEFAULT)
        service().onMessage(PushMessage(cancel("ended"), true), INSTANCE_DEFAULT)
        assertTrue(cancelled(start))
        service().onMessage(PushMessage(ring(startedAt = start + 5_000), true), INSTANCE_DEFAULT)
        assertFalse(cancelled(start + 5_000))
    }

    @Test
    fun aCancelTheSessionsCoreRefusesLeavesTheRing() {
        val start = System.currentTimeMillis()
        service().onMessage(PushMessage(ring(startedAt = start), true), INSTANCE_DEFAULT)
        // Core already rings a later call that isn't posted yet: the shown start alone would let
        // this cancel take the notification down.
        val core = object : CancelCore {
            var asked: ULong? = null

            override fun callCancelled(dmGroupId: String, startedAtMs: ULong?): Boolean {
                asked = startedAtMs
                return false
            }

            override fun inCall(dmGroupId: String) = false
        }
        service().cancel(PushedCallCancel(dm, CallCancelReason.ANSWERED, "Priya", start.toULong()), core)
        assertEquals(start.toULong(), core.asked)
        assertNotNull("still ringing", posted(IncomingCallNotification.tag(dm)))
        assertEquals("tok-1", RingTokens.get(dm))
    }

    @Test
    fun aRingWithNoSessionOwnerIsDropped() {
        PrefsPushStore(app).owner = null
        service().onMessage(PushMessage(ring(), true), INSTANCE_DEFAULT)
        assertTrue(manager.activeNotifications.isEmpty())
    }

    @Test
    fun declineTakesTheRingDownAtOnce() {
        service().onMessage(PushMessage(ring(), true), INSTANCE_DEFAULT)
        // No token: the token's request goes through uniffi.semaphore_mobile, whose bindings must
        // not load in Robolectric's sandbox (they would take over the native callbacks of the JVM
        // tests in the same JVM). The device test covers the token decline end to end.
        RingTokens.clear()
        val intent = Intent(app, CallActionReceiver::class.java)
            .setAction(CallActionReceiver.ACTION_DECLINE)
            .putExtra(CallActionReceiver.EXTRA_DM, dm)
        CallActionReceiver().onReceive(app, intent)
        assertNull(posted(IncomingCallNotification.tag(dm)))
    }

    @Test
    fun aRingSurvivesTheIntentsItsButtonsCarry() {
        val ring = Ring(dm, "Launch crew", "u-priya", "Priya", true, 1_000, 31_000, "tok")
        val intent = IncomingCallNotification.answerIntent(app, ring)
        assertEquals(IncomingCallNotification.ACTION_ANSWER, intent.action)
        assertEquals(ring, RingExtras.of(intent.extras))
        assertEquals(ring.copy(declineToken = null), RingExtras.of(RingExtras.put(Intent(), ring.copy(declineToken = null)).extras))
        // The full-screen ring draws the caller's picture from the intent.
        val pictured = ring.copy(isGroup = false, callerAvatarFileId = "f-priya")
        assertEquals(pictured, RingExtras.of(RingExtras.put(Intent(), pictured).extras))
    }
}
