// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatMessage
import app.semaphorechat.android.screens.ComposerMode
import app.semaphorechat.android.screens.MessageActionText
import app.semaphorechat.android.screens.MessageState
import app.semaphorechat.android.screens.messageActions
import java.net.HttpURLConnection
import java.net.URI
import java.nio.file.Files
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import uniffi.semaphore.ConnectionState
import uniffi.semaphore.Conversation
import uniffi.semaphore.ChannelKind
import uniffi.semaphore.CoreException
import uniffi.semaphore.MentionCandidate
import uniffi.semaphore.MentionKind
import uniffi.semaphore.MessageDraft
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.SessionState
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.SecretStore
import uniffi.semaphore_mobile.start

/**
 * Reply and Edit as composer modes (ComposerStore and ConversationStore over the generated
 * bindings and a host build of libsemaphore_mobile.so) against semaphore-fake-server: a reply
 * carries `replyToId` and the confirmed row quotes the message; the reply stays with the
 * conversation's composer; an edit puts the draft (and the reply, and the files) aside and brings
 * them back; an edit keeps its mention's id; unchanged words save nothing; a second tap on Save
 * sends nothing; a blank edit can't be saved; a refused edit puts the row back, says so, and
 * reopens the edit in an empty composer. native/scripts/android.sh passes the server.
 */
class ComposerModesFlowJvmTest {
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
    fun repliesAndEditsFromTheComposer() {
        assumeTrue("android.sh passes the fake server", server != null && channelId != null && authorId != null)
        val pipe = EventPipe()
        val host = runBlocking {
            start(
                MobileConfig(Files.createTempDirectory("semaphore-modes").toFile().path, "Semaphore-Android/0.0.0 (JVM test)", "JVM modes test", "0.0.0"),
                MemorySecrets(),
                Clock,
                pipe,
                null,
            )
        }
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        try {
            val core = host.core()
            var refuseEdits = false
            var refuseCode = "MESSAGE_TOO_LONG"
            // While set, a save waits for it: the reader types on before the server answers.
            var holdEdits: CompletableDeferred<Unit>? = null
            val editCalls = AtomicInteger()
            val editFailures = AtomicInteger()
            val gated = object : SemaphoreCoreInterface by core {
                override suspend fun editMessage(messageId: String, draft: MessageDraft, keepAttachmentIds: List<String>?) {
                    editCalls.incrementAndGet()
                    holdEdits?.await()
                    if (refuseEdits) throw CoreException.Refused(refuseCode, TOO_LONG)
                    core.editMessage(messageId, draft, keepAttachmentIds)
                }
            }
            val store = CoreStore(gated, scope, pipe.events)
            // As the sign-in screen does: the probe brings the server's settings (its message limit).
            runBlocking {
                core.probeServer(server!!)
                core.signIn(server!!, "me", "pw")
            }
            until("sign-in and the socket") { core.session() is SessionState.SignedIn && core.connection() == ConnectionState.CONNECTED }
            until("the channel listed") { core.communities().any { c -> core.channels(c.id).any { it.id == channelId } } }
            val communityId = core.communities().first { c -> core.channels(c.id).any { it.id == channelId } }.id
            val chat = store.conversation(Conversation.Channel(channelId!!), communityId)
            chat.open()
            until("the first page") { chat.state.value.face == ChatFace.Ready }
            // The composer on its own clock (Save's double-tap window), wired as CoreStore wires its own.
            var now = 1_000_000L
            val composer = ComposerStore(
                Conversation.Channel(channelId),
                communityId,
                channelId,
                gated,
                scope,
                onEditFailed = { reason -> editFailures.incrementAndGet(); chat.showProblem(reason ?: MessageActionText.COULDNT_EDIT) },
            ) { now }
            fun mode() = composer.state.value.mode

            control("advance_clock", """{"ms":1}""")
            control("post_as", """{"channelId":"$channelId","authorId":"$authorId","text":"Reply to this\nsecond line","broadcast":true}""")
            fun theirs() = chat.state.value.messages.lastOrNull { words(it).startsWith("Reply to this") }
            until("their message") { theirs() != null }
            val target = theirs()!!
            val offered = messageActions(target, chat.state.value.rights)!!
            assertTrue("anyone's sent message may be replied to", offered.canReply)
            assertFalse("only the author edits", offered.canEdit)
            assertFalse("nothing to reply to while the reader can't post", messageActions(target, chat.state.value.rights, canPost = false)!!.canReply)

            // Reply: what is typed stays; the bar names the author and the first line.
            composer.onDraftChange(TextFieldValue("my answer", TextRange(9)))
            composer.reply(target.id!!, target.author, target.copyText)
            assertEquals(ComposerMode.Replying(target.id!!, target.author, "Reply to this"), mode())
            assertEquals("my answer", composer.draft.text)
            // Cancel keeps the words; reply again and send it.
            composer.cancelMode()
            assertEquals(ComposerMode.Normal, mode())
            assertEquals("my answer", composer.draft.text)
            composer.reply(target.id!!, target.author, target.copyText)
            composer.send()
            assertEquals("the bar closes with the field", ComposerMode.Normal, mode())
            assertEquals("", composer.draft.text)
            // Until the field has drawn the cleared value, every change it reports was computed from its
            // buffer of the words before (Compose takes in a new value only when it recomposes), so each
            // is dropped: a composing region on the last word, an autocorrection committed after Send, and
            // a second command in the same frame, built on the first.
            composer.onDraftChange(TextFieldValue("my answer", TextRange(9), TextRange(3, 9)))
            assertEquals("a late composing region", "", composer.draft.text)
            composer.onDraftChange(TextFieldValue("my answer ", TextRange(10)))
            assertEquals("a late autocorrection", "", composer.draft.text)
            composer.onDraftChange(TextFieldValue("my answer!", TextRange(10)))
            assertEquals("a second late command in the frame", "", composer.draft.text)
            // A frame that drew something other than the draft doesn't end the wait.
            composer.fieldShows(TextFieldValue("my answer", TextRange(9)))
            composer.onDraftChange(TextFieldValue("my answer?", TextRange(10)))
            assertEquals("still dropped", "", composer.draft.text)
            // Once the field shows the cleared draft, typing counts, the same words too.
            composer.fieldShows(composer.draft)
            composer.onDraftChange(TextFieldValue("m", TextRange(1)))
            composer.onDraftChange(TextFieldValue("my answer", TextRange(9)))
            assertEquals("my answer", composer.draft.text)
            composer.onDraftChange(TextFieldValue())
            fun answer() = chat.state.value.messages.lastOrNull { words(it) == "my answer" && it.state == MessageState.Sent }
            until("the reply confirmed with its quote") { answer()?.replyTo?.text?.startsWith("Reply to this") == true }

            // The reply stays with the conversation's composer (CoreStore's, kept across screens).
            val kept = store.composer(communityId, channelId)
            kept.reply(target.id!!, target.author, target.copyText)
            assertTrue(store.composer(communityId, channelId).state.value.mode is ComposerMode.Replying)
            kept.cancelMode()

            // My own message with a mention, picked from the suggestions.
            until("a member to mention") { core.mentionCandidates(communityId, "").any { it.kind == MentionKind.USER } }
            val member = suggestionOf(core.mentionCandidates(communityId, "").first { it.kind == MentionKind.USER })
            composer.userTypes(TextFieldValue("ping @", TextRange(6)))
            composer.pick(member)
            val sentText = "ping ${member.insertText}"
            composer.sendAndDraw()
            fun own() = chat.state.value.messages.lastOrNull { it.mine && it.state == MessageState.Sent && words(it).endsWith(member.insertText) }
            until("my message confirmed") { own() != null }
            val mine = own()!!
            assertTrue("the author may edit", messageActions(mine, chat.state.value.rights)!!.canEdit)

            // Edit, while a draft, a file and a reply wait: all are put aside, and come back.
            val file = PickedFile("notes.txt", 3, "text/plain") { "abc".toByteArray() }
            composer.userTypes(TextFieldValue("kept draft", TextRange(10)))
            composer.attach(listOf(file))
            composer.reply(target.id!!, target.author, target.copyText)
            assertTrue(composer.startEdit(mine.id!!, hasAttachments = false))
            assertEquals(ComposerMode.Editing(mine.id!!, false), mode())
            assertEquals("the message's words", sentText, composer.draft.text)
            assertTrue("no tray while editing", composer.state.value.files.isEmpty())
            composer.attach(listOf(file))
            assertTrue("an edit can't add files", composer.state.value.files.isEmpty())

            // Unchanged words: Save ends the edit and sends nothing.
            // The screen has drawn the edit by the time Save can be tapped.
            composer.fieldShows(composer.draft)
            composer.send()
            assertEquals(0, editCalls.get())
            assertTrue("the reply came back", mode() is ComposerMode.Replying)
            assertEquals("kept draft", composer.draft.text)
            assertEquals("the file came back", listOf("notes.txt"), composer.state.value.files.map { it.name })
            // The keyboard's late command on the edit's words doesn't replace the draft that came back.
            composer.onDraftChange(TextFieldValue("$sentText!", TextRange(sentText.length + 1)))
            assertEquals("kept draft", composer.draft.text)
            composer.fieldShows(composer.draft)
            now += SAVE_QUIET_MS

            // A blank edit can't be saved.
            assertTrue(composer.startEdit(mine.id!!, hasAttachments = false))
            composer.userTypes(TextFieldValue(""))
            composer.sendAndDraw()
            assertTrue("still editing", mode() is ComposerMode.Editing)
            assertEquals(0, editCalls.get())

            // A changed edit keeps the mention's id; a second tap on Save sends nothing more.
            val edited = "pong ${member.insertText}"
            composer.userTypes(TextFieldValue(edited, TextRange(edited.length)))
            composer.sendAndDraw()
            composer.sendAndDraw()
            assertEquals("the second tap didn't send the draft", "kept draft", composer.draft.text)
            until("the edit sent") { editCalls.get() == 1 }
            until("the row edited") { chat.state.value.messages.any { it.id == mine.id && it.edited && words(it) == edited } }
            val mention = core.editDraft(mine.id!!)!!.mentions.single()
            assertEquals(MentionKind.USER, mention.kind)
            assertEquals(member.id, mention.id)
            assertNull(chat.state.value.actionProblem)
            now += SAVE_QUIET_MS

            // An edit opens on its message's own words, which may end in a mention: nothing to
            // suggest, and no search for it (the edit already carries the mention's id).
            val candidates = AtomicInteger()
            val counted = object : SemaphoreCoreInterface by core {
                override fun channelMentionCandidates(communityId: String, channelId: String, query: String): List<MentionCandidate> {
                    candidates.incrementAndGet()
                    return core.channelMentionCandidates(communityId, channelId, query)
                }
            }
            val quiet = ComposerStore(Conversation.Channel(channelId), communityId, channelId, counted, scope) { now }
            assertEquals("nothing searched while it holds only a draft", 0, candidates.get())
            assertTrue(quiet.startEdit(mine.id!!, hasAttachments = false))
            assertTrue("no suggestions for the edit's own words", quiet.state.value.suggestions.isEmpty())
            assertEquals("no search for the mention the edit opened with", 0, candidates.get())
            quiet.cancelMode()
            assertEquals("no search when the edit ends either", 0, candidates.get())
            quiet.close()

            // Starting an edit from a reply-less, empty composer; refused: the row goes back, the
            // chat says so, and the words come back in the edit.
            composer.cancelMode()
            composer.userTypes(TextFieldValue(""))
            composer.removeFile(0)
            assertEquals(ComposerMode.Normal, mode())
            refuseEdits = true
            assertTrue(composer.startEdit(mine.id!!, hasAttachments = false))
            composer.userTypes(TextFieldValue("refused words", TextRange(13)))
            composer.sendAndDraw()
            // In the server's words, not the generic line.
            until("the refusal said") { chat.state.value.actionProblem == TOO_LONG }
            assertEquals(1, editFailures.get())
            until("the edit reopened") { mode() == ComposerMode.Editing(mine.id!!, false) && composer.draft.text == "refused words" }
            until("the row put back") { chat.state.value.messages.any { it.id == mine.id && words(it) == edited } }
            composer.cancelMode()
            assertEquals(ComposerMode.Normal, mode())
            assertEquals("", composer.draft.text)

            // Refused while a draft is held: the draft stays, and the words are offered back.
            fun offered() = composer.state.value.refusedEdit
            val release = CompletableDeferred<Unit>()
            holdEdits = release
            assertTrue(composer.startEdit(mine.id!!, hasAttachments = false))
            composer.userTypes(TextFieldValue("words to keep", TextRange(13)))
            now += SAVE_QUIET_MS
            composer.sendAndDraw()
            composer.userTypes(TextFieldValue("a new draft", TextRange(11)))
            assertNull("nothing offered before the answer", offered())
            release.complete(Unit)
            until("the words offered back") { offered() == "words to keep" }
            assertEquals("a new draft", composer.draft.text)
            assertEquals(ComposerMode.Normal, mode())

            // Edit again: the words are back, the draft put aside; cancelling keeps the offer.
            holdEdits = null
            composer.editAgain()
            assertEquals(ComposerMode.Editing(mine.id!!, false), mode())
            assertEquals("words to keep", composer.draft.text)
            composer.cancelMode()
            assertEquals("a new draft", composer.draft.text)
            assertEquals("words to keep", offered())
            // Refused again, the composer still busy: offered again.
            composer.editAgain()
            composer.fieldShows(composer.draft)
            now += SAVE_QUIET_MS
            composer.sendAndDraw()
            until("offered again") { editCalls.get() == 4 && offered() == "words to keep" }
            assertEquals("a new draft", composer.draft.text)
            // Accepted this time: nothing left to offer, the draft still there.
            refuseEdits = false
            composer.editAgain()
            composer.fieldShows(composer.draft)
            now += SAVE_QUIET_MS
            composer.sendAndDraw()
            until("the edit saved") { chat.state.value.messages.any { it.id == mine.id && words(it) == "words to keep" } }
            assertNull(offered())
            assertEquals("a new draft", composer.draft.text)

            // Discard gives the words up.
            refuseEdits = true
            composer.fieldShows(composer.draft)
            assertTrue(composer.startEdit(mine.id!!, hasAttachments = false))
            composer.userTypes(TextFieldValue("to be discarded", TextRange(15)))
            now += SAVE_QUIET_MS
            composer.sendAndDraw()
            until("offered") { offered() == "to be discarded" }
            composer.discardRefused()
            assertNull(offered())
            assertEquals("a new draft", composer.draft.text)
            refuseEdits = false
            composer.fieldShows(composer.draft)
            composer.userTypes(TextFieldValue(""))

            // An offered edit goes with its message: not found on saving, or deleted since.
            fun refuseOne(words: String) {
                composer.fieldShows(composer.draft)
                composer.userTypes(TextFieldValue(""))
                assertTrue(composer.startEdit(mine.id!!, hasAttachments = false))
                composer.userTypes(TextFieldValue(words, TextRange(words.length)))
                now += SAVE_QUIET_MS
                // Refused only once the composer is busy again, so the words are offered.
                val answer = CompletableDeferred<Unit>()
                holdEdits = answer
                val calls = editCalls.get()
                composer.sendAndDraw()
                composer.userTypes(TextFieldValue("busy", TextRange(4)))
                until("the save asked") { editCalls.get() == calls + 1 }
                answer.complete(Unit)
            }
            val failures = editFailures.get()
            refuseCode = "NOT_FOUND"
            refuseEdits = true
            refuseOne("for a message that is gone")
            until("the failure said") { editFailures.get() == failures + 1 }
            Thread.sleep(200)
            assertNull("nothing offered", offered())
            refuseCode = "MESSAGE_TOO_LONG"
            refuseOne("words for a message")
            until("offered before the delete") { offered() == "words for a message" }
            holdEdits = null
            runBlocking { core.deleteMessage(mine.id!!, null) }
            composer.refresh()
            assertNull("dropped with its message", offered())
            refuseEdits = false

            // After a send that went, a failure reading the wait doesn't bring the draft back.
            var broken = false
            var waiting: String? = null
            val gifs = AtomicInteger()
            val failing = object : SemaphoreCoreInterface by core {
                override fun slowmodeWait(communityId: String, channelId: String): String? {
                    if (broken) throw IllegalStateException("broken")
                    return waiting
                }
                override suspend fun sendMessageWithRow(conversation: Conversation, draft: MessageDraft): String {
                    if (draft.text.startsWith("https://")) gifs.incrementAndGet()
                    val nonce = core.sendMessageWithRow(conversation, draft)
                    broken = true
                    return nonce
                }
            }
            val other = ComposerStore(Conversation.Channel(channelId), communityId, channelId, failing, scope) { now }
            other.userTypes(TextFieldValue("sent only once", TextRange(14)))
            other.send()
            until("sent") { chat.state.value.messages.any { words(it) == "sent only once" && it.state == MessageState.Sent } }
            Thread.sleep(200)
            assertEquals("", other.draft.text)

            // A GIF waits out slow mode too: nothing goes, the reply and the countdown stay.
            broken = false
            waiting = "Slow mode: you can send again in 9 s"
            other.reply(target.id!!, target.author, target.copyText)
            other.sendGif("https://example.invalid/a.gif")
            Thread.sleep(200)
            assertEquals(0, gifs.get())
            assertTrue(other.state.value.mode is ComposerMode.Replying)
            assertEquals(waiting, other.state.value.slowmode)
            other.close()

            // Near the server's limit (4000) the counter shows what is left; over it, Send is off.
            composer.userTypes(TextFieldValue("a".repeat(3599)))
            assertEquals(null, composer.state.value.counter)
            composer.userTypes(TextFieldValue("a".repeat(3700)))
            assertEquals(300, composer.state.value.counter)
            assertEquals(false, composer.state.value.overLimit)
            composer.userTypes(TextFieldValue("a".repeat(4001)))
            assertEquals(-1, composer.state.value.counter)
            assertEquals(true, composer.state.value.overLimit)
            composer.userTypes(TextFieldValue(""))
            assertEquals(null, composer.state.value.counter)

            // A typed (not picked) #channel counts as the channel mention send makes of it (16,
            // `#unknown-channel`), not as its letters: the counter agrees with core's refusal.
            val named = core.channels(communityId).first { it.kind == ChannelKind.TEXT }.name
            val typed = "a".repeat(3990) + " #$named"
            composer.userTypes(TextFieldValue(typed))
            assertEquals(4000 - (3991 + 16), composer.state.value.counter)
            assertTrue("over as a mention", composer.state.value.overLimit)
            // Sent anyway (a keyboard's Enter), past the last save's quiet window: core refuses
            // it here, and the reason shows.
            now += 60_000
            composer.sendAndDraw()
            until("the reason") { composer.state.value.fileProblem?.startsWith("Messages can be at most 4000 characters") == true }
            until("the words back") { composer.draft.text == typed }
            composer.userTypes(TextFieldValue(""))

            // A send that can't go (its file unreadable) puts the words back, and that ends the wait for
            // the field: what is typed next counts, before any frame.
            composer.attach(listOf(PickedFile("gone.txt", 3, "text/plain") { throw UnreadableFile("gone.txt") }))
            composer.userTypes(TextFieldValue("lost words", TextRange(10)))
            composer.send()
            until("the words back") { composer.draft.text == "lost words" }
            composer.userTypes(TextFieldValue("lost words!", TextRange(11)))
            assertEquals("lost words!", composer.draft.text)
            composer.removeFile(0)
            composer.userTypes(TextFieldValue())

            // An edit can't start on a message core doesn't have.
            assertFalse(composer.startEdit("not-a-message", hasAttachments = false))
            assertEquals(ComposerMode.Normal, mode())
            composer.close()
        } finally {
            pipe.close()
            scope.cancel()
            host.shutdown()
        }
    }
}

/** The server's words for an edit over the limit. */
private const val TOO_LONG = "Messages can be at most 4000 characters. This one has 4001."
