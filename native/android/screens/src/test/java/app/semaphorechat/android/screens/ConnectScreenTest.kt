// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The connect screen's scheme selector, its plain-http notice and its address error. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ConnectScreenTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun theSchemeSelectorShowsTheHttpNoticeAndAnAddressError() {
        var state by mutableStateOf(ConnectState(scheme = ServerScheme.Http, url = "chat.example.com"))
        var chosen: ServerScheme? = null
        rule.setContent {
            SemaphoreTheme(palette = STORY_THEMES.first().palette) {
                KitRoot {
                    ConnectScreen(
                        state = state,
                        onSchemeChange = { chosen = it },
                        onUrlChange = { state = state.copy(url = it) },
                        onConnect = {},
                        onContinue = {},
                        onOpenWeb = {},
                    )
                }
            }
        }

        rule.onNodeWithText(INSECURE_NOTICE).assertExists()
        rule.onNodeWithContentDescription("Protocol").performClick()
        rule.onNodeWithText("https://").performClick()
        assertEquals(ServerScheme.Https, chosen)

        state = state.copy(urlError = "Enter only the server address, like chat.example.com")
        rule.waitForIdle()
        rule.onNodeWithText("Enter only the server address, like chat.example.com").assertExists()
    }
}
