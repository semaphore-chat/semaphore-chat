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
import android.app.PendingIntent
import android.content.Intent
import android.os.Bundle
import android.service.notification.StatusBarNotification
import androidx.core.app.NotificationCompat
import androidx.core.app.RemoteInput
import androidx.core.content.pm.ShortcutManagerCompat
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import uniffi.semaphore.Conversation
import uniffi.semaphore.MessageLink
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.NotifySound
import uniffi.semaphore.OsNotification
import uniffi.semaphore.UserView

/**
 * Conversation notifications (#1179): MessagingStyle with the sender as a person, the
 * conversation's shortcut, the Reply and Mark as read actions and their intents, and what a reply
 * does to the notification afterwards.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class ConversationNotificationRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()
    private val manager = app.getSystemService(NotificationManager::class.java)

    private fun id(n: Int) = "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d%02d".format(n)

    private val me = PushOwner("https://chat.example", "0f6f0c1e-2f4a-4b31-9d6e-3c1a2b4c5d99")

    @Before
    fun notificationsOn() {
        shadowOf(manager).setNotificationsEnabled(true)
        PrefsNotificationOwner(app).owner = me
    }

    private val ada = UserView(id(50), "ada", "Ada L", null)

    private fun channelMessage(body: String, sender: UserView? = ada, message: Int = 60) = OsNotification(
        id = "n-$message",
        tag = "channel:${id(1)}",
        kind = NotificationKind.CHANNEL_MESSAGE,
        title = "Ada L in #general",
        body = body,
        link = MessageLink(id(90), Conversation.Channel(id(1)), id(message)),
        parentMessageId = null,
        sound = NotifySound.DEFAULT,
        sender = sender,
        conversationTitle = "#general",
        isGroup = true,
    )

    private fun dm(body: String) = OsNotification(
        id = "n-dm",
        tag = "dm:${id(2)}",
        kind = NotificationKind.DIRECT_MESSAGE,
        title = "Ada L",
        body = body,
        link = MessageLink(null, Conversation.DirectMessage(id(2)), id(61)),
        parentMessageId = null,
        sound = NotifySound.DM,
        sender = ada,
        conversationTitle = null,
        isGroup = false,
    )

    private fun threadReply() = OsNotification(
        id = "n-thread",
        tag = "channel:${id(1)}",
        kind = NotificationKind.THREAD_REPLY,
        title = "Ada L replied in a thread in #general",
        body = "+1",
        link = MessageLink(id(90), Conversation.Channel(id(1)), id(62)),
        parentMessageId = id(63),
        sound = NotifySound.MENTION,
        sender = ada,
        conversationTitle = "#general",
        isGroup = true,
    )

    private fun posted(tag: String): Notification =
        checkNotNull(manager.activeNotifications.firstOrNull { it.tag == tag && it.id == 0 }) { "not posted: $tag" }.notification

    private fun style(tag: String) = checkNotNull(NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(posted(tag)))

    private fun action(notification: Notification, label: String) =
        notification.actions?.firstOrNull { it.title.toString() == label }

    @Test
    fun aChannelMessageIsAGroupConversationWithTheSenderAsAPerson() {
        AndroidNotifier(app).show(channelMessage("Ada L: lunch at noon?"))
        val style = style("channel:${id(1)}")
        assertEquals("#general", style.conversationTitle)
        assertTrue(style.isGroupConversation)
        val message = style.messages.single()
        assertEquals("the push's \"Name: \" is the person's, not the text's", "lunch at noon?", message.text)
        assertEquals("Ada L", message.person?.name)
        assertEquals(id(50), message.person?.key)
        // The shortcut it names is there: a conversation notification.
        val notification = posted("channel:${id(1)}")
        assertEquals("channel:${id(1)}", notification.shortcutId)
        val shortcut = ShortcutManagerCompat.getDynamicShortcuts(app).single { it.id == "channel:${id(1)}" }
        assertEquals("#general", shortcut.shortLabel)
        assertTrue(shortcut.categories!!.contains(ConversationShortcuts.CONVERSATION_CATEGORY))
        // The lock screen still gets nothing of it.
        val public = notification.publicVersion!!
        assertEquals("Semaphore", public.extras.getString(Notification.EXTRA_TITLE))
        assertNull(NotificationCompat.MessagingStyle.extractMessagingStyleFromNotification(public))
    }

    @Test
    fun aDirectMessageIsThePersonAndItsShortcutCarriesThemAndTheTap() {
        AndroidNotifier(app).show(dm("hi"))
        val style = style("dm:${id(2)}")
        assertNull(style.conversationTitle)
        assertFalse(style.isGroupConversation)
        val shortcut = ShortcutManagerCompat.getDynamicShortcuts(app).single { it.id == "dm:${id(2)}" }
        assertEquals("Ada L", shortcut.shortLabel)
        val tap = TapExtras.tapOf(shortcut.intent.extras)!!
        assertEquals(Conversation.DirectMessage(id(2)), tap.link.conversation)
        assertEquals(MainActivity::class.java.name, shortcut.intent.component?.className)
        assertEquals(Intent.ACTION_VIEW, shortcut.intent.action)
    }

    @Test
    fun newMessagesJoinTheConversationsNotificationUpToItsHistory() {
        val notifier = AndroidNotifier(app)
        (1..AndroidNotifier.HISTORY + 2).forEach { notifier.show(channelMessage("Ada L: m$it", message = 60 + it)) }
        val texts = style("channel:${id(1)}").messages.map { it.text.toString() }
        assertEquals((3..AndroidNotifier.HISTORY + 2).map { "m$it" }, texts)
    }

    @Test
    fun anOlderServersPushStillShowsWithTheTitleAsThePerson() {
        AndroidNotifier(app).show(channelMessage("Ada L: hello", sender = null).copy(conversationTitle = null))
        val message = style("channel:${id(1)}").messages.single()
        assertEquals("nothing is stripped without a sender", "Ada L: hello", message.text)
        assertEquals("Ada L in #general", message.person?.name)
        assertNull(message.person?.key)
    }

    @Test
    fun replyAndMarkAsReadAreActionsOnTheirOwnIntents() {
        AndroidNotifier(app).show(channelMessage("Ada L: lunch?"))
        AndroidNotifier(app).show(dm("hi"))
        val channel = posted("channel:${id(1)}")
        val reply = checkNotNull(action(channel, "Reply"))
        val input = reply.remoteInputs.single()
        assertEquals(NotificationActions.KEY_REPLY, input.resultKey)
        assertFalse("no system-made replies", reply.allowGeneratedReplies)
        val replyIntent = shadowOf(reply.actionIntent)
        assertTrue(replyIntent.isForegroundService)
        assertTrue("a RemoteInput needs a mutable intent", replyIntent.flags and PendingIntent.FLAG_MUTABLE != 0)
        assertEquals(NotificationActionService::class.java.name, replyIntent.savedIntent.component?.className)

        val read = checkNotNull(action(channel, "Mark as read"))
        assertTrue(shadowOf(read.actionIntent).flags and PendingIntent.FLAG_IMMUTABLE != 0)
        assertTrue(shadowOf(read.actionIntent).isForegroundService)
        assertEquals(NotificationActions.ACTION_MARK_READ, shadowOf(read.actionIntent).savedIntent.action)

        // Each conversation's own intents: the DM's reply isn't the channel's.
        val dmReply = shadowOf(checkNotNull(action(posted("dm:${id(2)}"), "Reply")).actionIntent).savedIntent
        assertNotEquals(replyIntent.savedIntent.data, dmReply.data)
        assertEquals("dm:${id(2)}", dmReply.getStringExtra(NotificationActions.EXTRA_TAG))
    }

    @Test
    fun withNoKnownAccountANotificationHasNoActions() {
        PrefsNotificationOwner(app).owner = null
        AndroidNotifier(app).show(channelMessage("Ada L: lunch?"))
        assertNull(posted("channel:${id(1)}").actions)
    }

    @Test
    fun aSignInAsAnotherAccountClearsTheLastOnesNotificationsAndTheSameOneKeepsThem() {
        val store = PrefsNotificationOwner(app)
        val notifications = SessionNotifications(AndroidNotifier(app), store)
        val notifier = AndroidNotifier(app)
        notifier.show(dm("hi"))
        // The same account again (a restore): nothing goes.
        notifications.signedIn(me.server, me.userId)
        assertEquals(1, ShortcutManagerCompat.getDynamicShortcuts(app).size)
        assertTrue(manager.activeNotifications.any { it.tag == "dm:${id(2)}" })
        // Another user (after a restore that was unreachable, so nothing ended): all of it goes.
        notifications.signedIn(me.server, id(98))
        assertTrue(ShortcutManagerCompat.getDynamicShortcuts(app).isEmpty())
        assertTrue(manager.activeNotifications.isEmpty())
        assertEquals(PushOwner(me.server, id(98)), store.owner)
        // Another server, same id: also another account.
        notifier.show(dm("hi"))
        notifications.signedIn("https://other.example", id(98))
        assertTrue(manager.activeNotifications.isEmpty())
        // A session's end forgets the owner.
        notifications.sessionEnded()
        assertNull(store.owner)
    }

    @Test
    fun aThreadReplyCanBeAnsweredButHasNoReadMark() {
        AndroidNotifier(app).show(threadReply())
        val notification = posted("channel:${id(1)}")
        assertNotNull(action(notification, "Reply"))
        assertNull(action(notification, "Mark as read"))
    }

    @Test
    fun theReplyIntentReadsBackWithItsTextAndForgedOnesAreRefused() {
        AndroidNotifier(app).show(channelMessage("Ada L: lunch?"))
        val sent = Intent(shadowOf(action(posted("channel:${id(1)}"), "Reply")!!.actionIntent).savedIntent)
        RemoteInput.addResultsToIntent(
            arrayOf(RemoteInput.Builder(NotificationActions.KEY_REPLY).build()),
            sent,
            Bundle().apply { putCharSequence(NotificationActions.KEY_REPLY, "  yes please  ") },
        )
        val parsed = NotificationActions.parse(sent) as NotificationAction.Reply
        assertEquals("yes please", parsed.text)
        assertEquals("channel:${id(1)}", parsed.target.tag)
        assertEquals(Conversation.Channel(id(1)), parsed.target.replyTo)
        assertEquals(Conversation.Channel(id(1)) to id(60), parsed.target.readMark)
        assertEquals("whose notification it is rides in the intent", me, parsed.target.owner)

        // A blank reply is no reply.
        RemoteInput.addResultsToIntent(
            arrayOf(RemoteInput.Builder(NotificationActions.KEY_REPLY).build()),
            sent,
            Bundle().apply { putCharSequence(NotificationActions.KEY_REPLY, "   ") },
        )
        assertNull(NotificationActions.parse(sent))

        // A tag that isn't the conversation's, an id that isn't one, an unknown action: refused.
        val extras = TapExtras.of(MessageLink(null, Conversation.Channel(id(1)), id(60)), null)
        val forged = Bundle().apply {
            extras.forEach { (k, v) -> putString(k, v) }
            putString(NotificationActions.EXTRA_TAG, "dm:${id(2)}")
        }
        assertNull(NotificationActions.parse(NotificationActions.ACTION_MARK_READ, forged, null))
        forged.putString(NotificationActions.EXTRA_TAG, "channel:${id(1)}")
        assertNotNull(NotificationActions.parse(NotificationActions.ACTION_MARK_READ, forged, null))
        assertNull(NotificationActions.parse("something.else", forged, null))
        forged.putString(TapExtras.ID, "../../etc")
        assertNull(NotificationActions.parse(NotificationActions.ACTION_MARK_READ, forged, null))
    }

    @Test
    fun aSentReplyJoinsTheNotificationSilentlyAndAFailureKeepsTheText() {
        val notifier = AndroidNotifier(app)
        notifier.show(dm("lunch?"))
        val target = ActionTarget("dm:${id(2)}", NotificationTap(MessageLink(null, Conversation.DirectMessage(id(2)), id(61)), null))

        notifier.replied(target, "on my way")
        val after = style("dm:${id(2)}").messages
        assertEquals(listOf("lunch?", "on my way"), after.map { it.text.toString() })
        assertNull("my own reply has no sender person", after.last().person)
        val updated = posted("dm:${id(2)}")
        assertTrue("updated without alerting", updated.flags and Notification.FLAG_ONLY_ALERT_ONCE != 0)
        assertNotNull("the actions stay", action(updated, "Reply"))

        notifier.replyFailed(target, "see you", ReplyFailure.NOT_SENT)
        assertEquals("Not sent: see you", style("dm:${id(2)}").messages.last().text.toString())

        // The notification was dismissed meanwhile: the failure posts one of its own.
        manager.cancelAll()
        notifier.replyFailed(target, "later", ReplyFailure.NOT_SIGNED_IN)
        val alone = posted("dm:${id(2)}")
        assertEquals("Sign in to send: later", alone.extras.getCharSequence(Notification.EXTRA_TEXT).toString())
        assertEquals(Conversation.DirectMessage(id(2)), TapExtras.tapOf(shadowOf(alone.contentIntent).savedIntent.extras)!!.link.conversation)
    }

    @Test
    fun aColdStartsSignedOutReadKeepsEverythingAndOnlyARealSessionEndClears() {
        val notifications = SessionNotifications(AndroidNotifier(app), PrefsNotificationOwner(app))
        val notifier = AndroidNotifier(app)
        notifier.show(dm("hi"))
        notifier.show(channelMessage("Ada L: yo"))
        assertEquals(2, ShortcutManagerCompat.getDynamicShortcuts(app).size)

        // CoreStore's clear on the signed-out read every cold start makes before its restore.
        notifications.forStore.clearAll()
        assertEquals("shortcuts intact", 2, ShortcutManagerCompat.getDynamicShortcuts(app).size)
        assertTrue("notifications intact", manager.activeNotifications.any { it.tag == "dm:${id(2)}" })
        // Shows and withdraws still go through.
        notifications.forStore.withdraw("dm:${id(2)}")
        assertTrue(manager.activeNotifications.none { it.tag == "dm:${id(2)}" })

        // Signed out (or the restore came back signed out).
        notifications.sessionEnded()
        assertTrue(ShortcutManagerCompat.getDynamicShortcuts(app).isEmpty())
        assertTrue(manager.activeNotifications.isEmpty())
    }

    @Test
    fun repostsKeepEachMessagesIdAndSentTime() {
        val notifier = AndroidNotifier(app)
        val tag = "channel:${id(1)}"
        fun message(n: Int, at: Long?) = channelMessage("Ada L: m$n", message = 60 + n).copy(sentAtMs = at)
        fun fields() = style(tag).messages.map { it.extras.getString(TapExtras.MESSAGE) to it.extras.getLong(TapExtras.SENT_AT) }
        val target = ActionTarget(tag, NotificationTap(MessageLink(id(90), Conversation.Channel(id(1)), id(62)), null))

        notifier.show(message(1, 1_000L))
        notifier.show(message(2, 2_000L))
        assertEquals(listOf(id(61) to 1_000L, id(62) to 2_000L), fields())

        // A newer message joins them.
        notifier.show(message(3, 3_000L))
        assertEquals(listOf(id(61) to 1_000L, id(62) to 2_000L, id(63) to 3_000L), fields())

        // A reply and a failed reply each repost the conversation's notification.
        notifier.replied(target, "on my way")
        assertEquals(listOf(id(61) to 1_000L, id(62) to 2_000L, id(63) to 3_000L), fields().take(3))
        notifier.replyFailed(target, "see you", ReplyFailure.NOT_SENT)
        assertEquals(listOf(id(61) to 1_000L, id(62) to 2_000L, id(63) to 3_000L), fields().take(3))
    }

    /** A notifier whose list of showing notifications stays as [seen] was, as Android's does for a moment. */
    private fun lagging(seen: Array<StatusBarNotification>) =
        AndroidNotifier(app, owner = { null }, listed = { seen })

    @Test
    fun aReadRightAfterThePostTakesItDownBeforeAndroidListsIt() {
        val tag = "channel:${id(1)}"
        val read: List<(Notifier) -> Unit> = listOf(
            { it.withdraw(tag) },
            { it.withdrawRead(tag, 1_000L) },
            { it.withdrawRead(null, 1_000L) },
            { it.withdrawRead(null, null) },
            { it.withdrawReceipt(tag, id(61), 5_000L) },
            { it.clearAll() },
        )
        read.forEachIndexed { index, action ->
            val notifier = lagging(emptyArray())
            notifier.show(channelMessage("Ada L: m1", message = 61).copy(sentAtMs = 1_000L))
            action(notifier)
            assertTrue("read $index", manager.activeNotifications.none { it.tag == tag })
        }
    }

    @Test
    fun aReadLeavesANewerMessageThatAndroidDoesNotListYet() {
        val tag = "channel:${id(1)}"
        AndroidNotifier(app).show(channelMessage("Ada L: m1", message = 61).copy(sentAtMs = 1_000L))
        val notifier = lagging(manager.activeNotifications)
        notifier.show(channelMessage("Ada L: m2", message = 62).copy(sentAtMs = 2_000L))
        notifier.withdrawRead(tag, 1_000L)
        assertEquals("m2 is unread", id(62), style(tag).messages.last().extras.getString(TapExtras.MESSAGE))

        // And one not listed at all.
        lagging(emptyArray()).withdrawRead(null, 1_000L)
        assertTrue(manager.activeNotifications.any { it.tag == tag })
        lagging(emptyArray()).withdrawRead(null, 2_000L)
        assertTrue(manager.activeNotifications.none { it.tag == tag })
    }

    @Test
    fun readingEverythingTakesTheSummaryWhileAndroidStillListsTheRest() {
        val shown = AndroidNotifier(app)
        shown.show(channelMessage("Ada L: m1").copy(sentAtMs = 1_000L))
        shown.show(dm("hi").copy(sentAtMs = 1_000L))
        lagging(manager.activeNotifications).withdrawRead(null, 2_000L)
        assertTrue(manager.activeNotifications.isEmpty())

        // One by one too, as core withdraws them.
        shown.show(channelMessage("Ada L: m1").copy(sentAtMs = 1_000L))
        shown.show(dm("hi").copy(sentAtMs = 1_000L))
        val notifier = lagging(manager.activeNotifications)
        notifier.withdraw("channel:${id(1)}")
        assertTrue("a DM is left", manager.activeNotifications.any { it.tag == AndroidNotifier.SUMMARY_TAG })
        notifier.withdraw("dm:${id(2)}")
        assertTrue(manager.activeNotifications.isEmpty())
    }

    @Test
    fun aMessageAfterAReadDoesNotBringTheReadOnesBack() {
        val tag = "channel:${id(1)}"
        AndroidNotifier(app).show(channelMessage("Ada L: m1", message = 61).copy(sentAtMs = 1_000L))
        val notifier = lagging(manager.activeNotifications)
        notifier.withdraw(tag)
        notifier.show(channelMessage("Ada L: m2", message = 62).copy(sentAtMs = 2_000L))
        assertEquals(listOf(id(62)), style(tag).messages.map { it.extras.getString(TapExtras.MESSAGE) })
    }

    /** A receipt says when the channel was read, which is later than the message read was sent. */
    @Test
    fun aReceiptKeepsAMessageSentBeforeTheReadButAfterTheOneRead() {
        val notifier = AndroidNotifier(app)
        val tag = "channel:${id(1)}"
        notifier.show(channelMessage("Ada L: m1", message = 61).copy(sentAtMs = 1_000L))
        notifier.show(channelMessage("Ada L: m2", message = 62).copy(sentAtMs = 2_000L))
        notifier.withdrawReceipt(tag, id(61), readAtMs = 3_000L)
        assertEquals(listOf(id(62)), style(tag).messages.map { it.extras.getString(TapExtras.MESSAGE) })

        // The message read isn't in it: only those sent before the read go.
        notifier.withdrawReceipt(tag, id(99), readAtMs = 1_500L)
        assertEquals(listOf(id(62)), style(tag).messages.map { it.extras.getString(TapExtras.MESSAGE) })
        notifier.withdrawReceipt(tag, id(99), readAtMs = 3_000L)
        assertTrue(manager.activeNotifications.none { it.tag == tag })
    }

    @Test
    fun sentAfterKeepsOnlyKnownTimesLaterThanTheCutoff() {
        val message = { text: String, at: Long? ->
            NotificationCompat.MessagingStyle.Message(text, 1, androidx.core.app.Person.Builder().setName("Ada").build()).also {
                it.extras.putString(TapExtras.MESSAGE, text)
                if (at != null) it.extras.putLong(TapExtras.SENT_AT, at)
            }
        }
        val messages = listOf(message("old", 1_000L), message("equal", 2_000L), message("newer", 3_000L), message("unknown", null))
        assertEquals(listOf("newer"), AndroidNotifier.sentAfter(messages, 2_000L).map { it.text.toString() })
        assertTrue(AndroidNotifier.sentAfter(messages, null).isEmpty())
    }

    @Test
    fun markAsReadWithdrawsUpToTheMarkedMessageAndKeepsNewerOnes() {
        val notifier = AndroidNotifier(app)
        val tag = "channel:${id(1)}"
        notifier.show(channelMessage("Ada L: one", message = 61))
        notifier.show(channelMessage("Ada L: two", message = 62))
        notifier.replied(ActionTarget(tag, NotificationTap(MessageLink(id(90), Conversation.Channel(id(1)), id(62)), null)), "mine")
        // Marked as read at 62, but 63 came in while core reconnected.
        notifier.show(channelMessage("Ada L: three", message = 63))
        notifier.readUpTo(tag, id(62))
        val kept = style(tag).messages
        assertEquals(listOf("three"), kept.map { it.text.toString() })
        assertEquals(id(63), kept.single().extras.getString(TapExtras.MESSAGE))
        assertEquals("#general", style(tag).conversationTitle.toString())

        // Read up to the newest: it goes.
        notifier.readUpTo(tag, id(63))
        assertTrue(manager.activeNotifications.none { it.tag == tag })
    }

    @Test
    fun markAsReadOfAMessageTrimmedOffKeepsWhatIsLeftAndAnIdlessNotificationGoes() {
        val newer = listOf(
            NotificationCompat.MessagingStyle.Message("b", 2, androidx.core.app.Person.Builder().setName("Ada").setKey("u").build())
                .also { it.extras.putString(TapExtras.MESSAGE, id(71)) },
        )
        assertEquals("the read one is older than all left", newer, AndroidNotifier.newerThan(newer, id(70)))
        val idless = listOf(NotificationCompat.MessagingStyle.Message("a", 1, androidx.core.app.Person.Builder().setName("Ada").build()))
        assertTrue(AndroidNotifier.newerThan(idless, id(70)).isEmpty())
    }
}
