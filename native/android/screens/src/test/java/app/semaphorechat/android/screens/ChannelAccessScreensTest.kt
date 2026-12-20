// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Settings > Private channels, a channel's Members and Webhooks, and the editor's rows to them. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ChannelAccessScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun show(content: @Composable () -> Unit) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } }
    }

    private fun field(tag: String) = SemanticsMatcher.keyIsDefined(SemanticsProperties.EditableText) and hasAnyAncestor(hasTestTag(tag))

    private val secret = ChannelAdminItem("p1", "secret", isPrivate = true)
    private val ada = PersonRow("ada", "Ada", "@ada")
    private val bob = PersonRow("bob", "bob")

    @Test
    fun privateChannelsListsOnlyThePrivateOnesAndOpensTheirMembers() {
        val opened = mutableListOf<String>()
        show {
            PrivateChannelsScreen(
                PrivateChannelsModel(Load.Ready(listOf(ChannelAdminItem("g", "general"), secret))),
                onOpen = { opened += it },
                onRetry = {},
                onBack = {},
            )
        }
        rule.onAllNodesWithTag(ChannelAccessTags.privateChannel("g")).assertCountEquals(0)
        rule.onNodeWithTag(ChannelAccessTags.privateChannel("p1")).performClick()
        assertEquals(listOf("p1"), opened)
    }

    @Test
    fun noPrivateChannelsSaysWhereToMakeOne() {
        show { PrivateChannelsScreen(PrivateChannelsModel(Load.Ready(listOf(ChannelAdminItem("g", "general")))), {}, {}, {}) }
        rule.onNodeWithText(PrivateMembersText.NO_PRIVATE).assertExists()
    }

    @Test
    fun membersRemoveAsksAndAddSendsThePerson() {
        val model = mutableStateOf(ChannelMembersModel(secret, Load.Ready(listOf(ada)), Load.Ready(listOf(bob))))
        val added = mutableListOf<String>()
        var confirmed = 0
        show {
            ChannelMembersScreen(
                model.value,
                ChannelMembersActions(
                    onAdd = { added += it.id },
                    onAskRemove = { model.value = model.value.copy(confirmRemove = it) },
                    onConfirmRemove = { confirmed++ },
                ),
                onBack = {},
            )
        }
        rule.onNodeWithText(PrivateMembersText.count(1)).assertExists()
        rule.onNodeWithContentDescription(PrivateMembersText.removeLabel("Ada")).performClick()
        rule.onNodeWithText(PrivateMembersText.removeTitle("Ada", "#secret")).assertExists()
        rule.onNodeWithText(PrivateMembersText.REMOVE).performClick()
        assertEquals(1, confirmed)
        model.value = model.value.copy(confirmRemove = null)
        rule.onNodeWithTag(ChannelAccessTags.add("bob")).performScrollTo().performClick()
        assertEquals(listOf("bob"), added)
    }

    @Test
    fun withOneMemberRightOnlyThatActionShows() {
        val model = mutableStateOf(
            ChannelMembersModel(secret, Load.Ready(listOf(ada)), Load.Ready(listOf(bob)), canAdd = true, canRemove = false),
        )
        show { ChannelMembersScreen(model.value, ChannelMembersActions(), onBack = {}) }
        rule.onNodeWithTag(ChannelAccessTags.SEARCH).assertExists()
        rule.onNodeWithTag(ChannelAccessTags.add("bob")).performScrollTo().assertExists()
        rule.onAllNodesWithTag(ChannelAccessTags.remove("ada")).assertCountEquals(0)
        model.value = model.value.copy(canAdd = false, canRemove = true)
        rule.onAllNodesWithTag(ChannelAccessTags.SEARCH).assertCountEquals(0)
        rule.onAllNodesWithTag(ChannelAccessTags.add("bob")).assertCountEquals(0)
        rule.onNodeWithTag(ChannelAccessTags.remove("ada")).assertExists()
    }

    @Test
    fun aRefusedRemoveShowsTheServersWordsInTheQuestion() {
        show {
            ChannelMembersScreen(
                ChannelMembersModel(secret, Load.Ready(emptyList()), Load.Ready(emptyList()), confirmRemove = ada, removeError = "Missing permission"),
                ChannelMembersActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText("Missing permission").assertExists()
    }

    @Test
    fun aTruncatedCommunitySaysOnlyItsFirstMembersCanBeFound() {
        val model = mutableStateOf(ChannelMembersModel(secret, Load.Ready(listOf(ada)), Load.Ready(listOf(bob))))
        show { ChannelMembersScreen(model.value, ChannelMembersActions(), {}) }
        rule.onAllNodesWithText(PrivateMembersText.TRUNCATED).assertCountEquals(0)
        model.value = model.value.copy(truncated = true)
        rule.onNodeWithText(PrivateMembersText.TRUNCATED).performScrollTo().assertExists()
        // With no match too: the note says why someone may be missing.
        model.value = model.value.copy(query = "zed", candidates = Load.Ready(emptyList()))
        rule.onNodeWithText(PrivateMembersText.TRUNCATED).performScrollTo().assertExists()
    }

    @Test
    fun noCandidatesSaysWhy() {
        show { ChannelMembersScreen(ChannelMembersModel(secret, Load.Ready(listOf(ada)), Load.Ready(emptyList())), ChannelMembersActions(), {}) }
        rule.onNodeWithText(PrivateMembersText.ALL_IN).performScrollTo().assertExists()
    }

    @Test
    fun webhookCreateSendsAndTheUrlCardCopiesAndAsksOnDone() {
        val model = mutableStateOf(WebhooksModel(ChannelAdminItem("t", "deploys"), Load.Ready(emptyList())))
        var created = 0
        val copied = mutableListOf<String>()
        var done = 0
        show {
            WebhooksScreen(
                model.value,
                WebhooksActions(
                    onName = { model.value = model.value.copy(draft = model.value.draft.copy(name = it)) },
                    onCreate = { created++ },
                    onCopy = { copied += it },
                    onDone = { done++ },
                ),
                onBack = {},
            )
        }
        rule.onNode(field(ChannelAccessTags.WEBHOOK_NAME), useUnmergedTree = true).performTextInput("CI")
        assertEquals("CI", model.value.draft.name)
        rule.onNodeWithTag(ChannelAccessTags.WEBHOOK_CREATE).performScrollTo().performClick()
        assertEquals(1, created)
        model.value = model.value.copy(secret = WebhookSecret("w1", "CI", "https://chat.example/api/webhooks/w1/abc"))
        rule.onNodeWithText("https://chat.example/api/webhooks/w1/abc", useUnmergedTree = true).assertExists()
        rule.onNodeWithTag(ChannelAccessTags.SECRET_COPY).performScrollTo().performClick()
        assertEquals(listOf("https://chat.example/api/webhooks/w1/abc"), copied)
        rule.onNodeWithTag(ChannelAccessTags.SECRET_DONE).performClick()
        assertEquals(1, done)
        model.value = model.value.copy(confirmClose = true)
        rule.onNodeWithText(WebhookText.CLOSE_BODY).assertExists()
    }

    @Test
    fun backWithAnUncopiedUrlAsksInsteadOfLeaving() {
        var left = 0
        var back = 0
        show {
            WebhooksScreen(
                WebhooksModel(ChannelAdminItem("t", "deploys"), Load.Ready(emptyList()), secret = WebhookSecret("w1", "CI", "https://x/y")),
                WebhooksActions(onLeave = { left++ }),
                onBack = { back++ },
            )
        }
        rule.onNodeWithContentDescription(SettingsText.BACK).performClick()
        assertEquals(1 to 0, left to back)
    }

    @Test
    fun webhookDeleteAsks() {
        val model = mutableStateOf(WebhooksModel(ChannelAdminItem("t", "deploys"), Load.Ready(listOf(WebhookItem("w1", "CI", "Created Nov 10, 2026")))))
        var confirmed = 0
        show {
            WebhooksScreen(
                model.value,
                WebhooksActions(onAskDelete = { model.value = model.value.copy(confirmDelete = it) }, onConfirmDelete = { confirmed++ }),
                onBack = {},
            )
        }
        rule.onNodeWithContentDescription(WebhookText.deleteLabel("CI")).performScrollTo().performClick()
        rule.onNodeWithText(WebhookText.DELETE_BODY).assertExists()
        rule.onNodeWithText(WebhookText.DELETE).performClick()
        assertEquals(1, confirmed)
    }

    @Test
    fun theEditorOffersMembersAndWebhooksWhereAllowed() {
        var members = 0
        var webhooks = 0
        show {
            ChannelEditScreen(
                Load.Ready(ChannelEditForm(secret, canMembers = true, canWebhooks = true)),
                ChannelEditActions(onMembers = { members++ }, onWebhooks = { webhooks++ }),
                onBack = {},
            )
        }
        rule.onNodeWithTag(ChannelSettingsTags.MEMBERS).performScrollTo().performClick()
        rule.onNodeWithTag(ChannelSettingsTags.WEBHOOKS).performScrollTo().performClick()
        assertEquals(1 to 1, members to webhooks)
    }

    @Test
    fun aWebhooksOnlyUserGetsTheRowsSheetWithJustWebhooks() {
        val opened = mutableListOf<String>()
        show {
            ChannelsScreen(
                ChannelsPageModel(Load.Ready(listOf(ChannelAdminItem("t", "deploys"))), ChannelRights(webhooks = true), open = "t"),
                ChannelsPageActions(onWebhooks = { opened += it }),
                onBack = {},
            )
        }
        rule.onAllNodesWithTag(ChannelSettingsTags.EDIT).assertCountEquals(0)
        rule.onAllNodesWithTag(ChannelSettingsTags.MOVE_UP).assertCountEquals(0)
        rule.onNodeWithTag(ChannelSettingsTags.WEBHOOKS).performClick()
        assertEquals(listOf("t"), opened)
    }
}
