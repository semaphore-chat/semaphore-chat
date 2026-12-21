// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.Text
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.SettingsLayout
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.kit.stories.STORY_THEMES
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/**
 * Settings on [SettingsLayout] with the app's navigator rules, over the real list and section
 * screens: the list and a section side by side, another section replacing the open one, Back from
 * a first-level section and from a deeper page, the unsaved-changes question both ways out, a
 * width change in the middle of an edit, and a user with limited rights. The hosts that feed the
 * screens from core are wired the same way (SettingsPagesHost).
 */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w1280dp-h800dp-xhdpi")
class SettingsPanesTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private val navigator = Navigator(Route.Community("c1")).also { it.push(Route.Channel("c1", "general")) }
    private val width = MutableStateFlow(WidthRange.Wide)
    private val account = SettingsAccount("u-me", "Alex Rivera", "alex")
    private val profile = ProfileForm(username = "alex", draft = ProfileDraft("Alex Rivera", "", ""))
    private var notifications by mutableStateOf(NotificationsForm())
    private var flags = 0
    private var communitySections: List<CommunitySection> = CommunitySection.entries

    private fun open(vararg routes: Route) {
        navigator.openSettings()
        routes.forEach { navigator.openSectionFromList(it) }
    }

    /** SettingsPagesHost's rules (guard, selected row, settle, Back, first-level) over the real screens. */
    @Composable
    private fun Settings() {
        val stack by navigator.stack.collectAsState()
        val range by width.collectAsState()
        val frame = frameOf(stack) as? Frame.SettingsPages ?: return
        val guard = remember { SettingsGuard({ navigator.stack.value }, navigator::popTo) }
        LaunchedEffect(stack, range) {
            val defaults = SettleDefaults(
                communityRights = mapOf("c1" to CommunityRights(createInvite = communitySections.contains(CommunitySection.Invites))),
            )
            settle(stack, range, defaults)?.let { navigator.pushIf(stack, it) }
        }
        BackHandler(enabled = navigator.canBack(range)) { navigator.back(range) }
        val nav = frame.detail?.let(::sectionOf)
        CompositionLocalProvider(LocalWidthRange provides range) {
            SettingsLayout(
                nav = {
                    when (frame.list) {
                        is Route.CommunitySettings -> CommunitySettingsListScreen(
                            community = "Lumen Studio",
                            sections = communitySections,
                            onOpen = { if (!guard.blocked()) navigator.openSectionFromList(Route.CommunitySettings("c1", it)) },
                            onBack = { if (!guard.blocked()) navigator.back(range) },
                            selected = (nav as? NavSection.Community)?.section,
                        )
                        else -> SettingsListScreen(
                            account = account,
                            onBack = { if (!guard.blocked()) navigator.back(range) },
                            onOpen = { if (!guard.blocked()) navigator.openSectionFromList(Route.Settings(it)) },
                            onSignOut = {},
                            selected = (nav as? NavSection.Settings)?.section,
                        )
                    }
                },
                navLabel = SettingsPaneText.SECTIONS,
                content = {
                    val detail = frame.detail
                    if (detail != null) {
                        CompositionLocalProvider(
                            LocalSettingsGuard provides guard,
                            LocalSettingsRoute provides detail,
                            LocalFirstLevelBeside provides isFirstLevelSection(stack, frame),
                        ) { Page(detail, range) }
                    }
                },
                contentLabel = SettingsPaneText.PAGE,
                phonePane = phonePaneOf(frame),
                phoneContentBare = true,
                phonePaneTitles = false,
            )
        }
    }

    @Composable
    private fun Page(route: Route, range: WidthRange) {
        val back = { navigator.back(range); Unit }
        when (route) {
            Route.Settings(SettingsSection.Profile) -> ProfileScreen(Load.Ready(profile), ProfileActions(), back)
            Route.Settings(SettingsSection.Notifications) -> NotificationsScreen(
                Load.Ready(notifications),
                NotificationsActions(onFlag = { flags++ }),
                back,
            )
            Route.Settings(SettingsSection.Appearance) -> SettingsFrame(SettingsSection.Appearance.title, back) {
                var draft by remember { mutableStateOf("") }
                BasicTextField(draft, { draft = it }, Modifier.testTag("draft"))
            }
            Route.Licences -> LicencesScreen("the licence text", back)
            else -> SettingsFrame(route.toString(), back) { Text("page") }
        }
    }

    private fun show() {
        rule.setContent { SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { Settings() } } }
        rule.waitForIdle()
    }

    private fun systemBack() {
        rule.runOnUiThread { rule.activity.onBackPressedDispatcher.onBackPressed() }
        rule.waitForIdle()
    }

    private fun row(section: SettingsSection) = rule.onNodeWithTag("settings-row-${section.name}")

    private val chat = listOf(Route.Community("c1"), Route.Channel("c1", "general"))

    @Test
    fun theListAndTheFirstSectionShowSideBySideWithOnlyTheListsBackArrow() {
        open()
        show()
        assertEquals(chat + listOf(Route.Settings(), Route.Settings(SettingsSection.Profile)), navigator.stack.value)
        row(SettingsSection.Profile).assertIsSelected()
        row(SettingsSection.Appearance).assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.Selected))
        rule.onNode(SemanticsMatcher.expectValue(SemanticsProperties.PaneTitle, SettingsPaneText.PAGE)).assertExists()
        // The list's own Back closes settings; the first-level section beside it has none.
        rule.onAllNodesWithContentDescription(SettingsText.BACK).assertCountEquals(1)
    }

    @Test
    fun anotherSectionReplacesTheOpenOneAndTheStackStaysShort() {
        open()
        show()
        row(SettingsSection.Appearance).performClick()
        row(SettingsSection.Sessions).performClick()
        rule.waitForIdle()
        assertEquals(chat + listOf(Route.Settings(), Route.Settings(SettingsSection.Sessions)), navigator.stack.value)
        row(SettingsSection.Sessions).assertIsSelected()
        row(SettingsSection.Appearance).assert(SemanticsMatcher.keyNotDefined(SemanticsProperties.Selected))
    }

    @Test
    fun backFromAFirstLevelSectionClosesSettingsToTheChat() {
        open()
        show()
        row(SettingsSection.Appearance).performClick()
        systemBack()
        assertEquals(chat, navigator.stack.value)
    }

    @Test
    fun aDeeperPageKeepsItsBackArrowAndBackGoesOneStep() {
        open(Route.Settings(SettingsSection.About))
        navigator.push(Route.Licences)
        show()
        rule.onAllNodesWithContentDescription(SettingsText.BACK).assertCountEquals(2)
        row(SettingsSection.About).assertIsSelected()
        systemBack()
        assertEquals(chat + listOf(Route.Settings(), Route.Settings(SettingsSection.About)), navigator.stack.value)
        rule.onAllNodesWithContentDescription(SettingsText.BACK).assertCountEquals(1)
    }

    @Test
    fun aDirtyFormAsksFirstWhenAnotherSectionIsTappedAndWhenBackIsPressed() {
        open(Route.Settings(SettingsSection.Notifications))
        notifications = NotificationsForm(dirty = true, changes = 1)
        show()
        row(SettingsSection.Appearance).performClick()
        rule.waitForIdle()
        assertEquals("the row tap flagged the form", 1, flags)
        assertEquals(Route.Settings(SettingsSection.Notifications), navigator.top)

        systemBack()
        assertEquals("the system Back flagged it", 2, flags)
        assertEquals(Route.Settings(SettingsSection.Notifications), navigator.top)

        // The list's own Back is a way out too.
        rule.onAllNodesWithContentDescription(SettingsText.BACK).assertCountEquals(1)
        rule.onAllNodesWithContentDescription(SettingsText.BACK)[0].performClick()
        rule.waitForIdle()
        assertEquals(3, flags)
        assertEquals(Route.Settings(SettingsSection.Notifications), navigator.top)

        // Saved or reset: the same tap goes through.
        rule.runOnIdle { notifications = NotificationsForm() }
        rule.waitForIdle()
        row(SettingsSection.Appearance).performClick()
        rule.waitForIdle()
        assertEquals(Route.Settings(SettingsSection.Appearance), navigator.top)
        assertEquals(3, flags)
    }

    @Test
    fun aWidthChangeInTheMiddleOfAnEditKeepsTheSectionAndWhatWasTyped() {
        open(Route.Settings(SettingsSection.Appearance))
        show()
        rule.onNodeWithTag("draft").performTextInput("half a thought")
        for (range in listOf(WidthRange.Phone, WidthRange.Compact, WidthRange.Wide)) {
            rule.runOnIdle { width.value = range }
            rule.waitForIdle()
            rule.onNodeWithText("half a thought", useUnmergedTree = true).assertExists()
            assertEquals(Route.Settings(SettingsSection.Appearance), navigator.top)
        }
        // On a phone the list is the other pane: Back goes to it, and the section stays composed.
        rule.runOnIdle { width.value = WidthRange.Phone }
        rule.waitForIdle()
        row(SettingsSection.Appearance).assertDoesNotExist()
        rule.onAllNodesWithContentDescription(SettingsText.BACK).assertCountEquals(1)
    }

    @Test
    fun aUserWithLimitedRightsLandsOnTheFirstSectionTheyMayOpen() {
        navigator.reset(Route.Community("c1"))
        navigator.openCommunitySettings("c1")
        communitySections = listOf(CommunitySection.Invites)
        show()
        assertEquals(Route.CommunitySettings("c1", CommunitySection.Invites), navigator.top)
        rule.onNodeWithTag(CommunitySettingsTags.section(CommunitySection.Invites)).assertIsSelected()
        assertTrue(navigator.canBack(WidthRange.Wide))
    }
}
