// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.MessageDraft
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.WallClock

/**
 * The composer's typing signals on a virtual clock and dispatcher: "started" at most once every
 * [TYPING_EVERY_MS] while keys arrive, "stopped" once [TYPING_IDLE_MS] passes without one, and at
 * once on send, on clearing the field, and when the composer leaves the screen (which is also the
 * app going to the background).
 */
class ComposerTypingJvmTest {
    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    /** Nothing reaches this core's own listener: the test only reads the typing signals. */
    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private class TypingCore : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
        /** The signals as they were sent: true for started, false for stopped. */
        val signals = CopyOnWriteArrayList<Boolean>()

        override suspend fun sendTyping(conversation: Conversation, started: Boolean) {
            signals += started
        }

        // Send's own work is not what this test reads: it must only not fail.
        override fun atLiveEdge(conversation: Conversation): Boolean = true

        override suspend fun sendMessageWithRow(conversation: Conversation, draft: MessageDraft): String = "row"
    }

    private fun signals(core: TypingCore) = core.signals.toList()

    @Test
    fun stoppedTypingGoesOutAfterFiveSecondsWithoutAKeystroke() = runTest {
        val core = TypingCore()
        val composer = ComposerStore(Conversation.DirectMessage("dm-typing-idle"), null, null, core, this) {
            testScheduler.currentTime
        }
        try {
            composer.onDraftChange(TextFieldValue("h", TextRange(1)))
            runCurrent()
            assertEquals("started once", listOf(true), signals(core))

            advanceTimeBy(TYPING_IDLE_MS - 1)
            runCurrent()
            assertEquals("still typing, just inside the idle time", listOf(true), signals(core))

            advanceTimeBy(1)
            runCurrent()
            assertEquals("stopped at 5 s", listOf(true, false), signals(core))
        } finally {
            composer.close()
        }
    }

    @Test
    fun aKeystrokeBeforeTheIdleTimeRestartsTheCountdown() = runTest {
        val core = TypingCore()
        val composer = ComposerStore(Conversation.DirectMessage("dm-typing-still"), null, null, core, this) {
            testScheduler.currentTime
        }
        try {
            composer.onDraftChange(TextFieldValue("h", TextRange(1)))
            advanceTimeBy(4_000)
            composer.onDraftChange(TextFieldValue("he", TextRange(2)))
            runCurrent()
            assertEquals("a start refreshes at the 3 s interval", listOf(true, true), signals(core))

            advanceTimeBy(TYPING_IDLE_MS - 1)
            runCurrent()
            assertEquals("no stop while the keys keep coming", listOf(true, true), signals(core))

            advanceTimeBy(1)
            runCurrent()
            assertEquals("stopped 5 s after the last keystroke", listOf(true, true, false), signals(core))
        } finally {
            composer.close()
        }
    }

    @Test
    fun sendStopsTypingAtOnce() = runTest {
        val core = TypingCore()
        val composer = ComposerStore(Conversation.DirectMessage("dm-typing-send"), null, null, core, this) {
            testScheduler.currentTime
        }
        try {
            composer.onDraftChange(TextFieldValue("hello", TextRange(5)))
            runCurrent()
            assertEquals("started", listOf(true), signals(core))

            composer.send()
            runCurrent()
            assertEquals("started, stopped on send", listOf(true, false), signals(core))

            advanceTimeBy(TYPING_IDLE_MS * 2)
            runCurrent()
            assertEquals("the idle countdown was ended by the stop", listOf(true, false), signals(core))
        } finally {
            composer.close()
        }
    }

    @Test
    fun clearingTheFieldStopsTypingAtOnce() = runTest {
        val core = TypingCore()
        val composer = ComposerStore(Conversation.DirectMessage("dm-typing-clear"), null, null, core, this) {
            testScheduler.currentTime
        }
        try {
            composer.onDraftChange(TextFieldValue("h", TextRange(1)))
            runCurrent()
            composer.onDraftChange(TextFieldValue())
            runCurrent()
            assertEquals("started, stopped on clearing", listOf(true, false), signals(core))

            advanceTimeBy(TYPING_IDLE_MS * 2)
            runCurrent()
            assertEquals("no second stop", listOf(true, false), signals(core))
        } finally {
            composer.close()
        }
    }

    @Test
    fun leavingTheScreenStopsTypingAtOnce() = runTest {
        val core = TypingCore()
        val composer = ComposerStore(Conversation.DirectMessage("dm-typing-leave"), null, null, core, this) {
            testScheduler.currentTime
        }
        try {
            composer.setShown(true)
            composer.onDraftChange(TextFieldValue("h", TextRange(1)))
            runCurrent()
            assertEquals("started while shown", listOf(true), signals(core))

            // The composable calls this when it is disposed and when the app leaves RESUMED (the
            // background): either way the reader is no longer typing here.
            composer.setShown(false)
            runCurrent()
            assertEquals("started, stopped on leaving", listOf(true, false), signals(core))

            advanceTimeBy(TYPING_IDLE_MS * 2)
            runCurrent()
            assertEquals("no second stop", listOf(true, false), signals(core))
        } finally {
            composer.close()
        }
    }

    @Test
    fun keysWithinTheIntervalSendOneStart() = runTest {
        val core = TypingCore()
        val composer = ComposerStore(Conversation.DirectMessage("dm-typing-every"), null, null, core, this) {
            testScheduler.currentTime
        }
        try {
            composer.onDraftChange(TextFieldValue("a", TextRange(1)))
            advanceTimeBy(1_000)
            composer.onDraftChange(TextFieldValue("ab", TextRange(2)))
            advanceTimeBy(TYPING_EVERY_MS - 1_001)
            composer.onDraftChange(TextFieldValue("abc", TextRange(3)))
            runCurrent()
            assertEquals("one start inside the 3 s interval", listOf(true), signals(core))

            advanceTimeBy(1)
            composer.onDraftChange(TextFieldValue("abcd", TextRange(4)))
            runCurrent()
            assertEquals("a start once the interval is up", listOf(true, true), signals(core))
        } finally {
            composer.close()
        }
    }
}
