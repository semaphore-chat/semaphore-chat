// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertTextContains
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasAnyDescendant
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasScrollAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.unit.dp
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.layout.PhonePane
import app.semaphorechat.android.kit.layout.SettingsLayout
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * Unfolding and folding inside one composition (MainActivity handles the size change itself), with
 * the real [ProfileScreen] (a [SettingsFrame]) in a [SettingsLayout]'s content pane, as the Lounge
 * twin [LoungeUnfoldTest]: a field's text and focus and the page's scroll position stay.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
class SettingsUnfoldTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private var width by mutableStateOf(PHONE)
    private var draft by mutableStateOf(ProfileDraft(displayName = "Ann"))

    private fun show() {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                Box(Modifier.size(width.dp, 600.dp)) {
                    KitRoot {
                        SettingsLayout(
                            nav = { Text("the sections") },
                            navLabel = "Sections",
                            content = {
                                val form = ProfileForm(id = "u-ann", username = "ann", draft = draft, dirty = true, changes = 1)
                                ProfileScreen(
                                    Load.Ready(form),
                                    ProfileActions(onChange = { field, text -> if (field == ProfileField.Bio) draft = draft.copy(bio = text) }),
                                    onBack = {},
                                )
                            },
                            contentLabel = "Page",
                            phonePane = PhonePane.Centre,
                            phoneContentBare = true,
                        )
                    }
                }
            }
        }
        rule.waitForIdle()
    }

    private fun resize(to: Int) {
        rule.runOnIdle { width = to }
        rule.waitForIdle()
    }

    /** The text input inside the tagged field. */
    private val input = hasSetTextAction() and hasAnyAncestor(hasTestTag(BIO))

    private fun scrolled(): Float {
        val scroller = rule.onNode(hasScrollAction() and hasAnyDescendant(hasTestTag(BIO)))
        return scroller.fetchSemanticsNode().config[SemanticsProperties.VerticalScrollAxisRange].value()
    }

    @Test
    fun anEditedFieldKeepsItsTextFocusAndScrollAcrossEveryUnfoldAndFold() {
        show()
        rule.onNode(hasScrollAction() and hasAnyDescendant(hasTestTag(BIO))).performScrollToNode(hasTestTag(BIO))
        rule.onNode(input).performClick()
        rule.onNode(input).performTextInput("typed on a phone")
        rule.onNode(input).assertIsFocused()
        assertTrue("the page is long enough to scroll", scrolled() > 0f)
        for (to in listOf(COMPACT, PHONE, WIDE, PHONE)) {
            resize(to)
            rule.onNode(input).assertTextContains("typed on a phone", substring = true)
            rule.onNode(input).assertIsFocused()
            assertTrue("the scroll position stays at $to dp", scrolled() > 0f)
            rule.onNodeWithTag(UNSAVED_BAR).assertExists()
        }
    }

    private companion object {
        const val BIO = "profile-bio"
        const val UNSAVED_BAR = "settings-unsaved-bar"
        const val PHONE = 392
        const val COMPACT = 800
        const val WIDE = 1250
    }
}
