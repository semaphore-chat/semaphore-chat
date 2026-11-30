// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.chat.EmojiCell
import app.semaphorechat.android.kit.chat.emojiSections
import app.semaphorechat.android.kit.chat.insertText
import app.semaphorechat.android.kit.chat.reactionKey
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatMessage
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
import uniffi.semaphore.Conversation
import uniffi.semaphore.SessionState
import uniffi.semaphore.ViewKey
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * The emoji picker's data and a reaction made through it (ConversationStore over the generated
 * bindings and a host build of libsemaphore_mobile.so) against semaphore-fake-server: the
 * community's emoji come first, a built-in pick and a community pick each toggle a reaction whose
 * chip is named and (for the community's) carries its image, and the emoji a pick inserts in the
 * composer is the character or `:name:`. native/scripts/android.sh passes the server.
 */
class EmojiPickerFlowJvmTest {
    private val server: String? = System.getProperty("semaphore.fakeServer")
    private val channelId: String? = System.getProperty("semaphore.channelId")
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

    private fun words(message: ChatMessage) = message.pieces.joinToString("") { it.text }

    @Test
    fun reactsThroughThePickerWithABuiltInAndACommunityEmoji() {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null && authorId != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-emoji").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM emoji test", "0.0.0"),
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
            until("sign-in and the socket") { core.session() is SessionState.SignedIn && core.connection() == ConnectionState.CONNECTED }
            until("the channel listed") { core.communities().any { c -> core.channels(c.id).any { it.id == channelId } } }
            val communityId = core.communities().first { c -> core.channels(c.id).any { it.id == channelId } }.id
            val chat = store.conversation(Conversation.Channel(channelId!!), communityId)
            chat.open()
            until("the first page") { chat.state.value.face == ChatFace.Ready }
            val picker = chat.emoji

            // The categories come from core, whole.
            assertTrue("categories: ${picker.categories.map { it.name }}", picker.categories.size >= 5)
            assertTrue(picker.categories.all { it.emoji.isNotEmpty() })

            // The community's emoji are read from the server after the first look: wait for them.
            until("the community's emoji") { emojiSections(picker, "").firstOrNull()?.id == "custom" }
            val sections = emojiSections(picker, "")
            val slugs = picker.categories.map { it.name.lowercase().replace(Regex("[^a-z0-9]+"), "-").trim('-') }
            assertEquals("custom first, then the categories in core's order", listOf("custom") + slugs, sections.map { it.id })
            val party = sections.first().cells.filterIsInstance<EmojiCell.Custom>().first { it.name == "party" }
            assertTrue("the custom emoji draws from a file", party.fileId.isNotEmpty())

            // Core also fires `Mentionables` for member searches: a refresh carrying the same emoji
            // list must not redraw the reactions or read the picker again (the version stays put).
            val mentionables = setOf(ViewKey.Mentionables(communityId))
            chat.refresh(ConnectionState.CONNECTED, mentionables)
            val settledVersion = picker.version.value
            chat.refresh(ConnectionState.CONNECTED, mentionables)
            assertEquals("an unchanged emoji list does not bump the version", settledVersion, picker.version.value)

            // A search finds a built-in by its name, with its label for a screen reader.
            val thumbs = emojiSections(picker, "thumbs up").flatMap { it.cells }.filterIsInstance<EmojiCell.Unicode>().first { it.emoji == "👍" }
            assertEquals("thumbs up", thumbs.label)
            // And the community's emoji by its name, ahead of the built-ins.
            assertEquals("party", emojiSections(picker, "party").first().cells.first().label)

            control("advance_clock", """{"ms":1}""")
            control("post_as", """{"channelId":"$channelId","authorId":"$authorId","text":"Pick for this","broadcast":true}""")
            fun theirs() = chat.state.value.messages.lastOrNull { words(it) == "Pick for this" }
            until("their message") { theirs() != null }
            val target = theirs()!!

            // React with the built-in pick: the chip is named by core's label.
            chat.react(target.id!!, thumbs.reactionKey())
            until("my thumbs up") { theirs()!!.reactions.any { it.key == "👍" && it.mine && it.count == 1 } }
            assertEquals("thumbs up", theirs()!!.reactions.single { it.key == "👍" }.label)
            until("settled") { chat.state.value.messages.none { m -> m.reactions.any { it.busy } } }

            // React with the community's emoji: the key is custom:<id>, and the chip draws its image.
            chat.react(target.id!!, party.reactionKey())
            until("my party reaction") { theirs()!!.reactions.any { it.key == party.reactionKey() && it.mine } }
            val chip = theirs()!!.reactions.single { it.key == party.reactionKey() }
            assertEquals("party", chip.label)
            assertEquals(party.fileId, chip.customFileId)
            until("settled again") { chat.state.value.messages.none { m -> m.reactions.any { it.busy } } }

            // The same pick again takes it back (a toggle).
            chat.react(target.id!!, party.reactionKey())
            until("party gone") { theirs()!!.reactions.none { it.key == party.reactionKey() } }
            assertFalse(theirs()!!.reactions.any { it.key == party.reactionKey() })
            assertNotNull(theirs()!!.reactions.singleOrNull { it.key == "👍" })

            // What the composer inserts.
            assertEquals("👍", thumbs.insertText())
            assertEquals(":party:", party.insertText())
        } finally {
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }
}
