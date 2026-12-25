// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.app.Application
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.runtime.collectAsState
import app.semaphorechat.android.kit.KitPalette
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.ComposerText
import app.semaphorechat.android.screens.ChatActions
import app.semaphorechat.android.screens.ChatFace
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.ChatHeaderModel
import app.semaphorechat.android.screens.ChatModel
import app.semaphorechat.android.screens.ChatScreen
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import uniffi.semaphore.Conversation
import uniffi.semaphore.CoreEvent
import uniffi.semaphore.CoreListener
import uniffi.semaphore.MentionCandidate
import uniffi.semaphore.MentionKind
import uniffi.semaphore.MessageDraft
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SemaphoreCoreInterface
import uniffi.semaphore.WallClock

/**
 * A keystroke that the composer's store hasn't heard of yet, or that the field makes to words the
 * store has just replaced: the store and the screen's field together, with no frame in between.
 */
@RunWith(NativeSharingTestRunner::class)
@Config(sdk = [34], application = Application::class, qualifiers = "w411dp-h891dp-xhdpi")
class ComposerRaceRobolectricTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private object Clock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    private object Quiet : CoreListener {
        override fun onEvent(event: CoreEvent) = Unit
    }

    private val answer = CompletableDeferred<Unit>()
    @Volatile
    private var sending = false
    @Volatile
    private var sent: MessageDraft? = null

    private val core: SemaphoreCoreInterface = object : SemaphoreCoreInterface by SemaphoreCore(Clock, Quiet) {
        override fun channelMentionCandidates(communityId: String, channelId: String, query: String): List<MentionCandidate> =
            listOf(MentionCandidate(MentionKind.USER, "u1", "Sam", "@sam", null))

        override fun atLiveEdge(conversation: Conversation): Boolean = true

        /** Refused once the test says so. */
        override suspend fun sendMessageWithRow(conversation: Conversation, draft: MessageDraft): String {
            sending = true
            sent = draft
            answer.await()
            throw IllegalStateException("refused")
        }
    }

    // Unconfined: the refusal puts the words back inside the call that delivers it.
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Unconfined)
    private val composer = ComposerStore(Conversation.Channel("c1"), "k1", "c1", core, scope)

    @After
    fun tearDown() {
        composer.close()
        scope.cancel()
    }

    private fun show() = rule.setContent {
        SemaphoreTheme(KitPalette.fromPacked(List(16) { 0x808080FFL }, dark = true)) {
            KitRoot {
                val state by composer.state.collectAsState()
                ChatScreen(
                    ChatHeaderModel("general"),
                    ChatModel(ChatFace.Ready),
                    ChatFormat.fixed(1_789_763_400_000L),
                    ChatActions(
                        onDraftChange = composer::onDraftChange,
                        onDraftShown = composer::fieldShows,
                        onSend = composer::send,
                        onPickMention = composer::pick,
                    ),
                    draft = composer.draft,
                    composer = state,
                )
            }
        }
    }

    private fun type(text: String) {
        rule.onNodeWithTag(ComposerText.FIELD_TAG).performTextInput(text)
        rule.waitForIdle()
    }

    private fun connection(): InputConnection {
        fun find(view: View): View? =
            if (view.onCheckIsTextEditor()) view else (view as? ViewGroup)?.let { group -> (0 until group.childCount).firstNotNullOfOrNull { find(group.getChildAt(it)) } }
        return rule.runOnUiThread { checkNotNull(checkNotNull(find(rule.activity.window.decorView)).onCreateInputConnection(EditorInfo())) }
    }

    private fun fieldText() =
        rule.onNodeWithTag(ComposerText.FIELD_TAG).fetchSemanticsNode().config[SemanticsProperties.EditableText].text

    @Test
    fun aPickRightAfterAKeystrokeStaysPicked() {
        show()
        type("@sa")
        val keyboard = connection()
        val pick = checkNotNull(rule.onNodeWithText("Sam").fetchSemanticsNode().config[SemanticsActions.OnClick].action)
        rule.runOnUiThread {
            keyboard.commitText("m", 1)
            pick()
        }
        rule.waitForIdle()
        assertEquals("@sam ", composer.draft.text)
        assertEquals("@sam ", fieldText())
    }

    @Test
    fun ofAMemberAndAGroupWithOneNameTheOnePickedLastIsMentioned() {
        val member = suggestionOf(MentionCandidate(MentionKind.USER, "u-ops", "Ops", "@ops", null))
        val group = suggestionOf(MentionCandidate(MentionKind.ALIAS, "g-ops", "ops", "@ops", null))
        for (pick in listOf(member, group, member)) composer.pick(pick)
        composer.send()
        rule.waitUntil(10_000) { sent != null }
        // The words are the same three times over, so all of them are the last pick.
        assertEquals("@ops @ops @ops", sent?.text)
        assertEquals(List(3) { "u-ops" }, sent?.mentions?.map { it.id })
    }

    @Test
    fun aRefusedSendKeepsItsWordsAndWhatWasTypedSince() {
        show()
        type("sent")
        rule.onNodeWithContentDescription(ComposerText.SEND).performClick()
        rule.waitUntil(10_000) { sending }
        type("x")
        val keyboard = connection()
        rule.runOnUiThread {
            answer.complete(Unit)
            // The field still holds only what was typed since.
            keyboard.commitText("y", 1)
        }
        rule.waitForIdle()
        // The one keystroke made before the field had the words back is dropped.
        assertEquals("sent\nx", composer.draft.text)
        assertEquals("sent\nx", fieldText())
    }
}
