// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.graphics.Bitmap
import android.graphics.Color
import app.semaphorechat.android.kit.AvatarSize
import app.semaphorechat.android.kit.chat.ImageLoad
import java.io.ByteArrayOutputStream
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.onSubscription
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/**
 * The avatar loaders with real decoding: a failed picture still on screen recovers when the
 * network comes back or after its retry window, a fetch that fails after sign-out leaves the next
 * session alone, and each size bucket decodes no bigger than it draws.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class AvatarLoaderTest {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    @After
    fun stop() = scope.cancel()

    private fun png(width: Int, height: Int): ByteArray {
        val bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888)
        bitmap.eraseColor(Color.MAGENTA)
        return ByteArrayOutputStream().also { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
    }

    /** Someone drawing [flow], as an avatar on screen does, once they have subscribed. */
    private suspend fun onScreen(flow: StateFlow<ImageLoad>): Job {
        val subscribed = CompletableDeferred<Unit>()
        val viewer = scope.launch { flow.onSubscription { subscribed.complete(Unit) }.collect {} }
        withTimeout(5_000) { subscribed.await() }
        return viewer
    }

    private suspend fun StateFlow<ImageLoad>.settled(): ImageLoad = withTimeout(5_000) { first { it !is ImageLoad.Loading } }

    private suspend fun StateFlow<ImageLoad>.ready(): ImageLoad.Ready =
        withTimeout(5_000) { first { it is ImageLoad.Ready } } as ImageLoad.Ready

    @Test
    fun aFailedAvatarOnScreenShowsOnceTheNetworkIsBack() = runBlocking<Unit> {
        val online = AtomicBoolean(false)
        val fetches = AtomicInteger()
        val bytes = png(64, 64)
        val loader = AttachmentLoader(
            { _, _ -> fetches.incrementAndGet(); if (online.get()) bytes else throw IllegalStateException("offline") },
            scope,
            maxSide = { 64 },
            cover = true,
        )
        val flow = loader.image("f-ava", false, null)
        val viewer = onScreen(flow)
        assertEquals(ImageLoad.Failed, flow.settled())
        // Asking again inside the minute costs nothing.
        loader.image("f-ava", false, null)
        assertEquals(1, fetches.get())
        online.set(true)
        loader.retryFailed()
        assertEquals("the same flow the avatar holds turns into the picture", 64, flow.ready().image.width)
        assertEquals(2, fetches.get())
        viewer.cancel()
    }

    @Test
    fun aFailedAvatarOnScreenIsTriedAgainAfterItsWindowWithNoNetworkSignal() = runBlocking<Unit> {
        val online = AtomicBoolean(false)
        val bytes = png(64, 64)
        val loader = AttachmentLoader(
            { _, _ -> if (online.get()) bytes else throw IllegalStateException("5xx") },
            scope,
            maxSide = { 64 },
            cover = true,
            retryAfterMs = 200,
        )
        val flow = loader.image("f-ava", false, null)
        val viewer = onScreen(flow)
        assertEquals(ImageLoad.Failed, flow.settled())
        online.set(true)
        flow.ready()
        viewer.cancel()
    }

    @Test
    fun aFailedAvatarOffScreenIsNotFetchedAgainByItself() = runBlocking<Unit> {
        val fetches = AtomicInteger()
        val loader = AttachmentLoader(
            { _, _ -> fetches.incrementAndGet(); throw IllegalStateException("offline") },
            scope,
            maxSide = { 64 },
            retryAfterMs = 20,
        )
        val flow = loader.image("f-ava", false, null)
        assertEquals(ImageLoad.Failed, flow.settled())
        // Its retry window passes with nobody drawing it: the loader lets the flow go instead of
        // fetching, and the next ask inside the minute is served from the negative cache.
        withTimeout(5_000) { while (loader.image("f-ava", false, null) === flow) kotlinx.coroutines.delay(10) }
        assertEquals(ImageLoad.Failed, loader.image("f-ava", false, null).value)
        assertEquals(1, fetches.get())
    }

    @Test
    fun aFetchThatFailsAfterSignOutLeavesTheNextSessionAlone() = runBlocking<Unit> {
        val oldFetch = CompletableDeferred<Unit>()
        val started = CompletableDeferred<Unit>()
        val bytes = png(64, 64)
        val calls = AtomicInteger()
        val loader = AttachmentLoader(
            { _, _ ->
                if (calls.incrementAndGet() == 1) {
                    started.complete(Unit)
                    oldFetch.await()
                    throw IllegalStateException("services torn down")
                }
                bytes
            },
            scope,
            maxSide = { 64 },
            cover = true,
        )
        val old = loader.image("f-icon", false, null)
        withTimeout(5_000) { started.await() }
        // Sign out mid-load; the old fetch fails afterwards.
        loader.clear()
        oldFetch.complete(Unit)
        assertEquals(ImageLoad.Failed, old.settled())
        // Signed in again within the minute: the same icon is fetched, not served as failed.
        val fresh = loader.image("f-icon", false, null)
        assertTrue(fresh !== old)
        fresh.ready()
        assertEquals(2, calls.get())
    }

    @Test
    fun aLoadOfTheNewSessionIsNotCancelledOrFailedByTheOldOnesFailure() = runBlocking<Unit> {
        val oldFetch = CompletableDeferred<Unit>()
        val newFetch = CompletableDeferred<Unit>()
        val started = CompletableDeferred<Unit>()
        val bytes = png(64, 64)
        val calls = AtomicInteger()
        val loader = AttachmentLoader(
            { _, _ ->
                if (calls.incrementAndGet() == 1) {
                    started.complete(Unit)
                    oldFetch.await()
                    throw IllegalStateException("services torn down")
                }
                newFetch.await()
                bytes
            },
            scope,
            maxSide = { 64 },
            cover = true,
        )
        loader.image("f-icon", false, null)
        withTimeout(5_000) { started.await() }
        loader.clear()
        // The new session asks while the old fetch is still out, and the old one fails first.
        val fresh = loader.image("f-icon", false, null)
        oldFetch.complete(Unit)
        withTimeout(5_000) { while (calls.get() < 2) kotlinx.coroutines.delay(5) }
        assertEquals(ImageLoad.Loading, fresh.value)
        assertTrue("the new session's flow is still the one handed out", loader.image("f-icon", false, null) === fresh)
        newFetch.complete(Unit)
        fresh.ready()
    }

    @Test
    fun eachBucketDecodesToTheSizeItDraws() = runBlocking<Unit> {
        val bytes = png(400, 300)
        val asked = java.util.concurrent.CopyOnWriteArrayList<Pair<String, Boolean>>()
        val fetch: suspend (String, Boolean) -> ByteArray = { id, thumbnail -> asked += id to thumbnail; bytes }
        val avatars = AvatarLoaders(
            small = AttachmentLoader(fetch, scope, maxSide = { 96 }, cover = true),
            large = AttachmentLoader(fetch, scope, maxSide = { 192 }, cover = true),
        )
        for (size in listOf(AvatarSize.Xs, AvatarSize.Sm, AvatarSize.Md)) {
            val image = avatars.avatar("f-ava", size).ready().image
            assertEquals("$size: the shorter side is the small bucket's", 96, minOf(image.width, image.height))
            assertEquals(128, image.width)
        }
        for (size in listOf(AvatarSize.Lg, AvatarSize.Xl)) {
            val image = avatars.avatar("f-ava", size).ready().image
            assertEquals("$size: the shorter side is the large bucket's", 192, minOf(image.width, image.height))
        }
        // Once per bucket, the whole file (no small copy of an avatar on the server).
        assertEquals(listOf("f-ava" to false, "f-ava" to false), asked.toList())
    }

    @Test
    fun aPictureSmallerThanItsBucketIsKeptAsItIs() = runBlocking<Unit> {
        val bytes = png(40, 40)
        val loader = AttachmentLoader({ _, _ -> bytes }, scope, maxSide = { 96 }, cover = true)
        val image = loader.image("f", false, null).ready().image
        assertEquals(40, image.width)
        assertEquals(40, image.height)
    }
}
