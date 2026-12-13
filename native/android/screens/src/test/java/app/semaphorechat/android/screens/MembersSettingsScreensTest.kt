// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import java.time.ZoneOffset
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Settings > Members, Settings > Mention groups and a group's editor. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class MembersSettingsScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun show(content: @Composable () -> Unit) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } }
    }

    private fun field(tag: String) = SemanticsMatcher.keyIsDefined(SemanticsProperties.EditableText) and hasAnyAncestor(hasTestTag(tag))

    private val me = MemberAdminRow(PersonRow("me", "Me"), "Owner", me = true)
    private val ada = MemberAdminRow(PersonRow("ada", "Ada", "@ada"), "Mod", 1_800_000_000_000L)
    private val bob = MemberAdminRow(PersonRow("bob", "bob"))
    private val cy = PersonRow("cy", "Cy", "@cyrus")

    @Test
    fun aMembersRowOpensItsActionsButNotTheUsersOwn() {
        val opened = mutableListOf<String>()
        show {
            MembersSettingsScreen(
                MembersPageModel(Load.Ready(listOf(me, ada, bob)), canModerate = true),
                MembersPageActions(onOpen = { opened += it.person.id }),
                onBack = {},
                zone = ZoneOffset.UTC,
            )
        }
        rule.onNodeWithText("@ada · Joined Jan 15, 2027").assertExists()
        rule.onNodeWithTag(MembersSettingsTags.member("me")).performClick()
        rule.onNodeWithTag(MembersSettingsTags.member("ada")).performClick()
        assertEquals(listOf("ada"), opened)
        // Without the right to add, no search.
        rule.onAllNodesWithTag(MembersSettingsTags.SEARCH).assertCountEquals(0)
    }

    @Test
    fun withTheRightToGiveRolesEveryRowOpensTheUsersOwnToo() {
        val opened = mutableListOf<String>()
        show {
            MembersSettingsScreen(
                MembersPageModel(Load.Ready(listOf(me, ada, bob)), canAssignRoles = true),
                MembersPageActions(onOpen = { opened += it.person.id }),
                onBack = {},
                zone = ZoneOffset.UTC,
            )
        }
        rule.onNodeWithTag(MembersSettingsTags.member("me")).performClick()
        rule.onNodeWithTag(MembersSettingsTags.member("bob")).performClick()
        assertEquals(listOf("me", "bob"), opened)
    }

    @Test
    fun theFilterNarrowsTheListAndSaysWhenNothingMatches() {
        val model = mutableStateOf(MembersPageModel(Load.Ready(listOf(me, ada, bob))))
        show { MembersSettingsScreen(model.value, MembersPageActions(onFilter = { model.value = model.value.copy(filter = it) }), onBack = {}) }
        rule.onNode(field(MembersSettingsTags.FILTER)).performTextInput("ad")
        rule.onAllNodesWithTag(MembersSettingsTags.member("bob")).assertCountEquals(0)
        rule.onNodeWithTag(MembersSettingsTags.member("ada")).assertExists()
        model.value = model.value.copy(filter = "zed")
        rule.onNodeWithText(MembersSettingsText.NO_MATCH).assertExists()
    }

    @Test
    fun searchResultsAddOrSayAdded() {
        val added = mutableListOf<String>()
        show {
            MembersSettingsScreen(
                MembersPageModel(
                    Load.Ready(listOf(me, ada)),
                    canAdd = true,
                    search = MemberSearch("a", Load.Ready(listOf(cy, ada.person))),
                ),
                MembersPageActions(onAdd = { added += it.id }),
                onBack = {},
            )
        }
        rule.onNodeWithTag(MembersSettingsTags.add("ada")).assertIsNotEnabled()
        rule.onNodeWithTag(MembersSettingsTags.add("cy")).performClick()
        assertEquals(listOf("cy"), added)
    }

    @Test
    fun aFailedSearchAndAFailedAddShowTheServersWords() {
        show {
            MembersSettingsScreen(
                MembersPageModel(
                    Load.Ready(listOf(me)),
                    canAdd = true,
                    search = MemberSearch("cy", Load.Failed("You can only search within your own communities")),
                    addError = "User is already a member of this community",
                ),
                MembersPageActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText("You can only search within your own communities").assertExists()
        rule.onNodeWithText("User is already a member of this community").assertExists()
    }

    @Test
    fun theGroupsListOpensARowAndCreatesByRight() {
        val opened = mutableListOf<String>()
        var created = 0
        val model = mutableStateOf(
            MentionGroupsPageModel(Load.Ready(listOf(MentionGroupItem("g1", "design", 3))), MentionGroupRights(create = true, rename = true)),
        )
        show { MentionGroupsScreen(model.value, MentionGroupsPageActions(onCreate = { created++ }, onOpen = { opened += it.id }), onBack = {}) }
        rule.onNodeWithText("@design").assertExists()
        rule.onNodeWithText("3 members").assertExists()
        rule.onNodeWithTag(MembersSettingsTags.group("g1")).performClick()
        rule.onNodeWithTag(MembersSettingsTags.GROUP_CREATE).performClick()
        assertEquals(listOf("g1"), opened)
        assertEquals(1, created)
        model.value = model.value.copy(rights = MentionGroupRights())
        rule.onAllNodesWithTag(MembersSettingsTags.GROUP_CREATE).assertCountEquals(0)
    }

    @Test
    fun theEditorPicksSelectsAllAndAsksBeforeDeleting() {
        val toggled = mutableListOf<String>()
        val all = mutableListOf<Boolean>()
        var asked = 0
        val people = listOf(ada.person, bob.person)
        show {
            MentionGroupScreen(
                Load.Ready(
                    MentionGroupForm(
                        groupId = "g1",
                        savedName = "design",
                        name = "design",
                        selected = setOf("ada"),
                        people = Load.Ready(people),
                        canRename = true,
                        canPick = true,
                        canDelete = true,
                    ),
                ),
                MentionGroupActions(onToggle = { toggled += it }, onAll = { all += it }, onAskDelete = { asked++ }),
                onBack = {},
            )
        }
        rule.onNodeWithText("@design").assertExists()
        rule.onNodeWithText(MentionGroupText.selected(1)).assertExists()
        rule.onNodeWithTag(MembersSettingsTags.pick("bob")).performClick()
        rule.onNodeWithTag(MembersSettingsTags.GROUP_ALL).performClick()
        rule.onNodeWithTag(MembersSettingsTags.GROUP_DELETE).performScrollTo().performClick()
        assertEquals(listOf("bob"), toggled)
        assertEquals(listOf(true), all)
        assertEquals(1, asked)
    }

    @Test
    fun aNewGroupCreatesWithItsButtonAndShowsWhyItFailed() {
        var saved = 0
        show {
            MentionGroupScreen(
                Load.Ready(
                    MentionGroupForm(
                        name = "design",
                        people = Load.Ready(listOf(ada.person)),
                        canRename = true,
                        canPick = true,
                        saveError = "An alias group with this name already exists",
                    ),
                ),
                MentionGroupActions(onSave = { saved++ }),
                onBack = {},
            )
        }
        rule.onNodeWithText(MentionGroupText.NEW).assertExists()
        rule.onNodeWithText("An alias group with this name already exists").assertExists()
        rule.onAllNodesWithTag(MembersSettingsTags.GROUP_DELETE).assertCountEquals(0)
        rule.onNodeWithTag(MembersSettingsTags.GROUP_SUBMIT).performScrollTo().performClick()
        assertEquals(1, saved)
    }

    @Test
    fun aReadOnlyEditorSaysSoAndLocksThePicks() {
        show {
            MentionGroupScreen(
                Load.Ready(MentionGroupForm(groupId = "g1", savedName = "design", name = "design", people = Load.Ready(listOf(ada.person)), canDelete = true)),
                MentionGroupActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText(MentionGroupText.READ_ONLY).assertExists()
        rule.onNodeWithTag(MembersSettingsTags.pick("ada")).assertIsNotEnabled()
    }
}
