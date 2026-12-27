// Semaphore Chat's Android screens. SPDX-License-Identifier: AGPL-3.0-only. See LICENSE.md.

package app.semaphorechat.android.screens.stories

import app.semaphorechat.android.screens.ThemesModel
import app.semaphorechat.android.screens.ThemeGridModel
import app.semaphorechat.android.screens.ThemeCustomModel
import app.semaphorechat.android.screens.SharedWords
import app.semaphorechat.android.screens.AppearanceLoad
import app.semaphorechat.android.kit.stories.themeOptions
import app.semaphorechat.android.kit.stories.LargeText
import app.semaphorechat.android.kit.SelectOption
import app.semaphorechat.android.kit.RadioOption
import app.semaphorechat.android.screens.SignInMethodsModel
import app.semaphorechat.android.screens.SignInMethodsContent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import app.semaphorechat.android.kit.Kit
import app.semaphorechat.android.kit.stories.WithImages
import app.semaphorechat.android.kit.stories.storyImage
import app.semaphorechat.android.kit.stories.ALL_STORY_SIZES
import app.semaphorechat.android.kit.stories.Story
import app.semaphorechat.android.screens.UpdateUploadDialog
import app.semaphorechat.android.screens.UpdateText
import app.semaphorechat.android.screens.AboutActions
import app.semaphorechat.android.screens.AboutModel
import app.semaphorechat.android.screens.AboutScreen
import app.semaphorechat.android.screens.AboutText
import app.semaphorechat.android.screens.CallSoundRow
import app.semaphorechat.android.screens.CallSoundsSettings
import app.semaphorechat.android.screens.SettingsFrame
import app.semaphorechat.android.screens.SettingsSection
import app.semaphorechat.android.screens.CallSoundsModel
import app.semaphorechat.android.screens.AppearanceActions
import app.semaphorechat.android.screens.PrivacyActions
import app.semaphorechat.android.screens.PrivacyModel
import app.semaphorechat.android.screens.PrivacyScreen
import app.semaphorechat.android.screens.ReplayVoiceModel
import app.semaphorechat.android.screens.AppearanceModel
import app.semaphorechat.android.screens.AppearanceScreen
import app.semaphorechat.android.screens.ChannelLevel
import app.semaphorechat.android.screens.CommunitySummary
import app.semaphorechat.android.screens.IntensityChoice
import app.semaphorechat.android.screens.LicencesScreen
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.LoungeScreen
import app.semaphorechat.android.screens.ModeChoice
import app.semaphorechat.android.screens.NotificationValues
import app.semaphorechat.android.screens.NotificationsActions
import app.semaphorechat.android.screens.NotificationsForm
import app.semaphorechat.android.screens.NotificationsScreen
import app.semaphorechat.android.screens.PictureKind
import app.semaphorechat.android.screens.PictureState
import app.semaphorechat.android.screens.ProfileActions
import app.semaphorechat.android.screens.ProfileDraft
import app.semaphorechat.android.screens.ProfileField
import app.semaphorechat.android.screens.ProfileForm
import app.semaphorechat.android.screens.ProfileScreen
import app.semaphorechat.android.screens.SessionConfirm
import app.semaphorechat.android.screens.SessionItem
import app.semaphorechat.android.screens.SessionsActions
import app.semaphorechat.android.screens.SessionsModel
import app.semaphorechat.android.screens.SessionsScreen
import app.semaphorechat.android.screens.SettingsAccount
import app.semaphorechat.android.screens.SettingsListScreen
import app.semaphorechat.android.screens.SettingsNotice
import app.semaphorechat.android.screens.SignOutDialog
import app.semaphorechat.android.screens.SignOutPhase
import app.semaphorechat.android.screens.InputModeChoice
import app.semaphorechat.android.screens.MicQualityChoice
import app.semaphorechat.android.screens.VoiceSettingsActions
import app.semaphorechat.android.screens.CameraTest
import app.semaphorechat.android.screens.DeviceTestModel
import app.semaphorechat.android.screens.MicTest
import app.semaphorechat.android.screens.TestProblem
import app.semaphorechat.android.kit.stories.FakeVideoSurface
import app.semaphorechat.android.screens.VoiceSettingsModel
import app.semaphorechat.android.screens.EntranceSwitch
import app.semaphorechat.android.screens.TEST_ENTRANCE_WORDS
import app.semaphorechat.android.screens.UpdateBanner
import app.semaphorechat.android.screens.UpdateInfo
import app.semaphorechat.android.screens.UpdateSettingsActions
import app.semaphorechat.android.screens.UpdateSettingsModel
import app.semaphorechat.android.screens.UpdateState
import app.semaphorechat.android.screens.TEST_DEVICE_WORDS
import app.semaphorechat.android.screens.UpdatesScreen
import app.semaphorechat.android.screens.VoiceSettingsScreen
import app.semaphorechat.android.screens.VolumeSettings
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.unit.Density

private val none: () -> Unit = {}
private val IN_CALL = DeviceTestModel(inCall = true)
private val ACCOUNT = SettingsAccount("u-me", "Alex Rivera", "alex")

@Composable
private fun ListScreen(dialog: SignOutPhase = SignOutPhase.Idle) {
    SettingsListScreen(ACCOUNT, none, {}, none, version = "0.13.0")
    SignOutDialog(dialog, none, none)
}

private fun notifications(form: NotificationsForm = NotificationsForm()) = Load.Ready(form)

@Composable
private fun Notifications(form: Load<NotificationsForm>) = NotificationsScreen(form, NotificationsActions(), none)

private val DIRTY = NotificationsForm(
    values = NotificationValues(channelLevel = ChannelLevel.All, doNotDisturb = true, dndStart = "22:00", dndEnd = "08:00"),
    dirty = true,
    changes = 2,
)

@Composable
private fun Appearance(model: AppearanceModel) = AppearanceScreen(model, AppearanceActions(), none)

private fun grid(
    dark: Boolean,
    selected: String? = null,
    canStart: Boolean = false,
    copyNote: String? = null,
    custom: ThemeCustomModel? = null,
    tiles: Int = Int.MAX_VALUE,
) = ThemeGridModel(
    mode = if (dark) ModeChoice.Dark else ModeChoice.Light,
    // A short grid keeps the marked tile.
    tiles = themeOptions(dark).let { all -> all.take(tiles) + all.drop(tiles).filter { it.key == selected } },
    selected = selected,
    canStart = canStart,
    copyNote = copyNote,
    custom = custom,
)

private fun themed(vararg grids: ThemeGridModel) = ThemesModel(
    grids.toList(),
    listOf(RadioOption("100", "Soft"), RadioOption("250", "Medium"), RadioOption("500", "Strong")),
)

private fun custom(stored: Boolean = false, note: String? = null) = ThemeCustomModel(
    background = "#8b5cf6",
    accent = "#0d9488",
    strength = "250",
    shade = "normal",
    shades = listOf(SelectOption("normal", "Normal"), SelectOption("deep", "Deep")),
    stored = stored,
    accentNote = note,
)

@Composable
private fun Themed(themes: ThemesModel, mode: ModeChoice = ModeChoice.Dark, matchSystem: Boolean = false) =
    Appearance(AppearanceModel(mode, matchSystem = matchSystem, themes = themes))

@Composable
private fun Voice(model: VoiceSettingsModel) = VoiceSettingsScreen(
    model.copy(entrance = model.entrance ?: ENTRANCE_SWITCH),
    VoiceSettingsActions(),
    none,
)

private val ENTRANCE_SWITCH = EntranceSwitch(TEST_ENTRANCE_WORDS.switch, TEST_ENTRANCE_WORDS.switchHelp)

@Composable
private fun Volume(model: VoiceSettingsModel) = SettingsFrame(SettingsSection.Voice.title, none) {
    VolumeSettings(model, VoiceSettingsActions())
}

@Composable
private fun MicTestStory(model: VoiceSettingsModel) = SettingsFrame(SettingsSection.Voice.title, none) {
    MicTest(model, VoiceSettingsActions())
}

@Composable
private fun CameraTestStory(test: DeviceTestModel) = SettingsFrame(SettingsSection.Voice.title, none) {
    CameraTest(test, VoiceSettingsActions())
}

@Composable
private fun CallSounds(model: CallSoundsModel, previewSilenced: Boolean = false) =
    SettingsFrame(SettingsSection.Voice.title, none) { CallSoundsSettings(model, VoiceSettingsActions(), previewSilenced) }

private fun item(id: String, name: String, current: Boolean = false, ip: String? = "203.0.113.${id.length}") =
    SessionItem(id, name, "Active 5 minutes ago" + (ip?.let { " · $it" } ?: ""), current)

private val SESSIONS = listOf(
    item("s1", "Pixel 8 · Semaphore Android", current = true),
    item("s2", "Firefox on Linux"),
    item("s3", "Semaphore Desktop on Windows"),
)

/** Android's largest font size. */
@Composable
private fun LargestFont(content: @Composable () -> Unit) {
    val density = LocalDensity.current
    CompositionLocalProvider(LocalDensity provides Density(density.density, fontScale = 2f), content = content)
}

private fun replayPrivacy(available: Boolean = true, on: Boolean = false, saving: Boolean = false, problem: String? = null) =
    PrivacyModel(
        ready = true,
        on = true,
        replay = ReplayVoiceModel(
            "Keep my voice out of replays",
            "Semaphore Chat apps leave your voice out of replays when this is on. It can't stop someone using a changed app or another recorder.",
            available = available,
            on = on,
            saving = saving,
            problem = problem,
        ),
    )

@Composable
private fun Privacy(model: PrivacyModel) = PrivacyScreen(model, PrivacyActions(), none)

@Composable
private fun Sessions(model: SessionsModel) = SessionsScreen(model, SessionsActions(), none)

private fun signInMethods(content: Load<SignInMethodsContent>) = SessionsModel(
    Load.Ready(SESSIONS.take(2)),
    signIn = SignInMethodsModel("Sign-in methods", content, "Couldn't load your sign-in methods"),
)

private val METHODS = SignInMethodsContent(
    passwordLine = "Set",
    providerLabel = "Sign-in provider",
    providerLine = "Not connected",
    changeLabel = "Change in browser",
    changeUrl = "https://chat.lumen.studio/#/settings/sessions",
)

private val CONNECTED = METHODS.copy(providerLine = "Connected as alex@lumen.studio", connected = "Connected")

@Composable
private fun Updates(model: UpdateSettingsModel) = UpdatesScreen(model, UpdateSettingsActions(), TEST_DEVICE_WORDS, none)

@Composable
private fun About(model: AboutModel) = AboutScreen(model, AboutActions(), none, none, none)

private val UPDATE = UpdateInfo(
    version = "0.13.0",
    url = "https://example.org/semaphore-chat-native-0.13.0-android-arm64.apk",
    sha256 = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
    size = 30_345_720,
    notesUrl = "https://example.org/releases/tag/v0.13.0",
)

private val PROFILE = ProfileForm(
    username = "alex",
    draft = ProfileDraft("Alex Rivera", "Shipping on Friday", "Designer. Likes mechanical keyboards and long walks."),
    avatar = PictureState(PictureKind.Keep, saved = true),
    banner = PictureState(),
)

@Composable
private fun Profile(form: Load<ProfileForm>) = ProfileScreen(form, ProfileActions(), none)

val SETTINGS_STORIES: List<Story> = listOf(
    // The list beside the open section at foldable, tablet and tablet-landscape sizes; a phone shows the section alone.
    Story("screen-settings-list-status") {
        SettingsListScreen(ACCOUNT.copy(status = "Shooting on Friday, back on Monday with the rest of the edit"), none, {}, none, onOpenProfile = none)
    },
    Story("screen-settings-wide", ALL_STORY_SIZES) {
        WithImages {
            WideSettings(
                list = { SettingsListScreen(ACCOUNT, none, {}, none, version = "0.13.0", selected = SettingsSection.Profile) },
                content = { Profile(Load.Ready(PROFILE)) },
            )
        }
    },
    // A section with unsaved changes, flagged: leaving it (another row, or Back) asks first.
    Story("screen-settings-wide-dirty", ALL_STORY_SIZES) {
        WideSettings(
            list = { SettingsListScreen(ACCOUNT, none, {}, none, version = "0.13.0", selected = SettingsSection.Notifications) },
            content = { Notifications(notifications(DIRTY.copy(flagged = true))) },
        )
    },
    // A page's question over the whole window, not inside its pane: the scrim covers the list too.
    Story("screen-settings-wide-confirm", ALL_STORY_SIZES) {
        WideSettings(
            list = { SettingsListScreen(ACCOUNT, none, {}, none, version = "0.13.0", selected = SettingsSection.Sessions) },
            content = { Sessions(SessionsModel(Load.Ready(SESSIONS), SessionConfirm.One("s2", "Firefox on Linux"))) },
        )
    },
    Story("settings-list") { ListScreen() },
    Story("settings-list-sign-out-confirm") { ListScreen(SignOutPhase.Confirming) },
    Story("settings-list-sign-out-working") { ListScreen(SignOutPhase.Working) },
    Story("settings-list-sign-out-failed") { ListScreen(SignOutPhase.Failed("Couldn't sign out. Try again.")) },
    Story("settings-list-long-name") {
        SettingsListScreen(SettingsAccount("u-x", "Alexandria Rivera-Montgomery the Third of Somewhere Far Away", "alexandria.rivera.montgomery"), none, {}, none)
    },
    Story("settings-lounge-sheet-foot") {
        LoungeScreen(
            communities = Load.Ready(listOf(CommunitySummary("c-lumen", "Lumen Studio"))),
            home = null,
            allOpen = true,
            sheetQuery = "",
            onSheetQuery = {},
            onOpenCommunity = {},
            onOpenAll = none,
            onCloseAll = none,
            onOpenChannel = {},
            onRetry = none,
            onOpenSettings = none,
            onSignOut = none,
        )
    },
    Story("settings-lounge-sheet-foot-no-communities") {
        LoungeScreen(Load.Ready(emptyList()), null, true, "", {}, {}, none, none, {}, none, onOpenSettings = none, onSignOut = none)
    },

    Story("settings-notifications") { Notifications(notifications()) },
    Story("settings-notifications-loading") { Notifications(Load.Loading) },
    Story("settings-notifications-error") { Notifications(Load.Failed("x")) },
    Story("settings-notifications-dirty") { Notifications(notifications(DIRTY)) },
    Story("settings-notifications-saving") { Notifications(notifications(DIRTY.copy(saving = true))) },
    Story("settings-notifications-save-failed") { Notifications(notifications(DIRTY.copy(saveFailed = true))) },
    Story("settings-notifications-flagged") { Notifications(notifications(DIRTY.copy(flagged = true))) },
    Story("settings-notifications-saved") {
        Notifications(notifications(NotificationsForm(notice = SettingsNotice("Notification settings saved", true))))
    },
    Story("settings-notifications-time-error") {
        Notifications(
            notifications(
                DIRTY.copy(values = DIRTY.values.copy(dndStart = "25:99", dndEnd = "8am")),
            ),
        )
    },
    Story("settings-notifications-dnd-all-day") {
        Notifications(notifications(NotificationsForm(NotificationValues(doNotDisturb = true, dndStart = "", dndEnd = ""))))
    },
    Story("settings-notifications-dnd-one-time") {
        Notifications(notifications(DIRTY.copy(values = DIRTY.values.copy(dndEnd = ""))))
    },
    // A server with the "Friend requests" switch; the stories above are one without it.
    Story("settings-notifications-friend-requests-on") {
        Notifications(notifications(NotificationsForm(NotificationValues(friendRequests = true))))
    },
    Story("settings-notifications-friend-requests-off") {
        Notifications(notifications(NotificationsForm(NotificationValues(friendRequests = false))))
    },
    Story("settings-notifications-muted-off") {
        Notifications(
            notifications(
                NotificationsForm(
                    NotificationValues(dmNotifications = false, channelLevel = ChannelLevel.Nothing, playSound = false),
                ),
            ),
        )
    },

    Story("settings-voice") { Voice(VoiceSettingsModel()) },
    // The Volume group by itself: below the fold of the whole section.
    Story("settings-voice-volume") { Volume(VoiceSettingsModel(entrance = ENTRANCE_SWITCH)) },
    Story("settings-voice-volume-entrance-off") { Volume(VoiceSettingsModel(entrance = ENTRANCE_SWITCH.copy(on = false))) },
    Story("settings-voice-telecom-on") { Voice(VoiceSettingsModel(telecom = true)) },
    Story("settings-voice-telecom-off") { Voice(VoiceSettingsModel(telecom = false)) },
    // Absent (Telecom did not register) is "settings-voice" above.
    Story("settings-voice-in-call-sending") { Voice(VoiceSettingsModel(sensitivity = 30, level = 58f, sending = true, test = IN_CALL)) },
    Story("settings-voice-in-call-gated") { Voice(VoiceSettingsModel(sensitivity = 45, level = 22f, test = IN_CALL)) },
    Story("settings-voice-in-call-hangover") { Voice(VoiceSettingsModel(sensitivity = 30, level = 27f, sending = true, test = IN_CALL)) },
    Story("settings-voice-in-call-no-gate") { Voice(VoiceSettingsModel(level = 12f, sending = true, test = IN_CALL)) },
    Story("settings-voice-mic-test") { MicTestStory(VoiceSettingsModel(sensitivity = 30, level = 58f, sending = true, test = DeviceTestModel(micOn = true))) },
    Story("settings-voice-mic-test-idle") { MicTestStory(VoiceSettingsModel(sensitivity = 30)) },
    Story("settings-voice-mic-test-denied") { MicTestStory(VoiceSettingsModel(test = DeviceTestModel(micProblem = TestProblem.Denied))) },
    Story("settings-voice-mic-test-failed") { MicTestStory(VoiceSettingsModel(test = DeviceTestModel(micProblem = TestProblem.Failed))) },
    Story("settings-voice-mic-test-busy") { MicTestStory(VoiceSettingsModel(test = DeviceTestModel(micProblem = TestProblem.Busy))) },
    Story("settings-voice-mic-test-in-call") {
        MicTestStory(VoiceSettingsModel(sensitivity = 30, level = 58f, sending = true, test = DeviceTestModel(inCall = true)))
    },
    Story("settings-voice-camera-test-idle") { CameraTestStory(DeviceTestModel()) },
    Story("settings-voice-camera-test") { CameraTestStory(DeviceTestModel(cameraOn = true, video = FakeVideoSurface, canFlip = true)) },
    Story("settings-voice-camera-test-one-camera") {
        CameraTestStory(DeviceTestModel(cameraOn = true, video = FakeVideoSurface))
    },
    Story("settings-voice-camera-test-denied") { CameraTestStory(DeviceTestModel(cameraProblem = TestProblem.Denied)) },
    Story("settings-voice-camera-test-failed") { CameraTestStory(DeviceTestModel(cameraProblem = TestProblem.Failed)) },
    Story("settings-voice-camera-test-in-call") { CameraTestStory(DeviceTestModel(inCall = true)) },
    Story("settings-voice-soundboard-off") { Voice(VoiceSettingsModel(soundboardVolume = 0)) },
    Story("settings-voice-push-to-talk") { Voice(VoiceSettingsModel(inputMode = InputModeChoice.PushToTalk)) },
    Story("settings-voice-push-to-talk-in-call") {
        Voice(VoiceSettingsModel(inputMode = InputModeChoice.PushToTalk, level = 58f, sending = false, test = IN_CALL))
    },
    // The section's last group, by itself: below the fold of the whole section.
    Story("settings-voice-call-sounds") { CallSounds(CallSoundsModel()) },
    Story("settings-voice-call-sounds-some-off") {
        CallSounds(CallSoundsModel(off = setOf(CallSoundRow.JoinLeave, CallSoundRow.Connected)))
    },
    Story("settings-voice-call-sounds-off") { CallSounds(CallSoundsModel(enabled = false)) },
    Story("settings-voice-call-sounds-quiet-phone") { CallSounds(CallSoundsModel(volume = 35), previewSilenced = true) },
    Story("settings-voice-changed") {
        Voice(
            VoiceSettingsModel(
                noiseSuppression = false,
                echoCancellation = false,
                autoGain = false,
                sensitivity = 100,
                inputVolume = 200,
                outputVolume = 0,
                micQuality = MicQualityChoice.Music,
                dataSaver = true,
                level = 100f,
            ),
        )
    },

    Story("settings-appearance") { Appearance(AppearanceModel()) },
    Story("settings-appearance-light-vibrant") {
        Appearance(AppearanceModel(ModeChoice.Light, colourHex = "#06b6d4", intensity = IntensityChoice.Vibrant))
    },
    Story("settings-appearance-match-system") { Appearance(AppearanceModel(ModeChoice.Light, matchSystem = true)) },
    Story("settings-appearance-custom-colour") { Appearance(AppearanceModel(colourHex = "#8e75ff")) },

    // A server with themes. Dark mode, a named theme: the light grid marks nothing.
    Story("settings-appearance-themes", ALL_STORY_SIZES) { Themed(themed(grid(dark = true, selected = "midnight", canStart = true), grid(dark = false))) },
    Story("settings-appearance-themes-match-system") {
        Themed(
            themed(grid(dark = false, selected = "taxi", canStart = true, tiles = 16), grid(dark = true, selected = "custom", tiles = 3)),
            ModeChoice.Light,
            matchSystem = true,
        )
    },
    // A copy of a framed theme says what it leaves out.
    Story("settings-appearance-themes-copy-note") {
        Themed(themed(grid(dark = true, selected = "northern-lights", canStart = true, copyNote = SharedWords.WITHOUT_FRAME, tiles = 3)))
    },
    Story("settings-appearance-themes-high-contrast") {
        Themed(themed(grid(dark = true, selected = "chalkboard", canStart = true, copyNote = SharedWords.WITHOUT_CONTRAST, tiles = 3)))
    },
    Story("settings-appearance-themes-custom", ALL_STORY_SIZES) {
        Themed(themed(grid(dark = true, selected = "custom", custom = custom(stored = true, note = SharedWords.MADE_LIGHTER), tiles = 3)))
    },
    Story("settings-appearance-themes-custom-unstored") {
        Themed(themed(grid(dark = false, selected = "custom", custom = custom(), tiles = 3)), ModeChoice.Light)
    },
    // The pick is a theme this app doesn't have: no tile is marked.
    Story("settings-appearance-themes-unknown") { Themed(themed(grid(dark = true), grid(dark = false))) },
    Story("settings-appearance-themes-large-text") {
        LargeText { Themed(themed(grid(dark = true, selected = "permanent-marker", tiles = 8), grid(dark = false, selected = "permanent-marker", canStart = true))) }
    },
    Story("settings-appearance-themes-save-failed") {
        Appearance(AppearanceModel(saveFailed = true, themes = themed(grid(dark = true, selected = "ember", canStart = true))))
    },
    Story("settings-appearance-themes-loading") { Appearance(AppearanceModel(load = AppearanceLoad.Loading)) },
    Story("settings-appearance-themes-load-failed") { Appearance(AppearanceModel(load = AppearanceLoad.Failed)) },

    Story("settings-privacy") { Privacy(PrivacyModel(ready = true, on = true)) },
    Story("settings-privacy-off") { Privacy(PrivacyModel(ready = true, on = false)) },
    Story("settings-privacy-loading") { Privacy(PrivacyModel()) },
    Story("settings-privacy-error") { Privacy(PrivacyModel(failedRead = true)) },
    Story("settings-privacy-saving") { Privacy(PrivacyModel(ready = true, on = false, saving = true)) },
    Story("settings-privacy-held-off") { Privacy(PrivacyModel(ready = true, on = false, heldOff = true)) },
    Story("settings-privacy-replay-on") { Privacy(replayPrivacy(on = true)) },
    Story("settings-privacy-replay-saving") { Privacy(replayPrivacy(on = true, saving = true)) },
    Story("settings-privacy-replay-failed") { Privacy(replayPrivacy(problem = "Couldn't save the setting. Try again.")) },
    Story("settings-privacy-replay-unavailable") {
        Privacy(replayPrivacy(available = false, problem = "This server needs an update before you can turn this on."))
    },
    Story("settings-privacy-replay-large-font") { LargestFont { Privacy(replayPrivacy(on = true)) } },
    Story("settings-privacy-save-failed") { Privacy(PrivacyModel(ready = true, on = false, saveFailed = true)) },

    Story("settings-sessions") { Sessions(SessionsModel(Load.Ready(SESSIONS))) },
    Story("settings-sessions-sign-in") { Sessions(signInMethods(Load.Ready(METHODS))) },
    Story("settings-sessions-sign-in-connected") { Sessions(signInMethods(Load.Ready(CONNECTED))) },
    Story("settings-sessions-sign-in-provider-only") {
        Sessions(
            signInMethods(
                Load.Ready(
                    CONNECTED.copy(
                        passwordLine = "This account has no password",
                        note = "You sign in only through the provider. To disconnect it, first ask an administrator to set a password for you.",
                        changeUrl = null,
                    ),
                ),
            ),
        )
    },
    Story("settings-sessions-sign-in-long") {
        Sessions(signInMethods(Load.Ready(CONNECTED.copy(providerLine = "Connected as a-very-long-address-for-a-person@a-very-long-subdomain.example.com"))))
    },
    Story("settings-sessions-sign-in-loading") { Sessions(signInMethods(Load.Loading)) },
    Story("settings-sessions-sign-in-failed") { Sessions(signInMethods(Load.Failed("The server didn't answer."))) },
    Story("settings-sessions-loading") { Sessions(SessionsModel()) },
    Story("settings-sessions-error") { Sessions(SessionsModel(Load.Failed("x"))) },
    Story("settings-sessions-alone") { Sessions(SessionsModel(Load.Ready(SESSIONS.take(1)))) },
    Story("settings-sessions-long-list") {
        Sessions(SessionsModel(Load.Ready(SESSIONS.take(1) + List(14) { item("x$it", "Device number ${it + 1} with a rather long name to wrap") })))
    },
    Story("settings-sessions-confirm-one") { Sessions(SessionsModel(Load.Ready(SESSIONS), SessionConfirm.One("s2", "Firefox on Linux"))) },
    Story("settings-sessions-confirm-others") { Sessions(SessionsModel(Load.Ready(SESSIONS), SessionConfirm.Others(2))) },
    Story("settings-sessions-confirm-busy") { Sessions(SessionsModel(Load.Ready(SESSIONS), SessionConfirm.Others(2, busy = true))) },
    Story("settings-sessions-confirm-failed") {
        Sessions(SessionsModel(Load.Ready(SESSIONS), SessionConfirm.One("s2", "Firefox on Linux", error = "Couldn't sign out of Firefox on Linux. Try again.")))
    },
    Story("settings-sessions-notice") {
        Sessions(SessionsModel(Load.Ready(SESSIONS.take(2)), notice = SettingsNotice("Signed out of Semaphore Desktop on Windows", true)))
    },

    Story("settings-profile") { Profile(Load.Ready(PROFILE)) },
    Story("settings-profile-picture") { WithImages { Profile(Load.Ready(PROFILE.copy(avatarFileId = "avatar-warm"))) } },
    Story("settings-profile-picked-picture") {
        // A picked, unsaved picture shows in the preview in place of the saved one.
        val palette = Kit.palette
        val picked = remember(palette) { storyImage(120, 80, palette.positive, palette.accent) }
        WithImages {
            Profile(
                Load.Ready(
                    PROFILE.copy(
                        avatarFileId = "avatar-warm",
                        dirty = true,
                        changes = 1,
                        avatar = PictureState(PictureKind.Replace, true, "IMG_2041.jpg"),
                        pickedAvatar = picked,
                    ),
                ),
            )
        }
    },
    Story("settings-profile-removed-picture") {
        WithImages {
            Profile(Load.Ready(PROFILE.copy(avatarFileId = "avatar-warm", dirty = true, changes = 1, avatar = PictureState(PictureKind.Remove, true))))
        }
    },
    Story("settings-profile-loading") { Profile(Load.Loading) },
    Story("settings-profile-error") { Profile(Load.Failed("x")) },
    Story("settings-profile-dirty") {
        Profile(
            Load.Ready(
                PROFILE.copy(
                    dirty = true,
                    changes = 2,
                    avatar = PictureState(PictureKind.Replace, true, "IMG_2041.jpg"),
                    banner = PictureState(PictureKind.Remove, true),
                ),
            ),
        )
    },
    Story("settings-profile-validation-error") {
        Profile(
            Load.Ready(
                PROFILE.copy(
                    draft = ProfileDraft("   ", "", ""),
                    errors = mapOf(ProfileField.DisplayName to "Enter a display name."),
                    dirty = true,
                    changes = 1,
                ),
            ),
        )
    },
    Story("settings-profile-saving") {
        Profile(Load.Ready(PROFILE.copy(dirty = true, changes = 1, saving = true, uploading = "Uploading your avatar…")))
    },
    Story("settings-profile-save-failed") {
        Profile(Load.Ready(PROFILE.copy(dirty = true, changes = 1, saveError = "Couldn't save your profile. Try again.")))
    },
    Story("settings-profile-picture-problem") {
        Profile(Load.Ready(PROFILE.copy(avatarProblem = "Pick a JPEG, PNG, GIF or WebP image.", bannerProblem = "Pick an image of 10 MB or less.")))
    },
    Story("settings-profile-long-text") {
        Profile(
            Load.Ready(
                PROFILE.copy(
                    draft = ProfileDraft("A display name of exactly thirty-two", "S".repeat(128), "About me. ".repeat(50).take(500)),
                ),
            ),
        )
    },
    Story("settings-profile-saved") {
        Profile(Load.Ready(PROFILE.copy(notice = SettingsNotice("Profile saved", true))))
    },

    Story("settings-updates") { Updates(UpdateSettingsModel(automatic = true)) },
    Story("settings-updates-off") { Updates(UpdateSettingsModel(automatic = false)) },
    Story("settings-updates-checking") { Updates(UpdateSettingsModel(state = UpdateState.Checking)) },
    Story("settings-updates-up-to-date") { Updates(UpdateSettingsModel(state = UpdateState.UpToDate)) },
    Story("settings-updates-available") { Updates(UpdateSettingsModel(state = UpdateState.Available(UPDATE))) },
    Story("settings-updates-downloading") {
        Updates(UpdateSettingsModel(state = UpdateState.Downloading(UPDATE, 12_000_000, UPDATE.size)))
    },
    Story("settings-updates-verifying") { Updates(UpdateSettingsModel(state = UpdateState.Verifying(UPDATE))) },
    Story("settings-updates-installing") { Updates(UpdateSettingsModel(state = UpdateState.Installing(UPDATE))) },
    Story("settings-updates-needs-permission") { Updates(UpdateSettingsModel(state = UpdateState.NeedsPermission(UPDATE))) },
    Story("settings-updates-failed") {
        Updates(
            UpdateSettingsModel(
                state = UpdateState.Failed(UPDATE, "The download was damaged, so it wasn't installed. Try again."),
            ),
        )
    },
    Story("settings-updates-failed-check") {
        Updates(UpdateSettingsModel(state = UpdateState.Failed(null, "The update feed couldn't be reached.")))
    },
    Story("update-upload-running-dialog") { UpdateUploadDialog(true, {}, {}) },
    Story("update-banner-call-refused") { UpdateBanner(UpdateState.Failed(UPDATE, UpdateText.LEAVE_CALL), {}, {}, {}) },
    Story("update-banner-available") { UpdateBanner(UpdateState.Available(UPDATE), {}, {}, {}) },
    Story("update-banner-downloading") { UpdateBanner(UpdateState.Downloading(UPDATE, 12_000_000, UPDATE.size), {}, {}, {}) },
    Story("update-banner-needs-permission") { UpdateBanner(UpdateState.NeedsPermission(UPDATE), {}, {}, {}) },
    Story("update-banner-failed") { UpdateBanner(UpdateState.Failed(UPDATE, "The download didn't finish. Check your connection and try again."), {}, {}, {}) },
    Story("settings-updates-long-version") { Updates(UpdateSettingsModel(state = UpdateState.Available(UPDATE.copy(version = "2099.999.999")))) },

    Story("settings-about") { About(AboutModel("0.13.0")) },
    Story("settings-about-debug-on") { About(AboutModel("0.13.0", debugLogging = true)) },
    Story("settings-about-long-version") { About(AboutModel("2099.999.999")) },
    Story("settings-about-export-failed") { About(AboutModel("0.13.0", error = AboutText.EXPORT_FAILED)) },
    Story("settings-licences") {
        LicencesScreen(
            """
            Fonts: Figtree and Bricolage Grotesque
            =====================================

            SIL Open Font License, Version 1.1.
            Copyright (c) 2019 The Figtree Project Authors.

            This Font Software is licensed under the SIL Open Font License, Version 1.1.
            This license is copied below, and is also available with a FAQ at:
            https://openfontlicense.org

            Icons: Lucide
            =============

            ISC License. Copyright (c) for portions of Lucide are held by Cole Bemis 2013-2022.
            """.trimIndent(),
            none,
        )
    },
    Story("settings-licences-missing") { LicencesScreen(null, none) },
)
