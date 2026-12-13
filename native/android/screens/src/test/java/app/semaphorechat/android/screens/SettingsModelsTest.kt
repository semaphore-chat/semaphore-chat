// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsModelsTest {
    @Test
    fun sectionsFollowTheWebsOrder() {
        assertEquals(listOf("Profile", "Notifications", "Voice & video", "Appearance", "Privacy", "Sessions", "Updates", "About"), SettingsSection.entries.map { it.title })
    }

    @Test
    fun theWebsWordsForUnsavedChanges() {
        assertEquals("1 unsaved change", SettingsText.unsaved(1))
        assertEquals("3 unsaved changes", SettingsText.unsaved(3))
        assertEquals("This signs you out of 1 other device. You stay signed in here.", SettingsText.othersBody(1))
        assertEquals("This signs you out of 2 other devices. You stay signed in here.", SettingsText.othersBody(2))
    }

    @Test
    fun timesAreTwentyFourHourOnly() {
        listOf("00:00", "08:05", "22:00", "23:59").forEach { assertTrue(it, validTime(it)) }
        listOf("", "8:00", "24:00", "12:60", "8am", "22-00", "22:0", "22:000").forEach { assertFalse(it, validTime(it)) }
    }

    @Test
    fun timeErrorsOnlyCountWhileDoNotDisturbIsOn() {
        val off = NotificationValues(dndStart = "x", dndEnd = "y")
        assertNull(off.startError)
        assertTrue(off.valid)
        val on = off.copy(doNotDisturb = true)
        assertEquals(SettingsText.TIME_ERROR, on.startError)
        assertEquals(SettingsText.TIME_ERROR, on.endError)
        assertFalse(on.valid)
        assertTrue(on.copy(dndStart = "22:00", dndEnd = "07:30").valid)
    }

    @Test
    fun changesCountEachDifferingField() {
        val saved = NotificationValues()
        assertEquals(0, saved.changesFrom(saved))
        val edited = saved.copy(enabled = false, channelLevel = ChannelLevel.All, dndEnd = "09:00")
        assertEquals(3, edited.changesFrom(saved))
        assertEquals(8, NotificationValues(false, false, ChannelLevel.Nothing, false, SoundChoice.DirectMessage, true, "01:00", "02:00").changesFrom(saved))
    }

    @Test
    fun profileValidationIsTheWebs() {
        assertTrue(validateProfile(ProfileDraft("Alex", "", "")).isEmpty())
        assertEquals("Enter a display name.", validateProfile(ProfileDraft("   ", "", ""))[ProfileField.DisplayName])
        assertEquals("Use 32 characters or fewer.", validateProfile(ProfileDraft("a".repeat(33), "", ""))[ProfileField.DisplayName])
        assertTrue("32 is allowed", validateProfile(ProfileDraft("a".repeat(32), "s".repeat(128), "b".repeat(500))).isEmpty())
        val tooLong = validateProfile(ProfileDraft("ok", "s".repeat(129), "b".repeat(501)))
        assertEquals("Use 128 characters or fewer.", tooLong[ProfileField.Status])
        assertEquals("Use 500 characters or fewer.", tooLong[ProfileField.Bio])
        assertEquals("a name padded by spaces still counts trimmed", true, validateProfile(ProfileDraft(" ".repeat(5) + "a".repeat(32), "", "")).isEmpty())
    }

    @Test
    fun picturesNeedAKnownTypeAndTenMegabytes() {
        assertNull(PictureRules.problem("image/png", 1000))
        assertNull(PictureRules.problem("image/webp", null))
        assertNull(PictureRules.problem("image/jpeg", PictureRules.MAX_BYTES))
        assertEquals("Pick an image of 10 MB or less.", PictureRules.problem("image/gif", PictureRules.MAX_BYTES + 1))
        assertEquals("Pick a JPEG, PNG, GIF or WebP image.", PictureRules.problem("image/heic", 10))
        assertEquals("Pick a JPEG, PNG, GIF or WebP image.", PictureRules.problem("application/pdf", 10))
    }

    @Test
    fun aPictureOffersRemoveOnlyWhenOneShows() {
        assertFalse(PictureState().shown)
        assertTrue(PictureState(saved = true).shown)
        assertFalse(PictureState(PictureKind.Remove, saved = true).shown)
        assertTrue(PictureState(PictureKind.Replace, saved = false, fileName = "a.png").shown)
    }

    @Test
    fun coloursAreSixDigitHex() {
        assertTrue(validColour("#8e75ff"))
        assertTrue(validColour(" #AABBCC "))
        assertFalse(validColour("8e75ff"))
        assertFalse(validColour("#fff"))
        assertFalse(validColour("#8e75fg"))
        assertEquals(12, ACCENT_SWATCHES.size)
        assertTrue(ACCENT_SWATCHES.all { validColour(it.hex) })
    }

    @Test
    fun agesReadAsDateFnsSaysThem() {
        val now = 10_000_000_000L
        fun ago(ms: Long) = distanceAgo(now, now - ms)
        val minute = 60_000L
        val hour = 60 * minute
        val day = 24 * hour
        assertEquals("less than a minute ago", ago(10_000))
        assertEquals("1 minute ago", ago(40_000))
        assertEquals("5 minutes ago", ago(5 * minute))
        assertEquals("about 1 hour ago", ago(60 * minute))
        assertEquals("about 3 hours ago", ago(3 * hour))
        assertEquals("1 day ago", ago(30 * hour))
        assertEquals("5 days ago", ago(5 * day))
        assertEquals("about 1 month ago", ago(35 * day))
        assertEquals("3 months ago", ago(90 * day))
        assertEquals("about 1 year ago", ago(365 * day))
        assertEquals("over 1 year ago", ago(500 * day))
        assertEquals("almost 2 years ago", ago(700 * day))
        assertEquals("a clock behind the server never reads negative", "less than a minute ago", distanceAgo(now, now + 5 * minute))
    }

    @Test
    fun aSessionsDetailAddsTheAddressWhenThereIsOne() {
        val now = 10_000_000_000L
        assertEquals("Active 5 minutes ago · 203.0.113.7", sessionDetail(now, now - 300_000, "203.0.113.7"))
        assertEquals("Active 5 minutes ago", sessionDetail(now, now - 300_000, null))
        assertEquals("Active 5 minutes ago", sessionDetail(now, now - 300_000, "  "))
    }

    @Test
    fun theOthersAreTheSessionsThatAreNotThisDevice() {
        val model = SessionsModel(Load.Ready(listOf(SessionItem("a", "A", "", current = true), SessionItem("b", "B", ""))))
        assertEquals(listOf("b"), model.others.map { it.id })
        assertTrue(SessionsModel().others.isEmpty())
    }

    @Test
    fun signOutDialogIsOpenInEveryPhaseButIdle() {
        assertFalse(SignOutPhase.Idle.open)
        assertTrue(SignOutPhase.Confirming.open)
        assertTrue(SignOutPhase.Working.open)
        assertTrue(SignOutPhase.Failed("x").open)
    }
}
