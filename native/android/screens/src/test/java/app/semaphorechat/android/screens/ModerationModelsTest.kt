// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Moderation's pure rules: which rows show and why one is off, reasons, lengths and the dialog. */
class ModerationModelsTest {
    private val now = 1_800_000_000_000L
    private val all = ModerationTarget(canKick = true, canTimeout = true, canRemoveTimeout = true, canBan = true)

    @Test
    fun everyActionAllowedShowsKickTimeoutBanInOrder() {
        assertEquals(
            listOf(ModerationRow(ModAction.Kick), ModerationRow(ModAction.Timeout), ModerationRow(ModAction.Ban)),
            moderationRows(all),
        )
    }

    @Test
    fun aTimedOutMemberOffersRemoveTimeoutInstead() {
        val rows = moderationRows(all.copy(timedOutUntilMs = now + 60_000))
        assertEquals(listOf(ModAction.Kick, ModAction.RemoveTimeout, ModAction.Ban), rows.map { it.action })
        // Core says so only while the server does: even an end this device's clock has passed.
        val skewed = moderationRows(all.copy(timedOutUntilMs = now - 60_000))
        assertEquals(listOf(ModAction.Kick, ModAction.RemoveTimeout, ModAction.Ban), skewed.map { it.action })
    }

    @Test
    fun yourselfGetsNoGroup() {
        val me = ModerationTarget(notAllowed = Blocked.SelfTarget, kickNotAllowed = Blocked.SelfTarget, banNotAllowed = Blocked.SelfTarget)
        assertEquals(emptyList<ModerationRow>(), moderationRows(me))
        assertEquals(Blocked.SelfTarget, blocked(me.copy(canKick = true), ModAction.Kick))
    }

    @Test
    fun aMissingPermissionHidesTheRowAndRankDisablesIt() {
        // Ban and timeout but not kick: kick is hidden.
        val noKick = all.copy(canKick = false, kickNotAllowed = Blocked.Missing)
        assertEquals(listOf(ModAction.Timeout, ModAction.Ban), moderationRows(noKick).map { it.action })
        // They outrank: every action shows, off, with why.
        val higher = ModerationTarget(notAllowed = Blocked.Rank)
        assertEquals(
            listOf(ModerationRow(ModAction.Kick, Blocked.Rank), ModerationRow(ModAction.Timeout, Blocked.Rank), ModerationRow(ModAction.Ban, Blocked.Rank)),
            moderationRows(higher),
        )
        // Nothing at all: no group.
        assertEquals(emptyList<ModerationRow>(), moderationRows(ModerationTarget(notAllowed = Blocked.Missing)))
    }

    @Test
    fun anActionsOwnReasonWinsOverTheSharedOne() {
        val target = ModerationTarget(canKick = false, kickNotAllowed = Blocked.Missing, notAllowed = Blocked.Rank)
        assertEquals(Blocked.Missing, blocked(target, ModAction.Kick))
        assertEquals(Blocked.Rank, blocked(target, ModAction.Ban))
        // Core gave no reason at all: a missing permission.
        assertEquals(Blocked.Missing, blocked(ModerationTarget(), ModAction.Timeout))
    }

    @Test
    fun liftingATimeoutHasNoRankRule() {
        val target = ModerationTarget(notAllowed = Blocked.Rank, canRemoveTimeout = false, timedOutUntilMs = now + 1)
        assertEquals(Blocked.Missing, blocked(target, ModAction.RemoveTimeout))
        assertNull(blocked(target.copy(canRemoveTimeout = true), ModAction.RemoveTimeout))
        // A higher-ranked member who is timed out: Remove timeout works, kick and ban are off.
        val rows = moderationRows(target.copy(canRemoveTimeout = true))
        assertEquals(
            listOf(ModerationRow(ModAction.Kick, Blocked.Rank), ModerationRow(ModAction.RemoveTimeout), ModerationRow(ModAction.Ban, Blocked.Rank)),
            rows,
        )
    }

    @Test
    fun reasonsAreTrimmedCountedInCharactersAndCapped() {
        assertNull(reasonForSend("   "))
        assertEquals("spam", reasonForSend("  spam \n"))
        assertEquals(0, reasonLength("   "))
        // A letter with its combining accent is one character; an emoji outside the BMP is one too.
        assertEquals(2, reasonLength("e\u0301\uD83D\uDE00"))
        assertEquals("4/512", reasonCounter(" spam "))
        assertNull(reasonError("a".repeat(REASON_MAX)))
        assertEquals(ModerationText.REASON_TOO_LONG, reasonError("a".repeat(REASON_MAX + 1)))
        // Spaces around don't count against the cap.
        assertNull(reasonError("  " + "a".repeat(REASON_MAX) + "  "))
    }

    @Test
    fun durationsReadAsTheWebsPresets() {
        assertEquals("60 seconds", durationLabel(60))
        assertEquals("5 minutes", durationLabel(300))
        assertEquals("10 minutes", durationLabel(600))
        assertEquals("1 hour", durationLabel(3_600))
        assertEquals("1 day", durationLabel(86_400))
        assertEquals("1 week", durationLabel(604_800))
        assertEquals("1 month", durationLabel(2_592_000))
        assertEquals("90 seconds", durationLabel(90))
        assertEquals("1 second", durationLabel(1))
        assertEquals("2 days", durationLabel(172_800))
    }

    @Test
    fun presetsPickTheWantedThenTheDefaultThenTheFirst() {
        val presets = listOf(60, 300, 600)
        assertEquals(300, pickPreset(presets, 300, 600))
        assertEquals(600, pickPreset(presets, 42, 600))
        assertEquals(60, pickPreset(presets, null, 86_400))
        assertNull(pickPreset(emptyList(), null, 600))
    }

    @Test
    fun aDialogOpensAtTheWebsDefaultLength() {
        val timeout = ModerationDialogModel.open(ModerationDialogKind.Timeout, "Bo", listOf(60, 300, 600, 3_600))
        assertEquals(600, timeout.seconds)
        val ban = ModerationDialogModel.open(ModerationDialogKind.Ban, "Bo", listOf(3_600, 86_400))
        assertTrue(ban.permanent)
        assertEquals(86_400, ban.seconds)
    }

    @Test
    fun aDialogConfirmsOnlyWithAFittingReasonAndALength() {
        val kick = ModerationDialogModel(ModerationDialogKind.Kick, "Bo")
        assertTrue(kick.canConfirm)
        assertFalse(kick.copy(reason = "a".repeat(REASON_MAX + 1)).canConfirm)
        assertFalse(ModerationDialogModel(ModerationDialogKind.Timeout, "Bo", seconds = 0).canConfirm)
        assertTrue(ModerationDialogModel(ModerationDialogKind.Ban, "Bo", permanent = true, seconds = 0).canConfirm)
        assertFalse(ModerationDialogModel(ModerationDialogKind.Ban, "Bo", permanent = false, seconds = 0).canConfirm)
    }

    @Test
    fun theGroupWaitsForCoreAndSaysUntilWhenTheyAreTimedOut() {
        val format = ChatFormat.fixed(now)
        assertNull(memberModeration(Load.Loading, format).rows)
        assertNull(memberModeration(Load.Loading, format).failed)
        val failed = memberModeration(Load.Failed("Network down"), format)
        assertNull(failed.rows)
        assertEquals("Network down", failed.failed)
        assertNull(memberModeration(null, format).rows)
        val later = memberModeration(Load.Ready(all.copy(timedOutUntilMs = now + 60 * 60_000)), format)
        assertEquals(ModerationText.timedOut(format.time(now + 60 * 60_000)), later.timedOut)
        val nextWeek = memberModeration(Load.Ready(all.copy(timedOutUntilMs = now + 7 * 86_400_000L)), format)
        assertTrue(nextWeek.timedOut!!.contains(", "))
        assertNull(memberModeration(Load.Ready(all), format).timedOut)
    }

    @Test
    fun aRemovalIsSomeoneElsesMessageInAChannelWithTheRight() {
        val theirs = ChatMessage(1, "m1", "u-ann", "Ann", now, emptyList(), copyText = "x")
        assertTrue(messageActions(theirs, MessageRights(removeAny = true))!!.removal)
        assertFalse(messageActions(theirs.copy(mine = true), MessageRights(removeAny = true))!!.removal)
        assertFalse(messageActions(theirs, MessageRights(removeAny = true, inDm = true))?.removal ?: false)
    }
}
