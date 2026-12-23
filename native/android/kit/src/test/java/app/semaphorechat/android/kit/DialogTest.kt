// Semaphore Chat's Android Compose kit. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.kit

import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedDispatcherOwner
import androidx.activity.compose.LocalOnBackPressedDispatcherOwner
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import app.semaphorechat.android.kit.stories.StoryPalettes
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class DialogTest {
    @get:Rule
    val compose = createAndroidComposeRule<ComponentActivity>()

    private val palette = StoryPalettes.palette("#8E75FF", "dark", "minimal")

    private fun confirm(
        open: Boolean = true,
        busy: Boolean = false,
        error: String? = null,
        onConfirm: () -> Unit = {},
        onCancel: () -> Unit = {},
    ) = compose.setContent {
        SemaphoreTheme(palette) {
            KitRoot {
                ConfirmDialog(
                    open = open,
                    title = "Leave Launch crew?",
                    description = "You'll stop getting its messages.",
                    confirmLabel = "Leave group",
                    onConfirm = onConfirm,
                    onCancel = onCancel,
                    busy = busy,
                    error = error,
                )
            }
        }
    }

    @Test
    fun aClosedDialogDrawsNothing() {
        confirm(open = false)
        compose.onNodeWithText("Leave Launch crew?").assertDoesNotExist()
        compose.onNodeWithText("Leave group").assertDoesNotExist()
    }

    @Test
    fun anOpenDialogNamesWhatIsLostAndItsButtonsAnswer() {
        var confirmed = 0
        var cancelled = 0
        confirm(onConfirm = { confirmed++ }, onCancel = { cancelled++ })
        compose.onNodeWithText("Leave Launch crew?").assert(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading))
        compose.onNodeWithText("You'll stop getting its messages.").assertExists()
        compose.onNodeWithText("Cancel").performClick()
        assertEquals(1, cancelled)
        assertEquals(0, confirmed)
        compose.onNodeWithText("Leave group").performClick()
        assertEquals(1, confirmed)
    }

    @Test
    fun aBusyConfirmCannotBePressedOrWithdrawn() {
        var confirmed = 0
        var cancelled = 0
        confirm(busy = true, onConfirm = { confirmed++ }, onCancel = { cancelled++ })
        // The confirm keeps its label while it spins, and says it is busy.
        compose.onNodeWithText("Leave group").assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "Busy"))
        compose.onNodeWithText("Leave group").performClick()
        compose.onNodeWithText("Cancel").assertIsNotEnabled()
        compose.onNodeWithText("Cancel").performClick()
        assertEquals(0, confirmed)
        assertEquals(0, cancelled)
    }

    @Test
    fun aFailureStaysInTheDialogForTheSameButtonToRetry() {
        var confirmed = 0
        confirm(error = "Couldn't leave the group. Try again.", onConfirm = { confirmed++ })
        compose.onNodeWithText("Couldn't leave the group. Try again.").assertExists()
        compose.onNodeWithText("Leave group").performClick()
        assertEquals(1, confirmed)
    }

    @Test
    fun backClosesTheOpenDialogNotTheSheetItWasClosedUnder() {
        var open by mutableStateOf(false)
        var sheetClosed = 0
        var cancelled = 0
        lateinit var owner: OnBackPressedDispatcherOwner
        compose.setContent {
            owner = checkNotNull(LocalOnBackPressedDispatcherOwner.current) { "no Back dispatcher owner" }
            SemaphoreTheme(palette) {
                KitRoot {
                    // Composition order as DmSheetsHost has it: the dialog is in the tree, closed,
                    // before the details sheet opens over it.
                    ConfirmDialog(
                        open = open,
                        title = "Leave Launch crew?",
                        description = "You'll stop getting its messages.",
                        confirmLabel = "Leave group",
                        onConfirm = {},
                        onCancel = { cancelled++ },
                    )
                    Sheet(open = true, onClose = { sheetClosed++ }, title = "Priya") {}
                }
            }
        }
        compose.runOnIdle { open = true }
        compose.runOnIdle { owner.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
        assertEquals("the open dialog took Back", 1, cancelled)
        assertEquals("the sheet under it kept it", 0, sheetClosed)
    }

    @Test
    fun aPlainDialogShowsItsContentAndActionsInOrder() {
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    Dialog(open = true, onClose = {}, title = "Rename group", content = { Text("A field goes here") }) {
                        Button("Cancel", onClick = {})
                        Button("Save", onClick = {})
                    }
                }
            }
        }
        compose.onNodeWithText("Rename group").assertExists()
        compose.onNodeWithText("A field goes here").assertExists()
        compose.onNodeWithText("Save").assertExists()
    }

    @Test
    fun aTypedConfirmWaitsForThePhrase() {
        var typed by mutableStateOf("")
        var confirmed = 0
        compose.setContent {
            SemaphoreTheme(palette) {
                KitRoot {
                    ConfirmDialog(
                        open = true,
                        title = "Delete Lumen Studio?",
                        description = "Its channels, messages, roles and files go for everyone.",
                        confirmLabel = "Delete community",
                        onConfirm = { confirmed++ },
                        onCancel = {},
                        phrase = ConfirmPhrase("Lumen Studio", typed, { typed = it }, label = "Community name"),
                    )
                }
            }
        }
        compose.onNodeWithText("Type \u201cLumen Studio\u201d to confirm.").assertExists()
        compose.onNodeWithText("Delete community").assertIsNotEnabled()
        compose.onNodeWithText("Delete community").performClick()
        assertEquals(0, confirmed)
        compose.onNode(hasSetTextAction() and hasAnyAncestor(hasTestTag(CONFIRM_PHRASE_TAG)), useUnmergedTree = true).performTextInput("lumen studio")
        compose.onNodeWithText("Delete community").assertIsNotEnabled()
        typed = "  Lumen Studio "
        compose.onNodeWithText("Delete community").assertIsEnabled()
        compose.onNodeWithText("Delete community").performClick()
        assertEquals(1, confirmed)
    }

    @Test
    fun aPhraseIsTheSameTextWithoutTheSpacesAroundIt() {
        listOf(
            Triple("Northwind", "Northwind", true),
            Triple("  Northwind  ", "Northwind", true),
            Triple("Northwind", "  Northwind ", true),
            Triple("northwind", "Northwind", false),
            Triple("Northwin", "Northwind", false),
            Triple("", "Northwind", false),
            Triple("", "", false),
            Triple("  ", "  ", false),
            Triple("Caf\u00e9", "Caf\u00e9", true),
            Triple("Cafe", "Caf\u00e9", false),
            Triple("Cafe\u0301", "Caf\u00e9", false),
            Triple("\ud83d\ude80 Launch", "\ud83d\ude80 Launch", true),
            // One set of edge spaces in every client: Unicode White_Space and U+FEFF.
            Triple("\uFEFFLumen", "Lumen", true),
            Triple("Lumen", "\uFEFFLumen", true),
            Triple("\u0085Lumen\u0085", "Lumen", true),
            Triple("\u00A0Lumen\u3000", "Lumen", true),
            Triple("\u001CLumen", "Lumen", false),
            Triple("Lumen\u200B", "Lumen", false),
            Triple("\uFEFF", "\uFEFF", false),
        ).forEach { (typed, phrase, ok) -> assertEquals("$typed vs $phrase", ok, confirmsPhrase(typed, phrase)) }
    }
}
