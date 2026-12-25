// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit.chat

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.view.inputmethod.InputContentInfo
import android.view.inputmethod.InputConnection
import android.net.Uri
import android.content.ClipDescription
import android.text.InputType
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.ScrollState
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEvent as ComposeKeyEvent
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertContentDescriptionEquals
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.performKeyPress
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextInputSelection
import androidx.compose.ui.test.pressKey
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.height
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** What the composer's field does for its caller, as someone types, pastes and the caller sets it. */
@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ComposerFieldTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private var value by mutableStateOf(TextFieldValue())
    private var sends = 0
    private lateinit var scroll: ScrollState
    private val sent = mutableListOf<String>()
    private val shown = mutableListOf<TextFieldValue>()
    private val focus = mutableListOf<Boolean>()
    private val requester = FocusRequester()
    private val received = mutableListOf<List<Uri>>()
    private val picture = Uri.parse("content://com.example.gallery/1.png")

    private fun show(initial: TextFieldValue = TextFieldValue(), maxLines: Int = 4, pictures: Boolean = true) {
        value = initial
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    ComposerField(
                        value, { value = it }, "Message #general", maxLines = maxLines, canSend = true, scroll = rememberScrollState().also { scroll = it },
                        onSend = {
                            sends++
                            sent += value.text
                        },
                        focusRequester = requester, onFocusChanged = { focus += it }, onShown = { shown += it },
                        onContent = if (pictures) { content -> received += content.uris } else null,
                    )
                }
            }
        }
    }

    private fun field() = rule.onNodeWithTag(ComposerText.FIELD_TAG)

    private fun type(text: String) {
        field().performTextInput(text)
        rule.waitForIdle()
    }

    private fun set(next: TextFieldValue) {
        rule.runOnUiThread { value = next }
        rule.waitForIdle()
    }

    private fun assertField(text: String, caret: Int = text.length) {
        assertEquals(text, value.text)
        assertEquals(TextRange(caret), value.selection)
    }

    @Test
    fun typingReportsTheWordsAndTheCaret() {
        show()
        type("hello")
        assertField("hello")
        field().performTextInputSelection(TextRange(2))
        rule.waitForIdle()
        assertEquals("a moved caret is reported", TextRange(2), value.selection)
        type("y")
        assertField("heyllo", 3)
    }

    @Test
    fun whatTheCallerSetsReplacesTheFieldAndTypingGoesOnAtItsCaret() {
        show()
        type("hi @sa")
        // A picked mention: the caret after the name, not at the end.
        set(TextFieldValue("hi @sam  there", TextRange(8)))
        type("x")
        assertField("hi @sam x there", 9)
        assertEquals("each drawn value is told", value, shown.last())
        set(TextFieldValue())
        rule.onNodeWithText("Message #general", useUnmergedTree = true).assertExists()
        type("again")
        assertField("again")
    }

    @Test
    fun aKeptDraftIsThereWithItsCaret() {
        show(TextFieldValue("kept draft", TextRange(4)))
        rule.runOnUiThread { requester.requestFocus() }
        type("!")
        assertField("kept! draft", 5)
    }

    @Test
    fun enterOnAHardwareKeyboardAddsALineAndSendsNothing() {
        show()
        type("a")
        field().performKeyInput { pressKey(Key.Enter) }
        rule.waitForIdle()
        type("b")
        assertField("a\nb")
        assertEquals(0, sends)
    }

    @Test
    fun ctrlZUndoesTyping() {
        show()
        type("one")
        ctrl(KeyEvent.KEYCODE_Z)
        assertEquals("", value.text)
    }

    @Test
    fun ctrlVPastesTextAtTheCaret() {
        clipboard(ClipData.newPlainText("words", "pasted "))
        show()
        type("here")
        field().performTextInputSelection(TextRange(0))
        ctrl(KeyEvent.KEYCODE_V)
        assertField("pasted here", 7)
    }

    @Test
    fun rightToLeftWordsAreKeptAsTyped() {
        show()
        type("שלום ")
        type("עולם")
        assertField("שלום עולם")
    }

    @Test
    fun theFieldIsNamedAndTakesFocusWhenAsked() {
        show()
        field().assertContentDescriptionEquals("Message #general")
        rule.runOnUiThread { requester.requestFocus() }
        rule.waitForIdle()
        field().assertIsFocused()
        assertEquals(true, focus.last())
    }

    @Test
    fun theKeyboardIsAskedForSentencesAndANewLineKey() {
        show()
        field().performClick()
        rule.waitForIdle()
        val info = editorInfo()
        assertTrue("capitalises sentences", info.inputType and InputType.TYPE_TEXT_FLAG_CAP_SENTENCES != 0)
        assertTrue("several lines", info.inputType and InputType.TYPE_TEXT_FLAG_MULTI_LINE != 0)
        val action = info.imeOptions and EditorInfo.IME_MASK_ACTION
        assertTrue("no send or done key: $action", action == EditorInfo.IME_ACTION_NONE || action == EditorInfo.IME_ACTION_UNSPECIFIED)
    }

    @Test
    fun theFieldGrowsUpToItsLines() {
        show(maxLines = 3)
        val one = field().getBoundsInRoot().height
        set(TextFieldValue("1\n2\n3"))
        val three = field().getBoundsInRoot().height
        set(TextFieldValue("1\n2\n3\n4\n5\n6"))
        assertTrue(three > one * 2)
        assertEquals(three.value, field().getBoundsInRoot().height.value, 1f)
    }

    /** Ctrl and a letter, with the meta state a real keyboard sends. */
    private fun ctrl(code: Int) {
        val meta = KeyEvent.META_CTRL_ON or KeyEvent.META_CTRL_LEFT_ON
        for (action in listOf(KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP)) {
            // Robolectric gives a letter even with Ctrl held, which would be typed; a phone gives none.
            val event = object : KeyEvent(0L, 0L, action, code, 0, meta) {
                override fun getUnicodeChar() = 0
                override fun getUnicodeChar(metaState: Int) = 0
            }
            field().performKeyPress(ComposeKeyEvent(event))
        }
        rule.waitForIdle()
    }

    @Test
    fun aPastedPictureGoesToTheCallerAndLeavesTheWords() {
        clipboard(ClipData.newRawUri("picture", picture))
        show()
        type("here")
        paste()
        assertEquals(listOf(listOf(picture)), received)
        assertField("here")
    }

    @Test
    fun severalPicturesAndTheWordsOfOneMixedPasteAllArrive() {
        val second = Uri.parse("content://com.example.gallery/2.gif")
        clipboard(
            ClipData.newRawUri("mixed", picture).apply {
                addItem(ClipData.Item("look at these"))
                addItem(ClipData.Item(second))
            },
        )
        show()
        paste()
        assertEquals(listOf(listOf(picture, second)), received)
        assertField("look at these")
    }

    @Test
    fun wordsOnThePicturesOwnItemAreKept() {
        clipboard(ClipData("one", arrayOf("image/png", "text/plain"), ClipData.Item("a cat", null, picture)))
        show()
        paste()
        assertEquals(listOf(listOf(picture)), received)
        assertField("a cat")
    }

    @Test
    fun aLinkOnTheClipboardIsStillWords() {
        clipboard(ClipData.newPlainText("link", "https://example.com/a.png"))
        show()
        paste()
        assertTrue(received.isEmpty())
        assertField("https://example.com/a.png")
    }

    @Test
    fun theKeyboardIsToldItMaySendPicturesAndWhatItSendsArrives() {
        show()
        field().performClick()
        rule.waitForIdle()
        val (info, connection) = inputConnection()
        assertTrue(info.contentMimeTypes.orEmpty().toList().toString(), info.contentMimeTypes.orEmpty().any { it.startsWith("image/") || it == "*/*" })
        val gif = InputContentInfo(picture, ClipDescription("gif", arrayOf("image/gif")))
        rule.runOnUiThread { assertTrue(connection.commitContent(gif, 0, null)) }
        rule.waitForIdle()
        assertEquals(listOf(listOf(picture)), received)
    }

    @Test
    fun aFieldThatTakesNoPicturesAsksForNone() {
        show(pictures = false)
        field().performClick()
        rule.waitForIdle()
        assertTrue(inputConnection().first.contentMimeTypes.orEmpty().isEmpty())
    }

    /** The system's paste, as its menu and TalkBack run it. */
    private fun paste() {
        field().performSemanticsAction(SemanticsActions.PasteText)
        rule.waitForIdle()
    }

    @Test
    fun theKeyboardsComposingWordsAreReportedAsTheyChange() {
        show()
        field().performClick()
        rule.waitForIdle()
        val keyboard = inputConnection().second
        rule.runOnUiThread { keyboard.setComposingText("hel", 1) }
        rule.waitForIdle()
        assertField("hel")
        rule.runOnUiThread { keyboard.setComposingText("hello", 1) }
        rule.waitForIdle()
        // The word is still the keyboard's after the caller has drawn it, so it is replaced, not added to.
        assertField("hello")
        rule.runOnUiThread {
            keyboard.commitText("help", 1)
        }
        rule.waitForIdle()
        assertField("help")
    }

    @Test
    fun aKeystrokeTheCallerHasNotHeardOfGoesBeforeSend() {
        show()
        field().performClick()
        rule.waitForIdle()
        val keyboard = inputConnection().second
        val send = checkNotNull(rule.onNodeWithContentDescription(ComposerText.SEND).fetchSemanticsNode().config[SemanticsActions.OnClick].action)
        rule.runOnUiThread {
            keyboard.commitText("late", 1)
            send()
        }
        assertEquals(listOf("late"), sent)
    }

    @Test
    fun aKeptDraftsCaretIsInViewBeforeTheFieldHasFocus() {
        val long = (1..30).joinToString("\n") { "line $it" }
        show(TextFieldValue(long, TextRange(long.length)), maxLines = 4)
        rule.waitForIdle()
        assertTrue("there is something to scroll", scroll.maxValue > 0)
        assertEquals(scroll.maxValue, scroll.value)
    }

    @Test
    fun aCaretMovedByTheCallerIsBroughtIntoView() {
        val long = (1..30).joinToString("\n") { "line $it" }
        show(TextFieldValue(long, TextRange(0)), maxLines = 4)
        rule.waitForIdle()
        assertEquals(0, scroll.value)
        rule.runOnUiThread { value = TextFieldValue("$long\nmore", TextRange(long.length + 5)) }
        rule.waitForIdle()
        assertEquals(scroll.maxValue, scroll.value)
    }

    private fun clipboard(clip: ClipData) =
        (rule.activity.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).setPrimaryClip(clip)

    private fun editorInfo(): EditorInfo = inputConnection().first

    private fun inputConnection(): Pair<EditorInfo, InputConnection> {
        fun find(view: View): View? =
            if (view.onCheckIsTextEditor()) view else (view as? ViewGroup)?.let { group -> (0 until group.childCount).firstNotNullOfOrNull { find(group.getChildAt(it)) } }
        return rule.runOnUiThread {
            val info = EditorInfo()
            val connection = checkNotNull(find(rule.activity.window.decorView)).onCreateInputConnection(info)
            info to checkNotNull(connection)
        }
    }
}
