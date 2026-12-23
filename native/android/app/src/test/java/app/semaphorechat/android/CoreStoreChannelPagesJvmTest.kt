// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChannelPage
import app.semaphorechat.android.screens.CommunitySection
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PersonRow
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.WebhookItem
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test
import uniffi.semaphore.AccessDraft
import uniffi.semaphore.AccessTexts
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.OverrideState
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.WallClock

/** CoreStore keeps a Members, Webhooks or Permissions page's store only while its route is on the stack: a webhook's URL goes with the page. */
class CoreStoreChannelPagesJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private object Access : ChannelAccessBackend {
        override fun privateMembers(channelId: String): Load<List<PersonRow>> = Load.Ready(emptyList())
        override fun communityMembers(communityId: String) = CommunityPeople(Load.Ready(emptyList()))
        override suspend fun addPrivateMember(channelId: String, userId: String) = Unit
        override suspend fun removePrivateMember(channelId: String, userId: String) = Unit
        override fun canRemoveMembers(communityId: String) = true
        override fun webhooks(channelId: String): Load<List<WebhookItem>> = Load.Ready(listOf(WebhookItem("w1", "CI")))
        override suspend fun createWebhook(channelId: String, name: String, avatarUrl: String?) = "w2" to "https://chat.example/api/webhooks/w2/secret"
        override suspend fun deleteWebhook(channelId: String, webhookId: String) = Unit
    }

    private object Permissions : ChannelPermissionsBackend {
        override fun read(communityId: String, channelId: String) = PermissionsRead(Load.Loading)
        override fun texts() = AccessTexts("", "", "", "")
        override fun preview(draft: AccessDraft) = error("no draft")
        override fun matrix(draft: AccessDraft, roleId: String?) = error("no draft")
        override fun rebase(draft: AccessDraft) = draft
        override fun setOverride(draft: AccessDraft, roleId: String?, action: String, state: OverrideState) = draft
        override fun clear(draft: AccessDraft, roleId: String?) = draft
        override fun allowAbove(draft: AccessDraft, roleId: String, action: String) = draft
        override fun setView(draft: AccessDraft, roleId: String, on: Boolean) = draft
        override fun retry(channelId: String) = Unit
        override suspend fun save(draft: AccessDraft) = Unit
    }

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + 15_000_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    @Test
    fun aPoppedWebhooksPageTakesItsUrlAndQuestionWithIt() {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val store = CoreStore(SemaphoreCore(Clock, Quiet), scope, EventPipe().events, channelAccess = { Access }, channelPermissions = { Permissions })
        try {
            val base = listOf(Route.Community("c1"), Route.CommunitySettings("c1", CommunitySection.Channels))
            val webhooksPage = Route.ChannelSettings("c1", "t1", ChannelPage.Webhooks)
            var stack = base + webhooksPage
            val first = store.webhooks("t1")
            first.setName("Deploys")
            first.create()
            until("the URL") { first.model.value.secret != null }
            first.askDelete(WebhookItem("w1", "CI"))
            // Still on the stack: the same store, URL and all.
            store.keepChannelPages { stack }
            assertSame(first, store.webhooks("t1"))
            // Popped and pruned: a page opened again starts clean.
            stack = base
            store.keepChannelPages { stack }
            stack = base + webhooksPage
            val again = store.webhooks("t1")
            assertNotSame(first, again)
            assertNull(again.model.value.secret)
            assertNull(again.model.value.confirmDelete)
            assertEquals(listOf("w1"), (again.model.value.webhooks as Load.Ready).value.map { it.id })
            // Members' pages are pruned by their own route.
            val members = store.channelMembers("c1", "p1")
            store.keepChannelPages { stack }
            assertNotSame(members, store.channelMembers("c1", "p1"))
            // A Permissions page keeps its unsaved choice while on the stack, and only then.
            val permissionsPage = Route.ChannelSettings("c1", "t1", ChannelPage.Permissions)
            val permissions = store.permissionsPage("c1", "t1")
            permissions.pick(PresetCard.ReadOnly)
            stack = base + permissionsPage
            store.keepChannelPages { stack }
            assertSame(permissions, store.permissionsPage("c1", "t1"))
            assertEquals(PresetCard.ReadOnly, permissions.model.value.draft?.card)
            stack = base
            store.keepChannelPages { stack }
            assertNull(store.permissionsPage("c1", "t1").model.value.draft)
        } finally {
            scope.cancel()
        }
    }
}
