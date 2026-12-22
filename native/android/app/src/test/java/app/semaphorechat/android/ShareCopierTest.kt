// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.nio.file.Files
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The share's copier (#1178) against hostile streams: too large (said or not), too much in all,
 * the phone short of space, a stream that never ends, one that stops delivering, one that throws,
 * and a cancel. Failures are reported by kind only.
 */
class ShareCopierTest {
    private val dir: File = Files.createTempDirectory("share-copier").toFile()
    private val logged = mutableListOf<ShareFailure>()
    private val readers = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val blocked = CountDownLatch(1)

    @After
    fun cleanUp() {
        blocked.countDown()
        dir.deleteRecursively()
    }

    private fun copier(
        perFile: Long = 1_000,
        total: Long = 10_000,
        free: Long = Long.MAX_VALUE,
        stallMs: Long = 30_000,
    ) = ShareCopier(dir, perFile, total, { free }, stallMs, pollMs = 10, readers = readers, logFailure = { logged += it })

    private fun bytes(count: Int, name: String = "f$count", said: Long? = count.toLong()) =
        ShareSource(name, said, "application/octet-stream") { ByteArrayInputStream(ByteArray(count) { it.toByte() }) }

    /** Never ends: zeros forever. */
    private class Endless : InputStream() {
        override fun read(): Int = 0
        override fun read(b: ByteArray, off: Int, len: Int): Int = len
    }

    /** Delivers a little, then blocks in read until the test ends (a closed stream doesn't wake it). */
    private inner class Frozen : InputStream() {
        private var sent = false
        override fun read(): Int = throw UnsupportedOperationException()
        override fun read(b: ByteArray, off: Int, len: Int): Int {
            if (!sent) {
                sent = true
                return 1
            }
            blocked.await(60, TimeUnit.SECONDS)
            return -1
        }
    }

    @Test
    fun filesAreCopiedInOrderAndReadBack() = runBlocking {
        val result = copier().copy(listOf(bytes(10, "a"), bytes(20, "b", said = null)))
        assertEquals(listOf("a", "b"), result.files.map { it.name })
        assertEquals(listOf(10L, 20L), result.files.map { it.file.length() })
        assertEquals(20, result.files[1].picked().read().size)
        assertTrue(result.failures.isEmpty())
        assertTrue(result.files.all { it.file.parentFile == dir })
    }

    @Test
    fun aFileSaidOrFoundTooLargeIsRefused() = runBlocking {
        val said = copier(perFile = 100).copy(listOf(bytes(10, "liar", said = 500)))
        assertEquals(listOf("liar" to ShareFailure.TooLarge), said.failures)
        // The size it said was small: the limit holds while reading.
        val found = copier(perFile = 100).copy(listOf(bytes(500, "quiet", said = 5)))
        assertEquals(listOf("quiet" to ShareFailure.TooLarge), found.failures)
        assertTrue(found.files.isEmpty())
        assertEquals(0, dir.listFiles()!!.size)
        assertEquals(listOf(ShareFailure.TooLarge, ShareFailure.TooLarge), logged)
    }

    @Test
    fun anEndlessStreamStopsAtTheLimit() = runBlocking {
        val result = withTimeout(10_000) {
            copier(perFile = 1L shl 20, total = 4L shl 20).copy(listOf(ShareSource("endless", null, "text/plain") { Endless() }))
        }
        assertEquals(listOf("endless" to ShareFailure.TooLarge), result.failures)
        assertEquals(0, dir.listFiles()!!.size)
    }

    @Test
    fun theTotalIsCappedAcrossFiles() = runBlocking {
        val result = copier(perFile = 100, total = 150).copy(listOf(bytes(100, "one"), bytes(60, "two", said = 60), bytes(60, "three", said = null)))
        assertEquals(listOf("one"), result.files.map { it.name })
        assertEquals(listOf("two" to ShareFailure.TotalTooLarge, "three" to ShareFailure.TotalTooLarge), result.failures)
    }

    @Test
    fun aPhoneShortOfSpaceTakesNothing() = runBlocking {
        val result = copier(free = SHARE_FREE_MARGIN_BYTES + 5).copy(listOf(bytes(10, "big")))
        assertEquals(listOf("big" to ShareFailure.NoSpace), result.failures)
    }

    @Test
    fun aStreamThatStopsDeliveringIsGivenUpOn() = runBlocking {
        val started = System.nanoTime()
        val result = withTimeout(10_000) {
            copier(stallMs = 200).copy(listOf(ShareSource("frozen", null, "text/plain") { Frozen() }, bytes(5, "next")))
        }
        assertEquals(listOf("frozen" to ShareFailure.Stalled), result.failures)
        // The next file still comes: the frozen read was left behind, not waited for.
        assertEquals(listOf("next"), result.files.map { it.name })
        assertTrue((System.nanoTime() - started) / 1_000_000 < 5_000)
    }

    @Test
    fun anOpenThatNeverReturnsIsGivenUpOnAndWhatItOpensLaterIsClosed() = runBlocking {
        val late = CountDownLatch(1)
        var closed = false
        val stream = object : InputStream() {
            override fun read(): Int = -1
            override fun close() {
                closed = true
                late.countDown()
            }
        }
        val hanging = ShareSource("hangs", null, "text/plain") {
            blocked.await(60, TimeUnit.SECONDS)
            stream
        }
        val result = withTimeout(10_000) { copier(stallMs = 200).copy(listOf(hanging, bytes(3, "next"))) }
        assertEquals(listOf("hangs" to ShareFailure.Stalled), result.failures)
        assertEquals(listOf("next"), result.files.map { it.name })
        // The provider answers at last: its stream is closed, not leaked.
        blocked.countDown()
        assertTrue(late.await(10, TimeUnit.SECONDS))
        assertTrue(closed)
    }

    @Test
    fun aProviderThatThrowsIsUnreadable() = runBlocking {
        val throwing = ShareSource("gone", null, "text/plain") { throw SecurityException("grant revoked") }
        val none = ShareSource("none", null, "text/plain") { null }
        val breaks = ShareSource("breaks", null, "text/plain") {
            object : InputStream() {
                override fun read(): Int = throw IOException("pipe broke")
                override fun read(b: ByteArray, off: Int, len: Int): Int = throw IOException("pipe broke")
            }
        }
        val result = copier().copy(listOf(throwing, none, breaks))
        assertEquals(listOf(ShareFailure.Unreadable, ShareFailure.Unreadable, ShareFailure.Unreadable), result.failures.map { it.second })
        assertEquals(0, dir.listFiles()!!.size)
    }

    @Test
    fun cancellingDeletesWhatWasCopied() = runBlocking {
        val copying = async(Dispatchers.Default) {
            copier().copy(listOf(bytes(10, "done"), ShareSource("frozen", null, "text/plain") { Frozen() }))
        }
        // The first file is in once a file is there; the frozen one then holds the copy.
        val deadline = System.nanoTime() + 5_000_000_000
        while (dir.listFiles().orEmpty().size < 2 && System.nanoTime() < deadline) Thread.sleep(5)
        copying.cancelAndJoin()
        assertEquals(0, dir.listFiles().orEmpty().size)
    }

    @Test
    fun sweepsEmptyTheFolderOrOnlyTheOldFiles() {
        dir.mkdirs()
        File(dir, "a").writeText("x")
        File(dir, "sub").mkdirs()
        File(dir, "sub/b").writeText("y")
        ShareCopier.sweep(dir)
        assertEquals(0, dir.listFiles()!!.size)
        val old = File(dir, "old").apply { writeText("x") }
        old.setLastModified(1_000)
        val fresh = File(dir, "fresh").apply { writeText("x") }
        ShareCopier.sweepOlderThan(dir, CAPTURE_MAX_AGE_MS)
        assertEquals(listOf(fresh.name), dir.listFiles()!!.map { it.name })
        ShareCopier.sweep(File(dir, "missing"))
    }

    /** A cloud provider may download the whole file before its open returns: a pick waits for it. */
    @Test
    fun aPickWaitsMinutesForItsProvider() = kotlinx.coroutines.runBlocking {
        val into = java.nio.file.Files.createTempDirectory("pick").toFile()
        val clock = java.util.concurrent.atomic.AtomicLong()
        val opening = java.util.concurrent.CountDownLatch(1)
        val downloaded = java.util.concurrent.CountDownLatch(1)
        val source = ShareSource("cloud.bin", null, "application/octet-stream") {
            opening.countDown()
            downloaded.await(30, java.util.concurrent.TimeUnit.SECONDS)
            java.io.ByteArrayInputStream(ByteArray(10))
        }
        val result = kotlinx.coroutines.coroutineScope {
            val copy = async(kotlinx.coroutines.Dispatchers.IO) {
                pickCopier(1_000, into, now = clock::get, pollMs = 5).copy(listOf(source))
            }
            opening.await()
            clock.addAndGet(5L * 60 * 1000)
            kotlinx.coroutines.delay(100)
            downloaded.countDown()
            copy.await()
        }
        into.deleteRecursively()
        assertEquals(emptyList<Pair<String, ShareFailure>>(), result.failures)
        assertEquals(1, result.files.size)
    }
}
