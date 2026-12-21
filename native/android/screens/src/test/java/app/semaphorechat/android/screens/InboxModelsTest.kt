// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The inbox's pure parts, against the web's `data/inbox.ts` and `inboxModel.ts`. */
class InboxModelsTest {
    private val ava = DmPerson("u-ava", "Ava")
    private val ben = DmPerson("u-ben", "Ben")

    private fun dm(id: String, at: Long?, unread: Int = 0) = DmItem(id, id, false, listOf(ava), if (at == null) null else "hi", at, unread)
    private fun mention(id: String, at: Long, read: Boolean = false) = MentionItem(id, "Ava in #general", "hi", ava, at, read, isMention = true)

    @Test
    fun namesAreTheGroupsOwnThenThePeopleCompacted() {
        assertEquals("Launch crew", dmName("Launch crew", true, listOf("A", "B")))
        assertEquals("Ava", dmName(null, false, listOf("Ava")))
        assertEquals("Ava, Ben", dmName(null, true, listOf("Ava", "Ben")))
        assertEquals("A, B, C", dmName(" ", true, listOf("A", "B", "C")))
        assertEquals("A, B + 3", dmName(null, true, listOf("A", "B", "C", "D", "E")))
        assertEquals("Group Chat", dmName(null, true, emptyList()))
        assertEquals("Conversation", dmName(null, false, emptyList()))
    }

    @Test
    fun aGroupsPreviewNamesItsAuthorAndA1to1sDoesNot() {
        val people = listOf(ava, ben)
        assertEquals("You: on my way", dmPreview("on my way", "me", "me", true, people))
        assertEquals("Ben: sure", dmPreview("sure", "u-ben", "me", true, people))
        assertEquals("sure", dmPreview("sure", "u-ava", "me", false, listOf(ava)))
        assertEquals("Message", dmPreview(" ", "u-ava", "me", false, listOf(ava)))
        // Someone who left: no name to give, just the words.
        assertEquals("hello", dmPreview("hello", "u-gone", "me", true, people))
    }

    @Test
    fun tabsListNewestFirstAndAllMergesBoth() {
        val dms = listOf(dm("a", 30), dm("b", null), dm("c", 10))
        val mentions = listOf(mention("m1", 20), mention("m2", 40))
        assertEquals(listOf("mention:m2", "dm:a", "mention:m1", "dm:c", "dm:b"), inboxRows(InboxTab.All, dms, mentions).map { it.key })
        assertEquals(listOf("dm:a", "dm:c", "dm:b"), inboxRows(InboxTab.Messages, dms, mentions).map { it.key })
        assertEquals(listOf("mention:m2", "mention:m1"), inboxRows(InboxTab.Mentions, dms, mentions).map { it.key })
    }

    @Test
    fun aTabsFaceIsAFailureThenLoadingThenItsRows() {
        val failed = Load.Failed("down")
        val model = InboxModel(dms = failed, mentions = Load.Loading)
        assertEquals(failed, inboxFace(model))
        assertEquals(Load.Loading, inboxFace(model.copy(tab = InboxTab.Mentions)))
        val ready = InboxModel(tab = InboxTab.Messages, dms = Load.Ready(listOf(dm("a", 1))), mentions = failed)
        // Messages does not show the mentions' failure.
        assertEquals(1, (inboxFace(ready) as Load.Ready).value.size)
        assertEquals(InboxText.MENTIONS_FAILED, inboxFailedTitle(InboxTab.Mentions))
        assertEquals(InboxText.DMS_FAILED, inboxFailedTitle(InboxTab.All))
    }

    @Test
    fun countsAddDmsAndMentionsOnceEach() {
        val counts = InboxCounts(directMessages = 6, mentions = 1)
        assertEquals(7, counts.total)
        assertEquals(7, counts.of(InboxTab.All))
        assertEquals(6, counts.of(InboxTab.Messages))
        assertEquals(1, counts.of(InboxTab.Mentions))
    }

    @Test
    fun rowWordsAreTheWebs() {
        assertEquals("aiko in #general", mentionTitle("aiko", "general", MentionKind.Mention))
        assertEquals("aiko replied in #general", mentionTitle("aiko", "general", MentionKind.ThreadReply))
        assertEquals("aiko mentioned you", mentionTitle("aiko", null, MentionKind.Mention))
        assertEquals("Mentioned everyone", mentionTypeLine(MentionKind.Everyone))
        assertEquals("aiko in #general", mentionTitle("aiko", "general", MentionKind.Everyone))
        assertEquals("aiko mentioned everyone", mentionTitle("aiko", null, MentionKind.Everyone))
        assertEquals("Mentioned everyone: lunch?", mentionPreview("lunch?", "general", MentionKind.Everyone))
        assertEquals("Mentioned everyone", mentionPreview(" ", "general", MentionKind.Everyone))
        assertEquals("the title already says it", "lunch?", mentionPreview("lunch?", null, MentionKind.Everyone))
        assertEquals("lunch?", mentionPreview("lunch?", "general", MentionKind.Mention))
        assertEquals("Someone new message", mentionTitle(null, "", MentionKind.ChannelMessage))
        assertEquals("2 new messages, online", dmTrailingLabel(dm("a", 1, unread = 2).copy(online = true)))
        assertEquals("2 new messages, idle", dmTrailingLabel(dm("a", 1, unread = 2).copy(online = true, idle = true)))
        assertEquals("1 new message", dmTrailingLabel(dm("a", 1, unread = 1)))
        assertNull(dmTrailingLabel(dm("a", 1)))
        assertEquals("offline", dmTrailingLabel(dm("a", 1).copy(online = false)))
        assertEquals("offline", dmTrailingLabel(dm("a", 1).copy(online = false, idle = true)))
    }

    @Test
    fun aConversationsHeaderAndStart() {
        assertEquals("Online", dmSubtitle(DmHeaderModel(false, listOf(ava), online = true)))
        assertEquals("Idle", dmSubtitle(DmHeaderModel(false, listOf(ava), online = true, idle = true)))
        assertEquals("Offline", dmSubtitle(DmHeaderModel(false, listOf(ava), online = false)))
        assertEquals("Offline", dmSubtitle(DmHeaderModel(false, listOf(ava), online = false, idle = true)))
        assertNull(dmSubtitle(DmHeaderModel(false, listOf(ava))))
        // The members core lists leave the reader out: two others make three.
        assertEquals("3 members", dmSubtitle(DmHeaderModel(true, listOf(ava, ben))))
        assertEquals("1 member", dmSubtitle(DmHeaderModel(true, emptyList())))
        assertTrue(dmStartLine("Ava", false).endsWith("direct message history with Ava."))
        assertEquals("Welcome to the beginning of the Crew group.", dmStartLine("Crew", true))
        assertEquals("This is the beginning of your direct message history.", dmStartLine("", false))
        val header = ChatHeaderModel("Ava", dm = DmHeaderModel(false, listOf(ava)))
        assertEquals(dmStartLine("Ava", false), chatStartLine(header))
        assertEquals("This is the start of #general.", chatStartLine(ChatHeaderModel("general")))
    }

    @Test
    fun listTimesAreTheClockTodayThenYesterdayThenTheDate() {
        // Friday 18 September 2026, 20:30 UTC.
        val now = 1_789_763_400_000L
        val format = ChatFormat.fixed(now)
        val hour = 3_600_000L
        assertEquals("7:30 PM", format.listTime(now - hour))
        assertEquals("Yesterday", format.listTime(now - 24 * hour))
        assertEquals("Sep 15", format.listTime(now - 3 * 24 * hour))
        assertEquals("Aug 14, 2025", format.listTime(now - 400 * 24 * hour))
    }
}
