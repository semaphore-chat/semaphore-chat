// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithTag
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** A channel's Permissions: the presets, posters and attach switch, read-only without the right. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class ChannelPermissionsScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun show(content: @Composable () -> Unit) = rule.setContent {
        SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } }
    }

    private val general = ChannelAdminItem("c1", "general", managePermissions = true)
    private val info = ChannelPermissionsInfo(
        stored = PresetChoice(PresetCard.ReadOnly, listOf("admin", "mods")),
        editable = true,
        roles = listOf(PresetRole("admin", "Admin", belowMe = false), PresetRole("mods", "Mods", belowMe = true), PresetRole("crew", "Crew", belowMe = true)),
        missing = mapOf(PresetCard.Announcement to listOf("CREATE_MESSAGE")),
    )

    private fun preset(card: PresetCard) = hasText(card.title) and hasClickAction()

    @Test
    fun presetsPostersAndKeptRolesAct() {
        val chosen = mutableListOf<PresetCard>()
        val posters = mutableListOf<String>()
        show {
            ChannelPermissionsScreen(
                ChannelPermissionsModel(general, Load.Ready(info), autoAllowed = listOf("admin")),
                ChannelPermissionsActions(onChoose = { chosen += it }, onPoster = { posters += it }),
                onBack = {},
            )
        }
        rule.onNode(preset(PresetCard.Normal)).performClick()
        rule.onNode(preset(PresetCard.ModsOnly)).assertIsNotEnabled()
        // Announcement needs an action the user lacks: why shows, and it can't be picked.
        rule.onNode(preset(PresetCard.Announcement)).assertIsNotEnabled()
        rule.onNodeWithText("You need send messages to use this", substring = true).assertExists()
        rule.onNodeWithTag(ChannelPermissionsTags.poster("crew")).performScrollTo().performClick()
        // Admin ranks above the user: kept, locked.
        rule.onNodeWithTag(ChannelPermissionsTags.poster("admin")).performScrollTo().assertIsNotEnabled()
        rule.onNodeWithText(ChannelPermissionsText.KEPT).assertExists()
        assertEquals(listOf(PresetCard.Normal), chosen)
        assertEquals(listOf("crew"), posters)
    }

    private fun showRefused(readingAgain: Boolean) = show {
        ChannelPermissionsScreen(
            ChannelPermissionsModel(
                general,
                Load.Ready(info),
                draft = PresetChoice(PresetCard.Normal),
                conflict = "Changed meanwhile.",
                readingAgain = readingAgain,
            ),
            ChannelPermissionsActions(),
            onBack = {},
        )
    }

    @Test
    fun aRefusedSaveShowsTheStoredSetOnceItIsRead() {
        showRefused(readingAgain = false)
        rule.onNodeWithText(ChannelPermissionsText.NOW_SAVED, substring = true).assertExists()
        rule.onNodeWithTag(SettingsTags.SAVE).assertIsEnabled()
    }

    @Test
    fun whileTheSetIsReadAgainNothingIsNowSavedAndSaveIsOff() {
        showRefused(readingAgain = true)
        rule.onNodeWithText("Changed meanwhile.", substring = true).assertExists()
        rule.onNodeWithText(ChannelPermissionsText.NOW_SAVED, substring = true).assertDoesNotExist()
        rule.onNodeWithTag(SettingsTags.SAVE).assertIsNotEnabled()
    }

    @Test
    fun withoutTheRightItIsReadOnlyAndShowsOnlyWhoPosts() {
        show { ChannelPermissionsScreen(ChannelPermissionsModel(general, Load.Ready(info.copy(editable = false))), ChannelPermissionsActions(), onBack = {}) }
        rule.onNodeWithText(ChannelPermissionsText.READ_ONLY).assertExists()
        rule.onNode(preset(PresetCard.Normal)).assertIsNotEnabled()
        rule.onNodeWithTag(ChannelPermissionsTags.poster("mods")).performScrollTo().assertIsNotEnabled()
        rule.onAllNodesWithTag(ChannelPermissionsTags.poster("crew")).assertCountEquals(0)
    }

    @Test
    fun normalsAttachSwitchStaysOnWithoutAttachFiles() {
        val normal = info.copy(stored = PresetChoice(PresetCard.Normal), missing = mapOf(PresetCard.Normal to listOf("ATTACH_FILES")))
        show { ChannelPermissionsScreen(ChannelPermissionsModel(general, Load.Ready(normal)), ChannelPermissionsActions(), onBack = {}) }
        rule.onNodeWithTag(ChannelPermissionsTags.ATTACH).assertIsNotEnabled()
        rule.onNodeWithText(ChannelPermissionsText.ATTACH_LOCKED).assertExists()
        rule.onNode(preset(PresetCard.ReadOnly)).assertIsEnabled()
    }

    @Test
    fun aDraftShowsTheBarAndSaveSaves() {
        var saved = 0
        show {
            ChannelPermissionsScreen(
                ChannelPermissionsModel(general, Load.Ready(info), draft = PresetChoice(PresetCard.Normal)),
                ChannelPermissionsActions(onSave = { saved++ }),
                onBack = {},
            )
        }
        rule.onNodeWithText(SettingsText.SAVE).performClick()
        assertEquals(1, saved)
    }

    @Test
    fun theEditorAndTheRowSheetOpenPermissions() {
        var opened = 0
        show {
            ChannelEditScreen(Load.Ready(ChannelEditForm(general, canPermissions = true)), ChannelEditActions(onPermissions = { opened++ }), onBack = {})
        }
        rule.onNodeWithTag(ChannelSettingsTags.PERMISSIONS).performScrollTo().performClick()
        assertEquals(1, opened)
    }
}
