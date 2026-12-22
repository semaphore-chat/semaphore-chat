// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChannelIcon
import app.semaphorechat.android.screens.CommunityChannels
import app.semaphorechat.android.screens.CommunitySummary
import app.semaphorechat.android.screens.DmItem
import app.semaphorechat.android.screens.DmPerson
import app.semaphorechat.android.screens.ShareRowLook
import app.semaphorechat.android.screens.ShareTarget
import app.semaphorechat.android.screens.ShareText
import app.semaphorechat.android.screens.TextChannelItem
import java.io.File
import java.nio.file.Files
import java.util.Locale
import java.util.UUID
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The share's rules on plain values (#1178): names, types, text, the recent list, the picker's sections, captures. */
class ShareRulesTest {
    private val extensions = mapOf("jpg" to "image/jpeg", "png" to "image/png", "pdf" to "application/pdf")
    private val byExtension: (String) -> String? = { extensions[it] }
    private val extensionOf: (String) -> String? = { mime -> extensions.entries.firstOrNull { it.value == mime }?.key }

    @Test
    fun namesLoseTheirPathControlsAndBidiTricks() {
        assertEquals("photo.jpg", safeFileName("/storage/emulated/0/DCIM/photo.jpg", "image/jpeg", extensionOf))
        assertEquals("evil.txt", safeFileName("..\\..\\evil.txt", "text/plain", extensionOf))
        assertEquals("invoicefdp.exe", safeFileName("invoice‮fdp.exe", "application/octet-stream", extensionOf))
        assertEquals("ab.pdf", safeFileName("a\u0000b\n.pdf", "application/pdf", extensionOf))
        assertEquals("..hidden", safeFileName("..hidden..", "text/plain", extensionOf))
        assertEquals(".gitignore", safeFileName("/sdcard/.gitignore", "text/plain", extensionOf))
        assertTrue(safeFileName(" . . ", "text/plain", extensionOf).startsWith("shared-file"))
        // A lone surrogate can't cross to core: replaced, so the message can still be sent.
        assertEquals("a\uFFFD.txt", safeFileName("a\uD800.txt", "text/plain", extensionOf))
        assertEquals("shared-file.jpg", safeFileName(null, "image/jpeg", extensionOf))
        assertEquals("shared-file.jpg", safeFileName("  ../  ", "image/jpeg", extensionOf))
        assertEquals("shared-file", safeFileName("‮", "application/x-unknown", extensionOf))
    }

    @Test
    fun aLongNameIsCutToItsBytesWithTheExtensionKept() {
        val long = "é".repeat(300) + ".jpg"
        val cut = safeFileName(long, "image/jpeg", extensionOf)
        assertTrue(cut.endsWith(".jpg"))
        assertTrue(cut.toByteArray(Charsets.UTF_8).size <= SHARED_NAME_MAX_BYTES)
        // Never half a character: every é is whole.
        assertEquals(cut.removeSuffix(".jpg"), "é".repeat(cut.removeSuffix(".jpg").length))
        val emoji = "😀".repeat(100)
        val cutEmoji = safeFileName(emoji, "text/plain", extensionOf)
        assertTrue(cutEmoji.toByteArray(Charsets.UTF_8).size <= SHARED_NAME_MAX_BYTES)
        assertEquals(0, cutEmoji.length % 2)
    }

    @Test
    fun typesAreConcreteAndWellFormedOrOctetStream() {
        assertEquals("image/png", safeMimeType("IMAGE/PNG; charset=x", "image/*", "a.jpg", byExtension))
        assertEquals("image/jpeg", safeMimeType(null, "image/jpeg", "a.png", byExtension))
        assertEquals("image/png", safeMimeType("image/*", "*/*", "a.PNG", byExtension))
        assertEquals("application/pdf", safeMimeType("<script>", "text/*", "file.pdf", byExtension))
        assertEquals("text/html", safeMimeType(null, "text/html\n", "file.pdf", byExtension))
        assertEquals("application/octet-stream", safeMimeType(null, null, "noextension", byExtension))
        assertEquals("application/octet-stream", safeMimeType("x".repeat(200) + "/y", null, null, byExtension))
    }

    @Test
    fun theTextIsTheBodyElseTheSubjectTrimmedAndCapped() {
        assertEquals("hello", sharedText("  hello \n", "subject"))
        assertEquals("subject", sharedText("   ", " subject "))
        assertNull(sharedText(null, "  "))
        assertEquals(SHARED_TEXT_MAX, sharedText("a".repeat(SHARED_TEXT_MAX + 10), null)!!.length)
    }

    @Test
    fun theRecentListKeepsEightNewestFirstWithoutRepeats() {
        var list = emptyList<String>()
        (1..10).forEach { list = recentWith(list, "dm:$it") }
        assertEquals((10 downTo 3).map { "dm:$it" }, list)
        list = recentWith(list, "dm:5")
        assertEquals("dm:5", list.first())
        assertEquals(8, list.size)
        assertEquals(1, list.count { it == "dm:5" })
    }

    @Test
    fun theRecentListFileReadsBackOnlyWellFormedKeysAndClears() {
        val file = Files.createTempFile("recent", ".txt").toFile()
        file.writeText("dm:a\nnonsense\nchannel:c:x\ndm:\ndm:a\nchannel:only")
        val recent = FileRecentConversations(file)
        assertEquals(listOf("dm:a", "channel:c:x"), recent.keys.value)
        recent.opened("dm:b")
        assertEquals(listOf("dm:b", "dm:a", "channel:c:x"), FileRecentConversations(file).keys.value)
        recent.clear()
        assertTrue(recent.keys.value.isEmpty())
        assertFalse(file.exists())
    }

    @Test
    fun targetsRoundTripThroughTheirKeys() {
        val dm = ShareTarget.Dm("g1")
        val channel = ShareTarget.Channel("c1", "x1")
        assertEquals(dm, ShareTarget.fromKey(dm.key))
        assertEquals(channel, ShareTarget.fromKey(channel.key))
        assertNull(ShareTarget.fromKey("channel:c1"))
        assertNull(ShareTarget.fromKey("dm:a:b"))
        assertNull(ShareTarget.fromKey("thread:t"))
    }

    private val dms = listOf(
        DmItem("old", "Sam", false, listOf(DmPerson("u-sam", "Sam")), null, 10L),
        DmItem("new", "Priya", false, listOf(DmPerson("u-priya", "Priya", "pic")), null, 30L),
        DmItem("crew", "Crew", true, listOf(DmPerson("a", "A"), DmPerson("b", "B")), null, 20L),
        DmItem("quiet", "Quiet", false, listOf(DmPerson("u-q", "Quiet")), null, null),
    )
    private val communities = listOf(CommunitySummary("c1", "Couch"), CommunitySummary("c2", "Lumen"), CommunitySummary("c3", "Empty"))
    private val channels = mapOf(
        "c1" to CommunityChannels(listOf(TextChannelItem("g", "general"), TextChannelItem("s", "secret", ChannelIcon.Lock)), emptyList()),
        "c2" to CommunityChannels(listOf(TextChannelItem("n", "news", ChannelIcon.Megaphone)), emptyList()),
        "c3" to null,
    )

    @Test
    fun sectionsAreRecentThenDmsNewestFirstThenEachCommunity() {
        val sections = shareSections("", dms, communities, channels, listOf("channel:c1:g", "dm:gone", "dm:old"))
        assertEquals(listOf(ShareText.RECENT, ShareText.DIRECT_MESSAGES, "Couch", "Lumen"), sections.map { it.title })
        // A recent conversation this account no longer has is left out; a channel says its community.
        assertEquals(listOf("general", "Sam"), sections[0].rows.map { it.name })
        assertEquals("Couch", sections[0].rows[0].detail)
        assertEquals(listOf("new", "crew", "old", "quiet"), sections[1].rows.map { (it.target as ShareTarget.Dm).id })
        assertEquals(ShareRowLook.Person("u-priya", "pic"), sections[1].rows[0].look)
        assertEquals(ShareRowLook.Group, sections[1].rows[1].look)
        assertNull(sections[2].rows[0].detail)
        assertEquals(ShareRowLook.Channel(ChannelIcon.Lock), sections[2].rows[1].look)
        assertEquals(ShareTarget.Channel("c2", "n"), sections[3].rows.single().target)
    }

    @Test
    fun aQueryMatchesNamesAndLeavesRecentOut() {
        val sections = shareSections("  SE ", dms, communities, channels, listOf("channel:c1:g"))
        assertEquals(listOf("Couch"), sections.map { it.title })
        assertEquals(listOf("secret"), sections.single().rows.map { it.name })
        assertTrue(shareSections("zzz", dms, communities, channels, emptyList()).isEmpty())
    }

    @Test
    fun theSummarySaysWhatIsShared() {
        assertEquals("a.jpg", ShareText.summary(null, listOf("a.jpg")))
        assertEquals("3 files", ShareText.summary(null, listOf("a", "b", "c")))
        assertEquals("2 files and text", ShareText.summary("hi", listOf("a", "b")))
        assertEquals("first line", ShareText.summary("\n first line \nsecond", emptyList()))
    }

    @Test
    fun failuresAreSaidByTheFirstAndACount() {
        assertNull(failureText(emptyList(), 10))
        assertEquals("Couldn't read \"a‮.txt\"".replace("‮", ""), failureText(listOf("a‮.txt" to ShareFailure.Stalled), 10))
        assertEquals(
            "File \"big.mp4\" exceeds the 10 MB size limit and 1 more",
            failureText(listOf("big.mp4" to ShareFailure.TooLarge, "x" to ShareFailure.Unreadable), 10L * 1024 * 1024),
        )
        assertEquals("Not enough free space on this phone for \"x\"", failureText(listOf("x" to ShareFailure.NoSpace), 1))
        assertEquals("1 file can't be shared from there", refusedText(1))
        assertEquals("2 files can't be shared from there", refusedText(2))
    }

    @Test
    fun aCaptureIsKeptOnlyWhenItWroteSomething() {
        val dir = Files.createTempDirectory("capture").toFile()
        val empty = java.io.File(dir, "a.jpg").apply { writeBytes(ByteArray(0)) }
        assertNull(capturedFile(true, empty, CaptureKind.Photo, 0))
        assertFalse(empty.exists())
        val cancelled = java.io.File(dir, "b.jpg").apply { writeBytes(byteArrayOf(1)) }
        assertNull(capturedFile(false, cancelled, CaptureKind.Photo, 0))
        assertFalse(cancelled.exists())
        val good = java.io.File(dir, "c.mp4").apply { writeBytes(byteArrayOf(1, 2, 3)) }
        val shared = assertNotNullAndGet(capturedFile(true, good, CaptureKind.Video, 0))
        assertEquals("video/mp4", shared.mimeType)
        assertTrue(shared.name.startsWith("VID_19700101_") && shared.name.endsWith(".mp4"))
        val picked = shared.picked()
        assertEquals(3L, picked.sizeBytes)
        assertEquals(listOf<Byte>(1, 2, 3), picked.read().toList())
        picked.discard()
        assertFalse(good.exists())
    }

    @Test
    fun capturesAreNamedAsACameraNamesThem() {
        val noonUtc = 1_789_740_000_000L
        val name = captureName(CaptureKind.Photo, noonUtc, Locale.ROOT)
        assertTrue(name, Regex("IMG_\\d{8}_\\d{6}\\.jpg").matches(name))
    }

    @Test
    fun theSavedCaptureReadsBackOrNot() {
        val saved = PendingCapture(CaptureKind.Video, File("/x/y.mp4"), 42, "Channel(id=c|1)")
        assertEquals(saved, parsePending(saved.saved()))
        assertNull(parsePending(null))
        assertNull(parsePending("Audio|/x|1|c"))
        assertNull(parsePending("Photo|/x|1"))
        assertNull("an older build's capture, with no conversation, is dropped", parsePending("Video|/x/y.mp4|42"))
        assertNull(parsePending("Photo|/x|soon|c"))
    }

    @Test
    fun aCaptureLandsOnlyInTheConversationItWasTakenFor() {
        val dir = Files.createTempDirectory("capture").toFile()
        fun taken(conversation: String) = File(dir, "${UUID.randomUUID()}.jpg").apply { writeBytes(byteArrayOf(1, 2)) }
            .let { PendingCapture(CaptureKind.Photo, it, 7, conversation) }
        val here = taken("dm:a")
        assertNotNull(landCapture(here, success = true, here = "dm:a"))
        // The screens came back on another conversation (the same saved state): dropped and deleted.
        val elsewhere = taken("dm:a")
        assertNull(landCapture(elsewhere, success = true, here = "dm:b"))
        assertFalse(elsewhere.file.exists())
        val cancelled = taken("dm:a")
        assertNull(landCapture(cancelled, success = false, here = "dm:a"))
        assertFalse(cancelled.file.exists())
    }

    private fun <T> assertNotNullAndGet(value: T?): T {
        assertNotNull(value)
        return value!!
    }
}
