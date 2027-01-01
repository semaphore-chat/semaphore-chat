// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import org.unifiedpush.android.connector.FailedReason
import kotlinx.coroutines.runBlocking
import android.app.Notification
import android.app.NotificationManager
import android.content.Context
import android.os.Bundle
import androidx.core.app.NotificationCompat
import androidx.core.content.pm.ShortcutManagerCompat
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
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
import org.unifiedpush.android.connector.INSTANCE_DEFAULT
import org.unifiedpush.android.connector.data.PushMessage
import uniffi.semaphore.CallCancelReason
import uniffi.semaphore.Conversation
import uniffi.semaphore.MessageLink
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.NotifySound
import uniffi.semaphore.OsNotification
import uniffi.semaphore.PushedCallCancel

/**
 * Two servers that hand out the same ids: neither's push, notification, ring or action replaces,
 * clears or answers the other's. And what 0.17.0 stored, or had posted, stays the first server's.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class TwoServersRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()
    private val manager = app.getSystemService(NotificationManager::class.java)
    private val dm = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d12"
    private val message = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d15"
    private val a = "000000000000000a"
    private val b = "000000000000000b"
    private val urlA = "https://a.example.test"
    private val urlB = "https://b.example.test"

    @Before
    fun freshState() {
        shadowOf(manager).setNotificationsEnabled(true)
        for (prefs in listOf(PrefsPushStore.PREFS, "notification-owner", "friend-request-alerts")) {
            app.getSharedPreferences(prefs, Context.MODE_PRIVATE).edit().clear().commit()
        }
        manager.cancelAll()
        ShortcutManagerCompat.removeAllDynamicShortcuts(app)
        AndroidNotifier.createChannels(app)
        RingTokens.clear()
        LastPushedRing.clear()
        CancelledRings.clear()
    }

    private fun twoServers() {
        Servers.dataDir(app).mkdirs()
        Servers.dataDir(app).resolve("servers.json").writeText(
            """{"version":1,"last":"$a","servers":[
               {"id":"$a","url":"$urlA","legacy":true},{"id":"$b","url":"$urlB","legacy":false}]}""",
        )
        PrefsPushStore(app).owner = PushOwner(urlA, "me")
        PrefsPushStore(app, b).owner = PushOwner(urlB, "me")
    }

    private fun notifier(server: String?) = AndroidNotifier(app, server = { server })

    private fun direct(body: String, id: String = message) = OsNotification(
        id = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d13",
        tag = "dm:$dm",
        kind = NotificationKind.DIRECT_MESSAGE,
        title = "Priya",
        body = body,
        link = MessageLink(null, Conversation.DirectMessage(dm), id),
        parentMessageId = null,
        sound = NotifySound.DM,
    )

    private fun tags() = manager.activeNotifications.mapNotNull { it.tag }.toSet()
    private fun posted(tag: String) = manager.activeNotifications.first { it.tag == tag }.notification
    private fun lines(tag: String) = checkNotNull(
        NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(posted(tag)),
    ).messages.map { it.text.toString() }

    private fun shortcuts() = ShortcutManagerCompat.getDynamicShortcuts(app).map { it.id }.toSet()

    @Test
    fun theSameDmOnTwoServersIsTwoNotificationsThatLeaveEachOtherAlone() {
        twoServers()
        notifier(a).show(direct("from a"))
        notifier(b).show(direct("from b"))
        val tagA = "$a/dm:$dm"
        val tagB = "$b/dm:$dm"
        assertEquals(setOf(tagA, "summary", tagB, "$b/summary"), tags())
        assertEquals(listOf("from a"), lines(tagA))
        assertEquals(listOf("from b"), lines(tagB))
        assertEquals("semaphore.messages", posted(tagA).group)
        assertEquals("$b/semaphore.messages", posted(tagB).group)
        assertNotEquals(posted(tagA).contentIntent, posted(tagB).contentIntent)
        // The first server's keeps the bare id an older build gave it.
        assertEquals(setOf("dm:$dm", tagB), shortcuts())

        notifier(b).withdraw("dm:$dm")
        assertEquals(setOf(tagA, "summary"), tags())
        notifier(b).show(direct("from b"))
        notifier(b).withdrawRead(null, null)
        assertEquals(setOf(tagA, "summary"), tags())
        notifier(b).show(direct("from b"))
        notifier(b).clearAll()
        assertEquals(setOf(tagA, "summary"), tags())
        assertEquals(setOf("dm:$dm"), shortcuts())
        notifier(b).show(direct("from b"))
        notifier(a).clearAll()
        assertEquals(setOf(tagB, "$b/summary"), tags())
    }

    @Test
    fun whatAnOlderBuildPostedIsTheFirstServers() {
        twoServers()
        // As 0.17.0 posted it: no server in the tag or the extras.
        notifier(null).show(direct("old"))
        assertEquals(setOf("dm:$dm", "summary"), tags())
        val extras = TapExtras.of(MessageLink(null, Conversation.DirectMessage(dm), message), null)
        val tap = checkNotNull(TapExtras.tapOf(extras::get))
        assertNull(tap.server)
        assertEquals(a, Servers.byId(app, tap.server)?.id)

        notifier(b).withdraw("dm:$dm")
        assertTrue("dm:$dm" in tags())
        // A new message joins it, under the server's tag.
        notifier(a).show(direct("new", "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d16"))
        assertEquals(setOf("$a/dm:$dm", "summary"), tags())
        assertEquals(listOf("old", "new"), lines("$a/dm:$dm"))

        notifier(null).show(direct("old"))
        notifier(a).withdraw("dm:$dm")
        assertEquals(emptySet<String>(), tags())
    }

    @Test
    fun aNotificationsActionNamesItsServerAndAnOlderOnesStillParses() {
        twoServers()
        val owner = PushOwner(urlB, "me")
        val link = MessageLink(null, Conversation.DirectMessage(dm), message)
        fun extras(tag: String, server: String?) = Bundle().apply {
            TapExtras.of(link, null, server).forEach { (k, v) -> putString(k, v) }
            putString(NotificationActions.EXTRA_TAG, tag)
            putString(NotificationActions.EXTRA_SERVER, owner.server)
            putString(NotificationActions.EXTRA_USER, owner.userId)
        }

        val fromB = NotificationActions.parse(NotificationActions.ACTION_REPLY, extras("$b/dm:$dm", b), "hi")
        assertEquals(b, fromB?.target?.tap?.server)
        assertEquals("$b/dm:$dm", fromB?.target?.tag)
        val old = NotificationActions.parse(NotificationActions.ACTION_REPLY, extras("dm:$dm", null), "hi")
        assertNull(old?.target?.tap?.server)
        assertNull(NotificationActions.parse(NotificationActions.ACTION_REPLY, extras("$b/dm:$dm", a), "hi"))
        assertNotEquals(
            NotificationActions.requestCode(NotificationActions.ACTION_REPLY, "$a/dm:$dm"),
            NotificationActions.requestCode(NotificationActions.ACTION_REPLY, "$b/dm:$dm"),
        )
        assertNotEquals(FriendAction(dm, true, owner, a).tag, FriendAction(dm, true, owner, b).tag)
        assertNull(TapExtras.tapOf(extras("dm:$dm", "nonsense")))
    }

    private fun service() = Robolectric.buildService(SemaphorePushService::class.java).create().get()
        .apply { appOnScreen = { false } }

    private fun messagePush() = PushMessage(
        """{"title":"Priya","body":"hello","tag":"x","data":{"notificationId":"0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d13",
           "channelId":null,"communityId":null,"directMessageGroupId":"$dm","type":"DIRECT_MESSAGE",
           "messageId":"$message"}}""".toByteArray(),
        true,
    )

    private fun ringPush(token: String): PushMessage {
        val now = System.currentTimeMillis()
        return PushMessage(
            """{"title":"Priya is calling","body":"Incoming voice call","tag":"dm-call:$dm",
               "data":{"type":"DM_CALL_RING","v":1,"directMessageGroupId":"$dm","callerId":"c","callerName":"Priya",
               "isGroup":false,"startedAt":$now,"expiresAt":${now + 25_000},"declineToken":"$token"}}""".toByteArray(),
            true,
        )
    }

    @Test
    fun aPushBelongsToTheServerOfItsRegistration() {
        twoServers()
        service().onMessage(messagePush(), b)
        assertEquals(setOf("$b/dm:$dm", "$b/summary"), tags())
        service().onMessage(messagePush(), INSTANCE_DEFAULT)
        assertTrue("$a/dm:$dm" in tags())
    }

    @Test
    fun aPushForAnUnknownOrSignedOutServerIsDropped() {
        twoServers()
        service().onMessage(messagePush(), "000000000000000c")
        PrefsPushStore(app, b).owner = null
        service().onMessage(messagePush(), b)
        assertEquals(emptySet<String>(), tags())
    }

    @Test
    fun theSameDmRingsForBothServersAndOnesCancelLeavesTheOther() {
        twoServers()
        service().onMessage(ringPush("token-a"), INSTANCE_DEFAULT)
        service().onMessage(ringPush("token-b"), b)
        val ringA = IncomingCallNotification.tag(dm, a)
        val ringB = IncomingCallNotification.tag(dm, b)
        assertEquals(setOf(ringA, ringB), tags())
        assertEquals("token-a", RingTokens.get(dm, a))
        assertEquals("token-b", RingTokens.get(dm, b))
        assertEquals(urlA, RingDecline.declineAddress(app, a))
        assertEquals(urlB, RingDecline.declineAddress(app, b))
        assertEquals("an older build's ring", urlA, RingDecline.declineAddress(app, null))
        assertNull(RingDecline.declineAddress(app, "000000000000000c"))
        assertNotEquals(posted(ringA).contentIntent, posted(ringB).contentIntent)
        assertNotEquals(posted(ringA).actions?.map { it.actionIntent }, posted(ringB).actions?.map { it.actionIntent })

        service().cancel(PushedCallCancel(dm, CallCancelReason.ANSWERED, "Priya", null), server = b)
        assertEquals(setOf(ringA), tags())
        assertEquals("token-a", RingTokens.get(dm, a))
        assertNull(RingTokens.get(dm, b))
        assertNotNull(LastPushedRing.held(dm, a))
        assertNull(LastPushedRing.held(dm, b))
        val now = System.currentTimeMillis()
        val rung = Ring(dm, "Priya", "c", "Priya", false, now - 1_000, now + 20_000, server = a)
        assertEquals(false, CancelledRings.cancelled(rung, null, now))
        assertEquals(true, CancelledRings.cancelled(rung.copy(server = b), null, now))
    }

    @Test
    fun aRingsExtrasKeepItsServerAndAnOlderBuildsAreTheFirstServers() {
        twoServers()
        val ring = Ring(dm, "Priya", "c", "Priya", false, 1, 2, server = b)
        val intent = IncomingCallNotification.answerIntent(app, ring)
        assertEquals(b, RingExtras.of(app, intent.extras)?.server)
        assertEquals(b, IncomingCallNotification.declineIntent(app, ring).getStringExtra(CallActionReceiver.EXTRA_SERVER))
        val old = IncomingCallNotification.answerIntent(app, ring.copy(server = null))
        assertEquals(a, RingExtras.of(app, old.extras)?.server)
    }

    @Test
    fun whatZeroSeventeenStoredIsTheFirstServersAndNothingRegistersAgain() {
        // 0.17.0: `last-server`, unprefixed push and owner preferences, no list.
        Servers.dataDir(app).mkdirs()
        Servers.dataDir(app).resolve("last-server").writeText("$urlA\n")
        app.getSharedPreferences(PrefsPushStore.PREFS, Context.MODE_PRIVATE).edit()
            .putString("endpoint", "https://ntfy.example/up").putString("endpoint_server", urlA)
            .putString("registered_for", urlA).putString("owner_server", urlA).putString("owner_user", "me")
            .putBoolean("play_sound", false).commit()
        app.getSharedPreferences("notification-owner", Context.MODE_PRIVATE).edit()
            .putString("server", urlA).putString("user", "me").commit()

        val server = checkNotNull(Servers.byInstance(app, INSTANCE_DEFAULT))
        assertEquals(urlA, server.url)
        assertEquals(INSTANCE_DEFAULT, server.instance)
        assertEquals("the id stays", server.id, Servers.byId(app, null)?.id)
        val store = PrefsPushStore(app, server.instance)
        assertTrue(store.acceptedFor(urlA))
        assertEquals(PushOwner(urlA, "me"), store.owner)
        assertEquals(false, store.playSound)
        assertEquals(PushOwner(urlA, "me"), PrefsNotificationOwner(app) { server.id }.owner)

        service().onMessage(messagePush(), INSTANCE_DEFAULT)
        val tag = "${server.id}/dm:$dm"
        assertEquals(setOf(tag, "summary"), tags())
        assertEquals("sound off is kept", Notification.GROUP_ALERT_SUMMARY, posted(tag).groupAlertBehavior)
    }

    @Test
    fun eachServerHasItsOwnPushRecord() {
        twoServers()
        PrefsPushStore(app).endpoint = "https://ntfy.example/a"
        PrefsPushStore(app, b).endpoint = "https://ntfy.example/b"
        assertEquals(false, PrefsPushStore(app, b).lastSignedIn)
        PrefsPushStore(app, b).clear()
        assertEquals("https://ntfy.example/a", PrefsPushStore(app).endpoint)
        assertNull(PrefsPushStore(app, b).endpoint)
        assertEquals(true, PrefsPushStore(app).lastSignedIn)
    }

    @Test
    fun oneServersTemporaryFailureLeavesThePushAppAndTheOthersRecord() {
        twoServers()
        PrefsPushStore(app).endpoint = "https://ntfy.example/a"
        PrefsPushStore(app, b).endpoint = "https://ntfy.example/b"
        val distributor = PushRegistrarJvmTest.FakeDistributor(listOf("org.example.a", "org.example.b"))
            .apply { saved = "org.example.b" }
        runBlocking {
            PushRegistrar(PrefsPushStore(app, b), distributor, "test").registrationFailed(FailedReason.NETWORK)
        }
        assertEquals("org.example.b", distributor.saved)
        assertNull(PrefsPushStore(app, b).endpoint)
        assertEquals("https://ntfy.example/a", PrefsPushStore(app).endpoint)
        assertEquals(PushOwner(urlA, "me"), PrefsPushStore(app).owner)
    }

    @Test
    fun theConnectionStaysWhileAnotherServerNeedsIt() {
        ConnectionDemand.resetForTest()
        ConnectionService.resetForTest()
        ConnectionDemand.need(app, INSTANCE_DEFAULT, urlA)
        ConnectionDemand.need(app, b, urlB)
        ConnectionDemand.release(app, b)
        assertTrue(ConnectionDemand.needed(INSTANCE_DEFAULT))
        assertEquals(false, ConnectionDemand.needed(b))
        val started = generateSequence { shadowOf(app).nextStartedService }.toList()
        assertTrue(started.none { it.action == ConnectionService.ACTION_STOP })
        assertEquals("Connected to 2 servers", ConnectionService.titleOf("a.example.test", 2))
        ConnectionDemand.release(app, INSTANCE_DEFAULT)
        val after = generateSequence { shadowOf(app).nextStartedService }.toList()
        assertEquals(listOf(ConnectionService.ACTION_STOP), after.map { it.action })
    }
}
