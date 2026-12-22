// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChannelAdminItem
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PrivateMembersText
import app.semaphorechat.android.screens.PersonRow
import app.semaphorechat.android.screens.WebhookItem
import app.semaphorechat.android.screens.WebhookText
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceUntilIdle
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CoreException
import uniffi.semaphore.ViewKey

/** A private channel's Members and a text channel's Webhooks over a fake core. */
@OptIn(ExperimentalCoroutinesApi::class)
class ChannelAccessStoresTest {
    private enum class HeldRead { Members, Webhooks }

    private class FakeBackend : ChannelAccessBackend {
        val community = listOf(PersonRow("ada", "Ada", "@ada"), PersonRow("bob", "bob"), PersonRow("cy", "Cy", "@cyrus"))
        var members = mutableListOf(PersonRow("ada", "Ada", "@ada"))
        var hooks = mutableListOf(WebhookItem("w1", "CI"))
        var communityLoad: Load<List<PersonRow>>? = null
        var truncated = false
        var fails: String? = null
        var gate: CompletableDeferred<Unit>? = null
        var memberReads = 0
        var canRemove = true
        var hookReads = 0
        val added = mutableListOf<String>()
        var made = 0
        var heldRead: HeldRead? = null
        private val heldCalls = AtomicInteger(0)
        val firstHeld = CountDownLatch(1)
        val releaseHeld = CountDownLatch(1)
        val secondHeld = CountDownLatch(1)

        private fun <T> heldIf(kind: HeldRead, loading: T, ready: T): T {
            if (heldRead != kind) return ready
            return when (heldCalls.incrementAndGet()) {
                1 -> {
                    firstHeld.countDown()
                    if (!releaseHeld.await(HOLD_RELEASE_SECONDS, TimeUnit.SECONDS)) {
                        throw AssertionError("$kind: the held read was never released")
                    }
                    loading
                }
                2 -> {
                    secondHeld.countDown()
                    ready
                }
                else -> ready
            }
        }

        override fun privateMembers(channelId: String): Load<List<PersonRow>> {
            memberReads++
            return heldIf(HeldRead.Members, Load.Loading, Load.Ready(members.toList()))
        }
        override fun communityMembers(communityId: String) = CommunityPeople(communityLoad ?: Load.Ready(community), truncated)
        override suspend fun addPrivateMember(channelId: String, userId: String) {
            gate?.await()
            fails?.let { throw CoreException.Failed(it) }
            added += userId
            members += community.first { it.id == userId }
        }
        /** Core's remove: the row goes at once and comes back if the server refuses. */
        override suspend fun removePrivateMember(channelId: String, userId: String) {
            val index = members.indexOfFirst { it.id == userId }
            val removed = members.removeAt(index)
            gate?.await()
            fails?.let {
                members.add(index, removed)
                throw CoreException.Failed(it)
            }
        }
        override fun canRemoveMembers(communityId: String) = canRemove
        override fun webhooks(channelId: String): Load<List<WebhookItem>> {
            hookReads++
            return heldIf(HeldRead.Webhooks, Load.Loading, Load.Ready(hooks.toList()))
        }
        override suspend fun createWebhook(channelId: String, name: String, avatarUrl: String?): Pair<String, String> {
            gate?.await()
            fails?.let { throw CoreException.Failed(it) }
            made++
            hooks += WebhookItem("new$made", name)
            return "new$made" to "https://chat.example/api/webhooks/new$made/secret$made"
        }
        /** Core's delete: the row goes at once and comes back if the server refuses. */
        override suspend fun deleteWebhook(channelId: String, webhookId: String) {
            val index = hooks.indexOfFirst { it.id == webhookId }
            val removed = hooks.removeAt(index)
            gate?.await()
            fails?.let {
                hooks.add(index, removed)
                throw CoreException.Failed(it)
            }
        }
    }

    private val channel = ChannelAdminItem("p1", "secret", isPrivate = true)

    private fun TestScope.members(core: FakeBackend) = ChannelMembersStore("p1", "c1", core, this).also { it.read() }

    private fun TestScope.webhooks(core: FakeBackend) = WebhooksStore("t1", core, this).also { it.read() }

    private fun ids(load: Load<List<PersonRow>>) = (load as Load.Ready).value.map { it.id }

    @Test
    fun membersReadsOnItsChannelsAndItsCommunitysBursts() = runTest {
        val core = FakeBackend()
        val store = members(core)
        store.refresh(setOf(ViewKey.PrivateMembers("other"), ViewKey.Members("c2")), requested = false)
        assertEquals(1, core.memberReads)
        store.refresh(setOf(ViewKey.PrivateMembers("p1")), requested = false)
        store.refresh(setOf(ViewKey.Members("c1")), requested = false)
        store.refresh(emptySet(), requested = true)
        assertEquals(4, core.memberReads)
    }

    @Test
    fun theRemoveQuestionGoesWhenTheRightDoesAndConfirmingChecksItAgain() = runTest {
        val core = FakeBackend()
        val store = members(core)
        store.askRemove(PersonRow("ada", "Ada", "@ada"))
        assertEquals("ada", store.model.value.confirmRemove?.id)
        core.canRemove = false
        store.refresh(setOf(ViewKey.CommunityPermissions("c1")), requested = false)
        assertNull(store.model.value.confirmRemove)
        assertFalse(store.model.value.canRemove)
        // A question asked from a stale page still removes nothing.
        store.askRemove(PersonRow("ada", "Ada", "@ada"))
        store.confirmRemove()
        advanceUntilIdle()
        assertEquals(listOf("ada"), ids(store.model.value.members))
        assertNull(store.model.value.confirmRemove)
    }

    @Test
    fun candidatesAreTheCommunityLessTheMembersFilteredByTheQuery() = runTest {
        val core = FakeBackend()
        val store = members(core)
        val page = store.model.value.page(channel)
        assertEquals(listOf("ada"), ids(page.members))
        assertEquals(listOf("bob", "cy"), ids(page.candidates))
        store.setQuery("@cyr")
        assertEquals(listOf("cy"), ids(store.model.value.page(channel).candidates))
        store.setQuery("zed")
        assertEquals(emptyList<String>(), ids(store.model.value.page(channel).candidates))
    }

    @Test
    fun candidatesWaitForTheCommunityAndShowItsFailure() = runTest {
        val core = FakeBackend().apply { communityLoad = Load.Loading }
        val store = members(core)
        assertEquals(Load.Loading, store.model.value.page(channel).candidates)
        core.communityLoad = Load.Failed("No server")
        store.read()
        assertEquals(Load.Failed("No server"), store.model.value.page(channel).candidates)
    }

    @Test
    fun addingMarksThePersonUntilTheServerAnswersAndOnlyOnce() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = members(core)
        val bob = PersonRow("bob", "bob")
        store.add(bob)
        store.add(bob)
        runCurrent()
        assertEquals(setOf("bob"), store.model.value.adding)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertEquals(listOf("bob"), core.added)
        assertEquals(emptySet<String>(), store.model.value.adding)
        assertEquals(listOf("ada", "bob"), ids(store.model.value.members))
        assertEquals(listOf("cy"), ids(store.model.value.page(channel).candidates))
    }

    @Test
    fun aFailedAddShowsTheServersWords() = runTest {
        val core = FakeBackend().apply { fails = "User is not a member of this community" }
        val store = members(core)
        store.add(PersonRow("bob", "bob"))
        advanceUntilIdle()
        assertEquals("User is not a member of this community", store.model.value.addError)
        assertEquals(emptySet<String>(), store.model.value.adding)
    }

    @Test
    fun removeKeepsTheQuestionWhileCoreHasDroppedTheRowAndClosesItOnSuccess() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = members(core)
        val ada = PersonRow("ada", "Ada", "@ada")
        store.askRemove(ada)
        store.confirmRemove()
        runCurrent()
        // Core already took the row out: the question still names Ada, busy.
        assertEquals(ada, store.model.value.confirmRemove)
        assertTrue(store.model.value.removing)
        store.cancelRemove()
        store.askRemove(PersonRow("bob", "bob"))
        assertEquals(ada, store.model.value.confirmRemove)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertNull(store.model.value.confirmRemove)
        assertFalse(store.model.value.removing)
        assertEquals(emptyList<String>(), ids(store.model.value.members))
    }

    @Test
    fun aRefusedRemoveKeepsTheQuestionWithTheServersWordsAndTheRowComesBack() = runTest {
        val core = FakeBackend().apply { fails = "Missing permission" }
        val store = members(core)
        store.askRemove(PersonRow("ada", "Ada", "@ada"))
        store.confirmRemove()
        advanceUntilIdle()
        assertEquals("Missing permission", store.model.value.removeError)
        assertEquals("ada", store.model.value.confirmRemove?.id)
        assertEquals(listOf("ada"), ids(store.model.value.members))
    }

    @Test
    fun aRefusalWithoutWordsUsesTheFallback() = runTest {
        val core = FakeBackend().apply { fails = "" }
        val store = members(core)
        store.askRemove(PersonRow("ada", "Ada"))
        store.confirmRemove()
        advanceUntilIdle()
        assertEquals(PrivateMembersText.REMOVE_FAILED, store.model.value.removeError)
    }

    @Test
    fun webhooksReadOnlyOnTheirChannelsBursts() = runTest {
        val core = FakeBackend()
        val store = webhooks(core)
        store.refresh(setOf(ViewKey.Webhooks("other")), requested = false)
        assertEquals(1, core.hookReads)
        store.refresh(setOf(ViewKey.Webhooks("t1")), requested = false)
        assertEquals(2, core.hookReads)
    }

    @Test
    fun createChecksTheNameThenShowsTheUrlOnceAndClearsTheForm() = runTest {
        val core = FakeBackend()
        val store = webhooks(core)
        store.setName("   ")
        store.create()
        assertEquals(WebhookText.NAME_EMPTY, store.model.value.draft.nameError)
        assertEquals(0, core.made)
        store.setName(" Deploys ")
        store.create()
        advanceUntilIdle()
        val state = store.model.value
        assertEquals("Deploys", state.secret?.name)
        assertEquals("https://chat.example/api/webhooks/new1/secret1", state.secret?.url)
        assertEquals("", state.draft.name)
        assertTrue(state.page(channel).unsaved)
        assertEquals(listOf("w1", "new1"), (state.webhooks as Load.Ready).value.map { it.id })
    }

    @Test
    fun aFailedCreateKeepsTheFormWithTheServersWords() = runTest {
        val core = FakeBackend().apply { fails = "Webhooks are only for text channels" }
        val store = webhooks(core)
        store.setName("Deploys")
        store.create()
        advanceUntilIdle()
        assertEquals("Webhooks are only for text channels", store.model.value.createError)
        assertEquals("Deploys", store.model.value.draft.name)
        assertNull(store.model.value.secret)
    }

    @Test
    fun doneAndBackAskFirstUntilTheUrlIsCopied() = runTest {
        val core = FakeBackend()
        val store = webhooks(core)
        store.setName("Deploys")
        store.create()
        advanceUntilIdle()
        // Done, not copied: the question; Cancel keeps the URL.
        store.done()
        assertTrue(store.model.value.confirmClose)
        store.cancelClose()
        assertTrue(store.model.value.secret != null)
        // Back, not copied: the question, and "Close anyway" leaves.
        assertFalse(store.leave())
        assertTrue(store.model.value.confirmClose)
        assertTrue(store.confirmClose())
        assertNull(store.model.value.secret)
        // With nothing to lose, Back goes at once.
        assertTrue(store.leave())
    }

    @Test
    fun closeAnywayFromDoneStaysOnThePage() = runTest {
        val store = webhooks(FakeBackend())
        store.setName("Deploys")
        store.create()
        advanceUntilIdle()
        store.done()
        assertFalse(store.confirmClose())
        assertNull(store.model.value.secret)
    }

    @Test
    fun theCommunitysCapReachesThePage() = runTest {
        val core = FakeBackend().apply { truncated = true }
        val store = members(core)
        assertTrue(store.model.value.page(channel).truncated)
        core.truncated = false
        store.read()
        assertFalse(store.model.value.page(channel).truncated)
    }

    @Test
    fun backDuringACreateWaitsForTheUrlThenAsks() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = webhooks(core)
        store.setName("Deploys")
        store.create()
        runCurrent()
        // On its way: the page counts as unsaved, and Back doesn't leave (the URL would be lost).
        assertTrue(store.model.value.page(channel).unsaved)
        assertFalse(store.leave())
        assertFalse(store.model.value.confirmClose)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        // The URL landed: the question, and "Close anyway" leaves.
        assertEquals("Deploys", store.model.value.secret?.name)
        assertTrue(store.model.value.confirmClose)
        assertTrue(store.confirmClose())
    }

    @Test
    fun backDuringACreateThatFailsStaysWithTheError() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred(); fails = "Webhooks can only be created for text channels" }
        val store = webhooks(core)
        store.setName("Deploys")
        store.create()
        runCurrent()
        assertFalse(store.leave())
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertFalse(store.model.value.confirmClose)
        assertEquals("Webhooks can only be created for text channels", store.model.value.createError)
        assertTrue(store.leave())
    }

    @Test
    fun aCopiedUrlClosesOnDoneWithoutAQuestion() = runTest {
        val store = webhooks(FakeBackend())
        store.setName("Deploys")
        store.create()
        advanceUntilIdle()
        store.copied()
        assertTrue(store.leave())
        store.done()
        assertFalse(store.model.value.confirmClose)
        assertNull(store.model.value.secret)
    }

    @Test
    fun deleteHoldsTheQuestionUntilTheServerAnswers() = runTest {
        val core = FakeBackend().apply { gate = CompletableDeferred() }
        val store = webhooks(core)
        val ci = WebhookItem("w1", "CI")
        store.askDelete(ci)
        store.confirmDelete()
        runCurrent()
        assertEquals(ci, store.model.value.confirmDelete)
        assertTrue(store.model.value.deleting)
        store.cancelDelete()
        assertEquals(ci, store.model.value.confirmDelete)
        core.gate!!.complete(Unit)
        advanceUntilIdle()
        assertNull(store.model.value.confirmDelete)
        assertEquals(emptyList<WebhookItem>(), (store.model.value.webhooks as Load.Ready).value)
    }

    @Test
    fun aRefusedDeleteShowsTheServersWordsAndTheRowComesBack() = runTest {
        val core = FakeBackend().apply { fails = "Webhook not found" }
        val store = webhooks(core)
        store.askDelete(WebhookItem("w1", "CI"))
        store.confirmDelete()
        advanceUntilIdle()
        assertEquals("Webhook not found", store.model.value.deleteError)
        assertFalse(store.model.value.deleting)
        assertEquals(listOf("w1"), (store.model.value.webhooks as Load.Ready).value.map { it.id })
    }

    /** Without the read lock the second read stores Ready first, then the stale Loading overwrites it. */
    private fun aLateReadDoesNotOverwriteANewerOne(
        core: FakeBackend,
        snapshotReady: () -> Boolean,
        firstRead: () -> Unit,
        secondRead: () -> Unit,
    ) {
        val firstFailure = AtomicReference<Throwable?>()
        val secondFailure = AtomicReference<Throwable?>()
        val first = Thread({
            try {
                firstRead()
            } catch (failure: Throwable) {
                firstFailure.set(failure)
            }
        }, "access-first-read")
        val second = Thread({
            try {
                secondRead()
            } catch (failure: Throwable) {
                secondFailure.set(failure)
            }
        }, "access-second-read")
        try {
            first.start()
            assertTrue(
                "the first read never took its Loading snapshot",
                core.firstHeld.await(HOLD_RELEASE_SECONDS, TimeUnit.SECONDS),
            )
            second.start()
            if (core.secondHeld.await(SECOND_READ_WAIT_MS, TimeUnit.MILLISECONDS)) {
                second.join(HOLD_RELEASE_SECONDS * 1000)
                assertFalse("the second read did not finish", second.isAlive)
            }
        } finally {
            core.releaseHeld.countDown()
        }
        first.join(HOLD_RELEASE_SECONDS * 1000)
        assertFalse("the first read did not finish", first.isAlive)
        second.join(HOLD_RELEASE_SECONDS * 1000)
        assertFalse("the second read did not finish", second.isAlive)
        firstFailure.get()?.let { throw AssertionError("the first read failed", it) }
        secondFailure.get()?.let { throw AssertionError("the second read failed", it) }
        assertTrue("the older Loading snapshot overwrote the newer Ready one", snapshotReady())
    }

    @Test
    fun aLateMembersReadDoesNotOverwriteANewerOne() = runTest {
        val core = FakeBackend().apply { heldRead = HeldRead.Members }
        val store = ChannelMembersStore("p1", "c1", core, this)
        aLateReadDoesNotOverwriteANewerOne(
            core,
            { store.model.value.members is Load.Ready },
            { store.read() },
            { store.refresh(emptySet(), requested = true) },
        )
    }

    @Test
    fun aLateWebhooksReadDoesNotOverwriteANewerOne() = runTest {
        val core = FakeBackend().apply { heldRead = HeldRead.Webhooks }
        val store = WebhooksStore("t1", core, this)
        aLateReadDoesNotOverwriteANewerOne(
            core,
            { store.model.value.webhooks is Load.Ready },
            { store.read() },
            { store.refresh(emptySet(), requested = true) },
        )
    }

    private companion object {
        const val HOLD_RELEASE_SECONDS = 10L
        const val SECOND_READ_WAIT_MS = 500L
    }
}
