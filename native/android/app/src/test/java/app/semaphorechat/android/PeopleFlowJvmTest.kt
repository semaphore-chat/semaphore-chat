// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.PickerMode
import app.semaphorechat.android.screens.LeavePhase
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SearchStatus
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.OsNotification
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * New message and the conversation's details (AppModel, the people stores and CoreStore over the
 * generated bindings and a host build of libsemaphore_mobile.so) against semaphore-fake-server's
 * showcase, as the sheets drive them: search (the reader left out), a 1:1 with someone new and with
 * someone you already talk to, a group, its details, Add people (members left out), and Leave.
 * native/scripts/android.sh passes the fake server.
 */
class PeopleFlowJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")

    private class MemorySecrets : SecretStore {
        val values = ConcurrentHashMap<String, String>()
        override fun load(key: String): String? = values[key]
        override fun save(key: String, value: String) {
            values[key] = value
        }
        override fun delete(key: String) {
            values.remove(key)
        }
    }

    private class MemoryLastCommunity : LastCommunity {
        val values = ConcurrentHashMap<String, String>()
        override fun get(server: String): String? = values[server]
        override fun set(server: String, communityId: String) {
            values[server] = communityId
        }
    }

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    /** Core's notifications as CoreStore hands them on: what was shown, and what was withdrawn. */
    private class RecordingNotifier : Notifier {
        val withdrawn = java.util.concurrent.CopyOnWriteArrayList<String>()

        override fun show(notification: OsNotification) = Unit

        override fun withdraw(tag: String) {
            withdrawn += tag
        }

        override fun withdrawRead(tag: String?, readUpToMs: Long?) = Unit
        override fun withdrawAll() = Unit
        override fun clearAll() = Unit
    }

    private val timeoutMs: Long = if (System.getenv("CI") == "true") 60_000 else 15_000

    private fun until(what: String, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    /** Types [query] into [store]'s box and waits for the answer (the debounce runs for real). */
    private fun search(store: PeoplePickerStore, query: String): List<String> {
        store.setQuery(query)
        until("the search for $query") { store.model.value.query == query && store.model.value.status == SearchStatus.Ready }
        return store.model.value.people.map { it.name }
    }

    private fun dmRows(store: CoreStore) = (store.inbox.state.value.dms as? Load.Ready)?.value.orEmpty()

    @Test
    fun searchCreateAddPeopleAndLeave() {
        assumeTrue("android.sh passes the fake server", server != null)
        val url = server!!
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-people").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM people test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val core = host.core()
        val notifier = RecordingNotifier()
        val store = CoreStore(core, scope, pipe.events, notifier)
        val model = AppModel(core, store, scope, MemoryLastCommunity(), host.lastServer())
        try {
            runBlocking { core.signIn(url, "me", "pw") }
            until("the signed-in Lounge") { (model.navigator.top as? Route.Community)?.id != null }
            model.openInbox()
            until("the inbox's DMs") { dmRows(store).size == 5 }
            val priya = dmRows(store).first { !it.isGroup && it.people.single().name == "pri" }

            // Search: the box is empty to begin with, a name finds its person, the reader is left out.
            val picker = model.newMessagePicker()
            assertEquals(SearchStatus.Idle, picker.model.value.status)
            assertEquals(listOf("noahbody"), search(picker, "noah"))
            assertEquals("a name that matches no one", emptyList<String>(), search(picker, "zzzz"))
            assertEquals("the reader (alexk) is never offered", emptyList<String>(), search(picker, "alexk"))
            assertEquals(listOf("noahbody"), search(picker, " noah "))

            // One new person: a 1:1 that opens over the inbox, so Back returns to the list.
            picker.toggle(picker.model.value.people.single())
            var created: String? = null
            picker.submit { created = it }
            until("the conversation created") { created != null }
            val noahDm = created!!
            model.createdDm(noahDm)
            assertEquals(listOf(Route.Inbox, Route.Dm(noahDm)), model.navigator.stack.value)
            until("the new conversation in the inbox") { dmRows(store).size == 6 && dmRows(store).any { it.id == noahDm } }
            val row = dmRows(store).first { it.id == noahDm }
            assertFalse(row.isGroup)
            assertEquals("noahbody", row.name)
            val chat = model.dmChat(noahDm)
            chat.open()
            until("the new conversation's first page") { chat.state.value.face == ChatFace.Ready }
            assertTrue("nothing said yet", chat.state.value.messages.isEmpty())
            chat.leave()
            assertTrue(model.back())
            assertEquals(Route.Inbox, model.navigator.top)
            picker.close()

            // Someone you already talk to: the server hands back that conversation, not a new one.
            val again = model.newMessagePicker()
            search(again, "pri")
            again.toggle(again.model.value.people.single())
            var existing: String? = null
            again.submit { existing = it }
            until("the existing conversation") { existing != null }
            assertEquals(priya.id, existing)
            again.close()
            until("no extra conversation") { dmRows(store).size == 6 }

            // Several: a group, listing the others and then the reader.
            val groupPicker = model.newMessagePicker()
            search(groupPicker, "mateo").single().let { assertEquals("mateo", it) }
            groupPicker.toggle(groupPicker.model.value.people.single())
            search(groupPicker, "zara")
            // The first pick stays while the query moves on.
            assertEquals(listOf("mateo"), groupPicker.model.value.selected.map { it.name })
            groupPicker.toggle(groupPicker.model.value.people.single())
            var group: String? = null
            groupPicker.submit { group = it }
            until("the group created") { group != null }
            val groupId = group!!
            groupPicker.close()
            until("the group in the inbox") { dmRows(store).any { it.id == groupId } }
            assertTrue(dmRows(store).first { it.id == groupId }.isGroup)

            // Its details: the others, then the reader.
            until("the group's row") { model.details(groupId) != null }
            val details = model.details(groupId)!!
            assertTrue(details.isGroup)
            assertEquals(listOf(false, false, true), details.members.map { it.you })
            assertEquals(setOf("mateo", "zara"), details.members.filter { !it.you }.map { it.name }.toSet())

            // Add people: the members are left out of the search, a new person joins.
            val adding = model.addPeoplePicker(groupId)
            assertEquals(PickerMode.AddPeople, adding.mode)
            assertEquals("a member is not offered again", emptyList<String>(), search(adding, "mateo"))
            assertEquals(listOf("noahbody"), search(adding, "noah"))
            adding.toggle(adding.model.value.people.single())
            var added: String? = null
            adding.submit { added = it }
            until("the people added") { added != null }
            assertEquals(groupId, added)
            adding.close()
            until("the group with four people") { model.details(groupId)?.members?.size == 4 }

            // A 1:1 can't grow: the server refuses, and the picker says so while keeping the pick.
            val refused = model.addPeoplePicker(noahDm)
            search(refused, "mateo")
            refused.toggle(refused.model.value.people.single())
            refused.submit { error("a 1:1 took a new member") }
            until("the refusal") { refused.model.value.error != null && !refused.model.value.submitting }
            assertEquals(1, refused.model.value.selected.size)
            refused.close()

            // Leave: over the group's conversation, behind its confirm; its row goes and Back is the inbox.
            model.openDm(groupId)
            val leave = model.leaveStore()
            leave.ask()
            assertEquals(LeavePhase.Confirming, leave.phase.value)
            leave.cancel()
            assertEquals(LeavePhase.Idle, leave.phase.value)
            assertEquals("cancel left nothing", 1, dmRows(store).count { it.id == groupId })
            leave.ask()
            notifier.withdrawn.clear()
            var left = false
            leave.confirm(groupId) {
                model.leftDm(groupId)
                left = true
            }
            until("the group left") { left }
            assertEquals(LeavePhase.Idle, leave.phase.value)
            assertEquals(listOf<Route>(Route.Inbox), model.navigator.stack.value)
            assertTrue("the left conversation's notification went", notifier.withdrawn.contains("dm:$groupId"))
            until("the group gone from the inbox") { dmRows(store).none { it.id == groupId } }
            assertTrue(store.session.value is SessionState.SignedIn)
        } finally {
            assertTrue(host.flush(2_000u))
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }
}
