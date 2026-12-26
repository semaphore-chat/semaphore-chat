// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens

import app.semaphorechat.android.kit.stories.themeOptions
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import app.semaphorechat.android.screens.SignInMethodsModel
import app.semaphorechat.android.screens.SignInMethodsContent
import androidx.activity.ComponentActivity
import androidx.compose.runtime.Composable
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.assertCountEquals
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasTestTag
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performTextReplacement
import app.semaphorechat.android.kit.RadioOption
import app.semaphorechat.android.kit.SelectOption
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsOff
import androidx.compose.ui.test.assertIsOn
import androidx.compose.ui.test.assertContentDescriptionEquals
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.SemaphoreTheme
import app.semaphorechat.android.kit.stories.STORY_THEMES
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "w360dp-h800dp-xhdpi")
class SettingsScreensTest {
    @get:Rule
    val rule = createAndroidComposeRule<ComponentActivity>()

    private fun themed(content: @Composable () -> Unit) =
        rule.setContent { SemaphoreTheme(STORY_THEMES.first().palette) { KitRoot { content() } } }

    @Test
    fun theListOpensASectionAndOffersSignOut() {
        val opened = mutableListOf<SettingsSection>()
        var signOut = 0
        themed { SettingsListScreen(SettingsAccount("u", "Alex", "alex"), {}, { opened += it }, { signOut++ }) }
        rule.onNodeWithText("Alex").assertExists()
        rule.onNodeWithText("@alex").assertExists()
        SettingsSection.entries.forEach { rule.onNodeWithTag("settings-row-${it.name}").performScrollTo().performClick() }
        assertEquals(SettingsSection.entries.toList(), opened)
        rule.onNodeWithText("Sign out…").performScrollTo().performClick()
        assertEquals(1, signOut)
    }

    @Test
    fun backLeavesAnUnchangedSection() {
        var left = 0
        var flagged = 0
        themed { NotificationsScreen(Load.Ready(NotificationsForm()), NotificationsActions(onFlag = { flagged++ }), onBack = { left++ }) }
        rule.onNodeWithContentDescription("Back").performClick()
        assertEquals(1, left)
        assertEquals(0, flagged)
    }

    @Test
    fun backFlagsADirtySectionAndStays() {
        var left = 0
        var flagged = 0
        themed {
            NotificationsScreen(Load.Ready(NotificationsForm(dirty = true, changes = 1)), NotificationsActions(onFlag = { flagged++ }), onBack = { left++ })
        }
        rule.onNodeWithContentDescription("Back").performClick()
        assertEquals("a dirty section stays", 0, left)
        assertEquals(1, flagged)
    }

    @Test
    fun theBarSaysWhatIsUnsavedAndSavesOrResets() {
        var saved = 0
        var reset = 0
        val actions = NotificationsActions(onSave = { saved++ }, onReset = { reset++ })
        themed { NotificationsScreen(Load.Ready(NotificationsForm(dirty = true, changes = 2)), actions, onBack = {}) }
        rule.onNodeWithText("2 unsaved changes").assertExists()
        rule.onNodeWithText("Save changes").performClick()
        rule.onNodeWithText("Reset").performClick()
        assertEquals(1, saved)
        assertEquals(1, reset)
    }

    @Test
    fun aWrongTimeFixesTheBarsTextAndShowsItsError() {
        val values = NotificationValues(doNotDisturb = true, dndStart = "25:00")
        themed { NotificationsScreen(Load.Ready(NotificationsForm(values, dirty = true, changes = 2)), NotificationsActions(), onBack = {}) }
        rule.onNodeWithText(SettingsText.FIX_FIELDS).assertExists()
        rule.onNodeWithText(SettingsText.TIME_ERROR).assertExists()
    }

    @Test
    fun aDoNotDisturbWithoutHoursSaysItIsAllDay() {
        val saved = NotificationValues(doNotDisturb = true, dndStart = "", dndEnd = "")
        themed { NotificationsScreen(Load.Ready(NotificationsForm(saved)), NotificationsActions(), onBack = {}) }
        rule.onNodeWithText("No hours set: no notifications all day.").assertExists()
        rule.onNodeWithText("22:00").assertDoesNotExist()
        rule.onNodeWithText("08:00").assertDoesNotExist()
    }

    @Test
    fun savingDisablesTheFields() {
        themed { NotificationsScreen(Load.Ready(NotificationsForm(dirty = true, changes = 1, saving = true)), NotificationsActions(), onBack = {}) }
        rule.onNodeWithText("Direct messages").assertIsNotEnabled()
    }

    @Test
    fun theSoundsRowOpensAndroidsNotificationSettings() {
        var opened = 0
        themed { NotificationsScreen(Load.Ready(NotificationsForm()), NotificationsActions(onOpenSystemSettings = { opened++ }), onBack = {}) }
        rule.onNodeWithText(SettingsText.SOUNDS_IN_ANDROID_SETTINGS).performScrollTo().performClick()
        assertEquals(1, opened)
    }

    @Test
    fun theSoundsRowIsHiddenWhileSoundsAreOff() {
        themed {
            NotificationsScreen(
                Load.Ready(NotificationsForm(NotificationValues(playSound = false))),
                NotificationsActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText(SettingsText.SOUNDS_IN_ANDROID_SETTINGS).assertDoesNotExist()
    }

    @Test
    fun aFailedLoadOffersTryAgain() {
        var retried = 0
        themed { NotificationsScreen(Load.Failed("x"), NotificationsActions(onRetry = { retried++ }), onBack = {}) }
        rule.onNodeWithText(SettingsText.NOTIFICATIONS_FAILED).assertExists()
        rule.onNodeWithText("Try again").performClick()
        assertEquals(1, retried)
    }

    @Test
    fun theSessionsListAsksBeforeSigningOut() {
        val asked = mutableListOf<String>()
        var others = 0
        val model = SessionsModel(
            Load.Ready(listOf(SessionItem("a", "Pixel", "Active now", current = true), SessionItem("b", "Firefox", "Active 5 minutes ago"))),
        )
        themed { SessionsScreen(model, SessionsActions(onAskRevoke = { asked += it }, onAskRevokeOthers = { others++ }), onBack = {}) }
        rule.onNodeWithText("This device").assertExists()
        rule.onNodeWithContentDescription("Sign out of Firefox").performClick()
        assertEquals(listOf("b"), asked)
        rule.onNodeWithText(SettingsText.SIGN_OUT_OTHERS).performClick()
        assertEquals(1, others)
    }

    @Test
    fun signInMethodsShowOnlyWhereThereAreSomeAndOpenTheWebPage() {
        val sessions = Load.Ready(listOf(SessionItem("a", "Pixel", "Active now", current = true)))
        var model by mutableStateOf(SessionsModel(sessions))
        val opened = mutableListOf<String>()
        themed { SessionsScreen(model, SessionsActions(onChangeSignIn = { opened += it }), onBack = {}) }
        rule.onNodeWithText("Sign-in methods").assertDoesNotExist()

        val content = SignInMethodsContent(
            passwordLine = "Set",
            providerLabel = "Sign-in provider",
            providerLine = "Connected as ada@example.com",
            connected = "Connected",
            changeLabel = "Change in browser",
            changeUrl = "https://chat.example.com/#/settings/sessions",
        )
        model = SessionsModel(sessions, signIn = SignInMethodsModel("Sign-in methods", Load.Ready(content), "Couldn't load"))
        rule.waitForIdle()
        rule.onNodeWithText("Connected as ada@example.com").assertExists()
        rule.onNodeWithText("Change in browser").performScrollTo().performClick()
        assertEquals(listOf("https://chat.example.com/#/settings/sessions"), opened)

        model = model.copy(signIn = model.signIn!!.copy(content = Load.Ready(content.copy(changeUrl = null, note = "Ask an administrator."))))
        rule.waitForIdle()
        rule.onNodeWithText("Ask an administrator.").assertExists()
        rule.onNodeWithText("Change in browser").assertDoesNotExist()
    }

    @Test
    fun withNoOtherDeviceThereIsNothingToSignOut() {
        val model = SessionsModel(Load.Ready(listOf(SessionItem("a", "Pixel", "Active now", current = true))))
        themed { SessionsScreen(model, SessionsActions(), onBack = {}) }
        rule.onNodeWithText(SettingsText.ALONE).assertExists()
        rule.onNodeWithText(SettingsText.SIGN_OUT_OTHERS).assertDoesNotExist()
    }

    @Test
    fun theSessionConfirmNamesTheDeviceAndRunsOnConfirm() {
        var confirmed = 0
        var cancelled = 0
        val model = SessionsModel(
            Load.Ready(listOf(SessionItem("a", "Pixel", "x", current = true), SessionItem("b", "Firefox", "x"))),
            SessionConfirm.One("b", "Firefox"),
        )
        themed { SessionsScreen(model, SessionsActions(onConfirm = { confirmed++ }, onCancel = { cancelled++ }), onBack = {}) }
        rule.onNodeWithText("Sign out of Firefox?").assertExists()
        rule.onNodeWithText("Cancel").performClick()
        rule.onNodeWithText("Sign out").performClick()
        assertEquals(1, confirmed)
        assertEquals(1, cancelled)
    }

    @Test
    fun aValidationErrorMarksTheFieldAndFixesTheBar() {
        val form = ProfileForm(
            username = "alex",
            draft = ProfileDraft("", "", ""),
            errors = mapOf(ProfileField.DisplayName to "Enter a display name."),
            dirty = true,
            changes = 1,
        )
        themed { ProfileScreen(Load.Ready(form), ProfileActions(), onBack = {}) }
        rule.onNodeWithText("Enter a display name.").assertExists()
        rule.onNodeWithText(SettingsText.FIX_FIELDS).assertExists()
    }

    @Test
    fun removeIsOfferedOnlyForAPictureThatShows() {
        val form = ProfileForm(username = "alex", draft = ProfileDraft("Alex", "", ""), avatar = PictureState(saved = true))
        val removed = mutableListOf<Picture>()
        themed { ProfileScreen(Load.Ready(form), ProfileActions(onRemove = { removed += it }), onBack = {}) }
        rule.onNodeWithText("Remove avatar").performClick()
        rule.onNodeWithText("Remove banner").assertDoesNotExist()
        assertEquals(listOf(Picture.Avatar), removed)
    }

    @Test
    fun theSheetsFootOffersSettingsAndSignOutEvenWithNoCommunities() {
        var settings = 0
        var signOut = 0
        themed {
            LoungeScreen(
                Load.Ready(emptyList()), null, true, "", {}, {}, {}, {}, {}, {},
                onOpenSettings = { settings++ },
                onSignOut = { signOut++ },
            )
        }
        rule.onNodeWithTag(LoungeTags.SIGN_OUT).performClick()
        assertEquals(1, signOut)
        rule.onNodeWithTag(LoungeTags.SETTINGS).performClick()
        assertEquals(1, settings)
    }

    @Test
    fun theListShowsTheVersionAndOpensAbout() {
        val opened = mutableListOf<SettingsSection>()
        themed { SettingsListScreen(SettingsAccount("u", "Alex", "alex"), {}, { opened += it }, {}, version = "1.2.3") }
        rule.onNodeWithTag(SettingsTags.VERSION).performScrollTo().assertExists()
        rule.onNodeWithText("Version 1.2.3").assertExists()
        rule.onNodeWithTag("settings-row-About").performScrollTo().performClick()
        assertEquals(listOf(SettingsSection.About), opened)
    }

    @Test
    fun aboutShowsTheVersionLicenceSourceAndLibraries() {
        var source = 0
        var licences = 0
        themed {
            AboutScreen(
                AboutModel("1.2.3"),
                AboutActions(),
                onOpenSource = { source++ },
                onOpenLicences = { licences++ },
                onBack = {},
            )
        }
        rule.onNodeWithText("Version 1.2.3").assertExists()
        rule.onNodeWithText(AboutText.LICENCE).assertExists()
        rule.onNodeWithText(AboutText.SOURCE).performScrollTo().performClick()
        assertEquals(1, source)
        rule.onNodeWithText(AboutText.THIRD_PARTY).performScrollTo().performClick()
        assertEquals(1, licences)
    }

    @Test
    fun aboutDebugLoggingOffTurnsItOn() {
        var requested: Boolean? = null
        themed {
            AboutScreen(
                AboutModel("1.2.3", debugLogging = false),
                AboutActions(onDebugLogging = { requested = it }),
                {},
                {},
                {},
            )
        }
        rule.onNodeWithText(AboutText.DEBUG_LOGGING).performScrollTo().assertExists()
        rule.onNodeWithText(AboutText.DEBUG_LOGGING_DESCRIPTION).performScrollTo().assertExists()
        rule.onNodeWithTag(SettingsTags.ABOUT_DEBUG_LOGGING).performScrollTo().assertIsOff().performClick()
        assertEquals(true, requested)
    }

    @Test
    fun aboutDebugLoggingOnShowsCheckedAndExports() {
        var exported = 0
        themed {
            AboutScreen(
                AboutModel("1.2.3", debugLogging = true),
                AboutActions(onExportLogs = { exported++ }),
                {},
                {},
                {},
            )
        }
        rule.onNodeWithTag(SettingsTags.ABOUT_DEBUG_LOGGING).performScrollTo().assertIsOn()
        rule.onNodeWithTag(SettingsTags.ABOUT_EXPORT_LOGS).performScrollTo().performClick()
        assertEquals(1, exported)
    }

    @Test
    fun aboutShowsAndDismissesALoggingError() {
        var dismissed = 0
        themed {
            AboutScreen(
                AboutModel("1.2.3", error = AboutText.EXPORT_FAILED),
                AboutActions(onDismissError = { dismissed++ }),
                {},
                {},
                {},
            )
        }
        rule.onNodeWithText(AboutText.EXPORT_FAILED).performScrollTo().assertExists()
        rule.onNodeWithContentDescription("Dismiss").performScrollTo().performClick()
        assertEquals(1, dismissed)
    }

    @Test
    fun theLicencesPageShowsTheShortListAndTheFullTexts() {
        val full = "Fonts: Figtree and Bricolage Grotesque\n====================================\n\nSIL Open Font License, Version 1.1."
        themed { LicencesScreen(full, onBack = {}) }
        rule.onNodeWithText("Jetpack Compose and AndroidX — Apache-2.0").assertExists()
        rule.onNodeWithText("Rust crates: see the source repository").performScrollTo().assertExists()
        rule.onNodeWithText(AboutText.FULL_LICENCES).performScrollTo().assertExists()
        rule.onNodeWithTag(SettingsTags.LICENCES_TEXT).performScrollTo().assertExists()
        rule.onNodeWithText(full).assertExists()
    }

    @Test
    fun theLicencesPageWithoutTheAssetShowsTheShortListOnly() {
        themed { LicencesScreen(null, onBack = {}) }
        rule.onNodeWithText("Jetpack Compose and AndroidX — Apache-2.0").assertExists()
        rule.onNodeWithText(AboutText.FULL_LICENCES).assertDoesNotExist()
        rule.onNodeWithTag(SettingsTags.LICENCES_TEXT).assertDoesNotExist()
    }

    @Test
    fun theAllCommunitiesSheetOffersTryAgain() {
        var retried = 0
        themed {
            LoungeScreen(
                Load.Failed("Service Unavailable (503)"), null, true, "", {}, {}, {}, {}, {}, { retried++ },
                onOpenSettings = {}, onSignOut = {},
            )
        }
        rule.onNode(hasText(LoungeText.TRY_AGAIN) and hasAnyAncestor(hasTestTag(LoungeTags.SHEET))).performClick()
        assertEquals(1, retried)
    }

    // ----- voice & video ---------------------------------------------------------------------------

    @Test
    fun voiceSwitchesRadiosAndSlidersReportTheirChange() {
        val changes = mutableListOf<String>()
        val actions = VoiceSettingsActions(
            onNoiseSuppression = { changes += "noise $it" },
            onEchoCancellation = { changes += "echo $it" },
            onAutoGain = { changes += "gain $it" },
            onSensitivity = { changes += "sensitivity $it" },
            onInputVolume = { changes += "input $it" },
            onOutputVolume = { changes += "output $it" },
            onMicQuality = { changes += "quality $it" },
            onDataSaver = { changes += "saver $it" },
        )
        themed { VoiceSettingsScreen(VoiceSettingsModel(), actions, onBack = {}) }
        rule.onNodeWithText(VoiceSettingsText.NOISE).performScrollTo().performClick()
        rule.onNodeWithText(VoiceSettingsText.ECHO).performScrollTo().performClick()
        rule.onNodeWithText(VoiceSettingsText.AUTO_GAIN).performScrollTo().performClick()
        rule.onNodeWithContentDescription(VoiceSettingsText.THRESHOLD).performScrollTo()
            .performSemanticsAction(SemanticsActions.SetProgress) { it(41.6f) }
        rule.onNodeWithContentDescription(VoiceSettingsText.INPUT_VOLUME).performScrollTo()
            .performSemanticsAction(SemanticsActions.SetProgress) { it(150f) }
        rule.onNodeWithContentDescription(VoiceSettingsText.OUTPUT_VOLUME).performScrollTo()
            .performSemanticsAction(SemanticsActions.SetProgress) { it(30f) }
        rule.onNodeWithText(MicQualityChoice.Music.label).performScrollTo().performClick()
        rule.onNodeWithText(VoiceSettingsText.DATA_SAVER).performScrollTo().performClick()
        assertEquals(
            listOf(
                "noise false", "echo false", "gain false", "sensitivity 42", "input 150", "output 30",
                "quality Music", "saver true",
            ),
            changes,
        )
    }

    @Test
    fun theTelecomRowShowsOnlyWhenOfferedAndReportsItsToggle() {
        val chosen = mutableListOf<Boolean>()
        val actions = VoiceSettingsActions(onTelecom = { chosen += it })
        var model by mutableStateOf(VoiceSettingsModel())
        themed { VoiceSettingsScreen(model, actions, onBack = {}) }
        rule.onNodeWithText(VoiceSettingsText.TELECOM).assertDoesNotExist()
        rule.onNodeWithText(VoiceSettingsText.DM_CALLS).assertDoesNotExist()

        model = VoiceSettingsModel(telecom = true)
        rule.onNodeWithText(VoiceSettingsText.DM_CALLS).assertExists()
        rule.onNodeWithText(VoiceSettingsText.TELECOM_DESCRIPTION).assertExists()
        rule.onNodeWithText(VoiceSettingsText.TELECOM).performScrollTo().assertIsOn().performClick()

        model = VoiceSettingsModel(telecom = false)
        rule.onNodeWithText(VoiceSettingsText.TELECOM).performScrollTo().assertIsOff().performClick()
        assertEquals(listOf(false, true), chosen)
    }

    @Test
    fun theInputModeIsChosen() {
        var chosen: InputModeChoice? = null
        themed { VoiceSettingsScreen(VoiceSettingsModel(), VoiceSettingsActions(onInputMode = { chosen = it }), onBack = {}) }
        rule.onNodeWithText(InputModeChoice.VoiceActivity.label).assertExists()
        rule.onNodeWithText(InputModeChoice.PushToTalk.label).performScrollTo().performClick()
        assertEquals(InputModeChoice.PushToTalk, chosen)
    }

    @Test
    fun pushToTalkExplainsTheButtonAndHidesTheThreshold() {
        themed {
            VoiceSettingsScreen(
                VoiceSettingsModel(inputMode = InputModeChoice.PushToTalk),
                VoiceSettingsActions(),
                onBack = {},
            )
        }
        rule.onNodeWithText(VoiceSettingsText.PUSH_TO_TALK_HINT).performScrollTo().assertExists()
        rule.onAllNodesWithText(VoiceSettingsText.THRESHOLD).assertCountEquals(0)
        rule.onNodeWithText(VoiceSettingsText.SENSITIVITY_DESCRIPTION).assertDoesNotExist()
    }

    @Test
    fun noEchoWarningWhileItIsOn() {
        themed { VoiceSettingsScreen(VoiceSettingsModel(), VoiceSettingsActions(), onBack = {}) }
        rule.onAllNodesWithText(VoiceSettingsText.ECHO_OFF_WARNING).assertCountEquals(0)
    }

    @Test
    fun theEchoWarningShowsWhileItIsOff() {
        themed { VoiceSettingsScreen(VoiceSettingsModel(echoCancellation = false), VoiceSettingsActions(), onBack = {}) }
        rule.onNodeWithTag(VoiceSettingsTags.ECHO_WARNING).assertExists()
    }

    @Test
    fun outsideACallTheMeterSaysToJoinOne() {
        themed { VoiceSettingsScreen(VoiceSettingsModel(level = null), VoiceSettingsActions(), onBack = {}) }
        rule.onNodeWithText(VoiceSettingsText.NO_LEVEL).assertExists()
    }

    @Test
    fun theMeterFollowsTheGateNotTheLevel() {
        // Threshold 30, level 27: under the threshold, but the gate is held open (27 > 30 - 5).
        themed { VoiceSettingsScreen(VoiceSettingsModel(sensitivity = 30, level = 27f, sending = true), VoiceSettingsActions(), onBack = {}) }
        rule.onNodeWithTag(VoiceSettingsTags.METER).assertContentDescriptionEquals("Mic level 27, Sending")
        rule.onNodeWithText(VoiceSettingsText.SENDING, useUnmergedTree = true).assertExists()
    }

    @Test
    fun theMeterSaysWhenTheMicIsTooQuiet() {
        themed { VoiceSettingsScreen(VoiceSettingsModel(sensitivity = 30, level = 31f, sending = false), VoiceSettingsActions(), onBack = {}) }
        rule.onNodeWithTag(VoiceSettingsTags.METER).assertContentDescriptionEquals("Mic level 31, Too quiet to send")
    }

    @Test
    fun theUpdatesSectionTogglesAutomaticChecksAndChecksNow() {
        var automatic: Boolean? = null
        var checks = 0
        themed {
            UpdatesScreen(
                UpdateSettingsModel(automatic = true),
                UpdateSettingsActions(onAutomatic = { automatic = it }, onCheckNow = { checks++ }),
                TEST_DEVICE_WORDS,
                onBack = {},
            )
        }
        rule.onNodeWithTag(SettingsTags.UPDATE_AUTOMATIC).performClick()
        assertEquals(false, automatic)
        rule.onNodeWithTag(SettingsTags.UPDATE_CHECK_NOW).performClick()
        assertEquals(1, checks)
    }

    @Test
    fun theUpdatesSectionOffersTheUpdate() {
        val update = UpdateInfo("0.13.0", "https://example.org/a.apk", "9f".repeat(32), 10, null)
        var installed = 0
        themed {
            UpdatesScreen(
                UpdateSettingsModel(state = UpdateState.Available(update)),
                UpdateSettingsActions(onInstall = { installed++ }),
                TEST_DEVICE_WORDS,
                onBack = {},
            )
        }
        rule.onNodeWithText("Update available (0.13.0)").assertExists()
        rule.onNodeWithText(UpdateText.UPDATE).performClick()
        assertEquals(1, installed)
    }

    @Test
    fun theUpdatesSectionOffersTheAndroidPermission() {
        val update = UpdateInfo("0.13.0", "https://example.org/a.apk", "9f".repeat(32), 10, null)
        var settings = 0
        themed {
            UpdatesScreen(
                UpdateSettingsModel(state = UpdateState.NeedsPermission(update)),
                UpdateSettingsActions(onOpenSettings = { settings++ }),
                TEST_DEVICE_WORDS,
                onBack = {},
            )
        }
        rule.onNodeWithText(UpdateText.OPEN_SETTINGS).performClick()
        assertEquals(1, settings)
    }

    @Test
    fun theUpdateBannerOffersTheDownloadedVersion() {
        val update = UpdateInfo("0.13.0", "https://example.org/a.apk", "9f".repeat(32), 100, null)
        var installed: UpdateInfo? = null
        themed {
            UpdateBanner(
                state = UpdateState.Available(update),
                onInstall = { installed = it },
                onOpenSettings = {},
                onRetry = {},
            )
        }
        rule.onNodeWithText("Update available (0.13.0)").assertExists()
        rule.onNodeWithTag(UpdateBannerTags.ACTION).performClick()
        assertEquals(update, installed)
    }

    @Test
    fun theUpdateBannerShowsTheDownloadProgress() {
        val update = UpdateInfo("0.13.0", "https://example.org/a.apk", "9f".repeat(32), 100, null)
        themed {
            UpdateBanner(
                state = UpdateState.Downloading(update, 50, 100),
                onInstall = {},
                onOpenSettings = {},
                onRetry = {},
            )
        }
        rule.onNodeWithText("Downloading update… 50%").assertExists()
    }

    @Test
    fun eachCallSoundHasAPlayButtonAndASilentPhoneIsSaid() {
        val played = mutableListOf<CallSoundRow>()
        var heard = false
        rule.setContent {
            SemaphoreTheme(STORY_THEMES.first().palette) {
                KitRoot {
                    CallSoundsSettings(
                        CallSoundsModel(),
                        VoiceSettingsActions(onPreviewCallSound = { played += it; heard }),
                    )
                }
            }
        }
        rule.onNodeWithText(VoiceSettingsText.PREVIEW_SILENT).assertDoesNotExist()
        rule.onNodeWithContentDescription("Play Muted by a moderator").performClick()
        rule.onNodeWithText(VoiceSettingsText.PREVIEW_SILENT).assertExists()
        heard = true
        rule.onNodeWithContentDescription("Play Camera on and off").performClick()
        rule.onNodeWithText(VoiceSettingsText.PREVIEW_SILENT).assertDoesNotExist()
        assertEquals(listOf(CallSoundRow.Errors, CallSoundRow.Camera), played)
    }

    private fun grid(dark: Boolean, selected: String?) = ThemeGridModel(
        if (dark) ModeChoice.Dark else ModeChoice.Light,
        themeOptions(dark).take(3),
        selected = selected,
        canStart = selected != null && selected != "custom",
    )

    @Test
    fun aTileIsPickedOnceAndANamedOneCanBeCopied() {
        val picked = mutableListOf<Pair<ModeChoice, String>>()
        val started = mutableListOf<ModeChoice>()
        val themes = ThemesModel(listOf(grid(true, "midnight"), grid(false, null)), emptyList())
        themed {
            AppearanceScreen(
                AppearanceModel(themes = themes),
                AppearanceActions(onTheme = { mode, key -> picked += mode to key }, onStart = { started += it }),
                onBack = {},
            )
        }
        val chosen = themeOptions(true)[1]
        rule.onNodeWithContentDescription("${chosen.name}. ${chosen.line}").performScrollTo().assertIsSelected().performClick()
        rule.onNodeWithText(SharedWords.START_FROM_THEME).performScrollTo().performClick()
        val light = themeOptions(false)[1]
        rule.onNodeWithContentDescription("${light.name}. ${light.line}").performScrollTo().assertIsNotSelected().performClick()
        assertEquals(listOf(ModeChoice.Light to light.key), picked)
        assertEquals(listOf(ModeChoice.Dark), started)
    }

    @Test
    fun eachCustomControlAndResetSendItsOwnChangeForItsMode() {
        val changes = mutableListOf<Pair<ModeChoice, CustomChange>>()
        val resets = mutableListOf<ModeChoice>()
        val custom = ThemeCustomModel(
            background = "#101418",
            accent = "#8e75ff",
            strength = "100",
            shade = "soft",
            shades = listOf(SelectOption("soft", "Soft"), SelectOption("deep", "Deep")),
            stored = true,
        )
        val light = grid(false, "custom").copy(custom = custom)
        val themes = ThemesModel(listOf(light), listOf(RadioOption("100", "Calm"), RadioOption("500", "Loud")))
        themed {
            AppearanceScreen(
                AppearanceModel(mode = ModeChoice.Light, themes = themes),
                AppearanceActions(onCustom = { mode, change -> changes += mode to change }, onReset = { resets += it }),
                onBack = {},
            )
        }
        rule.onNodeWithContentDescription("${SharedWords.BACKGROUND} (hex)").performScrollTo().performTextReplacement("#123456")
        rule.onNodeWithContentDescription("${SharedWords.ACCENT} (hex)").performScrollTo().performTextReplacement("#654321")
        rule.onNodeWithText("Loud").performScrollTo().performClick()
        rule.onNodeWithContentDescription(SharedWords.SHADE).performScrollTo().performClick()
        rule.onNodeWithText("Deep").performClick()
        rule.onNodeWithText(SharedWords.RESET).performScrollTo().performClick()
        assertEquals(
            listOf(
                CustomChange.Background("#123456"),
                CustomChange.Accent("#654321"),
                CustomChange.Strength("500"),
                CustomChange.Shade("deep"),
            ).map { ModeChoice.Light to it },
            changes,
        )
        assertEquals(listOf(ModeChoice.Light), resets)
    }

    @Test
    fun aFailedSaveAndAFailedReadOfferToTryAgain() {
        var saves = 0
        var reads = 0
        var model by mutableStateOf(AppearanceModel(saveFailed = true))
        themed { AppearanceScreen(model, AppearanceActions(onRetrySave = { saves++ }, onRetryRead = { reads++ }), onBack = {}) }
        rule.onNodeWithText("Try again").performClick()
        model = AppearanceModel(load = AppearanceLoad.Failed)
        rule.onNodeWithText(SharedWords.THEMES_LOAD_FAILED).assertExists()
        rule.onNodeWithText("Try again").performClick()
        assertEquals(1 to 1, saves to reads)
    }
}
