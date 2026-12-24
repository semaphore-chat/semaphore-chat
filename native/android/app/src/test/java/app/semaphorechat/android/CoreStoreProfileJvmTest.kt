// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ProfileCard
import app.semaphorechat.android.screens.ProfileState
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.ErrorView
import uniffi.semaphore.LoadState
import uniffi.semaphore.Profile
import uniffi.semaphore.ProfileView
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.UserView
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WallClock

/** CoreStore's profiles: core's `ProfileView` as the sheet shows it, and kept current. */
class CoreStoreProfileJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private fun until(what: String, timeoutMs: Long = 15_000, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    private fun failed(code: String) = LoadState.Failed(ErrorView(code, "$code (500): it broke", retryable = true, retryAfterMs = null))

    private fun profile(name: String?, isMe: Boolean = false) = Profile(
        UserView("u-ann", "ann", name, "f-avatar"),
        bio = "Hello",
        status = "",
        bannerFileId = "f-banner",
        isMe = isMe,
    )

    @Test
    fun aCachedProfileShowsWhateverTheLoadState() {
        val expected = ProfileState.Ready(
            ProfileCard("u-ann", "Ann", "ann", avatarFileId = "f-avatar", bannerFileId = "f-banner", status = null, bio = "Hello"),
        )
        assertEquals(expected, CoreStore.profileOf(ProfileView(LoadState.Ready, profile("Ann"))))
        // Offline, or a refetch that failed: the last copy stands.
        assertEquals(expected, CoreStore.profileOf(ProfileView(failed("CLIENT_UNREACHABLE"), profile("Ann"))))
        assertEquals(expected, CoreStore.profileOf(ProfileView(LoadState.Loading, profile("Ann"))))
    }

    @Test
    fun aBlankDisplayNameFallsBackToTheUsernameAndIsMeCarries() {
        val state = CoreStore.profileOf(ProfileView(LoadState.Ready, profile(" ", isMe = true))) as ProfileState.Ready
        assertEquals("ann", state.card.name)
        assertTrue(state.card.isMe)
    }

    @Test
    fun withNothingCachedTheLoadStateDecides() {
        assertEquals(ProfileState.Loading, CoreStore.profileOf(ProfileView(LoadState.Loading, null)))
        assertEquals(ProfileState.NotFound, CoreStore.profileOf(ProfileView(failed("NOT_FOUND"), null)))
        assertEquals(ProfileState.NotFound, CoreStore.profileOf(ProfileView(LoadState.Ready, null)))
        assertTrue(CoreStore.profileOf(ProfileView(failed("INTERNAL_ERROR"), null)) is ProfileState.Failed)
    }

    @Test
    fun aWatchedProfileFollowsItsViewAndResetsOnSignOut() {
        val pipe = EventPipe()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val session = AtomicReference<SessionState>(SessionState.SignedIn(UserView("u-me", "me", null, null)))
        val view = AtomicReference(ProfileView(LoadState.Loading, null))
        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun session(): SessionState = session.get()
            override fun loadState(view: ViewKey): LoadState = LoadState.Ready
            override fun profile(userId: String): ProfileView = view.get()
        }
        val store = CoreStore(core, scope, pipe.events)
        try {
            val watched = store.watchProfile("u-ann")
            assertEquals(ProfileState.Loading, watched.value)

            view.set(ProfileView(LoadState.Ready, profile("Ann")))
            pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Profile("u-ann")))
            until("the profile") { (watched.value as? ProfileState.Ready)?.card?.name == "Ann" }

            // Their name changed: their view says so.
            view.set(ProfileView(LoadState.Ready, profile("Ann Lee")))
            pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Profile("u-ann")))
            until("the new name") { (watched.value as? ProfileState.Ready)?.card?.name == "Ann Lee" }

            // Signed out: the profile is the old account's view of them.
            session.set(SessionState.SignedOut)
            pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Session))
            until("the reset") { watched.value == ProfileState.Loading }
        } finally {
            pipe.close()
            scope.cancel()
        }
    }

    @Test
    fun aForgottenProfileIsNotReadAgain() {
        val pipe = EventPipe()
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val session = AtomicReference<SessionState>(SessionState.SignedIn(UserView("u-me", "me", null, null)))
        val reads = java.util.concurrent.ConcurrentHashMap<String, java.util.concurrent.atomic.AtomicInteger>()
        val bo = AtomicReference(ProfileView(LoadState.Ready, profile("Bo")))
        val core = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
            override fun session(): SessionState = session.get()
            override fun loadState(view: ViewKey): LoadState = LoadState.Ready
            override fun profile(userId: String): ProfileView {
                reads.getOrPut(userId) { java.util.concurrent.atomic.AtomicInteger() }.incrementAndGet()
                // A failed profile: re-read on every burst while it is watched.
                return if (userId == "u-ann") ProfileView(failed("INTERNAL_ERROR"), null) else bo.get()
            }
        }
        val store = CoreStore(core, scope, pipe.events)
        try {
            store.watchProfile("u-ann")
            val watchedBo = store.watchProfile("u-bo")
            // A second watcher of Bo (Settings' card beside the sheet) leaving keeps Bo watched.
            store.watchProfile("u-bo")
            store.forgetProfile("u-bo")
            until("both read on the collector") { (reads["u-ann"]?.get() ?: 0) >= 2 && (reads["u-bo"]?.get() ?: 0) >= 2 }
            store.forgetProfile("u-ann")
            // The start's burst may still be reading Ann. Bo's first change can show in that same
            // burst; the second, made after it, only in a later one, begun when Ann was forgotten.
            for (name in listOf("Bo Two", "Bo Three")) {
                bo.set(ProfileView(LoadState.Ready, profile(name)))
                pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Profile("u-bo")))
                until(name) { (watchedBo.value as? ProfileState.Ready)?.card?.name == name }
            }
            val annReads = reads.getValue("u-ann").get()
            // A burst that reaches every watched profile: Bo's change lands, Ann is not read.
            bo.set(ProfileView(LoadState.Ready, profile("Bo Four")))
            pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Profile("u-ann")))
            pipe.onEvent(CoreEvent.ViewChanged(ViewKey.Profile("u-bo")))
            until("Bo's change") { (watchedBo.value as? ProfileState.Ready)?.card?.name == "Bo Four" }
            assertEquals(annReads, reads.getValue("u-ann").get())
        } finally {
            pipe.close()
            scope.cancel()
        }
    }
}
