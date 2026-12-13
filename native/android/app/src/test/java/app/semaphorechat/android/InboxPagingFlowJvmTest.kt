// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.MentionAction
import app.semaphorechat.android.screens.MentionItem
import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * The inbox's Mentions against semaphore-fake-server (#1180): more mentions than one page, read
 * page by page to the end with a failed page and its Try again on the way; then one dismissed (gone
 * from core's list too), one refused dismiss that keeps the row, and one marked read, each from
 * its options sheet.
 */
class InboxPagingFlowJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")
    private val authorId: String? = System.getProperty("semaphore.authorId")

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

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private fun until(what: String, timeoutMs: Long = 15_000, condition: () -> Boolean) {
        val deadline = System.nanoTime() + timeoutMs * 1_000_000
        while (!condition()) {
            check(System.nanoTime() < deadline) { "timed out waiting for $what" }
            Thread.sleep(10)
        }
    }

    private fun control(name: String, body: String) {
        val connection = URI("$server/__control/$name").toURL().openConnection() as HttpURLConnection
        connection.requestMethod = "POST"
        connection.doOutput = true
        connection.setRequestProperty("Content-Type", "application/json")
        connection.outputStream.use { it.write(body.toByteArray()) }
        assertEquals("$name answered", 200, connection.responseCode)
        connection.disconnect()
    }

    @Test
    fun mentionsPageToTheEndAndOneCanBeDismissedOrMarkedRead() {
        assumeTrue("android.sh passes the fake server", server != null && authorId != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(
                    dataDir = Files.createTempDirectory("semaphore-inbox-paging").toFile().path,
                    userAgent = "Semaphore-Android/0.0.0 (JVM test)",
                    deviceName = "JVM inbox paging test",
                    appVersion = "0.0.0",
                ),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val core = host.core()
            val store = CoreStore(core, scope, pipe.events)
            runBlocking { core.signIn(server!!, "me", "pw") }
            until("sign-in and the socket") {
                core.session() is SessionState.SignedIn && core.connection() == ConnectionState.CONNECTED
            }
            val me = (core.session() as SessionState.SignedIn).me.id
            until("the channels listed") { core.communities().any { c -> core.channels(c.id).any { it.name == "clips" } } }
            val clips = core.communities().flatMap { core.channels(it.id) }.first { it.name == "clips" }.id

            // More than a page (50) of mentions, made before the inbox first reads the list. Not
            // broadcast: the first read fetches them, so core's first page is a full one.
            // Zero-padded, so no text is part of another; the mention's own span joins the words.
            val seeded = (1..SEEDED).map { "paging mention %03d".format(it) }
            for (text in seeded) {
                control("advance_clock", """{"ms":1}""")
                control(
                    "post_as",
                    """{"channelId":"$clips","authorId":"$authorId","text":"$text","broadcast":false,"mentionUserId":"$me"}""",
                )
            }

            val inbox = store.inbox
            fun mentions(): List<MentionItem> = (inbox.state.value.mentions as? Load.Ready)?.value.orEmpty()
            store.watchInbox()
            until("the first page") { mentions().isNotEmpty() && inbox.state.value.hasMore }
            val firstPage = mentions().size

            // A page refused once: its words, until Try again, which reads it.
            control("fail_route", """{"operationId":"NotificationsController_getNotifications","status":503,"code":"UNAVAILABLE"}""")
            inbox.loadMore()
            until("the failed page") { inbox.state.value.moreFailed != null }
            assertFalse(inbox.state.value.loadingMore)
            inbox.loadMore()
            until("the next page") { mentions().size > firstPage && !inbox.state.value.loadingMore }
            assertEquals(null, inbox.state.value.moreFailed)

            // The rest, page by page, to the end.
            var pages = 0
            while (inbox.state.value.hasMore) {
                check(pages++ < MAX_PAGES) { "never reached the end" }
                inbox.loadMore()
                until("page $pages") { !inbox.state.value.loadingMore }
                check(inbox.state.value.moreFailed == null) { "page $pages failed: ${inbox.state.value.moreFailed}" }
            }
            val all = mentions()
            assertEquals("each mention once", all.size, all.map { it.id }.toSet().size)
            fun seededRow(text: String) = all.single { text in it.preview }
            for (text in seeded) seededRow(text)

            // Dismiss from the sheet: gone from the list and from core's.
            val dismissed = seededRow(seeded[0])
            inbox.openOptions(dismissed.id)
            inbox.dismiss(dismissed.id)
            until("the dismissed mention gone") { mentions().none { it.id == dismissed.id } && inbox.state.value.options == null }
            assertTrue(core.notifications().rows.none { it.id == dismissed.id })

            // A refused dismiss: the server's words in the sheet, and the row stays.
            val kept = seededRow(seeded[1])
            control("fail_route", """{"operationId":"NotificationsController_dismissNotification","status":403,"code":"FORBIDDEN"}""")
            inbox.openOptions(kept.id)
            inbox.dismiss(kept.id)
            until("the refusal") { inbox.state.value.options?.failed == MentionAction.Dismiss }
            assertNotNull(inbox.state.value.options?.error)
            assertTrue(mentions().any { it.id == kept.id })
            inbox.closeOptions()

            // Mark as read from the sheet.
            val unread = seededRow(seeded[2])
            assertFalse(unread.read)
            inbox.openOptions(unread.id)
            inbox.markRead(unread.id)
            until("the mention read") { mentions().first { it.id == unread.id }.read && inbox.state.value.options == null }

            // The fake server is shared by the run's later tests: the seeded mentions go again.
            runBlocking {
                for (row in all) if (seeded.any { it in row.preview } && row.id != dismissed.id) core.dismissNotification(row.id)
            }
        } finally {
            scope.cancel()
            pipe.close()
            host.shutdown()
        }
    }

    private companion object {
        const val SEEDED = 60
        const val MAX_PAGES = 20
    }
}
