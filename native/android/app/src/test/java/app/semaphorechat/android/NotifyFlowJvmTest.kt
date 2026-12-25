// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.CommunityChannels
import java.net.HttpURLConnection
import java.net.URI
import java.nio.ByteBuffer
import java.security.MessageDigest
import java.util.UUID
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.LoadState
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.NotificationSettingsPatch
import uniffi.semaphore.NotifyLevel
import uniffi.semaphore.FriendRequestAlert
import uniffi.semaphore.OsNotification
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * Core's notifications through CoreStore to a [Notifier], against semaphore-fake-server: another
 * member's mention raises one (with core's own kind), nothing is raised while that channel is on
 * screen, a read on another device withdraws it, and a muted channel raises nothing.
 */
class NotifyFlowJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")
    private val channelId: String? = System.getProperty("semaphore.channelId")
    private val authorId: String? = System.getProperty("semaphore.authorId")

    private class MemorySecrets : SecretStore {
        val values = ConcurrentHashMap<String, String>()
        override fun load(key: String): String? = values[key]
        override fun save(key: String, value: String) {
            values[key] = value
        }
        override fun delete(key: String) {
            values.remove(key)
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    /** What CoreStore handed on, in order. */
    private class FakeNotifier : Notifier {
        val shown = CopyOnWriteArrayList<OsNotification>()
        val withdrawn = CopyOnWriteArrayList<String>()
        val requests = CopyOnWriteArrayList<FriendRequestAlert>()
        @Volatile var cleared = 0

        override fun show(notification: OsNotification) {
            shown += notification
        }
        override fun friendRequest(alert: FriendRequestAlert) {
            requests += alert
        }
        override fun withdraw(tag: String) {
            withdrawn += tag
        }
        override fun withdrawRead(tag: String?, readUpToMs: Long?) = Unit
        override fun withdrawAll() = Unit
        override fun clearAll() {
            cleared++
        }
    }

    private fun until(what: String, timeoutMs: Long = 15_000, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    private fun control(name: String, body: String) {
        val connection = URI("$server/__control/$name").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        connection.outputStream.use { it.write(body.toByteArray()) }
        assertEquals("$name answered", 200, connection.responseCode)
        connection.disconnect()
    }

    /** Another member mentions [me] in [channel]. */
    private fun mention(channel: String, me: String, text: String) {
        control("advance_clock", """{"ms":1}""")
        control(
            "post_as",
            """{"channelId":"$channel","authorId":"$authorId","text":"$text","broadcast":true,"mentionUserId":"$me"}""",
        )
    }

    /** Another member posts in [channel], mentioning no one. */
    @Test
    fun aMentionNotifiesUnlessShownOrMutedAndAReadElsewhereWithdrawsIt() {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null && authorId != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(
                    dataDir = Files.createTempDirectory("semaphore-notify").toFile().path,
                    userAgent = "Semaphore-Android/0.0.0 (JVM test)",
                    deviceName = "JVM notify test",
                    appVersion = "0.0.0",
                ),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val notifier = FakeNotifier()
        try {
            val core = host.core()
            val store = CoreStore(core, scope, pipe.events, notifier = notifier)
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("sign-in and the socket") {
                core.session() is SessionState.SignedIn && core.connection() == ConnectionState.CONNECTED
            }
            val me = (core.session() as SessionState.SignedIn).me.id
            until("the channels listed") { core.communities().any { c -> core.channels(c.id).any { it.id == channelId } } }
            val community = core.communities().first { c -> core.channels(c.id).any { it.id == channelId } }.id
            val memes = core.channels(community).first { it.name == "memes" }.id
            val general = channelId!!
            fun tags() = notifier.shown.map { it.tag }

            // On screen: #general's mention raises nothing. #memes's, after it, does: so the first
            // was decided (and refused) by then, the socket's events being in order.
            val chat = store.conversation(Conversation.Channel(general))
            chat.open()
            chat.setShown(true)
            mention(general, me, "seen as it lands")
            mention(memes, me, "the first marker")
            until("the marker's notification") { "channel:$memes" in tags() }
            assertEquals("nothing for the channel on screen", listOf("channel:$memes"), tags())

            // Left: the next mention there notifies, as a mention (core's kind, from its list).
            chat.leave()
            mention(general, me, "are you around")
            until("the mention's notification") { "channel:$general" in tags() }
            val raised = notifier.shown.last()
            assertEquals("channel:$general", raised.tag)
            assertEquals(NotificationKind.MENTION, raised.kind)
            assertEquals(Conversation.Channel(general), raised.link.conversation)
            assertEquals(community, raised.link.communityId)
            assertTrue(raised.title, raised.title.contains("mentioned you"))
            assertTrue(raised.body.startsWith("are you around"))
            assertEquals(NotifyChannels.MENTIONS, NotificationPlan.of(raised).channel)

            // Read on another device: the server says so, and core withdraws it.
            control(
                "emit",
                """{"event":"readReceiptUpdated","payload":{"channelId":"$general","lastReadMessageId":"read-elsewhere","lastReadAt":"2026-11-28T12:00:00Z"}}""",
            )
            until("the withdrawal") { "channel:$general" in notifier.withdrawn }

            // Muted: #memes raises nothing; #general's marker after it does.
            runBlocking { core.setChannelNotifyLevel(memes, NotifyLevel.MUTED) }
            until("#memes muted") { core.channelNotifyLevel(memes).effective == NotifyLevel.MUTED }
            // The channel list dims it, and it alone.
            val listed = store.watch(community)
            fun dimmed() = (listed.value as? Load.Ready<CommunityChannels>)?.value?.text?.filter { it.muted }?.map { it.id }
            until("#memes dimmed in the list") { dimmed() == listOf(memes) }
            val before = notifier.shown.size
            mention(memes, me, "muted here")
            mention(general, me, "the second marker")
            until("the second marker") { notifier.shown.size > before && tags().last() == "channel:$general" }
            assertEquals("nothing from the muted channel", listOf("channel:$general"), tags().drop(before))
            runBlocking { core.setChannelNotifyLevel(memes, null) }
            until("#memes undimmed") { dimmed() == emptyList<String>() }

            // Signing out clears what was shown (the cold start's own clear is the first, if any).
            val clearedBefore = notifier.cleared
            runBlocking { core.signOut() }
            until("the sign-out cleared them") { notifier.cleared > clearedBefore }
        } finally {
            scope.cancel()
            pipe.close()
            host.shutdown()
        }
    }

    /** The fake server's UUID for a scenario id (its `entity_uuid`, a version 5 UUID). */
    private fun entityUuid(readable: String): String {
        val namespace = UUID.fromString("5e3a9b0e-0000-4000-8000-656e74697479")
        val bytes = ByteBuffer.allocate(16).putLong(namespace.mostSignificantBits).putLong(namespace.leastSignificantBits)
        val hash = MessageDigest.getInstance("SHA-1").apply { update(bytes.array()) }.digest(readable.toByteArray())
        hash[6] = (hash[6].toInt() and 0x0f or 0x50).toByte()
        hash[8] = (hash[8].toInt() and 0x3f or 0x80).toByte()
        val out = ByteBuffer.wrap(hash)
        return UUID(out.long, out.long).toString()
    }

    @Test
    fun aFriendRequestNotifiesInTheBackgroundOnlyAndItsCancelWithdrawsIt() {
        assumeTrue("android.sh passes the fake server", server != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(
                    dataDir = Files.createTempDirectory("semaphore-friend-notify").toFile().path,
                    userAgent = "Semaphore-Android/0.0.0 (JVM test)",
                    deviceName = "JVM friend notify test",
                    appVersion = "0.0.0",
                ),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val notifier = FakeNotifier()
        val onScreen = AtomicReference(true)
        val sender = entityUuid("u-samira")
        fun send() = control("friend_request", """{"senderId":"$sender"}""")
        fun cancel() = control("friend_request", """{"senderId":"$sender","kind":"cancel"}""")
        var pending = false
        try {
            // As SemaphoreHost does at its start.
            val core = unfocusedCore(host)
            CoreStore(core, scope, pipe.events, notifier = notifier, inForeground = onScreen::get)
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("sign-in, the socket and the settings") {
                core.session() is SessionState.SignedIn && core.connection() == ConnectionState.CONNECTED &&
                    // Not loaded yet, core holds an alert and a cancel drops it before the screen gate.
                    core.notificationSettings().state == LoadState.Ready
            }

            // On screen: nothing. Its cancel's withdrawal shows it was handled.
            send()
            pending = true
            cancel()
            pending = false
            until("the first request's end") { notifier.withdrawn.any { it.startsWith("friend-request:") } }
            assertTrue("none on screen", notifier.requests.isEmpty())

            onScreen.set(false)
            send()
            pending = true
            until("the alert") { notifier.requests.isNotEmpty() }
            val alert = notifier.requests.single()
            assertEquals("friend-request:${alert.friendshipId}", alert.tag)
            assertEquals("Sent you a friend request", alert.body)
            cancel()
            pending = false
            until("its withdrawal") { alert.tag in notifier.withdrawn }
        } finally {
            if (pending) runCatching { cancel() }
            scope.cancel()
            pipe.close()
            host.shutdown()
        }
    }

    @Test
    fun thePhonesOwnSwitchDecidesInPlaceOfTheAccounts() {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null && authorId != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(
                    dataDir = Files.createTempDirectory("semaphore-phone-switch").toFile().path,
                    userAgent = "Semaphore-Android/0.0.0 (JVM test)",
                    deviceName = "JVM phone switch test",
                    appVersion = "0.0.0",
                ),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val notifier = FakeNotifier()
        val core = host.core()
        fun account(on: Boolean) = runBlocking {
            core.updateNotificationSettings(
                NotificationSettingsPatch(
                    desktopEnabled = on,
                    playSound = null,
                    sound = null,
                    dnd = null,
                    dndStart = null,
                    dndEnd = null,
                    dndTimezone = null,
                    defaultLevel = null,
                    dmNotifications = null,
                ),
            )
        }
        try {
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("sign-in, the socket and the settings") {
                core.session() is SessionState.SignedIn && core.connection() == ConnectionState.CONNECTED &&
                    core.notificationSettings().state == LoadState.Ready
            }
            val me = (core.session() as SessionState.SignedIn).me.id
            account(false)
            val phone = java.util.concurrent.atomic.AtomicBoolean(true)
            CoreStore(core, scope, pipe.events, notifier = notifier, phoneNotifications = phone::get).refresh()

            mention(channelId!!, me, "the phone is on, the account's desktop is off")
            until("the phone's notification") { notifier.shown.any { "desktop is off" in it.body } }

            account(true)
            phone.set(false)
            core.setDeviceNotifications(false)
            val unread = core.notifications().unreadCount
            mention(channelId, me, "the phone is off")
            // Core has heard of it, so its decision is made.
            until("the mention in core") { core.notifications().unreadCount > unread }
            phone.set(true)
            core.setDeviceNotifications(true)
            mention(channelId, me, "and on again")
            until("the one after") { notifier.shown.any { "on again" in it.body } }
            assertTrue("nothing while off", notifier.shown.none { "phone is off" in it.body })
        } finally {
            runCatching { account(true) }
            scope.cancel()
            pipe.close()
            host.shutdown()
        }
    }

    @Test
    fun thePushSoundCacheFollowsCoreSettings() {
        assumeTrue("android.sh passes the fake server", server != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(
                    dataDir = Files.createTempDirectory("semaphore-sound").toFile().path,
                    userAgent = "Semaphore-Android/0.0.0 (JVM test)",
                    deviceName = "JVM sound test",
                    appVersion = "0.0.0",
                ),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val core = host.core()
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("sign-in") { core.session() is SessionState.SignedIn }
            runBlocking {
                core.updateNotificationSettings(
                    NotificationSettingsPatch(
                        desktopEnabled = null,
                        playSound = false,
                        sound = null,
                        dnd = null,
                        dndStart = null,
                        dndEnd = null,
                        dndTimezone = null,
                        defaultLevel = null,
                        dmNotifications = null,
                    ),
                )
            }
            until("sound off on the server") { !core.notificationSettings().settings.playSound }

            // The push payload cannot carry settings, so CoreStore hands its read to the cache.
            val cached = AtomicReference<Boolean?>()
            val store = CoreStore(core, scope, pipe.events, onPlaySound = { cached.set(it) })
            store.refresh()
            until("the cached sound setting") { cached.get() == false }
        } finally {
            scope.cancel()
            pipe.close()
            host.shutdown()
        }
    }
}
