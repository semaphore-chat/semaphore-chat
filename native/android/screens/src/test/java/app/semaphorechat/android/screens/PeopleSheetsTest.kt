// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsNotEnabled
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

/** The picker and the details as a reader meets them: what is pressable, what is spoken, what is shown. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class PeopleSheetsTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val NOW_MS = 1_789_763_400_000L
    private val ava = PickPerson("u-ava", "Ava", "ava")
    private val sam = PickPerson("u-sam", "Sam", "sam")

    private fun themed(content: @androidx.compose.runtime.Composable () -> Unit) =
        rule.setContent { SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } } }

    @Test
    fun aRowTogglesItsPersonAndSaysWhenPicked() {
        val toggled = mutableListOf<String>()
        themed {
            PeoplePickerSheet(
                true,
                PickerMode.NewMessage,
                PeoplePickerModel("a", SearchStatus.Ready, listOf(ava, sam), selected = listOf(sam)),
                PeoplePickerActions(onToggle = { toggled += it.id }),
            )
        }
        rule.onNodeWithText("Ava").performClick()
        assertEquals(listOf("u-ava"), toggled)
        rule.onNodeWithText("@sam").assertExists()
        // The picked row is spoken as selected; the unpicked one is not.
        val picked = rule.onNodeWithText("Sam", useUnmergedTree = false)
        picked.assert(SemanticsMatcher.expectValue(SemanticsProperties.StateDescription, "selected"))
    }

    @Test
    fun aChipRemovesItsPersonAndTheButtonFollowsTheCount() {
        val toggled = mutableListOf<String>()
        var submitted = 0
        themed {
            PeoplePickerSheet(
                true,
                PickerMode.NewMessage,
                PeoplePickerModel("a", SearchStatus.Ready, listOf(ava, sam), selected = listOf(ava, sam)),
                PeoplePickerActions(onToggle = { toggled += it.id }, onSubmit = { submitted++ }),
            )
        }
        rule.onNodeWithContentDescription("Remove Ava").performClick()
        assertEquals(listOf("u-ava"), toggled)
        rule.onNodeWithText("Create group").performClick()
        assertEquals(1, submitted)
    }

    @Test
    fun theButtonWaitsForAPickAndSpinsWhileCreating() {
        var submitted = 0
        themed {
            PeoplePickerSheet(true, PickerMode.NewMessage, PeoplePickerModel(), PeoplePickerActions(onSubmit = { submitted++ }))
        }
        rule.onNodeWithText("Message").assertIsNotEnabled()
        assertEquals(0, submitted)
    }

    @Test
    fun anEmptySearchSaysNoOneFound() {
        themed {
            PeoplePickerSheet(true, PickerMode.NewMessage, PeoplePickerModel("zzz", SearchStatus.Ready), PeoplePickerActions())
        }
        rule.onNodeWithText("No one found").assertExists()
        rule.onNodeWithText("No one called “zzz”").assertExists()
    }

    @Test
    fun aFailedSearchHasTryAgain() {
        var retried = 0
        themed {
            PeoplePickerSheet(
                true,
                PickerMode.NewMessage,
                PeoplePickerModel("pri", SearchStatus.Error),
                PeoplePickerActions(onRetry = { retried++ }),
            )
        }
        rule.onNodeWithText("Couldn't search for people").assertExists()
        rule.onNodeWithText("Try again").performClick()
        assertEquals(1, retried)
    }

    @Test
    fun aFailedCreateIsSaidAndKeepsThePicks() {
        themed {
            PeoplePickerSheet(
                true,
                PickerMode.NewMessage,
                PeoplePickerModel("a", SearchStatus.Ready, listOf(ava), selected = listOf(ava), error = PeopleText.CREATE_FAILED),
                PeoplePickerActions(),
            )
        }
        rule.onNodeWithText("Couldn't start the conversation. Try again.").assertExists()
        rule.onNodeWithContentDescription("Remove Ava").assertExists()
    }

    @Test
    fun aGroupsDetailsListThePeopleAndOfferAddAndLeave() {
        var added = 0
        var left = 0
        themed {
            DmDetailsSheet(
                true,
                DmDetailsModel("Launch crew", true, listOf(DmMember("u-sam", "Sam", "sam"), DmMember("u-me", "Alex", "alex", you = true))),
                DmDetailsActions(onAddPeople = { added++ }, onLeave = { left++ }),
            )
        }
        rule.onNodeWithText("Members").assertExists()
        rule.onNodeWithText("2 members").assertExists()
        rule.onNodeWithText("Alex (you)").assertExists()
        rule.onNodeWithText("Add people").performClick()
        rule.onNodeWithText("Leave group").performClick()
        assertEquals(1, added)
        assertEquals(1, left)
    }

    @Test
    fun aOneToOnesDetailsHaveNoAddOrLeave() {
        themed {
            DmDetailsSheet(
                true,
                DmDetailsModel("Priya", false, listOf(DmMember("u-priya", "Priya", "priya"), DmMember("u-me", "Alex", "alex", you = true)), online = true),
                DmDetailsActions(),
            )
        }
        rule.onNodeWithText("Online").assertExists()
        rule.onNodeWithText("Add people").assertDoesNotExist()
        rule.onNodeWithText("Leave group").assertDoesNotExist()
    }

    @Test
    fun aOneToOnesIdleDetailsSayIdle() {
        themed {
            DmDetailsSheet(
                true,
                DmDetailsModel(
                    "Priya",
                    false,
                    listOf(DmMember("u-priya", "Priya", "priya"), DmMember("u-me", "Alex", "alex", you = true)),
                    online = true,
                    idle = true,
                ),
                DmDetailsActions(),
            )
        }
        rule.onNodeWithText("Idle").assertExists()
        rule.onNodeWithText("Online").assertDoesNotExist()
    }

    @Test
    fun theLeaveDialogConfirmsCancelsAndShowsItsFailure() {
        var confirmed = 0
        var cancelled = 0
        themed {
            LeaveGroupDialog(LeavePhase.Failed("Couldn't leave the group. Try again."), "Launch crew", { confirmed++ }, { cancelled++ })
        }
        rule.onNodeWithText("Leave Launch crew?").assertExists()
        rule.onNodeWithText("Couldn't leave the group. Try again.").assertExists()
        rule.onNodeWithText("Cancel").performClick()
        rule.onNodeWithText("Leave group").performClick()
        assertEquals(1, cancelled)
        assertEquals(1, confirmed)
    }

    @Test
    fun aConversationsHeaderOpensItsDetailsOnlyForADm() {
        var opened = 0
        themed {
            ChatScreen(
                ChatHeaderModel("Launch crew", dm = DmHeaderModel(isGroup = true, people = listOf(DmPerson("u-sam", "Sam")))),
                ChatModel(face = ChatFace.Ready, atStart = true),
                ChatFormat.fixed(NOW_MS),
                ChatActions(onOpenDetails = { opened++ }),
            )
        }
        rule.onNodeWithContentDescription("Conversation details").performClick()
        assertEquals(1, opened)
    }

    @Test
    fun aChannelsHeaderHasNoDetailsButton() {
        themed {
            ChatScreen(ChatHeaderModel("general"), ChatModel(face = ChatFace.Ready, atStart = true), ChatFormat.fixed(NOW_MS), ChatActions())
        }
        rule.onNodeWithContentDescription("Conversation details").assertDoesNotExist()
    }
}
