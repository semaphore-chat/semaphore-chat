// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.CommunityAddField
import app.semaphorechat.android.screens.CommunityAddStart
import app.semaphorechat.android.screens.CommunityAddState
import app.semaphorechat.android.screens.CommunityAddText
import app.semaphorechat.android.screens.InviteCheck
import app.semaphorechat.android.screens.JoinOutcome
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.semaphore.CoreException
import uniffi.semaphore.ErrorView
import uniffi.semaphore.InviteJoin
import uniffi.semaphore.InviteLink
import uniffi.semaphore.InvitePreview
import uniffi.semaphore.InvitePreviewView
import uniffi.semaphore.InviteSkipReason
import uniffi.semaphore.JoinedCommunity
import uniffi.semaphore.LoadState
import uniffi.semaphore.SkippedInviteCommunity
import uniffi.semaphore.ViewKey

/** CommunityAddStore's states over a fake core and fake rules: no library needed. */
class CommunityAddStoreTest {
    private class FakeBackend : CommunityAddBackend {
        var canCreate: Boolean? = true
        val previews = mutableMapOf<String, InvitePreviewView>()
        var retries = 0
        val created = mutableListOf<Pair<String, String?>>()
        var createFailure: CoreException? = null
        val accepted = mutableListOf<String>()
        var acceptResult = InviteJoin(emptyList(), emptyList())
        var acceptFailure: CoreException? = null

        override fun canCreateCommunity() = canCreate
        override fun invitePreview(code: String) = previews[code] ?: InvitePreviewView(LoadState.Loading, null, null)
        override fun retryFailed() {
            retries++
        }

        override suspend fun createCommunity(name: String, description: String?): String {
            createFailure?.let { throw it }
            created += name to description
            return "c-new"
        }

        override suspend fun acceptInvite(code: String): InviteJoin {
            acceptFailure?.let { throw it }
            accepted += code
            return acceptResult
        }
    }

    /** Short rules: a name of 2+; links are `link:CODE`, `other:` is another server's. */
    private object Rules : CommunityAddRules {
        override fun validate(name: String, description: String) = buildMap {
            if (name.trim().length < 2) put(CommunityAddField.Name, "short")
            if (description.length > 5) put(CommunityAddField.Description, "long")
        }

        override fun readInvite(input: String, server: String?): InviteLink = when {
            input.startsWith("link:") -> InviteLink.Code(input.removePrefix("link:"))
            input.startsWith("other:") -> InviteLink.WrongServer("other.example", server ?: "?")
            else -> InviteLink.NotALink
        }

        override fun wrongServer(link: String, server: String) = "for $link, not $server"
        override fun date(epochMs: Long) = "day $epochMs"
    }

    private val backend = FakeBackend()
    private val opened = mutableListOf<String>()
    private val store = CommunityAddStore(backend, CoroutineScope(Dispatchers.Unconfined), Rules).also {
        it.onOpenCommunity = { id -> opened += id }
        it.server = "chat.example.com"
    }

    private fun ready(code: String, maxUses: UInt? = 10u) {
        backend.previews[code] = InvitePreviewView(LoadState.Ready, InvitePreview(code, "alex", 3u, maxUses, 5L), null)
    }

    @Test
    fun thePlusOffersCreateOnlyToSomeoneWhoMay() {
        store.open(CommunityAddStart.Choose)
        assertEquals(CommunityAddState.Choose(canCreate = true), store.state.value)
        assertTrue(store.canCreate.value)

        backend.canCreate = null
        store.open(CommunityAddStart.Choose)
        assertEquals("hidden while the roles load", CommunityAddState.Choose(canCreate = false), store.state.value)
        store.chooseCreate()
        assertEquals("no Create to choose", CommunityAddState.Choose(canCreate = false), store.state.value)

        backend.canCreate = true
        store.refresh(setOf(ViewKey.InstancePermissions), requested = false, signedIn = true)
        assertEquals(CommunityAddState.Choose(canCreate = true), store.state.value)

        backend.canCreate = false
        store.open(CommunityAddStart.Create)
        assertEquals("a stale Create tap joins instead", CommunityAddState.Join(), store.state.value)
    }

    @Test
    fun createShowsErrorsAfterThePressThenOpensTheNewCommunity() {
        store.open(CommunityAddStart.Choose)
        store.chooseCreate()
        store.onName("a")
        assertTrue("no errors before Create", (store.state.value as CommunityAddState.Create).errors.isEmpty())
        store.create()
        assertEquals(setOf(CommunityAddField.Name), (store.state.value as CommunityAddState.Create).errors.keys)
        assertTrue(backend.created.isEmpty())

        store.onName("  Synth Club ")
        assertTrue("errors follow the typing", (store.state.value as CommunityAddState.Create).errors.isEmpty())
        store.onDescription("   ")
        store.create()
        assertEquals(listOf("Synth Club" to null), backend.created)
        assertNull(store.state.value)
        assertEquals(listOf("c-new"), opened)
    }

    @Test
    fun aRefusedCreateSaysWhyAndKeepsTheForm() {
        store.open(CommunityAddStart.Create)
        store.onName("Club")
        backend.createFailure = CoreException.Failed("Name taken")
        store.create()
        val form = store.state.value as CommunityAddState.Create
        assertEquals("Name taken", form.error)
        assertEquals("Club", form.name)
        assertEquals(false, form.busy)

        backend.createFailure = CoreException.Unavailable("creating")
        store.create()
        assertEquals(CommunityAddText.CREATE_FAILED, (store.state.value as CommunityAddState.Create).error)
        assertTrue(opened.isEmpty())
    }

    @Test
    fun backGoesToTheChoiceOnlyWhenItWasThere() {
        store.open(CommunityAddStart.Choose)
        store.chooseJoin()
        assertEquals(CommunityAddState.Join(canGoBack = true), store.state.value)
        store.back()
        assertEquals(CommunityAddState.Choose(canCreate = true), store.state.value)

        store.open(CommunityAddStart.Join)
        store.back()
        assertEquals("opened on the form: Back is the sheet's own", CommunityAddState.Join(), store.state.value)
    }

    @Test
    fun aPastedLinkIsReadThenCheckedThenJoined() {
        store.open(CommunityAddStart.Join)
        store.submitInvite()
        assertEquals(CommunityAddText.NOT_A_LINK, (store.state.value as CommunityAddState.Join).error)
        store.onInvite("other:abc")
        assertNull("typing clears the error", (store.state.value as CommunityAddState.Join).error)
        store.submitInvite()
        assertEquals("for other.example, not chat.example.com", (store.state.value as CommunityAddState.Join).error)

        store.onInvite("link:abc")
        store.submitInvite()
        assertEquals(InviteCheck.Loading, (store.state.value as CommunityAddState.Preview).check)
        store.join()
        assertTrue("no Join until the check is ready", backend.accepted.isEmpty())

        ready("abc")
        store.refresh(setOf(ViewKey.InvitePreview("abc")), requested = false, signedIn = true)
        assertEquals(
            InviteCheck.Ready("alex", "3 of 10 uses · Expires day 5"),
            (store.state.value as CommunityAddState.Preview).check,
        )

        store.back()
        assertEquals("Back puts the link in the field again", CommunityAddState.Join("link:abc"), store.state.value)
        store.submitInvite()
        backend.acceptResult = InviteJoin(listOf(JoinedCommunity("c-1", "One"), JoinedCommunity("c-2", "Two")), emptyList())
        store.join()
        assertEquals(listOf("abc"), backend.accepted)
        assertNull(store.state.value)
        assertEquals(listOf("c-1"), opened)
    }

    @Test
    fun anInvalidOrFailedCheckSaysSoAndRetries() {
        backend.previews["bad"] = InvitePreviewView(LoadState.Ready, null, "This invite has expired")
        store.openInvite("bad")
        assertEquals(InviteCheck.Invalid("This invite has expired"), (store.state.value as CommunityAddState.Preview).check)

        backend.previews["gone"] = InvitePreviewView(LoadState.Ready, null, null)
        store.openInvite("gone")
        assertEquals(InviteCheck.Invalid(CommunityAddText.INVALID), (store.state.value as CommunityAddState.Preview).check)

        backend.previews["net"] = InvitePreviewView(LoadState.Failed(ErrorView("NETWORK", "No connection", true, null)), null, null)
        store.openInvite("net")
        assertTrue((store.state.value as CommunityAddState.Preview).check is InviteCheck.Failed)
        ready("net")
        store.retry()
        assertEquals(1, backend.retries)
        assertTrue((store.state.value as CommunityAddState.Preview).check is InviteCheck.Ready)
    }

    @Test
    fun anInviteThatJoinsNothingSaysWhy() {
        ready("abc", maxUses = null)
        store.openInvite("abc")
        backend.acceptResult = InviteJoin(emptyList(), listOf(SkippedInviteCommunity("c-1", "Lumen", InviteSkipReason.ALREADY_MEMBER)))
        store.join()
        assertEquals(JoinOutcome.AlreadyMember("c-1", "Lumen"), (store.state.value as CommunityAddState.Preview).outcome)
        store.openCommunity("c-1")
        assertEquals(listOf("c-1"), opened)
        assertNull(store.state.value)

        store.openInvite("abc")
        backend.acceptResult = InviteJoin(emptyList(), listOf(SkippedInviteCommunity("c-2", "Den", InviteSkipReason.BANNED)))
        store.join()
        assertEquals(JoinOutcome.Refused(CommunityAddText.banned("Den")), (store.state.value as CommunityAddState.Preview).outcome)

        store.openInvite("abc")
        backend.acceptResult = InviteJoin(emptyList(), emptyList())
        store.join()
        assertEquals(JoinOutcome.Refused(CommunityAddText.NOTHING_TO_JOIN), (store.state.value as CommunityAddState.Preview).outcome)

        store.openInvite("abc")
        backend.acceptFailure = CoreException.Failed("Invite used up")
        store.join()
        val preview = store.state.value as CommunityAddState.Preview
        assertEquals("Invite used up", preview.error)
        assertEquals(false, preview.busy)
    }

    @Test
    fun signingOutClosesTheSheet() {
        store.open(CommunityAddStart.Choose)
        store.refresh(emptySet(), requested = false, signedIn = false)
        assertNull(store.state.value)
        assertEquals(false, store.canCreate.value)
    }
}
