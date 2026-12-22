// Semaphore Chat's Android screens. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android.screens

import android.os.Looper
import androidx.activity.ComponentActivity
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.stories.STORY_THEMES
import java.time.Duration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

/** TalkBack hears a message that arrives while the reader is scrolled up, and none at the live edge (#1193). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ChatScreenAnnounceTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val now = 1_789_763_400_000L
    private val format = ChatFormat.fixed(now)

    private fun message(key: Long, text: String, author: String = "Ava") = ChatMessage(
        key = key,
        id = "m$key",
        authorId = "u-${author.lowercase()}",
        author = author,
        sentAtMs = now + key * 1_000L,
        pieces = listOf(ChatPiece(text)),
        copyText = text,
    )

    private fun messages(count: Int) = (1L..count).map { message(it, "message $it") }

    /** Shows [first], then each later model in turn, as the store publishes them. */
    private fun showInTurn(first: ChatModel, list: LazyListState): (ChatModel) -> Unit {
        var model by mutableStateOf(first)
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot { ChatScreen(ChatHeaderModel("general"), model, format, ChatActions(), list) }
            }
        }
        rule.waitForIdle()
        return { next ->
            model = next
            rule.waitForIdle()
        }
    }

    /** The live region's words: what TalkBack would say next. */
    private fun announced(): String =
        rule.onNodeWithTag(ChatText.ANNOUNCEMENT_TAG).fetchSemanticsNode().config
            .getOrNull(SemanticsProperties.ContentDescription)
            .orEmpty()
            .joinToString(" ")

    /** Past the batch window, on the looper the screen's timer runs on, then its words' frame. */
    private fun afterTheWindow() {
        shadowOf(Looper.getMainLooper()).idleFor(Duration.ofMillis(ANNOUNCEMENT_WINDOW_MS + 200))
        rule.mainClock.advanceTimeBy(100)
        rule.waitForIdle()
    }

    @Test
    fun aMessageArrivingWhileScrolledUpIsAnnounced() {
        // The list already scrolled up: its newest row (index 0, the list is reversed) is off screen.
        val list = LazyListState(firstVisibleItemIndex = 5)
        val rows = messages(40)
        val publish = showInTurn(ChatModel(ChatFace.Ready, rows, landingAt = LandingAt.Kept), list)
        assertTrue("the reader is away from the live edge", list.firstVisibleItemIndex > 0)

        publish(ChatModel(ChatFace.Ready, rows + message(41, "hello there")))
        afterTheWindow()

        assertEquals("Ava: hello there", announced())
    }

    @Test
    fun aMessageArrivingAtTheLiveEdgeIsNotAnnounced() {
        val list = LazyListState()
        val rows = messages(40)
        val publish = showInTurn(ChatModel(ChatFace.Ready, rows), list)
        assertEquals(0, list.firstVisibleItemIndex)

        publish(ChatModel(ChatFace.Ready, rows + message(41, "hello there")))
        afterTheWindow()

        assertEquals("", announced())
    }
}
