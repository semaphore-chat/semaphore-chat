// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import android.os.Looper
import android.view.View
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.chat.ComposerText
import app.semaphorechat.android.kit.stories.STORY_THEMES
import java.time.Duration
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

private const val NOW = 1_789_763_400_000L

private fun rows(count: Int) = (0 until count).map { n ->
    ChatMessage(n.toLong(), "m$n", "u-sam", "Sam", NOW - (100 - n) * 60_000L, listOf(ChatPiece("message $n")))
}

/**
 * A chat that shows [first], and [next] once its window is measured shorter: the change is
 * composed, and its effects start, inside that measure. The app does the same when the window
 * measures (the keyboard opens) with a change not composed yet, since its root ([KitRoot])
 * composes the screen while measuring.
 */
private class Screen(
    val activity: ComponentActivity,
    val first: ChatModel,
    val next: ChatModel,
    val content: @Composable (ChatModel, LazyListState) -> Unit = { model, list ->
        ChatScreen(ChatHeaderModel("general"), model, ChatFormat.fixed(NOW), ChatActions(), list)
    },
) {
    val list = LazyListState()
    private var changed = false

    fun show() = activity.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) {
            KitRoot {
                BoxWithConstraints {
                    val model = if (maxHeight < 700.dp) next else first
                    SideEffect { changed = model === next }
                    content(model, list)
                }
            }
        }
    }

    fun measureShorter() {
        val view = activity.findViewById<ViewGroup>(android.R.id.content).getChildAt(0) as ComposeView
        assertFalse(changed)
        val height = view.height - 400
        // It stays that short, like over a keyboard.
        view.layoutParams = view.layoutParams.apply { this.height = height }
        view.measure(exactly(view.width), exactly(height))
        assertTrue("composed inside the measure", changed)
        view.layout(0, 0, view.measuredWidth, view.measuredHeight)
    }

    private fun exactly(size: Int) = View.MeasureSpec.makeMeasureSpec(size, View.MeasureSpec.EXACTLY)
}

/** How far the unread divider is from the list's top edge; null when it isn't laid out. */
private fun dividerFromTop(list: LazyListState): Int? = with(list.layoutInfo) {
    visibleItemsInfo.firstOrNull { it.contentType == ChatEntry.Unread::class }?.let { viewportEndOffset - it.offset - it.size }
}

/**
 * The chat's effects scroll its list, which measures it at once: inside a measure Compose refuses
 * that ("performMeasureAndLayout called during measure layout"). The app never gets there, because
 * the window's own dispatcher posts every effect, so it runs after the measure. No Compose rule
 * here on purpose: a rule starts effects on the spot, which [ChatScreenRuleMeasureTest] covers.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ChatScreenMeasureTest {
    private val chat = ChatModel(ChatFace.Ready, rows(60), landing = 0)

    /** The list after [next] took [first]'s place inside a measure, and everything settled. */
    private fun change(first: ChatModel, next: ChatModel): LazyListState {
        val screen = Screen(Robolectric.buildActivity(ComponentActivity::class.java).setup().get(), first, next)
        screen.show()
        val looper = shadowOf(Looper.getMainLooper())
        looper.idleFor(Duration.ofSeconds(1))
        screen.measureShorter()
        looper.idleFor(Duration.ofSeconds(1))
        return screen.list
    }

    @Test
    fun aMessageArrivesInsideAMeasure() {
        assertEquals(0, change(chat.copy(landing = 1), chat.copy(messages = rows(61), landing = 1)).firstVisibleItemIndex)
    }

    @Test
    fun aConversationOpenedAgainInsideAMeasureGoesToItsDivider() {
        assertTrue(change(chat, chat.copy(unread = UnreadModel(afterKey = 19, count = 40), landing = 1)).firstVisibleItemIndex > 0)
    }

    @Test
    fun aMentionedMessageIsShownFromInsideAMeasure() {
        assertTrue(change(chat, chat.copy(focusKey = 19)).firstVisibleItemIndex > 0)
    }
}

/**
 * The same changes under a Compose rule, which starts effects on the spot: inside the measure that
 * composed them. The device tests run like this, so a scroll there must not measure the list
 * itself (#1717).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ChatScreenRuleMeasureTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val chat = ChatModel(ChatFace.Ready, rows(60), landing = 0)

    private fun change(first: ChatModel, next: ChatModel): LazyListState {
        val screen = Screen(rule.activity, first, next)
        rule.runOnUiThread { screen.show() }
        rule.waitForIdle()
        rule.runOnUiThread { screen.measureShorter() }
        settle()
        return screen.list
    }

    /** Reading a node lays the list out: nothing is drawn here, which does it on a device. */
    private fun settle() = rule.onNodeWithTag(ChatText.LIST_TAG).assertIsDisplayed()

    @Test
    fun aMessageArrivesInsideAMeasure() {
        assertEquals(0, change(chat.copy(landing = 1), chat.copy(messages = rows(61), landing = 1)).firstVisibleItemIndex)
    }

    /** The list got shorter in that measure: the divider is at the top of the list as it is now. */
    @Test
    fun aConversationOpenedAgainInsideAMeasureHasItsDividerAtTheTop() {
        val list = change(chat, chat.copy(unread = UnreadModel(afterKey = 19, count = 40), landing = 1))
        rule.waitUntil {
            settle()
            dividerFromTop(list) == 0
        }
    }

    @Test
    fun aMentionedMessageIsShownFromInsideAMeasure() {
        assertTrue(change(chat, chat.copy(focusKey = 19)).firstVisibleItemIndex > 0)
    }
}

/** The thread's scrolls, inside the same measure ([ChatScreenRuleMeasureTest]). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ThreadScreenRuleMeasureTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val parent = rows(1).first()
    private val chat = ChatModel(ChatFace.Ready, rows(61).drop(1), atStart = true)

    /** [before] runs on the shown thread, then [next] takes [chat]'s place inside a measure. */
    private fun change(next: ChatModel, before: () -> Unit = {}): LazyListState {
        val screen = Screen(rule.activity, chat, next) { model, list ->
            ThreadScreen(
                thread = ThreadHeaderModel(replyCount = model.messages.size),
                channelName = "general",
                parent = parent,
                chat = model,
                format = ChatFormat.fixed(NOW),
                actions = ChatActions(),
                listState = list,
                draft = TextFieldValue("a reply"),
            )
        }
        rule.runOnUiThread { screen.show() }
        rule.waitForIdle()
        before()
        rule.waitForIdle()
        rule.runOnUiThread { screen.measureShorter() }
        rule.onNodeWithTag(ThreadText.LIST_TAG).assertIsDisplayed()
        return screen.list
    }

    @Test
    fun aFocusedReplyIsShownFromInsideAMeasure() {
        // The parent and the count are above the replies: m20 is the twentieth.
        assertEquals(21, change(chat.copy(focusKey = 20)).firstVisibleItemIndex)
    }

    @Test
    fun yourOwnReplyArrivingInsideAMeasureIsFollowedToTheBottom() {
        val list = change(chat.copy(messages = rows(62).drop(1))) {
            rule.onNodeWithContentDescription(ComposerText.SEND).performClick()
        }
        assertFalse("at the bottom", list.canScrollForward)
    }
}

/** A new search's scroll to its newest result, inside the same measure ([ChatScreenRuleMeasureTest]). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class SearchScreenRuleMeasureTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun aNewSearchStartsAtTheTopFromInsideAMeasure() {
        val hits = (1..40).map { SearchItem("m$it", null, "u-sam", "Sam", sentAtMs = NOW, text = "friday $it") }
        val first = SearchModel(query = "friday", face = SearchFace.Results(hits))
        var place: SearchPlace? = null
        // The harness swaps chat models: the second stands for the new query.
        val chat = ChatModel(ChatFace.Ready, emptyList(), landing = 0)
        val search = Screen(rule.activity, chat, chat.copy(landing = 1)) { model, list ->
            val shown = if (model.landing == 1L) first.copy(query = "plans") else first
            SearchScreen(shown, ChatFormat.fixed(NOW), SearchActions(), place = place ?: SearchPlace(list).also { place = it }, focusOnOpen = false)
        }
        rule.runOnUiThread { search.show() }
        rule.waitForIdle()
        rule.runOnIdle { runBlocking { search.list.scrollToItem(30) } }
        rule.waitForIdle()
        rule.runOnUiThread { search.measureShorter() }
        rule.waitUntil {
            rule.onNodeWithTag(SearchText.LIST_TAG).assertIsDisplayed()
            search.list.firstVisibleItemIndex == 0
        }
    }
}
