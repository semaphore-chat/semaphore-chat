// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import app.semaphorechat.android.kit.voice.VoiceParticipant
import app.semaphorechat.android.kit.voice.description
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Voices in replays: the call's notices, the marks' sentences and the Privacy switch. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ReplayVoicesTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val mike = "Mike's replay includes voices"
    private val long = "A person with a very long display name that cannot fit on one line's replay includes voices"

    private fun show(content: @Composable () -> Unit) {
        rule.setContent { SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { Column { content() } } } }
    }

    private val items = listOf(ReplayNoticeItem("mike", mike), ReplayNoticeItem("ana", long))

    @Test
    fun oneCardSaysEachPersonInFullAndDismissesThoseItShows() {
        val closed = mutableListOf<List<String>>()
        var settings = 0
        show { ReplayNotices(items, "the line", { settings++ }, { closed += it }) }
        rule.onNodeWithText("$mike\n$long").assertExists()
        rule.onNodeWithText("the line").assertDoesNotExist()
        // TalkBack says it politely.
        val polite = SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite)
        assertEquals(1, rule.onAllNodes(polite).fetchSemanticsNodes().size)
        rule.onNodeWithText(REPLAY_NOTICE_SETTINGS).performClick()
        rule.onNodeWithContentDescription(app.semaphorechat.android.kit.KitText.DISMISS).performClick()
        assertEquals(1, settings)
        assertEquals(listOf(listOf("mike", "ana")), closed)
    }

    @Test
    fun theShortFormIsTheOneLineWithSettingsAsAnIcon() {
        var settings = 0
        show { ReplayNotices(items, "Replay includes voices: Mike, Ana", { settings++ }, {}, short = true) }
        rule.onNodeWithText("Replay includes voices: Mike, Ana").assertExists()
        rule.onNodeWithContentDescription(REPLAY_NOTICE_SETTINGS).performClick()
        assertEquals(1, settings)
    }

    @Test
    fun aPersonsMarkIsInTheirDescriptionAndTheirSheetSaysIt() {
        val person = VoiceParticipant("mike", "Mike", replay = mike)
        assertEquals("Mike, $mike", person.description())
        show {
            ParticipantSheet(
                VoiceCallModel("Lounge", CallStatus.Connected, listOf(person), sheet = ParticipantSheetState("mike")),
                ParticipantActions(),
            )
        }
        rule.onNodeWithText(mike).assertExists()
    }

    @Test
    fun aMarkBeforeJoiningShowsTheSentenceWhenPressed() {
        show { Column { PrejoinContent(PrejoinModel("Lounge", listOf(PrejoinPerson("mike", "Mike", replay = mike)), JoinMode.Full), onJoin = {}) } }
        rule.onNodeWithText(mike).assertDoesNotExist()
        rule.onNodeWithContentDescription(mike).performClick()
        rule.onNodeWithText(mike).assertExists()
    }

    private fun setting(available: Boolean = true, on: Boolean = false, saving: Boolean = false, problem: String? = null) =
        PrivacyModel(ready = true, replay = ReplayVoiceModel(LABEL, "note", available, on, saving, problem))

    @Test
    fun theSwitchStaysUsableWhileSaving() {
        val set = mutableListOf<Boolean>()
        show { PrivacyScreen(setting(on = true, saving = true), PrivacyActions(onKeepVoiceOut = { set += it }), {}) }
        rule.onNodeWithText(SettingsText.REPLAY_SAVING).assertExists()
        rule.onNodeWithText(LABEL).assertIsOn().performClick()
        assertEquals(listOf(false), set)
    }

    @Test
    fun aFailedSaveIsOffAndSaysSo() {
        show { PrivacyScreen(setting(problem = "Couldn't save."), PrivacyActions(), {}) }
        rule.onNodeWithText(LABEL).assertIsOff()
        rule.onNodeWithText("Couldn't save.").assertExists()
    }

    @Test
    fun aServerWithoutTheSettingDisablesIt() {
        show { PrivacyScreen(setting(available = false, problem = "Not on this server."), PrivacyActions(), {}) }
        rule.onNodeWithText(LABEL).assertIsNotEnabled()
        rule.onNodeWithText("Not on this server.").assertExists()
    }

    private companion object {
        const val LABEL = "Keep my voice out of replays"
    }
}
