// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import android.os.Looper
import android.view.View
import android.view.ViewGroup
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.chat.ChatPiece
import app.semaphorechat.android.kit.stories.STORY_THEMES
import java.time.Duration
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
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
private class Screen(val activity: ComponentActivity, val first: ChatModel, val next: ChatModel) {
    val list = LazyListState()
    private var changed = false

    fun show() = activity.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) {
            KitRoot {
                BoxWithConstraints {
                    val model = if (maxHeight < 700.dp) next else first
                    SideEffect { changed = model === next }
                    ChatScreen(ChatHeaderModel("general"), model, ChatFormat.fixed(NOW), ChatActions(), list)
                }
            }
        }
    }

    fun measureShorter() {
        val view = activity.findViewById<ViewGroup>(android.R.id.content).getChildAt(0) as ComposeView
        assertFalse(changed)
        view.measure(exactly(view.width), exactly(view.height - 400))
        assertTrue("composed inside the measure", changed)
        view.layout(0, 0, view.measuredWidth, view.measuredHeight)
    }

    private fun exactly(size: Int) = View.MeasureSpec.makeMeasureSpec(size, View.MeasureSpec.EXACTLY)
}

/**
 * The chat's effects scroll its list, which measures it at once: inside a measure Compose refuses
 * that ("performMeasureAndLayout called during measure layout"). The app never gets there, because
 * the window's own dispatcher posts every effect, so it runs after the measure. No Compose rule
 * here on purpose: a rule starts effects on the spot, and there the same change does throw, as a
 * device test can when the window measures between two of the rule's frames.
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
