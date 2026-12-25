// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composer
import androidx.compose.runtime.CompositionTracer
import androidx.compose.runtime.InternalComposeTracingApi
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTouchInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.LIST_ROW_SUFFIX_TAG
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** Who is in a voice room on the community home: their marks, and what a press on a person does. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class VoiceRoomCardTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val log = mutableListOf<String>()
    private val sam = PersonItem("sam", "Sam", muted = true)
    private val noor = PersonItem("noor", "Noor", serverMuted = true, deafened = true)
    private val ivan = PersonItem("ivan", "Ivan")

    private fun show(room: VoiceRoomItem) {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    VoiceRoomCard(room, onWatchLive = { log += "watch $it" }, onOpenPerson = { log += "profile $it" })
                }
            }
        }
    }

    @Test
    fun everyoneIsNamedWithTheirMarks() {
        show(VoiceRoomItem("v", "Lounge", listOf(sam, noor, ivan)))
        rule.onNodeWithText("Ivan").assertExists()
        rule.onNodeWithContentDescription(VoiceMarkText.MUTED, useUnmergedTree = true).assertExists()
        rule.onNodeWithContentDescription(VoiceMarkText.SERVER_MUTED, useUnmergedTree = true).assertExists()
        rule.onNodeWithContentDescription(VoiceMarkText.DEAFENED, useUnmergedTree = true).assertExists()
    }

    @Test
    fun aPressOpensTheProfileAndOnSomeoneLiveTheShare() {
        show(VoiceRoomItem("v", "Lounge", listOf(sam, ivan), live = listOf(sam)))
        rule.onNodeWithText("Ivan").performClick()
        rule.onNodeWithText("Sam").performClick()
        rule.onNodeWithText("Sam").performTouchInput { longClick() }
        assertEquals(listOf("profile ivan", "watch sam", "profile sam"), log)
    }

    @Test
    fun yourOwnRowSaysYou() {
        show(VoiceRoomItem("v", "Lounge", listOf(sam, ivan.copy(you = true))))
        rule.onNodeWithText("Ivan (you)").assertExists()
        rule.onNodeWithText("Sam").assertExists()
    }

    @Test
    // Real text measuring: without it a letter is a pixel and nothing is ever cut.
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun aLongNameIsCutBeforeYouIs() {
        val name = "Bartholomew Featherstonehaugh-Cholmondeley of the Upper Marshes"
        show(VoiceRoomItem("v", "Lounge", listOf(ivan.copy(name = name, you = true))))
        val row = rule.onNodeWithText("$name (you)").getUnclippedBoundsInRoot()
        // "(you)" is a text of its own, which is laid out first: drawn whole, inside the card.
        val you = rule.onNodeWithTag(LIST_ROW_SUFFIX_TAG, useUnmergedTree = true).getUnclippedBoundsInRoot()
        assertTrue("$you", (you.right - you.left).value > 20f)
        assertTrue("$you in $row", you.right.value <= 360f)
    }

    @Test
    fun theRoomSaysHowManyAreInIt() {
        show(VoiceRoomItem("v", "Lounge", listOf(sam, noor, ivan)))
        rule.onNodeWithContentDescription(LoungeText.peopleInRoom(3)).assertExists()
        assertEquals("1 person", LoungeText.peopleInRoom(1))
    }

    @Test
    fun rowsAreAPressTargetHighAndTouch() {
        show(VoiceRoomItem("v", "Lounge", listOf(sam, noor, ivan)))
        fun row(name: String) = rule.onNodeWithText(name).getUnclippedBoundsInRoot()
        assertEquals(48f, (row("Sam").bottom - row("Sam").top).value, 0.5f)
        assertEquals(row("Sam").bottom.value, row("Noor").top.value, 0.5f)
    }

    /**
     * Who is talking changes all the time: in a full room only the row it changed is composed again.
     * The compiler's trace markers name each composable body that runs; a skipped one has none.
     */
    @OptIn(InternalComposeTracingApi::class)
    @Test
    fun aChangeOfWhoIsTalkingComposesOneRow() {
        val rows = mutableListOf<String>()
        var tracing = true
        Composer.setTracer(object : CompositionTracer {
            override fun isTraceInProgress() = tracing
            override fun traceEventStart(key: Int, dirty1: Int, dirty2: Int, info: String) {
                if (".VoicePersonRow (" in info) rows += info
            }
            override fun traceEventEnd() = Unit
        })
        try {
            val people = (1..30).map { PersonItem("p$it", "Person $it") }
            val room = mutableStateOf(VoiceRoomItem("v", "Lounge", people))
            val open: (String) -> Unit = {}
            rule.setContent {
                SemaphoreTheme(STORY_THEMES.first().palette) {
                    KitRoot { VoiceRoomCard(room.value, onOpenPerson = open) }
                }
            }
            rule.waitForIdle()
            assertEquals("the markers are there", 30, rows.size)
            rows.clear()
            // New copies of everyone, as the call's read makes them; only one is different.
            room.value = room.value.copy(people = people.map { it.copy(speaking = it.id == "p7") })
            rule.waitForIdle()
            assertEquals(1, rows.size)
        } finally {
            tracing = false
        }
    }

    @Test
    fun anEmptyRoomSaysSo() {
        show(VoiceRoomItem("v", "Standup"))
        rule.onNodeWithText(LoungeText.NOBODY_HERE).assertExists()
    }
}
