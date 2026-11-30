// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * A group DM's row names the group once: the stack of faces beside the name is decorative, so
 * TalkBack reads the row's name as the row's text and not again from the avatars.
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class InboxRowSemanticsTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val group = DmItem(
        id = "dm-launch",
        name = "Launch crew 🚀",
        isGroup = true,
        people = listOf(DmPerson("u-sam", "Sam"), DmPerson("u-noor", "Noor")),
        preview = "Sam: Signed off. Ship it.",
        atMs = NOW,
        unread = 3,
    )

    @Test
    fun aGroupRowSaysItsNameOnce() {
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    InboxScreen(
                        communities = Load.Ready(emptyList()),
                        inbox = InboxModel(
                            counts = InboxCounts(directMessages = 3),
                            dms = Load.Ready(listOf(group)),
                            mentions = Load.Ready(emptyList()),
                        ),
                        format = ChatFormat.fixed(NOW),
                        actions = InboxActions(),
                        allOpen = false,
                        sheetQuery = "",
                        onSheetQuery = {},
                        onOpenCommunity = {},
                        onOpenAll = {},
                        onCloseAll = {},
                    )
                }
            }
        }
        val row = rule.onNodeWithText(group.name).fetchSemanticsNode()
        val text = row.config.getOrNull(SemanticsProperties.Text).orEmpty().joinToString(" ") { it.text }
        val descriptions = row.config.getOrNull(SemanticsProperties.ContentDescription).orEmpty().joinToString(" ")
        val spoken = "$text $descriptions"
        assertEquals("the group's name, spoken once: $spoken", 1, Regex(Regex.escape(group.name)).findAll(spoken).count())
    }

    private companion object {
        /** Friday 18 September 2026, 20:30 UTC: the stories' "now". */
        const val NOW = 1_789_763_400_000L
    }
}
