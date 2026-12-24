// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.dmTrailingLabel
import app.semaphorechat.android.screens.InboxModel
import app.semaphorechat.android.screens.DmPerson
import app.semaphorechat.android.screens.Load
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.Conversation
import uniffi.semaphore.DmList
import uniffi.semaphore.DmPreview
import uniffi.semaphore.DmRow
import uniffi.semaphore.ErrorView
import uniffi.semaphore.LoadState
import uniffi.semaphore.MessageLink
import uniffi.semaphore.NotificationKind
import uniffi.semaphore.NotificationList
import uniffi.semaphore.NotificationRow
import uniffi.semaphore.UserView

/** Core's DM rows and notifications as the inbox's rows (no core needed: plain records). */
class InboxMappingTest {
    private val ava = UserView("u-ava", "ava", "Ava", null)
    private val ben = UserView("u-ben", "benny", null, null)

    private fun dm(id: String, group: Boolean, members: List<UserView>, last: DmPreview? = null, unread: UInt = 0u, online: Boolean = false, name: String? = null, idle: Boolean = false) =
        DmRow(id, name, group, members, last, unread, 0u, online, idle)

    private fun notification(id: String, kind: NotificationKind, conversation: Conversation, read: Boolean = false, channel: String? = "general", author: UserView = ava, preview: String = "hi") =
        NotificationRow(id, kind, author, MessageLink("c", conversation, "m"), null, channel, preview, 1_000L, read)

    @Test
    fun peoplesAvatarsComeWithTheirRows() {
        val pictured = ava.copy(avatarFileId = "f-ava")
        assertEquals(listOf(DmPerson("u-ava", "Ava", "f-ava")), dmItem(dm("a", false, listOf(pictured)), "me").people)
        assertEquals("f-ava", dmHeader(dm("a", false, listOf(pictured))).people.single().avatarFileId)
        assertNull(dmItem(dm("b", false, listOf(ben)), "me").people.single().avatarFileId)
        val channel = Conversation.Channel("ch")
        assertEquals("f-ava", mentionItem(notification("1", NotificationKind.MENTION, channel, author = pictured)).author?.avatarFileId)
    }

    @Test
    fun aDmRowIsItsInboxRow() {
        val oneToOne = dmItem(dm("a", false, listOf(ava), DmPreview("u-ava", "see you", 50L), unread = 2u, online = true, idle = true), "me")
        assertEquals("Ava", oneToOne.name)
        assertEquals("see you", oneToOne.preview)
        assertEquals(50L, oneToOne.atMs)
        assertEquals(2, oneToOne.unread)
        assertEquals(true, oneToOne.online)
        assertEquals(true, oneToOne.idle)

        val group = dmItem(dm("g", true, listOf(ava, ben), DmPreview("me", "on my way", 60L), online = true, idle = true), "me")
        assertEquals("Ava, benny", group.name)
        assertEquals("You: on my way", group.preview)
        assertNull("a group has no presence", group.online)
        assertFalse("a group has no idle state", group.idle)
        assertEquals(listOf(DmPerson("u-ava", "Ava"), DmPerson("u-ben", "benny")), group.people)

        val quiet = dmItem(dm("q", false, listOf(ben)), "me")
        assertNull(quiet.preview)
        assertNull(quiet.atMs)
        assertEquals("Crew", dmItem(dm("n", true, listOf(ava), name = "Crew"), "me").name)

        val header = dmHeader(dm("a", false, listOf(ava), online = true, idle = true))
        assertFalse(header.isGroup)
        assertEquals(true, header.online)
        assertTrue(header.idle)
    }

    @Test
    fun mentionsLeaveOutDirectMessagesAndCalls() {
        val channel = Conversation.Channel("ch")
        assertTrue(isMentionNotification(notification("1", NotificationKind.MENTION, channel)))
        assertTrue(isMentionNotification(notification("0", NotificationKind.MENTION_EVERYONE, channel)))
        assertTrue(isMentionNotification(notification("2", NotificationKind.THREAD_REPLY, channel)))
        assertTrue(isMentionNotification(notification("3", NotificationKind.CHANNEL_MESSAGE, channel)))
        assertFalse(isMentionNotification(notification("4", NotificationKind.DIRECT_MESSAGE, Conversation.DirectMessage("d"))))
        // A mention inside a DM is the Messages tab's too: one conversation, counted once.
        assertFalse(isMentionNotification(notification("5", NotificationKind.MENTION, Conversation.DirectMessage("d"))))
        assertFalse(isMentionNotification(notification("6", NotificationKind.INCOMING_CALL, Conversation.DirectMessage("d"))))

        val mention = mentionItem(notification("1", NotificationKind.MENTION, channel))
        assertEquals("Ava in #general", mention.title)
        assertTrue(mention.isMention)
        val everyone = mentionItem(notification("8", NotificationKind.MENTION_EVERYONE, channel, preview = ""))
        assertEquals("Ava in #general", everyone.title)
        assertEquals("Mentioned everyone", everyone.preview)
        assertTrue(everyone.isMention)
        assertEquals(
            "Mentioned everyone: release at five",
            mentionItem(notification("8", NotificationKind.MENTION_EVERYONE, channel, preview = "release at five")).preview,
        )
        assertEquals("Ava mentioned everyone", mentionItem(notification("9", NotificationKind.MENTION_EVERYONE, channel, channel = null)).title)
        val reply = mentionItem(notification("2", NotificationKind.THREAD_REPLY, channel, read = true, preview = ""))
        assertEquals("Ava replied in #general", reply.title)
        assertEquals("Replied in a thread", reply.preview)
        assertFalse(reply.isMention)
        val nobody = mentionItem(notification("7", NotificationKind.MENTION, channel, channel = null, author = UserView("", "", null, null)))
        assertEquals("Someone mentioned you", nobody.title)
        assertNull(nobody.author)

        val list = NotificationList(
            LoadState.Ready,
            listOf(notification("1", NotificationKind.MENTION, channel), notification("4", NotificationKind.DIRECT_MESSAGE, Conversation.DirectMessage("d"))),
            2u,
            false,
        )
        assertEquals(listOf("1"), (inboxMentions(list) as Load.Ready).value.map { it.id })
    }

    @Test
    fun rowsWinOverAFailureOrAReload() {
        val error = ErrorView("CLIENT_UNREACHABLE", "down", true, null)
        val row = dm("a", false, listOf(ava))
        assertTrue(inboxDms(DmList(LoadState.Failed(error), emptyList()), "me") is Load.Failed)
        assertTrue(inboxDms(DmList(LoadState.Failed(error), listOf(row)), "me") is Load.Ready)
        assertEquals(Load.Loading, inboxDms(DmList(LoadState.Loading, emptyList()), "me"))
        assertTrue(inboxDms(DmList(LoadState.Loading, listOf(row)), "me") is Load.Ready)
        assertEquals(Load.Ready(emptyList<Any>()), inboxDms(DmList(LoadState.Ready, emptyList()), "me"))
    }

    @Test
    fun theConversationWhoseCallYouAreInIsMarked() {
        val items = listOf(dmItem(dm("dm-a", false, listOf(ava)), "u-me"), dmItem(dm("dm-b", false, listOf(ava)), "u-me"))
        val inbox = InboxModel(dms = Load.Ready(items))
        val marked = (markingCall(inbox, "dm-b").dms as Load.Ready).value
        assertEquals(listOf(false, true), marked.map { it.inCall })
        assertTrue(dmTrailingLabel(marked[1])!!.startsWith("in call"))
        assertEquals(inbox, markingCall(inbox, null))
    }
}
