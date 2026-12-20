// Semaphore Chat's Android kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Column
import androidx.compose.ui.autofill.ContentDataType
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** A credential field tells Autofill what it holds; any other field says nothing. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class TextFieldAutofillTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun aCredentialFieldCarriesItsContentType() {
        rule.setContent {
            SemaphoreTheme(palette = STORY_THEMES.first().palette) {
                KitRoot {
                    Column {
                        TextField("", {}, label = "Username", contentType = TextFieldContent.Username)
                        TextField("", {}, label = "Password", type = TextFieldType.Password, contentType = TextFieldContent.Password)
                        TextField("", {}, label = "New password", type = TextFieldType.Password, contentType = TextFieldContent.NewPassword)
                        TextField("", {}, label = "Email", type = TextFieldType.Email, contentType = TextFieldContent.Email)
                        TextField("", {}, label = "Search")
                    }
                }
            }
        }
        fun holds(type: ContentType) = SemanticsMatcher.expectValue(SemanticsProperties.ContentType, type)
        rule.onNodeWithContentDescription("Username").assert(holds(ContentType.Username))
        rule.onNodeWithContentDescription("Password").assert(holds(ContentType.Password))
        rule.onNodeWithContentDescription("New password").assert(holds(ContentType.NewPassword))
        rule.onNodeWithContentDescription("Email").assert(holds(ContentType.EmailAddress))
        rule.onNodeWithContentDescription("Search").assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.ContentType))
    }

    @Test
    fun aPasswordFieldWithNoContentTypeIsMarkedNotForAutofill() {
        rule.setContent {
            SemaphoreTheme(palette = STORY_THEMES.first().palette) {
                KitRoot {
                    Column {
                        PasswordField("", {}, label = "Theirs", contentType = null)
                        PasswordField("", {}, label = "Mine")
                    }
                }
            }
        }
        rule.onNodeWithContentDescription("Theirs").assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.ContentType))
        rule.onNodeWithContentDescription("Theirs").assert(SemanticsMatcher.expectValue(SemanticsProperties.ContentDataType, ContentDataType.None))
        rule.onNodeWithContentDescription("Mine").assert(SemanticsMatcher.expectValue(SemanticsProperties.ContentType, ContentType.Password))
    }
}
