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
import uniffi.semaphore.inboxLines

/** Core's DM rows and notifications as the inbox's rows (no core needed: plain records). */
class InboxMappingTest {
    private val ava = UserView("u-ava", "ava", "Ava", null)
    private val ben = UserView("u-ben", "benny", null, null)

    private fun dm(id: String, group: Boolean, members: List<UserView>, last: DmPreview? = null, unread: UInt = 0u, online: Boolean = false, name: String? = null, idle: Boolean = false) =
        DmRow(id, name, group, members, last, unread, 0u, online, idle)

    private fun notification(id: String, kind: NotificationKind, conversation: Conversation, read: Boolean = false, channel: String? = "general", author: UserView = ava, preview: String = "hi") =
        NotificationRow(id, kind, author, MessageLink("c", conversation, "m"), null, channel, preview, 1_000L, read)

    private fun item(row: DmRow, meId: String?) = dmItem(row, inboxLines(listOf(row), emptyList(), meId).dms.single())

    private fun mentions(vararg rows: NotificationRow) = inboxLines(emptyList(), rows.toList(), "me").mentions.map(::mentionItem)

    @Test
    fun peoplesAvatarsComeWithTheirRows() {
        val pictured = ava.copy(avatarFileId = "f-ava")
        assertEquals(listOf(DmPerson("u-ava", "Ava", "f-ava")), item(dm("a", false, listOf(pictured)), "me").people)
        assertEquals("f-ava", dmHeader(dm("a", false, listOf(pictured))).people.single().avatarFileId)
        assertNull(item(dm("b", false, listOf(ben)), "me").people.single().avatarFileId)
        val channel = Conversation.Channel("ch")
        assertEquals("f-ava", mentions(notification("1", NotificationKind.MENTION, channel, author = pictured)).single().author?.avatarFileId)
    }

    @Test
    fun aDmRowIsItsInboxRow() {
        val oneToOne = item(dm("a", false, listOf(ava), DmPreview("u-ava", "see you", 50L), unread = 2u, online = true, idle = true), "me")
        assertEquals("Ava", oneToOne.name)
        assertEquals("see you", oneToOne.preview)
        assertEquals(50L, oneToOne.atMs)
        assertEquals(2, oneToOne.unread)
        assertEquals(true, oneToOne.online)
        assertEquals(true, oneToOne.idle)

        val group = item(dm("g", true, listOf(ava, ben), DmPreview("me", "on my way", 60L), online = true, idle = true), "me")
        assertEquals("Ava, benny", group.name)
        assertEquals("You: on my way", group.preview)
        assertNull("a group has no presence", group.online)
        assertFalse("a group has no idle state", group.idle)
        assertEquals(listOf(DmPerson("u-ava", "Ava"), DmPerson("u-ben", "benny")), group.people)

        val quiet = item(dm("q", false, listOf(ben)), "me")
        assertNull(quiet.preview)
        assertNull(quiet.atMs)
        assertEquals("Crew", item(dm("n", true, listOf(ava), name = "Crew"), "me").name)

        val header = dmHeader(dm("a", false, listOf(ava), online = true, idle = true))
        assertFalse(header.isGroup)
        assertEquals(true, header.online)
        assertTrue(header.idle)
    }

    @Test
    fun theRowsSayCoresWords() {
        val channel = Conversation.Channel("ch")
        val line = mentions(
            notification("1", NotificationKind.MENTION_EVERYONE, channel, preview = "release\nat five"),
            notification("2", NotificationKind.DIRECT_MESSAGE, Conversation.DirectMessage("d")),
        ).single()
        assertEquals("Ava in #general", line.title)
        assertEquals("Mentioned everyone: release at five", line.preview)
        assertTrue(line.isMention)
        assertEquals("Unknown User", item(dm("u", false, emptyList()), "me").name)
        assertEquals("a b", item(dm("p", false, listOf(ava), DmPreview("u-ava", "a\nb", 1L)), "me").preview)
    }

    private fun dmsOf(list: DmList, meId: String?) = inboxDms(list, inboxLines(list.rows, emptyList(), meId))

    @Test
    fun rowsWinOverAFailureOrAReload() {
        val error = ErrorView("CLIENT_UNREACHABLE", "down", true, null)
        val row = dm("a", false, listOf(ava))
        assertTrue(dmsOf(DmList(LoadState.Failed(error), emptyList()), "me") is Load.Failed)
        assertTrue(dmsOf(DmList(LoadState.Failed(error), listOf(row)), "me") is Load.Ready)
        assertEquals(Load.Loading, dmsOf(DmList(LoadState.Loading, emptyList()), "me"))
        assertTrue(dmsOf(DmList(LoadState.Loading, listOf(row)), "me") is Load.Ready)
        assertEquals(Load.Ready(emptyList<Any>()), dmsOf(DmList(LoadState.Ready, emptyList()), "me"))
    }

    @Test
    fun theConversationWhoseCallYouAreInIsMarked() {
        val items = listOf(item(dm("dm-a", false, listOf(ava)), "u-me"), item(dm("dm-b", false, listOf(ava)), "u-me"))
        val inbox = InboxModel(dms = Load.Ready(items))
        val marked = (markingCall(inbox, "dm-b").dms as Load.Ready).value
        assertEquals(listOf(false, true), marked.map { it.inCall })
        assertTrue(dmTrailingLabel(marked[1])!!.startsWith("in call"))
        assertEquals(inbox, markingCall(inbox, null))
    }
}
