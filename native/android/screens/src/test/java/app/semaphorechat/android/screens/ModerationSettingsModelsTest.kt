// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.PillTone
import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Settings > Moderation's rules and wording, pinned to the desktop's `format_tests.rs` cases. */
class ModerationSettingsModelsTest {
    private val utc = ZoneOffset.UTC
    private val now = 1_780_000_000_000L
    private val ada = ModPerson("u-ada", "Ada")
    private val bo = ModPerson("u-bo", "Bo")

    @Test
    fun theSectionAndEachTabFollowTheirRights() {
        assertFalse(CommunitySection.Moderation in CommunityRights(moderate = true).sections())
        assertTrue(CommunitySection.Moderation in CommunityRights(viewBans = true).sections())
        assertTrue(CommunitySection.Moderation in CommunityRights(timeoutMembers = true).sections())
        assertTrue(CommunitySection.Moderation in CommunityRights(viewModerationLog = true).sections())
        assertEquals(listOf(ModerationTab.Bans, ModerationTab.Timeouts), CommunityRights(viewBans = true).moderationTabs())
        assertEquals(listOf(ModerationTab.Timeouts), CommunityRights(timeoutMembers = true).moderationTabs())
        assertEquals(listOf(ModerationTab.Timeouts, ModerationTab.Log), CommunityRights(timeoutMembers = true, viewModerationLog = true).moderationTabs())
        assertEquals(listOf(ModerationTab.Log), CommunityRights(viewModerationLog = true).moderationTabs())
        assertEquals(ModerationTab.entries, CommunityRights(viewBans = true, timeoutMembers = true, viewModerationLog = true).moderationTabs())
        assertEquals(emptyList<ModerationTab>(), CommunityRights().moderationTabs())
    }

    @Test
    fun aBansChipSaysPermanentExpiredOrUntilWhen() {
        assertEquals("Permanent" to PillTone.Danger, banStatus(null, now, utc))
        assertEquals("Expired" to PillTone.Neutral, banStatus(now, now, utc))
        assertEquals("Until May 28, 2026 at 8:27 PM" to PillTone.Warning, banStatus(now + 60_000, now, utc))
        assertEquals("Expired" to PillTone.Neutral, timeoutStatus(now - 1, now, utc))
        assertEquals("Until May 28, 2026 at 8:27 PM" to PillTone.Warning, timeoutStatus(now + 60_000, now, utc))
    }

    @Test
    fun rowsSayWhoAndWhenAndAReasonOnlyWithOne() {
        val ban = BanItem(bo, ada, "  spam\n links  ", now, null, canLift = true)
        assertEquals("Banned May 28, 2026 at 8:26 PM by Ada", bannedLine(ban, utc))
        assertEquals("Reason: spam links", reasonLine(ban.reason))
        assertEquals(null, reasonLine("   "))
        assertEquals(null, reasonLine(null))
        val timeout = TimeoutItem(bo, ada, null, now, now + 1, canLift = false)
        assertTrue(timedOutLine(timeout, utc).startsWith("Timed out May 28, 2026 at "))
        assertEquals("by someone", moderationBy(null))
    }

    @Test
    fun aLongReasonIsCutWithAnEllipsis() {
        assertEquals("abc", reasonPreview("abc", 3))
        assertEquals("ab…", reasonPreview("abcd", 3))
        assertEquals("a b…", reasonPreview("a  b   cdef", 4))
        assertEquals("", reasonPreview("abcd", 0))
        // A grapheme is one character: an accented letter and an emoji.
        assertEquals("é😀", reasonPreview("é😀", 2))
    }

    @Test
    fun aLogEntrysDetailsAndTheCount() {
        val full = LogItem("1", LogKind.Timeout, ada, bo, "Cool off", now, durationSeconds = 600, targetMessageId = "  9f1c2d3e4b5a ")
        assertEquals("Target: Bo • Message: 9f1c2d3e… • For 10 minutes • Reason: Cool off", logDetail(full))
        assertEquals("No additional details", logDetail(LogItem("2", LogKind.Unknown, null, null, " ", now)))
        assertEquals("1 entry", logCount(1, 1))
        assertEquals("0 entries", logCount(0, 0))
        assertEquals("Showing 50 of 120", logCount(50, 120))
    }

    @Test
    fun loadMoreShowsOnlyWhileMoreMatch() {
        val rows = listOf(LogItem("1", LogKind.Ban, ada, bo, null, now))
        assertTrue(ModerationLogModel(Load.Ready(rows), total = 2).hasMore)
        assertFalse(ModerationLogModel(Load.Ready(rows), total = 1).hasMore)
        assertFalse(ModerationLogModel(Load.Loading, total = 2).hasMore)
        assertEquals(LogKind.entries.size - 1, LogKind.FILTERS.size)
        assertFalse(LogKind.Unknown in LogKind.FILTERS)
    }
}
