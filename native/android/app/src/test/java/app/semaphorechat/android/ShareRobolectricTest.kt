// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.content.ClipData
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Bundle
import android.provider.MediaStore
import app.semaphorechat.android.screens.ComposerCaps
import java.io.ByteArrayInputStream
import java.io.File
import java.nio.file.Files
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/**
 * Sharing into the app (#1178) on Android's own classes: the share intents read and checked (a
 * `file:` path and this app's own provider refused, too many files, a malformed extra), the
 * trampoline handing the share to MainActivity with the grant, the share store copying in and
 * handing over, the camera's contracts and the manifest's filters.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
class ShareRobolectricTest {
    private val app = RuntimeEnvironment.getApplication()
    private val own = app.packageName
    private val photo = Uri.parse("content://com.example.gallery/media/1")
    private val doc = Uri.parse("content://com.example.docs/doc/2")
    private val owners = mapOf("com.example.gallery" to "com.example.gallery", "com.example.docs" to "com.example.docs", "sneaky.authority" to own)
    private val owner: (String) -> String? = { owners[it] }

    private fun send(text: String? = null, stream: Uri? = null, type: String = "image/jpeg") = Intent(Intent.ACTION_SEND).apply {
        setType(type)
        text?.let { putExtra(Intent.EXTRA_TEXT, it) }
        stream?.let { putExtra(Intent.EXTRA_STREAM, it) }
    }

    private fun sendMultiple(streams: List<Uri>) = Intent(Intent.ACTION_SEND_MULTIPLE).apply {
        type = "image/*"
        putParcelableArrayListExtra(Intent.EXTRA_STREAM, ArrayList(streams))
    }

    @Test
    fun textAloneIsAShare() {
        val request = readShare(send("look at this", type = "text/plain"), own, owner)!!
        assertEquals("look at this", request.text)
        assertTrue(request.streams.isEmpty())
        val subject = Intent(Intent.ACTION_SEND).putExtra(Intent.EXTRA_SUBJECT, "Only a subject").setType("text/plain")
        assertEquals("Only a subject", readShare(subject, own, owner)!!.text)
    }

    @Test
    fun oneFileAndSeveralAreRead() {
        val one = readShare(send(stream = photo), own, owner)!!
        assertEquals(listOf(photo), one.streams)
        assertEquals("image/jpeg", one.typeHint)
        val several = readShare(sendMultiple(listOf(photo, doc, photo)), own, owner)!!
        assertEquals("a file named twice is taken once", listOf(photo, doc), several.streams)
    }

    @Test
    fun aStreamOnlyInTheClipDataIsRead() {
        val intent = Intent(Intent.ACTION_SEND).setType("image/png")
        intent.clipData = ClipData.newRawUri(null, photo)
        assertEquals(listOf(photo), readShare(intent, own, owner)!!.streams)
    }

    @Test
    fun aPasteNeverReadsTheAppsOwnFiles() {
        val intake = contentIntake(app)
        val private = Uri.parse("file:///data/data/$own/shared_prefs/secrets.xml")
        val sources = intake.sources(listOf(private, Uri.parse("content://$own.files/x"), photo), "image/png").map { it() }
        assertEquals(listOf(true, true, false), sources.map { it === REFUSED_SOURCE })
        assertEquals("a sender that names no type gets the paste's", "image/png", sources[2].mimeType)
        assertEquals(outgoingDir(app), intake.dir)
    }

    @Test
    fun filePathsAndTheAppsOwnProvidersAreRefused() {
        val private = Uri.parse("file:///data/data/$own/shared_prefs/secrets.xml")
        val ours = Uri.parse("content://$own.files/open/a.pdf")
        val disguised = Uri.parse("content://sneaky.authority/x")
        val request = readShare(sendMultiple(listOf(private, ours, disguised, doc)), own, owner)!!
        assertEquals(listOf(doc), request.streams)
        assertEquals(3, request.refused)
        // Nothing left at all is still said: the picker names the refusal.
        val only = readShare(send(stream = private), own, owner)!!
        assertTrue(only.streams.isEmpty())
        assertEquals(1, only.refused)
        assertFalse(shareableUri(Uri.parse("content:///no-authority"), own, owner))
        // A user id before the authority reaches the provider after it; the name with it is no one's.
        assertFalse(shareableUri(Uri.parse("content://0@$own.files/open/x/a.pdf"), own) { null })
        assertFalse(shareableUri(Uri.parse("content://10@com.example.docs/doc/2"), own, owner))
        assertFalse(shareableUri(Uri.parse("http://example.com/x"), own, owner))
    }

    @Test
    fun moreFilesThanAMessageCarriesAreRefusedWhole() {
        val many = (0..ComposerCaps.MAX_FILES).map { Uri.parse("content://com.example.docs/doc/$it") }
        val request = readShare(sendMultiple(many), own, owner)!!
        assertTrue(request.tooMany)
        assertTrue(request.streams.isEmpty())
        val ten = readShare(sendMultiple(many.take(ComposerCaps.MAX_FILES)), own, owner)!!
        assertFalse(ten.tooMany)
        assertEquals(ComposerCaps.MAX_FILES, ten.streams.size)
    }

    @Test
    fun aHugeListIsRefusedBeforeAnyIsLookedUp() {
        var lookups = 0
        val many = (0 until 5_000).map { Uri.parse("content://com.example.docs/doc/$it") }
        val request = readShare(sendMultiple(many).putExtra(Intent.EXTRA_TEXT, "kept"), own) { lookups++; owners[it] }!!
        assertTrue(request.tooMany)
        assertTrue(request.streams.isEmpty())
        assertEquals("kept", request.text)
        assertEquals(0, lookups)
    }

    @Test
    fun filesThisAppCannotReadAreCountedAsRefused() {
        val request = ShareRequest("t", listOf(photo, doc), "image/*", null, refused = 1)
        val kept = keepReadable(request) { it == photo }!!
        assertEquals(listOf(photo), kept.streams)
        assertEquals(2, kept.refused)
        assertEquals(request, keepReadable(request) { true })
    }

    @Test
    fun aShareOfAFileTheSenderNeverGrantedDoesNotCrashTheApp() {
        // A provider of the sender's that grants us nothing: forwarding a grant for it would throw.
        val ungranted = Uri.parse("content://com.example.private/secret/1")
        ShareActivity.uriAccessForTests = { it != ungranted }
        val controller = try {
            Robolectric.buildActivity(ShareActivity::class.java, send(stream = ungranted)).create()
        } finally {
            ShareActivity.uriAccessForTests = null
        }
        assertTrue(controller.get().isFinishing)
        val next = shadowOf(app).nextStartedActivity
        val forwarded = readForwardedShare(next, own) { null }!!
        assertTrue(forwarded.streams.isEmpty())
        assertEquals(1, forwarded.refused)
        assertFalse(next.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
    }

    @Test
    fun otherActionsEmptySharesAndMalformedExtrasOpenNothing() {
        assertNull(readShare(Intent(Intent.ACTION_VIEW, photo), own, owner))
        assertNull(readShare(Intent(Intent.ACTION_SEND).setType("text/plain"), own, owner))
        // EXTRA_STREAM of the wrong type: read as nothing, never a crash.
        val wrong = Intent(Intent.ACTION_SEND).setType("image/png").putExtra(Intent.EXTRA_STREAM, "content://x/y")
        assertNull(readShare(wrong, own, owner))
        val wrongList = Intent(Intent.ACTION_SEND_MULTIPLE).setType("image/png").putExtra(Intent.EXTRA_STREAM, Bundle())
        assertNull(readShare(wrongList, own, owner))
    }

    @Test
    fun theDirectShareShortcutIsKept() {
        val intent = send("hi", type = "text/plain").putExtra(Intent.EXTRA_SHORTCUT_ID, "dm:g1")
        assertEquals("dm:g1", readShare(intent, own, owner)!!.shortcutId)
        val huge = send("hi", type = "text/plain").putExtra(Intent.EXTRA_SHORTCUT_ID, "x".repeat(5_000))
        assertNull(readShare(huge, own, owner)!!.shortcutId)
    }

    @Test
    fun theTrampolineHandsTheShareToTheAppWithTheGrantAndFinishes() {
        val shared = sendMultiple(listOf(photo, doc)).putExtra(Intent.EXTRA_TEXT, "two pictures").putExtra(Intent.EXTRA_SHORTCUT_ID, "channel:x1")
        val controller = Robolectric.buildActivity(ShareActivity::class.java, shared).create()
        assertTrue(controller.get().isFinishing)
        val next = shadowOf(app).nextStartedActivity
        assertEquals(MainActivity::class.java.name, next.component?.className)
        assertEquals(ACTION_SHARE, next.action)
        assertTrue(next.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
        assertTrue(next.flags and Intent.FLAG_ACTIVITY_NEW_TASK != 0)
        val clip = assertNotNullAndGet(next.clipData)
        assertEquals(listOf(photo, doc), (0 until clip.itemCount).map { clip.getItemAt(it).uri })
        val forwarded = readForwardedShare(next, own) { owners[it] }!!
        assertEquals(listOf(photo, doc), forwarded.streams)
        assertEquals("two pictures", forwarded.text)
        assertEquals("channel:x1", forwarded.shortcutId)
        assertEquals("image/*", forwarded.typeHint)
    }

    @Test
    fun theTrampolineForwardsTheRefusalsItCounted() {
        val private = Uri.parse("file:///data/data/$own/x")
        Robolectric.buildActivity(ShareActivity::class.java, send(stream = private)).create()
        val next = shadowOf(app).nextStartedActivity
        assertFalse("no grant for no file", next.flags and Intent.FLAG_GRANT_READ_URI_PERMISSION != 0)
        val forwarded = readForwardedShare(next, own, owner)!!
        assertEquals(1, forwarded.refused)
        assertTrue(forwarded.streams.isEmpty())
    }

    @Test
    fun theTrampolineOpensNothingForNothing() {
        Robolectric.buildActivity(ShareActivity::class.java, Intent(Intent.ACTION_SEND).setType("text/plain")).create()
        assertNull(shadowOf(app).nextStartedActivity)
    }

    @Test
    fun theAppChecksAForwardedShareAgain() {
        // Any app can name MainActivity with the internal action: the same checks hold.
        val forged = Intent(ACTION_SHARE).putParcelableArrayListExtra(Intent.EXTRA_STREAM, arrayListOf(Uri.parse("content://$own.files/open/x")))
        val request = readForwardedShare(forged, own, owner)!!
        assertTrue(request.streams.isEmpty())
        assertEquals(1, request.refused)
        assertNull(readForwardedShare(send("hi", type = "text/plain"), own, owner))
    }

    private fun store(
        dir: File,
        sources: Map<Uri, ShareSource>,
        resolveTimeoutMs: Long = SHARE_STALL_MS,
        deadlineMs: Long = SHARE_DEADLINE_MS,
        resolve: (Uri) -> ShareSource = { sources[it] ?: throw SecurityException("no grant") },
    ) = ShareStore(
        CoroutineScope(SupervisorJob() + Dispatchers.IO),
        dir,
        resolve = { uri, _ -> resolve(uri) },
        copierFor = { limit, into -> ShareCopier(into, limit, pollMs = 10, logFailure = {}) },
        resolveTimeoutMs = resolveTimeoutMs,
        deadlineMs = deadlineMs,
    )

    @Test
    fun aQueryThatNeverAnswersIsGivenUpOn() {
        val dir = File(Files.createTempDirectory("share").toFile(), "share")
        val release = java.util.concurrent.CountDownLatch(1)
        val ok = ShareSource("a.jpg", 1, "image/jpeg") { ByteArrayInputStream(byteArrayOf(1)) }
        val shares = store(dir, emptyMap(), resolveTimeoutMs = 200) { uri ->
            if (uri == doc) release.await(60, java.util.concurrent.TimeUnit.SECONDS)
            ok
        }
        try {
            shares.receive(ShareRequest(null, listOf(photo, doc), null, null), 1_000)
            until("the copy") { shares.pending.value?.copying == false }
            val pending = shares.pending.value!!
            assertEquals(listOf("a.jpg"), pending.files.map { it.name })
            assertEquals("Couldn't read \"file\"", pending.problem)
        } finally {
            release.countDown()
        }
    }

    @Test
    fun aShareThatTricklesPastTheDeadlineEndsWithNothingAttached() {
        val dir = File(Files.createTempDirectory("share").toFile(), "share")
        // A byte every 50 ms: never a stall, never an end.
        val trickle = ShareSource("slow.bin", null, "application/octet-stream") {
            object : java.io.InputStream() {
                override fun read(): Int = throw UnsupportedOperationException()
                override fun read(b: ByteArray, off: Int, len: Int): Int {
                    Thread.sleep(50)
                    return 1
                }
            }
        }
        val shares = store(dir, mapOf(photo to trickle), deadlineMs = 500)
        shares.receive(ShareRequest("caption", listOf(photo), null, null), 1_000_000)
        until("the deadline") { shares.pending.value?.copying == false }
        val pending = shares.pending.value!!
        assertTrue(pending.files.isEmpty())
        assertEquals(SHARE_TIMED_OUT, pending.problem)
        assertEquals("caption", pending.text)
        assertTrue("no copy is left", dir.walk().none { it.isFile })
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 10_000_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(5)
        }
    }

    @Test
    fun aTextOnlyShareCopiesNothing() {
        val dir = File(Files.createTempDirectory("share").toFile(), "share")
        val shares = store(dir, emptyMap())
        shares.receive(ShareRequest("words", emptyList(), null, null), 1_000)
        val pending = shares.pending.value!!
        assertFalse(pending.copying)
        assertEquals("words", pending.text)
        assertFalse("no folder, no storage touched", dir.exists())
        assertEquals(pending, shares.take())
        assertNull(shares.pending.value)
    }

    @Test
    fun filesAreCopiedThenHandedOverOnce() {
        val dir = File(Files.createTempDirectory("share").toFile(), "share")
        val sources = mapOf(
            photo to ShareSource("a.jpg", 3, "image/jpeg") { ByteArrayInputStream(byteArrayOf(1, 2, 3)) },
        )
        val shares = store(dir, sources)
        shares.receive(ShareRequest("caption", listOf(photo, doc), null, null), 1_000)
        until("the copy") { shares.pending.value?.copying == false }
        val pending = shares.pending.value!!
        assertEquals(listOf("a.jpg", "file"), pending.names)
        assertEquals(listOf("a.jpg"), pending.files.map { it.name })
        assertEquals("Couldn't read \"file\"", pending.problem)
        val taken = assertNotNullAndGet(shares.take())
        assertNull(shares.take())
        val file = taken.files.single().file
        assertTrue(file.exists())
        // The composer owns it now: sent or removed, the copy goes.
        taken.files.single().picked().discard()
        assertFalse(file.exists())
    }

    @Test
    fun aNewerShareReplacesAnOlderOneAndCancelDeletesItsCopies() {
        val dir = File(Files.createTempDirectory("share").toFile(), "share")
        val sources = mapOf(photo to ShareSource("a.jpg", 1, "image/jpeg") { ByteArrayInputStream(byteArrayOf(1)) })
        val shares = store(dir, sources)
        shares.receive(ShareRequest(null, listOf(photo), null, null), 1_000)
        until("the first copy") { shares.pending.value?.copying == false }
        val first = shares.pending.value!!.files.single().file
        shares.receive(ShareRequest("newer", emptyList(), null, null), 1_000)
        assertFalse("the older share's copy is deleted", first.exists())
        assertEquals("newer", shares.pending.value!!.text)
        shares.receive(ShareRequest(null, listOf(photo), null, null), 1_000)
        until("the second copy") { shares.pending.value?.copying == false }
        val second = shares.pending.value!!.files.single().file
        shares.cancel()
        assertNull(shares.pending.value)
        assertFalse(second.exists())
    }

    @Test
    fun theSessionEndingDropsTheShareAndEveryCopy() {
        val dir = File(Files.createTempDirectory("share").toFile(), "share")
        val sources = mapOf(photo to ShareSource("a.jpg", 1, "image/jpeg") { ByteArrayInputStream(byteArrayOf(1)) })
        val shares = store(dir, sources)
        shares.receive(ShareRequest(null, listOf(photo), null, null), 1_000)
        until("the copy") { shares.pending.value?.copying == false }
        val attached = shares.take()!!.files.single().file
        shares.receive(ShareRequest("waiting", emptyList(), null, null), 1_000)
        shares.dropAll()
        assertNull(shares.pending.value)
        assertFalse("a copy a composer held goes too", attached.exists())
    }

    @Test
    fun tooManyAndRefusedSayWhy() {
        val dir = File(Files.createTempDirectory("share").toFile(), "share")
        val shares = store(dir, emptyMap())
        shares.receive(ShareRequest("t", emptyList(), null, null, tooMany = true), 1_000)
        assertEquals("Maximum ${ComposerCaps.MAX_FILES} files per message", shares.pending.value!!.problem)
        shares.receive(ShareRequest(null, emptyList(), null, null, refused = 2), 1_000)
        assertEquals("2 files can't be shared from there", shares.pending.value!!.problem)
    }

    @Test
    fun theContentResolversNamesAndTypesAreMadeSafe() {
        val uri = Uri.parse("content://com.example.docs/doc/9")
        val source = contentSource(app.contentResolver)(uri, "image/png")
        // No provider answers in the test: the name falls back, the type is the share's hint.
        assertEquals("image/png", source.mimeType)
        assertTrue(source.name.startsWith("shared-file"))
    }

    @Test
    fun theVideoContractCarriesTheSizeLimit() {
        val uri = Uri.parse("content://$own.files/capture/x.mp4")
        val intent = CaptureVideoCapped { 1234L }.createIntent(app, uri)
        assertEquals(MediaStore.ACTION_VIDEO_CAPTURE, intent.action)
        assertEquals(1234L, intent.getLongExtra(MediaStore.EXTRA_SIZE_LIMIT, 0))
        assertEquals(uri, intent.getParcelableExtra(MediaStore.EXTRA_OUTPUT, Uri::class.java))
    }

    @Test
    fun theManifestDeclaresTheShareTargetAndTheCaptureFolder() {
        val pm = app.packageManager
        for (type in listOf("image/jpeg", "video/mp4", "text/plain", "application/pdf", "audio/ogg")) {
            val matches = pm.queryIntentActivities(Intent(Intent.ACTION_SEND).setType(type).setPackage(own), PackageManager.MATCH_ALL)
            assertTrue("SEND $type", matches.any { it.activityInfo.name == ShareActivity::class.java.name })
        }
        val multiple = pm.queryIntentActivities(Intent(Intent.ACTION_SEND_MULTIPLE).setType("image/png").setPackage(own), PackageManager.MATCH_ALL)
        assertTrue(multiple.any { it.activityInfo.name == ShareActivity::class.java.name })
        // A contact card is not offered the app (no */*).
        val contact = pm.queryIntentActivities(Intent(Intent.ACTION_SEND).setType("vnd.android.cursor.item/contact").setPackage(own), PackageManager.MATCH_ALL)
        assertTrue(contact.none { it.activityInfo.name == ShareActivity::class.java.name })
        val dir = captureDir(app).apply { mkdirs() }
        val uri = androidx.core.content.FileProvider.getUriForFile(app, fileAuthority(app), File(dir, "x.jpg"))
        assertEquals("$own.files", uri.authority)
    }

    private fun <T> assertNotNullAndGet(value: T?): T {
        assertNotNull(value)
        return value!!
    }

    /** Another app can answer the picker: this app's own files and `file:` paths are never read. */
    @Test
    fun aPickOfTheAppsOwnFilesIsNeverRead() {
        val asked = mutableListOf<String>()
        val uris = listOf(
            "content://app.semaphorechat.android.files/cache/secret",
            "content://0@app.semaphorechat.android.files/cache/secret",
            "file:///data/data/app.semaphorechat.android/files/secret",
            "content://ours.by.owner/x",
            "content://media/picker/1",
        ).map(android.net.Uri::parse)
        val sources = pickSources(uris, "app.semaphorechat.android", { if (it == "ours.by.owner") "app.semaphorechat.android" else null }) { uri, _ ->
            asked += uri.toString()
            ShareSource("a.jpg", 1, "image/jpeg") { java.io.ByteArrayInputStream(ByteArray(1)) }
        }.map { it() }
        assertEquals(listOf("content://media/picker/1"), asked)
        assertEquals(listOf(false, false, false, false, true), sources.map { it.open() != null })
    }
}
