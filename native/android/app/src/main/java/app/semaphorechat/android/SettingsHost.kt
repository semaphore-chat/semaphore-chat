// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.content.Context
import android.net.Uri
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.UiEffect
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.screens.EntranceSwitch
import app.semaphorechat.android.screens.AboutActions
import app.semaphorechat.android.screens.AboutModel
import app.semaphorechat.android.screens.AboutScreen
import app.semaphorechat.android.screens.AboutText
import app.semaphorechat.android.screens.AppearanceLoad
import app.semaphorechat.android.screens.LicencesScreen
import app.semaphorechat.android.screens.ModeChoice
import app.semaphorechat.android.screens.PrivacyActions
import app.semaphorechat.android.screens.PrivacyScreen
import app.semaphorechat.android.screens.AppearanceActions
import app.semaphorechat.android.screens.AppearanceScreen
import app.semaphorechat.android.screens.NotificationsActions
import app.semaphorechat.android.screens.NotificationsScreen
import app.semaphorechat.android.screens.Picture
import app.semaphorechat.android.screens.PictureRules
import app.semaphorechat.android.screens.ProfileActions
import app.semaphorechat.android.screens.ProfileScreen
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.ProfileState
import app.semaphorechat.android.screens.SessionsActions
import app.semaphorechat.android.screens.SessionsScreen
import app.semaphorechat.android.screens.SettingsAccount
import app.semaphorechat.android.screens.SettingsGuard
import app.semaphorechat.android.screens.SettingsListScreen
import app.semaphorechat.android.screens.SettingsSection
import app.semaphorechat.android.screens.SignOutDialog
import app.semaphorechat.android.screens.InputModeChoice
import app.semaphorechat.android.screens.MicQualityChoice
import app.semaphorechat.android.screens.VoiceSettingsActions
import app.semaphorechat.android.screens.VoiceSettingsModel
import app.semaphorechat.android.screens.VoiceSettingsScreen
import app.semaphorechat.android.screens.UpdateSettingsActions
import app.semaphorechat.android.screens.UpdateSettingsModel
import app.semaphorechat.android.screens.UpdateState
import app.semaphorechat.android.screens.UpdatesScreen
import app.semaphorechat.android.telecom.TelecomRuntime
import app.semaphorechat.android.telecom.TelecomSwitch
import app.semaphorechat.android.voice.InputMode
import app.semaphorechat.android.voice.MediaSettings
import app.semaphorechat.android.voice.MicPreset
import app.semaphorechat.android.voice.MicState
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.semaphore.SessionState
import uniffi.semaphore_mobile.currentLogLevel
import uniffi.semaphore_mobile.debugLoggingUntil
import uniffi.semaphore_mobile.exportLogs
import uniffi.semaphore_mobile.logsExportFileName
import uniffi.semaphore_mobile.setDebugLogging

/**
 * A section opened from inside Settings (the list, your profile's Edit profile): it replaces the one
 * open, unless [guard] holds an unsaved page.
 */
internal fun openSectionFromSettings(model: AppModel, guard: SettingsGuard?, next: SettingsSection) {
    if (guard?.blocked() == true) return
    // A section replaced by another stops being read; a clean draft goes with it.
    model.navigator.stack.value.filterIsInstance<Route.Settings>()
        .mapNotNull { it.section }.filter { it != next }.forEach(model.store.settings::close)
    model.navigator.openSectionFromList(Route.Settings(next))
}

/** Your own status text, kept current while the account card shows. */
@Composable
private fun rememberOwnStatus(model: AppModel, userId: String): String? {
    val watched = remember(userId) { model.store.watchProfile(userId) }
    DisposableEffect(watched) { onDispose { model.store.forgetProfile(userId) } }
    val profile by watched.collectOnMain()
    return (profile as? ProfileState.Ready)?.card?.status
}

/**
 * The settings screen on top: the list, or a section over it. A section is read from core only
 * while it is shown (the store's [SettingsStore.open] and [SettingsStore.close]). [openWeb] opens
 * About's source repository in the browser (the app's own link opener); the version is this
 * module's BuildConfig, never read inside the screens.
 */
@Composable
fun SettingsHost(
    model: AppModel,
    route: Route.Settings,
    updates: UpdateController? = null,
    openWeb: (String) -> Unit = {},
    /** The section open beside the list (Compact and Wide): its row is the selected one. */
    selected: SettingsSection? = null,
    /** Asked before the list leaves the open page: a page with unsaved changes flags them and stays. */
    guard: SettingsGuard? = null,
    /** The list's account card was pressed. */
    onOpenProfile: (() -> Unit)? = null,
) {
    val settings = model.store.settings
    val section = route.section
    if (section == null) {
        val session by model.store.session.collectOnMain()
        val adminState by model.store.instanceAdmin.model.collectOnMain()
        val me = (session as? SessionState.SignedIn)?.me
        SettingsListScreen(
            account = me?.let { SettingsAccount(it.id, personName(it), it.username, it.avatarFileId, rememberOwnStatus(model, it.id)) },
            onOpenProfile = onOpenProfile,
            onBack = { if (guard?.blocked() != true) model.back() },
            onOpen = { next -> openSectionFromSettings(model, guard, next) },
            onSignOut = { if (guard?.blocked() != true) model.signOut.ask() },
            version = BuildConfig.VERSION_NAME,
            instanceAdmin = adminState.rights?.showAdmin == true,
            onInstanceAdmin = { if (guard?.blocked() != true) model.navigator.openInstanceAdmin() },
            selected = selected,
        )
        return
    }
    val activity = LocalContext.current.findActivity()
    DisposableEffect(section) {
        settings.open(section)
        // A recreation disposes this effect too: hide rather than close, so the draft survives it.
        onDispose { settings.hide(section, recreating = activity?.isChangingConfigurations == true) }
    }
    when (section) {
        SettingsSection.Notifications -> {
            val form by settings.notifications.form.collectOnMain()
            val context = LocalContext.current
            val actions = remember(settings, context) {
                NotificationsActions(
                    onChange = settings.notifications::change,
                    onReset = settings.notifications::discard,
                    onSave = settings.notifications::save,
                    onRetry = model.store::retry,
                    onFlag = settings.notifications::flag,
                    onPhoneNotifications = { PushController.setPhoneNotifications(context, it) },
                    onOpenSystemSettings = { PushIntents.open(context, PushIntents.appNotificationSettings(context)) },
                )
            }
            val (delivery, deliveryActions) = rememberDelivery(model)
            NotificationsScreen(
                form,
                actions,
                onBack = model::back,
                delivery = delivery,
                deliveryActions = deliveryActions,
                phoneNotifications = rememberPhoneNotifications(context),
            )
        }
        SettingsSection.Appearance -> {
            val appearance by model.store.appearanceView.collectOnMain()
            val systemDark = isSystemInDarkTheme()
            // Which grid is on top: the mode in use when the section opened or was last chosen
            // here. A tile that switches the mode leaves the order, so the grid stays put.
            var chosen by rememberSaveable { mutableStateOf<ModeChoice?>(null) }
            // Remembered: the grids are two calls into Rust and every tile's colours.
            val view = remember(appearance, systemDark, chosen) { appearanceModel(appearance, systemDark, chosen) }
            val ready = view.load == AppearanceLoad.Ready
            LaunchedEffect(ready, view.matchSystem) {
                if (ready && !view.matchSystem && chosen == null) chosen = view.mode
                if (view.matchSystem) chosen = null
            }
            val actions = remember(settings) {
                AppearanceActions(
                    onMode = {
                        chosen = it
                        settings.appearance.setMode(it)
                    },
                    onMatchSystem = settings.appearance::setMatchSystem,
                    onColour = settings.appearance::setColour,
                    onIntensity = settings.appearance::setIntensity,
                    onTheme = settings.appearance::pickTheme,
                    onStart = settings.appearance::startFromTheme,
                    onCustom = settings.appearance::changeCustom,
                    onReset = settings.appearance::resetCustom,
                    onRetrySave = settings.appearance::retrySave,
                    onRetryRead = settings.appearance::retryRead,
                )
            }
            AppearanceScreen(view, actions, onBack = model::back)
        }
        SettingsSection.Privacy -> model.remoteContent?.let { remote ->
            val privacy by remote.privacy.collectOnMain()
            val replay by settings.replayVoice.model.collectOnMain()
            val actions = remember(remote, settings) {
                PrivacyActions(
                    onSet = remote::set,
                    onRetrySave = remote::retrySave,
                    onRetryRead = remote::retryRead,
                    onKeepVoiceOut = settings.replayVoice::set,
                )
            }
            PrivacyScreen(privacy.copy(replay = replay), actions, onBack = model::back)
        }
        SettingsSection.Sessions -> {
            val sessions by settings.sessions.model.collectOnMain()
            val actions = remember(settings) {
                SessionsActions(
                    onAskRevoke = settings.sessions::askRevoke,
                    onAskRevokeOthers = settings.sessions::askRevokeOthers,
                    onConfirm = settings.sessions::confirm,
                    onCancel = settings.sessions::cancel,
                    onDismissNotice = settings.sessions::dismissNotice,
                    onChangeSignIn = openWeb,
                    onRetry = model.store::retry,
                )
            }
            val e2ee = model.store.e2ee
            val keys by e2ee.ui.collectOnMain()
            E2eeSecureWindow(keys.section?.dialog)
            val copied = LocalContext.current
            SessionsScreen(
                sessions,
                actions,
                onBack = model::back,
                keys.section,
                remember(e2ee, copied) { e2eeActions(e2ee) { copyRecoveryKey(copied, it, e2ee.copiedLine) } },
            )
        }
        SettingsSection.Profile -> ProfileHost(model)
        SettingsSection.About -> AboutHost(model, openWeb)
        SettingsSection.Voice -> VoiceSettingsHost(model)
        SettingsSection.Updates -> {
            if (updates == null) {
                UpdatesScreen(UpdateSettingsModel(), UpdateSettingsActions(), DEVICE_WORDS, onBack = model::back)
            } else {
                val state by updates.state.collectOnMain()
                val automatic by updates.automatic.collectOnMain()
                val activity = LocalContext.current.findActivity()
                val actions = remember(updates, activity) {
                    UpdateSettingsActions(
                        onAutomatic = updates::setAutomatic,
                        onCheckNow = updates::checkNow,
                        onInstall = { update -> activity?.let { updates.beginInstall(it, update) } },
                        onOpenSettings = { activity?.let(updates::requestInstallPermission) },
                        onRetry = {
                            val waiting = (updates.state.value as? UpdateState.Failed)?.update
                            if (waiting != null) activity?.let { updates.beginInstall(it, waiting) } else updates.checkNow()
                        },
                    )
                }
                UpdatesScreen(UpdateSettingsModel(automatic, state), actions, DEVICE_WORDS, onBack = model::back)
            }
        }
    }
}

private const val LOG_TAG = "SemaphoreLogs"

/**
 * Settings > About: the build's info and the device's log controls. The debug switch turns on 24
 * hours of file detail; Export logs writes one zip under cache/logs-export and shares it through
 * the FileProvider, so everything stays on the device until the person chooses a share target.
 */
@Composable
private fun AboutHost(model: AppModel, openWeb: (String) -> Unit) {
    val context = LocalContext.current.applicationContext
    val scope = rememberCoroutineScope()
    var debugLogging by remember { mutableStateOf(false) }
    var exporting by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }
    UiEffect(Unit) {
        debugLogging = withContext(Dispatchers.IO) {
            runCatching { debugLoggingUntil() != null }.getOrDefault(false)
        }
    }
    val actions = AboutActions(
        onDebugLogging = { on ->
            error = null
            scope.launch(UiDispatcher) {
                val outcome = withContext(Dispatchers.IO) { runCatching { setDebugLogging(on) } }
                outcome.onSuccess { expiry -> debugLogging = expiry != null }
                    .onFailure { failure ->
                        AppLog.w(LOG_TAG, "changing debug logging failed", failure)
                        error = AboutText.DEBUG_FAILED
                    }
            }
        },
        onExportLogs = {
            if (!exporting) {
                exporting = true
                error = null
                scope.launch(UiDispatcher) {
                    val result = runCatching {
                        withContext(Dispatchers.IO) {
                            val file = prepareExportFile(context.cacheDir, logsExportFileName())
                            val about = logsAboutText(
                                versionName = BuildConfig.VERSION_NAME,
                                release = Build.VERSION.RELEASE,
                                sdkInt = Build.VERSION.SDK_INT,
                                deviceModel = "${Build.MANUFACTURER} ${Build.MODEL}".trim(),
                                level = currentLogLevel(),
                                debugLogging = debugLoggingUntil() != null,
                            )
                            exportLogs(file.absolutePath, about)
                            file
                        }
                    }
                    result.onSuccess { file ->
                        if (!shareLogs(context, file)) {
                            AppLog.w(LOG_TAG, "no app to share the log export with")
                            error = AboutText.EXPORT_FAILED
                        }
                    }.onFailure { failure ->
                        AppLog.w(LOG_TAG, "exporting logs failed", failure)
                        error = AboutText.EXPORT_FAILED
                    }
                    exporting = false
                }
            }
        },
        onDismissError = { error = null },
    )
    AboutScreen(
        AboutModel(
            version = BuildConfig.VERSION_NAME,
            debugLogging = debugLogging,
            exporting = exporting,
            error = error,
        ),
        actions,
        onOpenSource = { openWeb(AboutText.SOURCE_URL) },
        onOpenLicences = { model.navigator.push(Route.Licences) },
        onBack = model::back,
    )
}

/**
 * Settings > About > Third-party licences. The full texts are the app's build-generated asset
 * (`assets/open_source_licences.txt`, see app/build.gradle.kts); it is read here, in the app
 * module, off the main thread and once per process ([LicenceTextAsset]), then handed to the
 * screens. A missing asset reads as null, and the page shows the short list only.
 */
@Composable
fun LicencesHost(model: AppModel) {
    val context = LocalContext.current.applicationContext
    val text by produceState(initialValue = LicenceTextAsset.cached, context) {
        withContext(UiDispatcher) { value = withContext(Dispatchers.IO) { LicenceTextAsset.load(context) } }
    }
    LicencesScreen(licenceText = text, onBack = model::back)
}

/** The bundled licences' text asset, read once per process (null when it is missing or unreadable). */
private object LicenceTextAsset {
    private const val NAME = "open_source_licences.txt"

    @Volatile
    private var loaded = false

    @Volatile
    private var text: String? = null

    val cached: String? get() = if (loaded) text else null

    @Synchronized
    fun load(context: Context): String? {
        if (!loaded) {
            text = runCatching { context.assets.open(NAME).bufferedReader().use { it.readText() } }.getOrNull()
            loaded = true
        }
        return text
    }
}

/**
 * Settings > Voice & video, over the phone's own [VoiceSettingsStore]. The mic's level is read
 * ten times a second while the section is shown, for the meter.
 */
@Composable
private fun VoiceSettingsHost(model: AppModel) {
    val store = model.voiceSettings
    if (store == null) {
        VoiceSettingsScreen(VoiceSettingsModel(), VoiceSettingsActions(), onBack = model::back)
        return
    }
    val settings by store.settings.collectOnMain()
    val sounds = model.callSounds
    val callSounds by (sounds?.settings ?: NO_CALL_SOUNDS).collectOnMain()
    val context = LocalContext.current.applicationContext
    // The mic and camera test: this page's own, gone with it.
    val room by (model.voice?.room ?: NO_ROOM).collectOnMain()
    val ringing by model.ringing.collectOnMain()
    val inCall = room != null || ringing != null
    val test = remember(store) {
        DeviceTest(
            AndroidMicSource(),
            AndroidCameraSource(context),
            settings = { store.settings.value },
            busy = { model.voice?.room?.value != null || model.ringing.value != null || phoneInCall(context) },
        )
    }
    DeviceTestEffects(test, inCall)
    val testing by test.state.collectOnMain()
    var mic by remember { mutableStateOf<MicState?>(null) }
    LaunchedEffect(store, test) {
        while (isActive) {
            test.applySettings()
            mic = test.level() ?: store.micState()
            delay(METER_REFRESH_MS)
        }
    }
    val toggleMic = rememberTestToggle(MIC_PERMISSION, { test.state.value.micOn }, test::startMic, test::stopMic, test::micDenied)
    val toggleCamera =
        rememberTestToggle(CAMERA_PERMISSION, { test.state.value.cameraOn }, test::startCamera, test::stopCamera, test::cameraDenied)

    // The phone's call system (#1008): the row shows only when the phone registered it.
    var telecom by remember {
        mutableStateOf(
            if (TelecomRuntime.registered) TelecomSwitch.isOn(context) else null,
        )
    }
    val actions = remember(store, test) {
        VoiceSettingsActions(
            onMicTest = toggleMic,
            onCameraTest = toggleCamera,
            onFlipCamera = test::flip,
            onAppSettings = { PushIntents.open(context, PushIntents.appDetails(context)) },
            onTelecom = { on ->
                TelecomSwitch.setOn(context, on)
                telecom = on
            },
            onNoiseSuppression = store::setNoiseSuppression,
            onEchoCancellation = store::setEchoCancellation,
            onAutoGain = store::setAutoGain,
            onSensitivity = store::setSensitivity,
            onInputVolume = store::setInputVolume,
            onOutputVolume = store::setOutputVolume,
            onMicQuality = { store.setMicPreset(MicPreset.valueOf(it.name)) },
            onDataSaver = store::setDataSaver,
            onSoundboardVolume = store::setSoundboardVolume,
            onEntranceSounds = store::setEntranceSounds,
            onInputMode = { store.setInputMode(if (it == InputModeChoice.PushToTalk) InputMode.PushToTalk else InputMode.VoiceActivity) },
            onCallSounds = { sounds?.setEnabled(it) },
            onCallSound = { row, on -> sounds?.setRow(row, on) },
            onCallSoundsVolume = { sounds?.setVolume(it) },
            onPreviewCallSound = { sounds?.preview?.invoke(it) ?: true },
        )
    }
    VoiceSettingsScreen(
        voiceSettingsModel(settings, mic).copy(
            callSounds = callSounds,
            telecom = telecom,
            test = testing.copy(inCall = inCall),
        ),
        actions,
        onBack = model::back,
    )
}

/** The stored settings and the mic's level and gate, as the section shows them. */
fun voiceSettingsModel(settings: MediaSettings, mic: MicState?) = VoiceSettingsModel(
    noiseSuppression = settings.noiseSuppression,
    echoCancellation = settings.echoCancellation,
    autoGain = settings.autoGain,
    sensitivity = settings.sensitivity,
    inputVolume = settings.inputVolume,
    outputVolume = settings.outputVolume,
    micQuality = MicQualityChoice.valueOf(settings.micPreset.name),
    dataSaver = settings.dataSaver,
    soundboardVolume = settings.soundboardVolume,
    entrance = EntranceSwitch(ENTRANCE_WORDS.switch, ENTRANCE_WORDS.switchHelp, settings.entranceSounds),
    inputMode = if (settings.inputMode == InputMode.PushToTalk) InputModeChoice.PushToTalk else InputModeChoice.VoiceActivity,
    level = mic?.level,
    sending = mic?.sending ?: false,
)

private const val METER_REFRESH_MS = 100L

internal val NO_ROOM = kotlinx.coroutines.flow.MutableStateFlow<CallRoomRef?>(null)

private val NO_CALL_SOUNDS = kotlinx.coroutines.flow.MutableStateFlow(app.semaphorechat.android.screens.CallSoundsModel())

/** The profile section, with the system's image picker behind Change avatar and Change banner. */
@Composable
private fun ProfileHost(model: AppModel) {
    val profile = model.store.settings.profile
    val form by profile.form.collectOnMain()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var picking by remember { mutableStateOf(Picture.Avatar) }
    // The system's photo picker: no storage permission, one content URI, read only on Save.
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { uri: Uri? ->
        if (uri != null) {
            val picture = picking
            scope.launch(UiDispatcher) {
                val file = withContext(Dispatchers.IO) { runCatching { pickedFile(context.contentResolver, uri, PictureRules.MAX_BYTES) }.getOrNull() }
                if (file != null) profile.pick(picture, file)
            }
        }
    }
    val actions = remember(profile) {
        ProfileActions(
            onChange = profile::change,
            onPick = {
                picking = it
                pick.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly))
            },
            onRemove = profile::remove,
            onReset = profile::discard,
            onSave = profile::save,
            onRetry = model.store::retry,
            onFlag = profile::flag,
        )
    }
    ProfileScreen(form, actions, onBack = model::back)
}

/** The Sign out confirm, over every screen that offers Sign out… (draw it after the screens). */
@Composable
fun SignOutHost(model: AppModel) {
    val phase by model.signOut.phase.collectOnMain()
    SignOutDialog(
        phase,
        onConfirm = model.signOut::confirm,
        onCancel = model.signOut::cancel,
        onChoose = model.signOut::choose,
        onTryAgain = model.signOut::tryAgain,
    )
}
