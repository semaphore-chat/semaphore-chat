// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** Custom emoji's and Soundboard's rules: the server's, in its (and desktop's) words. */
class CommunityAssetsModelsTest {
    @Test
    fun anEmojiNameIsTwoToThirtyTwoLowercaseLettersDigitsOrUnderscoresWithALetter() {
        listOf("party_blob", "a1", "blob123", "x_y", "thumbsup2", ":wave:", " ok ").forEach {
            assertNull(it, EmojiRules.nameError(it))
        }
        listOf("12", "__", "1_2", "a", "a".repeat(33), "Blob", "blob!", "bl ob", "bl-ob", "", "::").forEach {
            assertEquals(it, EmojiRules.NAME_RULE, EmojiRules.nameError(it))
        }
        assertNull(EmojiRules.nameError("a".repeat(32)))
        assertEquals("wave", EmojiRules.shortcode(" :wave: "))
    }

    @Test
    fun anEmojiFileIsAPngGifOrWebpOfAtMost256KB() {
        assertNull(EmojiRules.fileProblem("image/png", 256L * 1024))
        assertNull(EmojiRules.fileProblem("image/gif", null))
        assertNull(EmojiRules.fileProblem("image/webp", 1))
        assertEquals(EmojiRules.FILE_PROBLEM, EmojiRules.fileProblem("image/png", 256L * 1024 + 1))
        assertEquals(EmojiRules.FILE_PROBLEM, EmojiRules.fileProblem("image/jpeg", 10))
        assertEquals(EmojiRules.FILE_PROBLEM, EmojiRules.fileProblem("image/heic", 10))
    }

    @Test
    fun anEmojiTypeFallsBackToTheExtensionOnlyWhenThePickerSaidNothingUseful() {
        assertEquals("image/png", EmojiRules.type("image/PNG", "x.gif"))
        assertEquals("image/gif", EmojiRules.type("application/octet-stream", "blob.GIF"))
        assertEquals("image/webp", EmojiRules.type("", "a.webp"))
        assertEquals("image/jpeg", EmojiRules.type("image/jpeg", "a.png"))
    }

    @Test
    fun aPickedImagesNameBecomesItsShortcodeAsDiscordDoes() {
        assertEquals("party_blob", EmojiRules.nameFromFile("Party Blob!.png"))
        assertEquals("cat_2", EmojiRules.nameFromFile("cat (2).gif"))
        assertEquals("a".repeat(32), EmojiRules.nameFromFile("a".repeat(40) + ".png"))
        assertEquals("ab", EmojiRules.nameFromFile("__ab__.png"))
        // No letter left, or too short: the field is left for the user.
        assertEquals("", EmojiRules.nameFromFile("1234.png"))
        assertEquals("", EmojiRules.nameFromFile("x.png"))
        assertEquals("", EmojiRules.nameFromFile("日本.png"))
        // Cut at 32 leaves no trailing underscore.
        assertEquals("a".repeat(31), EmojiRules.nameFromFile("a".repeat(31) + " b.png"))
    }

    @Test
    fun aSoundNameIsOneToFiftyLettersDigitsSpacesHyphensOrUnderscores() {
        assertNull(SoundRules.nameError("Air horn"))
        assertNull(SoundRules.nameError("rim_shot-2"))
        assertNull(SoundRules.nameError("x".repeat(50)))
        assertEquals(SoundRules.NAME_EMPTY, SoundRules.nameError("   "))
        assertEquals(SoundRules.NAME_LONG, SoundRules.nameError("x".repeat(51)))
        assertEquals(SoundRules.NAME_CHARS, SoundRules.nameError("Wow!"))
        assertEquals(SoundRules.NAME_CHARS, SoundRules.nameError("café"))
    }

    @Test
    fun aSoundsEmojiIsAtMostSixteenUtf16Units() {
        assertNull(SoundRules.emojiError(""))
        assertNull(SoundRules.emojiError("📯"))
        // Code points, as the server counts: 9 horns are 18 UTF-16 units but 9 characters.
        assertNull(SoundRules.emojiError("📯".repeat(9)))
        assertNull(SoundRules.emojiError("📯".repeat(16)))
        assertEquals(SoundRules.EMOJI_LONG, SoundRules.emojiError("📯".repeat(17)))
        assertEquals(SoundRules.EMOJI_LONG, SoundRules.emojiError("a".repeat(17)))
        // The field's cap counts the same way and never cuts a horn in half.
        assertEquals("📯".repeat(24), SoundRules.capEmoji("📯".repeat(30)))
        assertEquals("📯".repeat(17), SoundRules.capEmoji("📯".repeat(17)))
    }

    @Test
    fun aSoundFileIsCheckedForSizeThenType() {
        assertNull(SoundRules.fileProblem("audio/mpeg", 1024L * 1024))
        assertNull(SoundRules.fileProblem("audio/x-wav", null))
        assertEquals(SoundRules.TOO_LARGE, SoundRules.fileProblem("audio/flac", 1024L * 1024 + 1))
        assertEquals(SoundRules.WRONG_TYPE, SoundRules.fileProblem("audio/flac", 10))
        assertEquals(SoundRules.WRONG_TYPE, SoundRules.fileProblem("audio/mp4", 10))
    }

    @Test
    fun androidsNamesForAudioBecomeTheServersTypes() {
        assertEquals("audio/aac", SoundRules.type("audio/mp4", "clip.m4a"))
        assertEquals("audio/aac", SoundRules.type("audio/x-m4a", "clip.m4a"))
        assertEquals("audio/mpeg", SoundRules.type("audio/mp3", "a.mp3"))
        assertEquals("audio/ogg", SoundRules.type("audio/opus", "a.opus"))
        assertEquals("audio/ogg", SoundRules.type("application/ogg", "a.ogg"))
        assertEquals("audio/wav", SoundRules.type("audio/wave", "a.wav"))
        assertEquals("audio/x-wav", SoundRules.type("audio/x-wav", "a.wav"))
        assertEquals("audio/webm", SoundRules.type("video/webm", "a.webm"))
        assertEquals("audio/mpeg", SoundRules.type("application/octet-stream", "Air Horn.MP3"))
        assertEquals("audio/flac", SoundRules.type("audio/flac", "a.flac"))
    }

    @Test
    fun aSoundOverThirtySecondsIsTooLongAndAnUnknownLengthIsTheServers() {
        assertFalse(SoundRules.tooLong(null))
        assertFalse(SoundRules.tooLong(30_000))
        assertTrue(SoundRules.tooLong(30_001))
    }

    @Test
    fun aPickedClipsNameDropsWhatTheServerRefuses() {
        assertEquals("air-horn 1", SoundRules.nameFromFile("air-horn (1).mp3"))
        assertEquals("Rim shot", SoundRules.nameFromFile("Rim   shot!.wav"))
        assertEquals("x".repeat(50), SoundRules.nameFromFile("x".repeat(60) + ".ogg"))
        assertEquals("", SoundRules.nameFromFile("日本.ogg"))
        assertEquals("noext", SoundRules.nameFromFile("noext"))
    }

    @Test
    fun theSectionsShowToWhoeverCanChangeSomethingInThem() {
        assertEquals(listOf(CommunitySection.CustomEmoji), CommunityRights(manageEmoji = true).sections())
        assertEquals(listOf(CommunitySection.Soundboard), CommunityRights(createSound = true).sections())
        assertEquals(listOf(CommunitySection.Soundboard), CommunityRights(deleteSound = true).sections())
        // The web's order: Roles, Custom emoji, Soundboard, then Moderation.
        assertEquals(
            listOf(CommunitySection.Roles, CommunitySection.CustomEmoji, CommunitySection.Soundboard, CommunitySection.Moderation),
            CommunityRights(createRole = true, manageEmoji = true, createSound = true, viewBans = true).sections(),
        )
    }

    @Test
    fun draftsShowTheNameRuleOnceTypedOrTried() {
        assertNull(EmojiDraft("a.png", 1).nameError)
        assertEquals(EmojiRules.NAME_RULE, EmojiDraft("a.png", 1, tried = true).nameError)
        assertEquals(EmojiRules.NAME_RULE, EmojiDraft("a.png", 1, name = "A").nameError)
        assertNull(SoundDraftModel("a.mp3", 1).nameError)
        assertEquals(SoundRules.NAME_EMPTY, SoundDraftModel("a.mp3", 1, tried = true).nameError)
    }
}
