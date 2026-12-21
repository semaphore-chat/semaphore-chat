// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.chat.GifPanel
import app.semaphorechat.android.screens.selfQuality
import app.semaphorechat.android.screens.CallDetailsSheet
import app.semaphorechat.android.screens.CallDetailsText
import app.semaphorechat.android.screens.CallMenuSheet
import app.semaphorechat.android.screens.CallSoundboardSheet
import app.semaphorechat.android.screens.JoinFailureAlert
import app.semaphorechat.android.screens.FriendsSummary
import app.semaphorechat.android.screens.ParticipantActions
import app.semaphorechat.android.screens.pushToTalkButtonEnabled
import app.semaphorechat.android.screens.PrivacyModel
import app.semaphorechat.android.screens.GifTab
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.media.projection.MediaProjectionManager
import androidx.activity.ComponentActivity
import app.semaphorechat.android.voice.ScreenConsent
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import android.widget.Toast
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import app.semaphorechat.android.kit.chat.LocalAttachmentImages
import app.semaphorechat.android.kit.chat.LocalRemotePictures
import app.semaphorechat.android.kit.chat.RemotePictures
import app.semaphorechat.android.kit.chat.displayName
import app.semaphorechat.android.screens.ComposerCaps
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.kit.LocalAvatarImages
import app.semaphorechat.android.kit.Alert
import app.semaphorechat.android.kit.AlertSeverity
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.Sheet
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.voice.AudioOutputOption
import app.semaphorechat.android.kit.voice.AudioOutputSheet
import app.semaphorechat.android.kit.voice.CallBar
import app.semaphorechat.android.kit.voice.IncomingCallBanner
import app.semaphorechat.android.screens.DmCallModel
import app.semaphorechat.android.screens.dmCallMode
import app.semaphorechat.android.screens.ChatActions
import app.semaphorechat.android.screens.ChatFormat
import app.semaphorechat.android.screens.ChatHeaderModel
import app.semaphorechat.android.screens.ChatMessage
import app.semaphorechat.android.screens.ChatModel
import app.semaphorechat.android.screens.ThreadHeaderModel
import app.semaphorechat.android.screens.ThreadScreen
import app.semaphorechat.android.screens.ThreadText
import kotlinx.coroutines.flow.MutableStateFlow
import app.semaphorechat.android.screens.MessageActionText
import app.semaphorechat.android.screens.CallEndedNotice
import app.semaphorechat.android.screens.CameraSettingsSheet
import app.semaphorechat.android.screens.ChatScreen
import app.semaphorechat.android.screens.DmHeaderModel
import app.semaphorechat.android.screens.InboxActions
import app.semaphorechat.android.screens.InboxScreen
import app.semaphorechat.android.screens.CommunityAddActions
import app.semaphorechat.android.screens.CommunityAddSheet
import app.semaphorechat.android.screens.CommunityHomeModel
import app.semaphorechat.android.screens.CommunityLeaveActions
import app.semaphorechat.android.screens.CommunityLeaveModel
import app.semaphorechat.android.screens.CommunityMenuActions
import app.semaphorechat.android.screens.CommunityMenuModel
import app.semaphorechat.android.screens.CreateOrigin
import app.semaphorechat.android.screens.onlineCount
import app.semaphorechat.android.screens.ConnectScreen
import app.semaphorechat.android.screens.LeavePhase
import app.semaphorechat.android.screens.Load
import app.semaphorechat.android.screens.open
import app.semaphorechat.android.screens.MicSettingsSheet
import app.semaphorechat.android.screens.LoungeScreen
import app.semaphorechat.android.screens.FullscreenWindow
import app.semaphorechat.android.screens.NoFullscreenWindow
import app.semaphorechat.android.screens.PrejoinContent
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.SettingsSection
import app.semaphorechat.android.screens.SignInScreen
import app.semaphorechat.android.screens.RegisterScreen
import app.semaphorechat.android.screens.ForgotPasswordScreen
import app.semaphorechat.android.screens.ResetPasswordScreen
import app.semaphorechat.android.screens.UpdateBanner
import app.semaphorechat.android.screens.UpdateInfo
import app.semaphorechat.android.screens.UpdateState
import app.semaphorechat.android.screens.StartScreen
import app.semaphorechat.android.screens.StartState
import app.semaphorechat.android.screens.VoiceCallScreen
import app.semaphorechat.android.screens.busy
import app.semaphorechat.android.screens.callStatusLine
import app.semaphorechat.android.screens.micOff
import androidx.lifecycle.Lifecycle
import java.time.ZoneId
import org.unifiedpush.android.connector.UnifiedPush
import uniffi.semaphore.Conversation
import uniffi.semaphore.Appearance
import uniffi.semaphore.SessionState
import app.semaphorechat.android.screens.AttachmentLook
import app.semaphorechat.android.screens.AttachmentModel
import app.semaphorechat.android.kit.chat.MediaItem
import app.semaphorechat.android.kit.chat.LocalViewerPictures
import androidx.compose.foundation.layout.fillMaxSize

private const val TAG = "SemaphoreMain"

/**
 * The app's one activity. The screens come from the `screens` module, fed by [AppModel] over the
 * networked core; which one shows is the navigator's top, and the session decides that.
 *
 * Lifecycle: going to the background suspends the core (the socket closes) and waits briefly for
 * its secrets to be written, since Android may end the process there without another word; coming
 * back resumes it. While [ConnectionService] runs, the core stays connected in the background
 * instead, so its notifications arrive. Both are recorded even before the core has started (SemaphoreHost).
 */
class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        AppLog.d(TAG, "activity created action=${intent?.action ?: "none"} deep_link=${intent?.dataString?.let(SemaphoreHost::isDeepLink) == true}")
        // TLS is initialised by SemaphoreApp.onCreate, before any component of this process starts.
        setContent { AppRoot() }
        // A recreated activity (a rotation) has the tap's intent again: it was opened already.
        if (savedInstanceState == null) openTapped(intent)
        joinAnswersWhileResumed()
    }

    /** singleTop: a tap while the activity is on top arrives here. */
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        openTapped(intent)
    }

    private fun openTapped(intent: Intent?) {
        // From the recents list Android replays the intent that launched the app, whatever the user
        // was doing since: its extras are the tap of that launch, not a new one.
        if (intent == null || intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        TapExtras.tapOf(intent.extras)?.let(SemaphoreHost::openTapped)
        // A `semaphore://` link (the manifest's filter): its screen, or an invite's join sheet.
        if (intent.action == Intent.ACTION_VIEW) intent.dataString?.let(SemaphoreHost::openAppLink)
        // Another app's share, from ShareActivity (#1178): checked again, then copied in at once
        // (this activity holds the read grant), signed in or not. The picker waits for the sign-in.
        readForwardedShare(intent, packageName, ::providerOwner)?.let { request ->
            val limit = SemaphoreHost.current()?.let { attachmentReadLimit(it.host.core()) } ?: ANDROID_MAX_ATTACHMENT_BYTES
            ShareStore.get(this).receive(request, limit)
        }
    }

    private fun providerOwner(authority: String): String? =
        runCatching { packageManager.resolveContentProvider(authority, 0)?.packageName }.getOrNull()

    override fun onStart() {
        super.onStart()
        AppLog.d(TAG, "activity started action=${intent?.action ?: "none"} deep_link=${intent?.dataString?.let(SemaphoreHost::isDeepLink) == true}")
        SemaphoreHost.foregrounded(this)
        // Back from Android's "install unknown apps" page: carry on with the update that waited.
        runCatching { UpdateHost.get(this).onPermissionResult(this) }
        // Several distributors installed and none chosen: the OS picker (or the current default)
        // chooses one. One distributor is saved by PushRegistrar itself, and none means the socket.
        if (runCatching { UnifiedPush.getDistributors(this) }.getOrDefault(emptyList()).size > 1) {
            UnifiedPush.tryUseCurrentOrDefaultDistributor(this) { ok ->
                if (ok) PushController.refresh(this)
            }
        }
        // Visible: the one time a foreground service may be started. A cold start isn't signed in
        // yet here; Screens runs the push decision once the session is.
        PushController.refresh(this)
    }

    override fun onStop() {
        super.onStop()
        AppLog.d(TAG, "activity stopped action=${intent?.action ?: "none"} deep_link=${intent?.dataString?.let(SemaphoreHost::isDeepLink) == true}")
        // A rotation stops and starts the activity at once: not a trip to the background.
        SemaphoreHost.backgroundedNow(this, isChangingConfigurations)
    }

    override fun onDestroy() {
        super.onDestroy()
        AppLog.d(TAG, "activity destroyed action=${intent?.action ?: "none"} deep_link=${intent?.dataString?.let(SemaphoreHost::isDeepLink) == true}")
    }
}

/**
 * What the core's `Appearance::default()` is (semaphore-core's `model/account.rs`: dark, the
 * server's default accent purple, minimal, base `DEFAULT_BASE` #8e75ff, no match-system), which
 * `appearance()` returns while signed out. The first frames use it too, so a cold start does not
 * change theme when the core arrives.
 */
/** No Privacy gate (a session without one): pictures from other sites stay off. */
private val NO_REMOTE: kotlinx.coroutines.flow.StateFlow<Boolean> = kotlinx.coroutines.flow.MutableStateFlow(false)

/**
 * The loader the chat screens get ([LocalRemotePictures]): [pictures] only while [allowed] (the
 * Privacy setting) says so, else null, and null with no gate at all. Link cards, GIFs in messages and
 * the GIF picker's previews all draw through it, so nothing from another site is asked for while off.
 */
@Composable
internal fun gatedRemotePictures(pictures: RemotePictures?, allowed: kotlinx.coroutines.flow.StateFlow<Boolean>?): RemotePictures? {
    val on by remotePicturesSwitch(allowed).collectOnMain()
    return picturesWhen(pictures, on)
}

/** The Privacy switch [gatedRemotePictures] follows: off with no gate. */
internal fun remotePicturesSwitch(allowed: kotlinx.coroutines.flow.StateFlow<Boolean>?): kotlinx.coroutines.flow.StateFlow<Boolean> = allowed ?: NO_REMOTE

/** [pictures] while [allowed], else none. */
internal fun picturesWhen(pictures: RemotePictures?, allowed: Boolean): RemotePictures? = pictures.takeIf { allowed }
private val NO_PRIVACY: kotlinx.coroutines.flow.StateFlow<PrivacyModel> = kotlinx.coroutines.flow.MutableStateFlow(PrivacyModel())

internal val DEFAULT_APPEARANCE = Appearance(
    mode = uniffi.semaphore.ThemeMode.DARK,
    accent = uniffi.semaphore.AccentColor.PURPLE,
    intensity = uniffi.semaphore.ThemeIntensity.MINIMAL,
    base = uniffi.semaphore.Rgb(0x8Eu, 0x75u, 0xFFu),
    matchSystem = false,
    newDesign = false,
    baseColourSettings = true,
    loadRemoteContent = true,
    remoteContentSetting = true,
)

/** [text] to the clipboard; [copied] says so where Android doesn't (13 and later show their own). */
internal fun copyToClipboard(context: Context, label: String, text: String, copied: String, sensitive: Boolean = false) {
    val clipboard = context.getSystemService(ClipboardManager::class.java)
    val clip = ClipData.newPlainText(label, text)
    // A secret (a webhook's URL): Android 13+ hides it from the clipboard preview and keyboards' suggestions.
    if (sensitive && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
        clip.description.extras = android.os.PersistableBundle().apply { putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true) }
    }
    clipboard?.setPrimaryClip(clip)
    if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
        Toast.makeText(context, copied, Toast.LENGTH_SHORT).show()
    }
}

/** Opens a server page in the browser: setup, registration and password reset live there. */
private fun openWeb(context: Context, url: String) {
    try {
        context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    } catch (_: ActivityNotFoundException) {
        // No browser on the device: nothing to open it in.
    }
}

/**
 * A message's web link (checked already: `LinkOpener`), in a Custom Tab of the user's browser over
 * the app. A browser without them opens it as a plain `VIEW` does.
 */
private fun openInTab(context: Context, url: String) {
    try {
        val tab = androidx.browser.customtabs.CustomTabsIntent.Builder().setShowTitle(true).build()
        // From the activity the tab opens over the app, in its task; only another context needs a new one.
        if (context.findActivity() == null) tab.intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        tab.launchUrl(context, Uri.parse(url))
    } catch (_: ActivityNotFoundException) {
        // No browser on the device: nothing to open it in.
    }
}

/**
 * Sign in with browser's page in a Custom Tab, pinned to the browser that serves Custom Tabs (the
 * default one when it does), so the server's sign-in page and its `intent:` hand-back run in that
 * browser and not in whatever else claims the URL. With no Custom Tabs browser, a plain `VIEW`.
 * Whether it opened: any failure to start it (no browser at all, a refused start) is false.
 */
private fun openSignInTab(context: Context, url: String): Boolean = try {
    val tab = androidx.browser.customtabs.CustomTabsIntent.Builder().setShowTitle(true).build()
    androidx.browser.customtabs.CustomTabsClient.getPackageName(context, null)?.let(tab.intent::setPackage)
    if (context.findActivity() == null) tab.intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    tab.launchUrl(context, Uri.parse(url))
    true
} catch (_: Exception) {
    false
}

@Composable
private fun AppRoot() {
    val context = LocalContext.current
    var session by remember { mutableStateOf(SemaphoreHost.current()) }
    var startError by remember { mutableStateOf<String?>(null) }
    // A start that failed can be tried again; there is no navigator before the core, so "Use
    // another server" starts it again and then goes to Connect ([pickServer]).
    var startAttempt by remember { mutableStateOf(0) }
    var pickServer by remember { mutableStateOf(false) }
    // The start returns from a worker: carry on on the main thread (see UiDispatcher).
    LaunchedEffect(startAttempt) {
        if (session == null) {
            startError = null
            withContext(UiDispatcher) {
                runCatching { SemaphoreHost.get(context) }
                    .onSuccess { session = it }
                    .onFailure {
                        pickServer = false
                        startError = it.message ?: it.javaClass.name
                    }
            }
        }
    }
    val loaded = session
    if (loaded == null) {
        CoreTheme(DEFAULT_APPEARANCE) {
            KitRoot {
                StartScreen(
                    startError?.let { StartState.StartFailed(it) } ?: StartState.Starting,
                    onRetry = { startAttempt++ },
                    onOtherServer = {
                        pickServer = true
                        startAttempt++
                    },
                )
            }
        }
        return
    }
    val model = loaded.model
    // "Use another server" asked while the core was down: the picker, once it is up.
    LaunchedEffect(loaded) {
        if (pickServer) {
            pickServer = false
            model.useAnotherServer()
        }
    }
    val appearance by model.store.appearance.collectOnMain()
    CoreTheme(appearance) {
        // Avatars and community icons everywhere in the app, from the session's own loader.
        KitRoot {
            CompositionLocalProvider(LocalAvatarImages provides loaded.avatars) {
                Screens(model, LinkOpener(launch = { openInTab(context, it) }, inApp = model::openAppLink)) { openWeb(context, it) }
            }
        }
    }
}

@Composable
private fun Screens(model: AppModel, links: LinkOpener, openWeb: (String) -> Unit) {
    val stack by model.navigator.stack.collectOnMain()
    val voice = requireNotNull(model.voice) { "the app starts voice with the core" }
    val call by voice.call.collectOnMain()
    val ended by voice.ended.collectOnMain()
    val prejoin by voice.prejoin.collectOnMain()
    val joinError by voice.joinError.collectOnMain()
    val details by voice.details.collectOnMain()
    val downgraded by voice.micDowngraded.collectOnMain()
    val inboxCounts by model.store.inbox.counts.collectOnMain()
    val ring by model.ringing.collectOnMain()
    val callRoom by voice.room.collectOnMain()
    val answer by model.answerRequest.collectOnMain()
    val context = LocalContext.current
    val ui = rememberCoroutineScope()
    // The window a share goes fullscreen in (landscape, no bars, screen on): the activity's.
    val fullscreenWindow: FullscreenWindow = remember(context) {
        (context.findActivity() as? ComponentActivity)?.let(::ActivityFullscreenWindow) ?: NoFullscreenWindow
    }
    // The update check and install, process-wide: a rotation during a download keeps it.
    val updates = remember(context) { UpdateHost.get(context) }
    val updateState by updates.state.collectOnMain()
    val activity = context.findActivity()
    // At launch, then while the process is alive: the controller itself refuses more than one
    // check in six hours. A debug build opts in at build time (see UpdateController).
    LaunchedEffect(updates) {
        while (isActive) {
            updates.maybeCheck()
            delay(30 * 60 * 1000L)
        }
    }
    val updateRetry: () -> Unit = {
        val waiting = (updates.state.value as? UpdateState.Failed)?.update
        if (waiting != null) activity?.let { updates.beginInstall(it, waiting) } else updates.checkNow()
    }
    // Back with no overlay open goes one screen back; at the root, to the platform (the activity
    // finishes). Registered before the screens', so an open sheet takes the Back first.
    BackHandler(enabled = stack.size > 1) { model.back() }
    var notice by remember { mutableStateOf<String?>(null) }
    // Emitted from CoreStore's collector, a worker: collected on the main thread.
    LaunchedEffect(model) {
        withContext(UiDispatcher) {
            model.store.notices.collect { if (it is CoreNotice.CommunityRemoved) notice = it.message }
        }
    }
    // A Create or Join that failed after its sheet closed: said here, not on another form.
    LaunchedEffect(model) {
        withContext(UiDispatcher) { model.store.communityAdd.notices.collect { notice = it } }
    }
    // A link to a place this account can't see (#1177): said once, here.
    LaunchedEffect(model) {
        withContext(UiDispatcher) {
            model.linkNotice.collect { text ->
                if (text != null) {
                    notice = text
                    model.linkNoticeShown()
                }
            }
        }
    }
    SignedInNotifications(model)
    // The permission dialog. The join (or mic) it was asked for is kept in `voice`, which outlives
    // this activity: a rotation during the dialog still joins as the button said.
    val permissions = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) { granted ->
        // A request made only for Bluetooth leaves the microphone out of the result: read the
        // device rather than the map.
        val mic = context.voiceMicGranted() || granted[VOICE_RECORD_AUDIO] == true
        val rationale = context.findActivity()?.shouldShowRequestPermissionRationale(VOICE_RECORD_AUDIO) == true
        AppLog.d(TAG, "permission $VOICE_RECORD_AUDIO granted=$mic")
        if (Build.VERSION.SDK_INT >= 31) {
            val bluetooth = context.checkSelfPermission(VOICE_BLUETOOTH_CONNECT) == PackageManager.PERMISSION_GRANTED
            AppLog.d(TAG, "permission $VOICE_BLUETOOTH_CONNECT granted=$bluetooth")
        }
        VoicePermissionPrefs.update(context) { micDenialOnAnswer(it, mic, rationale) }
        voice.permissionResult(mic)
    }
    val askPermissions = {
        VoicePermissionPrefs.update(context) { micDenialOnRequest(it, context.voiceMicGranted()) }
        permissions.launch(voicePermissions(Build.VERSION.SDK_INT).toTypedArray())
    }
    // The mic or the camera is off for good: the way on is the app's page in Settings.
    var micSettingsOpen by rememberSaveable { mutableStateOf(false) }
    var cameraSettingsOpen by rememberSaveable { mutableStateOf(false) }
    // The camera is asked for when its button is pressed, not at the join: the mic's pattern.
    val cameraPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        val rationale = context.findActivity()?.shouldShowRequestPermissionRationale(VOICE_CAMERA) == true
        AppLog.d(TAG, "permission $VOICE_CAMERA granted=$granted")
        CameraPermissionPrefs.update(context) { cameraDenialOnAnswer(it, granted, rationale) }
        voice.cameraPermissionResult(granted)
    }
    val askCamera = {
        CameraPermissionPrefs.update(context) { cameraDenialOnRequest(it, context.cameraGranted()) }
        cameraPermission.launch(VOICE_CAMERA)
    }
    val onCamera: () -> Unit = {
        when (cameraButtonAction(call?.cameraOn == true, context.cameraPermissionState())) {
            CameraButtonAction.TurnOff, CameraButtonAction.TurnOn -> voice.toggleCamera()
            CameraButtonAction.Ask -> {
                voice.requestCamera()
                askCamera()
            }
            CameraButtonAction.OpenSettings -> cameraSettingsOpen = true
        }
    }
    // The screen share asks the system every time (Android 14 lets one consent start one share);
    // a yes leaves the consent for the engine and starts the share, a cancel changes nothing.
    val shareConsent = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val data = result.data
        if (result.resultCode == Activity.RESULT_OK && data != null) {
            ScreenConsent.offer(data)
            voice.startScreenShare()
        }
    }
    val onShare: () -> Unit = {
        if (call?.sharing == true) {
            voice.stopScreenShare()
        } else {
            context.getSystemService(MediaProjectionManager::class.java)?.let {
                try {
                    shareConsent.launch(it.createScreenCaptureIntent())
                } catch (missing: ActivityNotFoundException) {
                    notice = "This device can't share its screen."
                }
            }
        }
    }
    val onJoin: (Boolean) -> Unit = { muted ->
        if (voice.pressJoin(muted, context.voicePermissionState()) == VoiceJoinDecision.RequestPermissions) askPermissions()
    }
    // A DM's call (its header, a ring's Join, a notification's Answer): no sheet, the mic asked on the press.
    val joinDm: (String, String, Boolean, Boolean) -> Unit = { id, name, video, held ->
        if (voice.pressDmJoin(id, name, video, context.voicePermissionState(), held) == VoiceJoinDecision.RequestPermissions) {
            askPermissions()
        }
    }
    // A ring's Join is an answer, which goes through Telecom's controller when it holds the call;
    // the controller then asks for the join below (`answer`).
    val onDmCall: (String, String, Boolean) -> Unit = { id, name, video ->
        if (model.telecom != null && ring?.dmGroupId == id) model.answerRing(id, name, video) else joinDm(id, name, video, false)
    }
    LaunchedEffect(answer) {
        val request = answer ?: return@LaunchedEffect
        AppLog.i("SemaphoreRing", "answering")
        model.answerHandled()
        joinDm(request.dmGroupId, request.name, request.video, request.held)
    }
    // The mic button of a listen-only call asks for the microphone; otherwise it mutes.
    val onMute: () -> Unit = {
        when (micButtonAction(call?.micAllowed != false, context.voicePermissionState().permanentlyDenied)) {
            MicButtonAction.Mute -> voice.toggleMute()
            MicButtonAction.OpenSettings -> micSettingsOpen = true
            MicButtonAction.Ask -> {
                voice.requestMic()
                askPermissions()
            }
        }
    }
    var audioOpen by remember { mutableStateOf(false) }
    var callMenuOpen by remember { mutableStateOf(false) }
    var soundboardOpen by remember { mutableStateOf(false) }
    // The call ended while its options were open: the next call starts with them closed.
    LaunchedEffect(call == null) {
        if (call == null) {
            callMenuOpen = false
            soundboardOpen = false
        }
    }
    // The soundboard of a channel call's community (#1182): its button shows with the right to see it.
    val soundboardCommunity = (callRoom as? VoiceRoomRef)?.communityId
    val soundboard = soundboardCommunity?.let { remember(it) { model.store.callSoundboard(it) } }
    val soundboardState by (soundboard?.model ?: remember { MutableStateFlow(CallSoundboardState()) }).collectOnMain()
    val soundboardShown = soundboardOpen && call != null && soundboard != null && soundboardState.available
    LaunchedEffect(soundboard, soundboardShown) {
        if (soundboardShown) soundboard?.open() else soundboard?.close()
    }
    val onSoundboard: (() -> Unit)? = if (soundboard != null && soundboardState.available) {
        { soundboardOpen = true }
    } else {
        null
    }
    // The inbox's New message picker and a conversation's sheets: they belong to the screen they
    // opened on, so another one starts them closed.
    val sheetRoute = stack.last()
    var composing by rememberSaveable(sheetRoute) { mutableStateOf(false) }
    var dmSheet by rememberSaveable(sheetRoute) { mutableStateOf(DmSheet.None) }
    var membersOpen by rememberSaveable(sheetRoute) { mutableStateOf(false) }
    var channelMenuFor by rememberSaveable(sheetRoute) { mutableStateOf<String?>(null) }
    var pinsFor by rememberSaveable(sheetRoute) { mutableStateOf<String?>(null) }
    // A person's profile (their user id), over the screen or over the members or details sheet it
    // was opened from, which shows again when it closes.
    var profileUser by rememberSaveable(sheetRoute) { mutableStateOf<String?>(null) }
    // Friends' Add friend search, over the Friends screen.
    var addingFriend by rememberSaveable(sheetRoute) { mutableStateOf(false) }
    val openProfile: (String) -> Unit = { profileUser = it }
    // Someone's options in a call (a tap of their tile, or a long press of any of theirs).
    val participantActions =
        ParticipantActions(
            open = voice::openParticipant,
            close = voice::closeParticipant,
            setVolume = voice::setVolume,
            saveVolume = voice::saveVolume,
            setStreamVolume = voice::setStreamVolume,
            saveStreamVolume = voice::saveStreamVolume,
            setMutedForMe = voice::setMutedForMe,
            viewProfile = { id ->
                voice.closeParticipant()
                profileUser = id
            },
            serverMute = voice::serverMute,
            askRemove = voice::askRemove,
            cancelRemove = voice::cancelRemove,
            confirmRemove = voice::confirmRemove,
            watch = voice::setWatching,
        )

    Box {
        val route = stack.last()
        when (route) {
            Route.Start -> {
                val start by model.start.collectOnMain()
                StartScreen(start, onRetry = model::retryRestore, onOtherServer = model::useAnotherServer)
            }
            Route.Connect -> {
                val state by model.connect.collectOnMain()
                ConnectScreen(
                    state,
                    onSchemeChange = model::onSchemeChange,
                    onUrlChange = model::onUrlChange,
                    onConnect = model::connect,
                    onContinue = model::continueInsecure,
                    onOpenWeb = openWeb,
                )
            }
            Route.SignIn -> {
                val state by model.signIn.collectOnMain()
                val browser by model.auth.browser.collectOnMain()
                state?.let {
                    SignInScreen(
                        it,
                        onUsernameChange = model::onUsernameChange,
                        onPasswordChange = model::onPasswordChange,
                        onSignIn = model::signIn,
                        onChangeServer = model::changeServer,
                        onForgot = model::openForgot,
                        onRegister = model::openRegister,
                        browser = browser,
                        onBrowser = {
                            model.auth.startBrowserSignIn { page ->
                                // Core answers on a worker: the tab starts on the main thread, from
                                // the activity showing now. The page carries the attempt's state:
                                // opened, never logged.
                                ui.launch(UiDispatcher) {
                                    val opener = SemaphoreHost.browserOpenerForTest
                                    val opened = if (opener != null) {
                                        opener(page)
                                        true
                                    } else {
                                        openSignInTab(context.findActivity() ?: context, page)
                                    }
                                    if (!opened) model.auth.browserTabFailed()
                                }
                            }
                        },
                        onCancelBrowser = model.auth::cancelBrowserSignIn,
                    )
                }
            }
            Route.Register -> {
                val state by model.auth.register.collectOnMain()
                state?.let {
                    RegisterScreen(
                        it,
                        onUsernameChange = model.auth::onUsernameChange,
                        onEmailChange = model.auth::onEmailChange,
                        onPasswordChange = model.auth::onRegisterPasswordChange,
                        onInviteCodeChange = model.auth::onInviteCodeChange,
                        onSubmit = model.auth::submitRegister,
                        onBack = model::backToSignIn,
                    )
                }
            }
            Route.ForgotPassword -> {
                val state by model.auth.forgot.collectOnMain()
                state?.let {
                    ForgotPasswordScreen(
                        it,
                        onEmailChange = model.auth::onForgotEmailChange,
                        onSend = model.auth::sendReset,
                        onHaveLink = model.auth::haveLink,
                        onResetLinkChange = model.auth::onResetLinkChange,
                        onOpenLink = model.auth::openResetLink,
                        onBack = model::backToSignIn,
                    )
                }
            }
            Route.ResetPassword -> {
                val state by model.auth.reset.collectOnMain()
                state?.let {
                    ResetPasswordScreen(
                        it,
                        onPasswordChange = model.auth::onResetPasswordChange,
                        onConfirmChange = model.auth::onResetConfirmChange,
                        onSubmit = model.auth::submitReset,
                        onRequestNew = model.auth::requestNewLink,
                        onSignIn = model::backToSignIn,
                    )
                }
            }
            is Route.Community -> {
                val communities by model.store.communities.collectOnMain()
                val canCreateCommunity by model.store.communityAdd.canCreate.collectOnMain()
                val allOpen by model.allOpen.collectOnMain()
                val query by model.sheetQuery.collectOnMain()
                val community = route.id?.let { id -> (communities as? Load.Ready)?.value?.firstOrNull { it.id == id } }
                val home = community?.let {
                    val channels by remember(it.id) { model.store.watch(it.id) }.collectOnMain()
                    val members by remember(it.id) { model.store.watchMembers(it.id) }.collectOnMain()
                    CommunityHomeModel(it, channels, onlineCount(members))
                }
                val leave by model.communityLeave.collectOnMain()
                // Only this community's question: another's never shows here.
                val leavePhase = leave?.takeIf { it.communityId == route.id }?.phase ?: LeavePhase.Idle
                val leaveActions = remember(model, route.id) {
                    route.id?.let { id ->
                        CommunityLeaveActions(
                            onAsk = { model.askLeaveCommunity(id) },
                            onConfirm = { model.confirmLeaveCommunity(id) },
                            onCancel = model::cancelLeaveCommunity,
                        )
                    }
                }
                // Read when the question opens: a call there is ended by leaving.
                val inCall = route.id?.let { id -> remember(id, leavePhase.open) { model.inCallIn(id) } } ?: false
                // The menu's Invite people and Community settings, by the user's rights here.
                // Keyed on the route, not on the community's row: the row is missing while the
                // list isn't Ready, and that must not drop an open Invite people with it.
                val admin = route.id?.let { rememberCommunityAdmin(model, it) }
                val adminState = admin?.let { store -> store.model.collectOnMain().value }
                // Create channel (the "+" on "Channels" and the menu's row), from its own store:
                // made only for someone with CREATE_CHANNEL here (the admin store's rights), so an
                // ordinary member's home reads no channel settings on every burst.
                val canCreateChannel = adminState?.rights?.createChannel == true
                val channelAdmin = route.id?.takeIf { canCreateChannel }?.let { rememberCommunityChannels(model, it) }
                val menuActions = remember(admin, channelAdmin, home?.community?.name) {
                    CommunityMenuActions(
                        onInvite = admin?.let { store -> { store.openSheet(home?.community?.name.orEmpty()) } },
                        onSettings = admin?.let { store -> { model.navigator.openCommunitySettings(store.communityId) } },
                        onCreateChannel = channelAdmin?.let { store -> { store.openCreate(CreateOrigin.Home) } },
                    )
                }
                LoungeScreen(
                    communities = communities,
                    home = home,
                    allOpen = allOpen,
                    sheetQuery = query,
                    onSheetQuery = model::onSheetQuery,
                    onOpenCommunity = model::openCommunity,
                    onOpenAll = model::openAll,
                    onCloseAll = model::closeAll,
                    onOpenChannel = model::openChannel,
                    onRetry = model.store::retry,
                    onJoinVoice = { communityId, channelId ->
                        model.openVoicePrejoin(communityId, channelId, micDenied = context.voicePermissionState().micDenied)
                    },
                    inboxCount = inboxCounts.total,
                    onOpenInbox = model::openInbox,
                    onOpenSettings = model::openSettings,
                    onSignOut = model.signOut::ask,
                    onOpenMembers = { membersOpen = true },
                    onAddCommunity = model::addCommunity,
                    canCreateCommunity = canCreateCommunity,
                    onChannelOptions = { channelMenuFor = it },
                    leave = CommunityLeaveModel(leavePhase, inCall),
                    leaveActions = leaveActions,
                    menu = CommunityMenuModel.of(adminState?.rights),
                    menuActions = menuActions,
                )
                if (admin != null) InviteSheetHost(admin, home?.community?.name.orEmpty())
                if (channelAdmin != null) CreateChannelSheetHost(model, channelAdmin)
            }
            Route.Inbox -> {
                val communities by model.store.communities.collectOnMain()
                val allOpen by model.allOpen.collectOnMain()
                val query by model.sheetQuery.collectOnMain()
                val inbox by model.store.inbox.state.collectOnMain()
                // Shown after a cold start too (a tapped DM notification): its lists load from here.
                LaunchedEffect(Unit) { model.store.watchInbox() }
                // The Friends entry's line and badge (#1174): read from here on.
                LaunchedEffect(Unit) { model.store.watchFriends() }
                val friends by model.store.friends.model.collectOnMain()
                val format = rememberChatFormat(context)
                val actions = remember(model) {
                    InboxActions(
                        onTab = model::setInboxTab,
                        onOpenDm = model::openDm,
                        onOpenMention = model::openMention,
                        onMarkAllRead = model.store.inbox::markAllRead,
                        onRetry = model.store::retry,
                        onNewMessage = { composing = true },
                        onOpenFriends = model::openFriends,
                        onLoadMore = model.store.inbox::loadMore,
                        onMentionOptions = model.store.inbox::openOptions,
                        onCloseOptions = model.store.inbox::closeOptions,
                        onMarkRead = model.store.inbox::markRead,
                        onDismiss = model.store.inbox::dismiss,
                    )
                }
                InboxScreen(
                    communities = communities,
                    inbox = inbox,
                    format = format,
                    actions = actions,
                    allOpen = allOpen,
                    sheetQuery = query,
                    onSheetQuery = model::onSheetQuery,
                    onOpenCommunity = model::openCommunity,
                    onOpenAll = model::openAll,
                    onCloseAll = model::closeAll,
                    onOpenSettings = model::openSettings,
                    onSignOut = model.signOut::ask,
                    onAddCommunity = model::addCommunity,
                    friends = (friends.data as? Load.Ready)?.value?.summary ?: FriendsSummary(),
                )
            }
            Route.Friends -> FriendsHost(model, onAddFriend = { addingFriend = true }, onOpenProfile = openProfile)
            is Route.Settings -> SettingsHost(model, route, updates, openWeb)
            is Route.CommunitySettings -> CommunitySettingsHost(model, route)
            is Route.InstanceAdmin -> InstanceAdminHost(model, route, openWeb)
            is Route.ChannelSettings -> ChannelSettingsHost(model, route)
            is Route.MentionGroupSettings -> MentionGroupSettingsHost(model, route)
            is Route.RoleSettings -> RoleSettingsHost(model, route)
            is Route.RoleMembers -> RoleMembersHost(model, route)
            is Route.MemberRoles -> MemberRolesHost(model, route)
            Route.PushSetup -> PushSetupHost(model)
            Route.PushTroubleshoot -> PushTroubleshootHost(model)
            Route.Licences -> LicencesHost(model)
            is Route.Dm -> {
                LaunchedEffect(Unit) { model.store.watchInbox() }
                val dms by model.store.inbox.dms.collectOnMain()
                val row = dms[route.id]
                val here = callRoom == DmCallRef(route.id)
                val ringHere = ring?.takeIf { it.dmGroupId == route.id }
                val callModel = DmCallModel(
                    mode = dmCallMode(
                        inHere = here && call != null,
                        joiningHere = here && (call == null || call?.status == app.semaphorechat.android.screens.CallStatus.Connecting),
                        ringingHere = ringHere != null,
                    ),
                    caller = ringHere?.callerName,
                    isGroup = ringHere?.isGroup ?: row?.isGroup ?: false,
                    elsewhere = call?.roomName?.takeIf { !here },
                )
                val name = row?.let { dmItem(it, null).name }.orEmpty()
                val header = row?.let { ChatHeaderModel(name, dm = dmHeader(it), call = callModel) }
                    ?: ChatHeaderModel("", dm = DmHeaderModel(isGroup = false, people = emptyList()), call = callModel)
                val callActions = DmCallActions(
                    onCall = { video -> onDmCall(route.id, name.ifBlank { ringHere?.name.orEmpty() }, video) },
                    onOpenCall = model::openCurrentCall,
                    onDecline = model::declineRing,
                )
                // Keyed: a notification for another conversation replaces this one at this call site.
                key(route.id) {
                    ConversationChat(
                        model,
                        links,
                        remember(route.id) { model.dmChat(route.id) },
                        remember(route.id) { model.dmComposer(route.id) },
                        header,
                        onOpenDetails = { dmSheet = DmSheet.Details },
                        onOpenProfile = openProfile,
                        call = callActions,
                        onOpenThread = { message -> message.id?.let { model.openThreadInDm(route.id, it) } },
                        linkOf = { message -> message.id?.let { model.messageLink(Conversation.DirectMessage(route.id), null, it) } },
                    )
                }
            }
            is Route.Search -> SearchHost(model, route, rememberChatFormat(context))
            is Route.DmCall -> call?.takeIf { callRoom == DmCallRef(route.dmGroupId) }?.let { current ->
                VoiceCallScreen(
                    current,
                    onMute = onMute,
                    onDeafen = voice::toggleDeafen,
                    onCamera = onCamera,
                    onOutput = { audioOpen = true },
                    onLeave = voice::leave,
                    onVideoTiles = voice::setVideoDemands,
                    onShare = onShare,
                    participants = participantActions,
                    onMore = { callMenuOpen = true },
                    onPushToTalk = voice::setPushToTalkHeld,
                    onFlipCamera = voice::switchCamera,
                    fullscreenWindow = fullscreenWindow,
                )
            }
            is Route.Channel -> {
                val communities by model.store.communities.collectOnMain()
                val channels by remember(route.communityId) { model.store.watch(route.communityId) }.collectOnMain()
                val channel = (channels as? Load.Ready)?.value?.text?.firstOrNull { it.id == route.channelId }
                val communityName = (communities as? Load.Ready)?.value
                    ?.firstOrNull { it.id == route.communityId }?.name.orEmpty()
                // Keyed: another channel at this call site (a #mention, then Back) is a new chat, with
                // its own remembered state and effects.
                key(route.channelId) {
                    ConversationChat(
                        model,
                        links,
                        remember(route.channelId) { model.chat(route.channelId, route.communityId) },
                        remember(route.communityId, route.channelId) { model.composer(route.communityId, route.channelId) },
                        ChatHeaderModel(channel?.name.orEmpty(), channel?.icon ?: app.semaphorechat.android.screens.ChannelIcon.Hash, communityName, members = true, menu = true),
                        onOpenMembers = { membersOpen = true },
                        onOpenChannelMenu = { channelMenuFor = route.channelId },
                        onOpenProfile = openProfile,
                        onOpenThread = { message -> message.id?.let { model.openThread(route.communityId, route.channelId, it) } },
                        linkOf = { message ->
                            message.id?.let { model.messageLink(Conversation.Channel(route.channelId), route.communityId, it) }
                        },
                    )
                }
            }
            is Route.Thread -> {
                val communityId = route.communityId
                val channelId = route.channelId
                val dmId = route.dmId
                val channelName = if (communityId != null && channelId != null) {
                    val channels by remember(communityId) { model.store.watch(communityId) }.collectOnMain()
                    (channels as? Load.Ready)?.value?.text?.firstOrNull { it.id == channelId }?.name.orEmpty()
                } else {
                    ""
                }
                // Back returns to what the thread is in: its channel, or its conversation.
                val backLabel = when {
                    dmId != null -> ThreadText.BACK_TO_CONVERSATION
                    channelName.isNotBlank() -> ThreadText.backTo(channelName)
                    else -> ThreadText.BACK
                }
                val contextChat = when {
                    dmId != null -> remember(dmId) { model.dmChat(dmId) }
                    communityId != null && channelId != null -> remember(communityId, channelId) { model.chat(channelId, communityId) }
                    else -> null
                }
                val contextState = chatStateOrEmpty(contextChat)
                val parent = contextState.messages.firstOrNull { it.id == route.parentMessageId }
                key(route.parentMessageId) {
                    ConversationChat(
                        model,
                        links,
                        remember(route.parentMessageId, communityId, channelId) { model.threadChat(route.parentMessageId, communityId, channelId) },
                        remember(route.parentMessageId, communityId, channelId) { model.threadComposer(route.parentMessageId, communityId, channelId) },
                        ChatHeaderModel(channelName),
                        thread = ThreadScreenConfig(parent, channelName, backLabel),
                        onOpenProfile = openProfile,
                        // A thread's messages link to the thread, at its first message: the web's
                        // own form (`highlight=P&thread=P`), so the link works there too.
                        // None when the route doesn't say what the thread is in (a thread-kind
                        // notification's tap): no link can be built, so the row is hidden.
                        linkOf = when {
                            dmId != null -> Conversation.DirectMessage(dmId)
                            channelId != null && communityId != null -> Conversation.Channel(channelId)
                            else -> null
                        }?.let { inside ->
                            { message: ChatMessage ->
                                message.id?.let { model.messageLink(inside, communityId, route.parentMessageId, route.parentMessageId) }
                            }
                        },
                    )
                }
            }
            is Route.Voice -> call?.let { current ->
                VoiceCallScreen(
                    current,
                    onMute = onMute,
                    onDeafen = voice::toggleDeafen,
                    onCamera = onCamera,
                    onOutput = { audioOpen = true },
                    onLeave = voice::leave,
                    onVideoTiles = voice::setVideoDemands,
                    onShare = onShare,
                    participants = participantActions,
                    onMore = { callMenuOpen = true },
                    onSoundboard = onSoundboard,
                    onPushToTalk = voice::setPushToTalkHeld,
                    onFlipCamera = voice::switchCamera,
                    fullscreenWindow = fullscreenWindow,
                )
            }
        }
        Column(
            modifier = Modifier.fillMaxWidth().safeDrawingPadding().padding(Tokens.Space.Md).align(Alignment.TopCenter),
            verticalArrangement = Arrangement.spacedBy(Tokens.Space.Sm),
        ) {
            val current = call
            if (callBarVisible(route, current) && current != null) {
                CallBar(
                    roomName = current.roomName,
                    status = callStatusLine(current.status, current.reconnectAttempt),
                    muted = micOff(current),
                    deafened = current.deafened,
                    onMute = onMute,
                    onDeafen = voice::toggleDeafen,
                    onLeave = voice::leave,
                    busy = current.status.busy(),
                    onOpen = model::openCurrentCall,
                    quality = current.selfQuality(),
                    onPushToTalk = if (current.pushToTalk) voice::setPushToTalkHeld else null,
                    pushToTalkHeld = current.pushToTalkHeld,
                    pushToTalkEnabled = pushToTalkButtonEnabled(current),
                    micAllowed = current.micAllowed,
                    serverMuted = current.serverMuted,
                    cameraOn = current.cameraOn,
                    onFlipCamera = voice::switchCamera,
                )
            }
            // A newer release from the signed feed: a non-blocking row, on every screen but the
            // Updates section that has the same controls.
            if (!(route is Route.Settings && route.section == SettingsSection.Updates)) {
                UpdateBanner(
                    state = updateState,
                    onInstall = { update -> activity?.let { updates.beginInstall(it, update) } },
                    onOpenSettings = { activity?.let(updates::requestInstallPermission) },
                    onRetry = updateRetry,
                )
            }
            // A DM call ringing while the app is open: on every screen but its DM (whose header
            // prompt has it) and a call screen.
            ring?.let { ringing ->
                if (incomingBannerVisible(route, ringing.dmGroupId)) {
                    IncomingCallBanner(
                        name = ringing.name,
                        isGroup = ringing.isGroup,
                        onJoin = { onDmCall(ringing.dmGroupId, ringing.name, false) },
                        onDecline = model::declineRing,
                        elsewhere = current?.roomName?.takeIf { callRoom != DmCallRef(ringing.dmGroupId) },
                        picture = ringing.picture,
                    )
                }
            }
            // The mic foreground type was refused after the service started: the call listens.
            if (current != null && downgraded) {
                Alert(AlertSeverity.Warning, "The microphone isn't available, so you're listening only.")
            }
            if (route !is Route.Voice && route !is Route.DmCall) {
                ended?.let { CallEndedNotice(it.model, onRetry = voice::retry, onDismiss = voice::dismissEnded) }
            }
            notice?.let { Alert(AlertSeverity.Warning, it, onClose = { notice = null }) }
            // A join without the pre-join sheet (a DM call, a ring's Answer) fails here; one from the
            // sheet shows in the sheet.
            if (prejoin == null) {
                joinError?.let {
                    JoinFailureAlert(it, onRetry = voice::retryJoin, onDetails = voice::openDetails, onDismiss = voice::dismissJoinError)
                }
            }
        }
    }

    // The overlays, after the content so they draw above it: the outputs of the call on screen,
    // then the pre-join sheet.
    if (audioOpen && call != null) {
        val outputs = rememberCallOutputs(call, voice.outputChanges) {
            CallOutputs(voice.audioOutputs(), voice.selectedOutputId())
        }
        AudioOutputSheet(
            open = true,
            options = outputs.options,
            selectedId = outputs.selectedId,
            onSelect = voice::selectOutput,
            onClose = { audioOpen = false },
        )
    }
    Sheet(open = prejoin != null, onClose = voice::dismissPrejoin, title = prejoin?.roomName.orEmpty()) {
        joinError?.let {
            JoinFailureAlert(it, onRetry = voice::retryJoin, onDetails = voice::openDetails, onDismiss = voice::dismissJoinError)
        }
        prejoin?.let { PrejoinContent(it, onJoin = onJoin, onOpenSettings = { openAppSettings(context) }) }
    }
    CallSoundboardSheet(
        open = soundboardShown,
        model = soundboardState.sheet,
        onPlay = { soundboard?.play(it) },
        onStop = { soundboard?.stop() },
        onRetry = model.store::retry,
        onClose = { soundboardOpen = false },
    )
    CallMenuSheet(
        open = callMenuOpen && call != null,
        onCallDetails = {
            callMenuOpen = false
            voice.openDetails()
        },
        onClose = { callMenuOpen = false },
    )
    // After the pre-join sheet: a failed join's Details opens it over that sheet.
    CallDetailsSheet(
        open = details != null,
        model = details,
        onCopy = {
            ui.launch {
                val report = voice.detailsReport()
                if (report.isNotEmpty()) copyToClipboard(context, "call report", report, CallDetailsText.COPIED)
            }
        },
        onClose = voice::closeDetails,
    )
    MicSettingsSheet(
        open = micSettingsOpen,
        onOpenSettings = {
            micSettingsOpen = false
            openAppSettings(context)
        },
        onClose = { micSettingsOpen = false },
    )
    CameraSettingsSheet(
        open = cameraSettingsOpen,
        onOpenSettings = {
            cameraSettingsOpen = false
            openAppSettings(context)
        },
        onClose = { cameraSettingsOpen = false },
    )
    // After the sheets above and the screens: over everything the conversation or the inbox draws.
    NewMessageHost(model, open = composing && sheetRoute == Route.Inbox, onClose = { composing = false })
    val profileShown = profileUser
    if (sheetRoute is Route.Dm && profileShown == null) {
        DmSheetsHost(model, sheetRoute.id, dmSheet, onSheet = { dmSheet = it }, onOpenPerson = openProfile)
    }
    // A community's members, over its home or one of its channels.
    val membersCommunity = when (sheetRoute) {
        is Route.Community -> sheetRoute.id
        is Route.Channel -> sheetRoute.communityId
        else -> null
    }
    // A channel's sheet, over its community's home (a long press) or the channel (its header).
    val menuChannel = channelMenuFor
    if (menuChannel != null && membersCommunity != null) {
        ChannelMenuHost(
            model,
            membersCommunity,
            menuChannel,
            onOpenPins = {
                channelMenuFor = null
                pinsFor = menuChannel
            },
            onOpenSearch = {
                channelMenuFor = null
                model.openSearch(communityId = membersCommunity, channelId = menuChannel)
            },
        ) { channelMenuFor = null }
    }
    // A channel's pinned messages, over the channel (or its community's home, from a row's long press).
    val pinsChannel = pinsFor
    if (pinsChannel != null && membersCommunity != null && profileShown == null) {
        PinsHost(model, membersCommunity, pinsChannel, rememberChatFormat(context)) { pinsFor = null }
    }
    // A member's long-press actions (#1190) stand in for the members sheet, which shows again after.
    val memberMenu by model.store.moderation.menu.collectOnMain()
    val menuOver = memberMenu?.key?.communityId?.takeIf { membersOpen && it == membersCommunity && profileShown == null }
    // The members sheet closed (or another screen's started closed): its member's sheet goes too.
    LaunchedEffect(membersOpen) { if (!membersOpen) model.store.moderation.closeMenu() }
    if (membersOpen && membersCommunity != null && profileShown == null && menuOver == null) {
        val membersChannel = (sheetRoute as? Route.Channel)?.channelId
        // A host of its own for each channel: a collected flow shows its last value for a frame after
        // a change, which would be another channel's people.
        key(membersCommunity, membersChannel) {
            MembersSheetHost(model, membersCommunity, channelId = membersChannel, onOpen = openProfile) { membersOpen = false }
        }
    }
    if (menuOver != null) MemberActionsHost(model, menuOver, rememberChatFormat(context), onProfile = openProfile)
    if (profileShown != null) {
        val profileCommunity = membersCommunity ?: (sheetRoute as? Route.Thread)?.communityId
        val profileDm = (sheetRoute as? Route.Dm)?.id ?: (sheetRoute as? Route.Thread)?.dmId
        val dms by model.store.inbox.dms.collectOnMain()
        // A 1:1's presence is the other person's: only theirs, never a group's.
        val theirDm = profileDm?.let { dms[it] }?.takeIf { row -> !row.isGroup && row.members.any { it.id == profileShown } }
        val dmOnline = theirDm?.online
        ProfileSheetHost(
            model,
            profileShown,
            communityId = profileCommunity,
            dmOnline = dmOnline,
            format = rememberChatFormat(context),
            dmIdle = theirDm?.idle == true,
            onClose = { profileUser = null },
            // In the 1:1 itself (not a thread of it), Message has nowhere to go but back to it.
            inTheirDm = theirDm != null && sheetRoute is Route.Dm,
        )
    }
    // Kick, timeout and ban, over the profile or the long-press sheet that asked. A member
    // kicked or banned has no profile here any more: it closes.
    ModerationDialogHost(model)
    LaunchedEffect(model, sheetRoute) {
        model.store.moderation.removed.collect { key -> if (profileUser == key.userId) profileUser = null }
    }
    if (addingFriend && sheetRoute == Route.Friends && profileShown == null) {
        AddFriendHost(model) { addingFriend = false }
    }
    // Remove friend and Block ask first, from a profile.
    FriendConfirmHost(model)
    // "Add a community", from the dock's "+", the sheet's foot, the empty state or an invite link.
    CommunityAddHost(model.store.communityAdd)
    // Another app's share waiting for its conversation (#1178), over whatever is shown.
    val shares = remember(context) { ShareStore.get(context) }
    val shareCore = remember { SemaphoreHost.current()?.host?.core() }
    ShareHost(model, shares, stack.last()) { shareCore?.let(::uploadLimitNow) }
    // The Sign out confirm, over the "All communities" sheet or the settings list it was asked from.
    SignOutHost(model)
}

@Composable
private fun CommunityAddHost(store: CommunityAddStore) {
    val state by store.state.collectOnMain()
    val actions = remember(store) {
        CommunityAddActions(
            onClose = store::close,
            onBack = store::back,
            onChooseCreate = store::chooseCreate,
            onChooseJoin = store::chooseJoin,
            onName = store::onName,
            onDescription = store::onDescription,
            onCreate = store::create,
            onInvite = store::onInvite,
            onContinue = store::submitInvite,
            onRetry = store::retry,
            onJoin = store::join,
            onOpenCommunity = store::openCommunity,
        )
    }
    CommunityAddSheet(state, actions)
}

/** `RECORD_AUDIO` is granted (the microphone can be used now). */
private fun Context.voiceMicGranted(): Boolean =
    checkSelfPermission(VOICE_RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

/** `CAMERA` is granted (the camera can be published now). */
internal fun Context.cameraGranted(): Boolean =
    checkSelfPermission(VOICE_CAMERA) == PackageManager.PERMISSION_GRANTED

/** What the device says about the camera now (see [CameraPermissionState]). */
internal fun Context.cameraPermissionState(): CameraPermissionState {
    val granted = cameraGranted()
    val denial = if (granted) {
        CameraPermissionPrefs.update(this) { cameraDenialOnAnswer(it, true, false) }
    } else {
        CameraPermissionPrefs.load(this)
    }
    return CameraPermissionState(granted, !granted && denial.permanent)
}

/** What the device says about the voice permissions now (see [VoicePermissionState]). */
private fun Context.voicePermissionState(): VoicePermissionState {
    val mic = voiceMicGranted()
    val bluetooth = Build.VERSION.SDK_INT < 31 || checkSelfPermission(VOICE_BLUETOOTH_CONNECT) == PackageManager.PERMISSION_GRANTED
    // Granted clears what was remembered about refusals.
    val denial = if (mic) VoicePermissionPrefs.update(this) { micDenialOnAnswer(it, true, false) } else VoicePermissionPrefs.load(this)
    return VoicePermissionState(mic, bluetooth, !mic && denial.permanent)
}

internal tailrec fun Context.findActivity(): android.app.Activity? = when (this) {
    is android.app.Activity -> this
    is android.content.ContextWrapper -> baseContext.findActivity()
    else -> null
}

/** The app's page in Settings, where the microphone can be allowed once the system stops asking. */
internal fun openAppSettings(context: Context) {
    try {
        context.startActivity(
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null))
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
        )
    } catch (_: ActivityNotFoundException) {
        // No Settings app: nothing to open.
    }
}

/** [MicDenial] in prefs (see its transitions in VoiceStore.kt). */
private object VoicePermissionPrefs {
    private const val FILE = "voice_permissions"
    private const val ASKED = "mic_asked"
    private const val PERMANENT = "permanently_denied"

    fun load(context: Context): MicDenial {
        val prefs = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)
        return MicDenial(prefs.getBoolean(ASKED, false), prefs.getBoolean(PERMANENT, false))
    }

    fun update(context: Context, change: (MicDenial) -> MicDenial): MicDenial {
        val next = change(load(context))
        context.getSharedPreferences(FILE, Context.MODE_PRIVATE).edit()
            .putBoolean(ASKED, next.asked).putBoolean(PERMANENT, next.permanent).apply()
        return next
    }
}

/** [CameraDenial] in prefs, kept apart from the microphone's. */
internal object CameraPermissionPrefs {
    private const val FILE = "camera_permissions"
    private const val ASKED = "camera_asked"
    private const val PERMANENT = "permanently_denied"

    fun load(context: Context): CameraDenial {
        val prefs = context.getSharedPreferences(FILE, Context.MODE_PRIVATE)
        return CameraDenial(prefs.getBoolean(ASKED, false), prefs.getBoolean(PERMANENT, false))
    }

    fun update(context: Context, change: (CameraDenial) -> CameraDenial): CameraDenial {
        val next = change(load(context))
        context.getSharedPreferences(FILE, Context.MODE_PRIVATE).edit()
            .putBoolean(ASKED, next.asked).putBoolean(PERMANENT, next.permanent).apply()
        return next
    }
}

/**
 * Once a session is signed in: asks for `POST_NOTIFICATIONS` the first time (API 33+), and starts
 * [ConnectionService] while the activity is visible and notifications are allowed.
 */
@Composable
private fun SignedInNotifications(model: AppModel) {
    val context = LocalContext.current
    val session by model.store.session.collectOnMain()
    val signedIn = session is SessionState.SignedIn
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    val refresh = {
        if (lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) PushController.refresh(context)
    }
    val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        AppLog.d(TAG, "permission ${NotificationPermission.PERMISSION} granted=$granted")
        if (granted) refresh()
    }
    LaunchedEffect(signedIn) {
        if (!signedIn) return@LaunchedEffect
        val asked = NotificationPermission.of(context).maybeAsk { ask.launch(NotificationPermission.PERMISSION) }
        if (!asked) refresh()
    }
}

/** A text channel's chat, over its [ConversationStore], opened when the screen shows. */
/** The phone's 12/24-hour setting and zone, read when the screen shows. */
@Composable
internal fun rememberChatFormat(context: Context): ChatFormat = remember(context) {
    ChatFormat(ZoneId.systemDefault(), android.text.format.DateFormat.is24HourFormat(context)) { System.currentTimeMillis() }
}

/** What a DM's call controls do, from its conversation's header and prompt. */
private class DmCallActions(val onCall: (Boolean) -> Unit, val onOpenCall: () -> Unit, val onDecline: () -> Unit)

/** The in-app ring's banner shows over every screen but its own DM's (which has the prompt) and a call's. */
fun incomingBannerVisible(route: Route, dmGroupId: String): Boolean =
    route != Route.Dm(dmGroupId) && route !is Route.DmCall && route !is Route.Voice

/** A thread's screen: the channel's (or conversation's) parent row, and where Back goes. */
private class ThreadScreenConfig(val parent: ChatMessage?, val channelName: String, val backLabel: String)

/** The state of [chat], or an empty one while there is none (a thread whose context has none). */
@Composable
private fun chatStateOrEmpty(chat: ConversationStore?): ChatModel {
    val empty = remember { MutableStateFlow(ChatModel()) }
    val state by (chat?.state ?: empty).collectOnMain()
    return state
}

/**
 * A conversation's chat (a channel's or a DM's), or a thread's, over its [ConversationStore]: its
 * list, composer, pickers and lifecycle. A [thread] draws [ThreadScreen] in place of [ChatScreen].
 */
@Composable
private fun ConversationChat(
    model: AppModel,
    links: LinkOpener,
    chat: ConversationStore,
    composer: ComposerStore,
    header: ChatHeaderModel,
    onOpenDetails: () -> Unit = {},
    onOpenMembers: () -> Unit = {},
    onOpenChannelMenu: () -> Unit = {},
    onOpenProfile: (String) -> Unit = {},
    call: DmCallActions? = null,
    onOpenThread: ((ChatMessage) -> Unit)? = null,
    thread: ThreadScreenConfig? = null,
    /** A message's web link for "Copy message link" (#1177): null for a message with none. */
    linkOf: ((ChatMessage) -> String?)? = null,
) {
    val context = LocalContext.current
    val composerState by composer.state.collectOnMain()
    val session = remember { checkNotNull(SemaphoreHost.current()) }
    val scope = rememberCoroutineScope()
    // The system's pickers: no storage permission, a content URI per file, read only when sent.
    val picked: (List<Uri>) -> Unit = { uris ->
        if (uris.isNotEmpty()) {
            scope.launch(UiDispatcher) {
                // The limit current at this pick, not when the screen opened: a cold start from a
                // notification opens the conversation before the server probe answers, so a cap
                // remembered then would be the 10 MB fallback. One read feeds the picker's cap and
                // the composer's check (the read is itself capped for this phone's heap).
                val serverLimit = uploadLimitNow(session.host.core())
                val readLimit = minOf(serverLimit, ANDROID_MAX_ATTACHMENT_BYTES)
                // A pick that can't even be read (the provider refuses the query, the grant was
                // revoked) is named in the tray instead of vanishing from the send.
                val (files, unreadable) = withContext(Dispatchers.IO) {
                    val readable = mutableListOf<PickedFile>()
                    val refused = mutableListOf<String>()
                    uris.forEach { uri ->
                        try {
                            readable += pickedFile(context.contentResolver, uri, readLimit)
                        } catch (_: Exception) {
                            refused += uri.lastPathSegment?.substringAfterLast('/')?.takeIf { it.isNotBlank() } ?: "file"
                        }
                    }
                    readable to refused
                }
                composer.attach(files, serverLimit)
                unreadable.forEach(composer::unreadable)
            }
        }
    }
    val pickMedia = rememberLauncherForActivityResult(ActivityResultContracts.PickMultipleVisualMedia(ComposerCaps.MAX_FILES), picked)
    val pickFiles = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments(), picked)
    // Take a photo or record a video with the camera app (#1178): into the tray like a pick.
    val camera = rememberCamera(composer.conversation.toString(), readLimit = { attachmentReadLimit(session.host.core()) }) { captured ->
        val serverLimit = uploadLimitNow(session.host.core())
        composer.attach(listOf(captured.picked(minOf(serverLimit, ANDROID_MAX_ATTACHMENT_BYTES))), serverLimit)
    }
    // The image and video viewer over a message's media, and its Save and Share.
    // Kept across a rotation: the viewer stays open, and a save picker's answer still has its item.
    val viewerState = rememberMediaViewerState()
    var saving by remember { mutableStateOf(false) }
    val saver = remember(session) { MediaSaver(context.contentResolver, session.files.ranges) }
    val savedOrNot: (Boolean, MediaItem) -> Unit = { saved, item ->
        val text = if (saved) "Saved" else "Couldn't save ${displayName(item.name)}"
        Toast.makeText(context, text, Toast.LENGTH_SHORT).show()
    }
    val saveTarget = rememberLauncherForActivityResult(SaveDocument()) { uri ->
        val item = viewerState.pendingSave
        viewerState.pendingSave = null
        if (uri != null && item == null) {
            // Nothing to write into it (should not happen now the item is kept): no empty file left.
            runCatching { android.provider.DocumentsContract.deleteDocument(context.contentResolver, uri) }
        }
        if (uri != null && item != null) {
            scope.launch(UiDispatcher) {
                saving = true
                val saved = try { saver.saveTo(uri, item.fileId) } finally { saving = false }
                savedOrNot(saved, item)
            }
        }
    }
    val saveMedia: (MediaItem) -> Unit = { item ->
        if (!saving) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                scope.launch(UiDispatcher) {
                    saving = true
                    val saved = try { saver.saveToGallery(item.fileId, item.name, item.mimeType, item.video) } finally { saving = false }
                    savedOrNot(saved, item)
                }
            } else {
                viewerState.pendingSave = item
                saveTarget.launch(item.name to item.mimeType)
            }
        }
    }
    val shareMedia: (MediaItem) -> Unit = { item ->
        scope.launch(UiDispatcher) {
            if (!session.files.share(item.fileId, item.name, item.mimeType)) {
                Toast.makeText(context, "Couldn't share ${displayName(item.name)}", Toast.LENGTH_SHORT).show()
            }
        }
    }
    val playbackAudio = remember(context) { AndroidPlaybackAudio(context.applicationContext) }
    val engines = remember(session) { VideoEngines { id -> MediaPlayerEngine(RangeDataSource(session.files.ranges, id)) } }
    // The chat's one audio player: its rows drive it, and the conversation leaving lets it go.
    val chatAudio = remember(context) { AndroidPlaybackAudio(context.applicationContext, CHAT_AUDIO) }
    val audioEngines = remember(session) { AudioEngines { id -> MediaPlayerAudio(RangeDataSource(session.files.ranges, id)) } }
    val audioPlayer = remember(audioEngines, chatAudio, scope) { AudioPlayer(audioEngines, chatAudio, scope) }
    val audioState by audioPlayer.model.collectOnMain()
    DisposableEffect(audioPlayer) { onDispose { audioPlayer.stop() } }
    // Joining a call takes the sound: a row that plays would speak over the people in it.
    val voiceCall by session.voice.call.collectOnMain()
    LaunchedEffect(voiceCall != null, audioPlayer) { if (voiceCall != null) audioPlayer.stop() }
    LaunchedEffect(chat) { chat.open() }
    // A thread's parent is drawn from its channel's list: the thread keeps the channel's copy for
    // its reactions ("who reacted" on the parent).
    LaunchedEffect(chat, thread?.parent) { if (thread != null) chat.setParentMessage(thread.parent) }
    val state by chat.state.collectOnMain()
    val lifecycle = androidx.lifecycle.compose.LocalLifecycleOwner.current.lifecycle
    val resumed = lifecycle.currentStateFlow.collectOnMain().value.isAtLeast(Lifecycle.State.RESUMED)
    // Shown while the app is resumed: core counts unread and the newest row is marked read only
    // then. Leaving closes the conversation in core, so it counts as unread again.
    LaunchedEffect(chat, resumed) {
        chat.setShown(resumed)
        composer.setShown(resumed)
    }
    DisposableEffect(chat) {
        onDispose {
            chat.leave()
            composer.setShown(false)
        }
    }
    val format = rememberChatFormat(context)
    val openDetails by rememberUpdatedState(onOpenDetails)
    val openMembers by rememberUpdatedState(onOpenMembers)
    val openChannelMenu by rememberUpdatedState(onOpenChannelMenu)
    val openProfile by rememberUpdatedState(onOpenProfile)
    // The DM's call controls change with its name and ring; the actions read the latest.
    val latestCall by rememberUpdatedState(call)
    val gifStore = model.store.gifs
    val actions = remember(chat) {
        ChatActions(
            onBack = { model.back() },
            onOpenDetails = { openDetails() },
            onOpenMembers = { openMembers() },
            onOpenChannelMenu = { openChannelMenu() },
            onRetry = chat::open,
            onLoadOlder = chat::loadOlder,
            onLoadNewer = chat::loadNewer,
            onJump = chat::jump,
            onJumpToUnread = chat::jumpToUnread,
            onMarkAllRead = chat::markAllRead,
            onAwayChanged = chat::setAway,
            // The store marks only while shown (resumed) and at the bottom.
            onSeenNewest = chat::markSeen,
            onOpenLink = { links.open(it) },
            onOpenChannel = model::openMentionedChannel,
            onOpenProfile = { openProfile(it) },
            onDraftChange = composer::onDraftChange,
            onDraftShown = composer::fieldShows,
            onSend = composer::send,
            onPickMention = composer::pick,
            onRetrySend = chat::retrySend,
            onDiscardSend = chat::discardSend,
            onAttachMedia = { pickMedia.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageAndVideo)) },
            onAttachFiles = { pickFiles.launch(arrayOf("*/*")) },
            onTakePhoto = camera.takePhoto,
            onRecordVideo = camera.recordVideo,
            onRemoveFile = composer::removeFile,
            onOpenAttachment = { file ->
                scope.launch(UiDispatcher) {
                    if (!session.files.open(file.fileId, file.name, file.mimeType)) {
                        Toast.makeText(context, "Couldn't open ${displayName(file.name)}", Toast.LENGTH_SHORT).show()
                    }
                }
            },
            onOpenMedia = { media, index -> viewerState.open = media.map(::mediaItem) to index },
            onRetryUpload = chat::retryUpload,
            onRemoveUpload = chat::removeUpload,
            onCall = { video -> latestCall?.onCall?.invoke(video) },
            onOpenCall = { latestCall?.onOpenCall?.invoke() },
            onDeclineCall = { latestCall?.onDecline?.invoke() },
            // The notice in a DM with someone blocked (#1259): the composer comes back once core's
            // block list drops them; a refusal shows on the chat's problem line.
            onUnblock = { userId -> model.store.friends.unblock(userId, onRefused = chat::showProblem) },
            onReact = chat::react,
            onCopy = { text -> copyToClipboard(context, "message", text, MessageActionText.COPIED) },
            onCopyLink = linkOf?.let { link ->
                { message: ChatMessage ->
                    link(message)?.let { copyToClipboard(context, "link", it, MessageActionText.LINK_COPIED) }
                    Unit
                }
            },
            onDelete = { chat.delete(it) },
            onRemove = chat::delete,
            onPin = chat::pin,
            onUnpin = chat::unpin,
            onShowPeople = chat::showPeople,
            onHidePeople = chat::hidePeople,
            onCannotReact = chat::cannotReact,
            onDismissProblem = chat::dismissProblem,
            onReply = { message -> message.id?.let { composer.reply(it, message.author, message.copyText) } },
            onEdit = { message ->
                val id = message.id
                if (id != null && !composer.startEdit(id, message.attachments.isNotEmpty())) chat.showProblem(MessageActionText.COULDNT_EDIT)
            },
            onCancelMode = composer::cancelMode,
            onEditEnded = { chat.showProblem(MessageActionText.EDIT_GONE) },
            onOpenThread = { message -> onOpenThread?.invoke(message) },
            onFollowThread = chat::toggleFollow,
            onFocusShown = chat::clearFocus,
            onGifShown = { shown -> if (shown) gifStore.show() else gifStore.hide() },
            onGifQuery = gifStore::setQuery,
            onGifPick = { item -> gifStore.urlOf(item)?.let(composer::sendGif) },
            onGifMore = gifStore::loadMore,
            onGifRetry = { model.store.retry() },
            onGifAllow = { session.model.remoteContent?.set(true) },
            onAudioPlayPause = audioPlayer::toggle,
            onAudioSeek = audioPlayer::seek,
        )
    }
    // The composer's GIF tab: offered while the server has GIF search; its notice's Allow follows
    // the Privacy setting (off while the settings aren't read, or a save is on its way).
    val gifModel by gifStore.state.collectOnMain()
    val privacy by (session.model.remoteContent?.privacy ?: NO_PRIVACY).collectOnMain()
    val gifTab = gifModel.takeIf { it.enabled }?.let { gif ->
        GifTab(gif.query, gif.panel?.let { panel -> if (panel is GifPanel.Notice) GifPanel.Notice(gifAllow(privacy)) else panel })
    }
    var attaching by rememberSaveable { mutableStateOf(false) }
    // Pictures from other sites reach the chat only while the Privacy setting allows them: off,
    // the cards keep their words, GIFs show as links, and nothing is asked for.
    val remotePictures = gatedRemotePictures(session.model.pictures, session.model.remoteContent?.allowed)
    CompositionLocalProvider(
        LocalAttachmentImages provides session.images,
        LocalRemotePictures provides remotePictures,
        LocalViewerPictures provides session.viewerPictures,
    ) {
      Box(Modifier.fillMaxSize()) {
        if (thread != null) {
            ThreadScreen(
                thread = state.thread ?: ThreadHeaderModel(),
                channelName = thread.channelName,
                backLabel = thread.backLabel,
                parent = thread.parent,
                chat = state,
                format = format,
                actions = actions,
                listState = chat.listState,
                draft = composer.draft,
                composer = composerState,
                attaching = attaching,
                onAttachingChange = { attaching = it },
                emoji = chat.emoji,
                gifs = gifTab,
                audio = audioState,
            )
        } else {
            ChatScreen(header, state, format, actions, chat.listState, composer.draft, composerState, attaching, onAttachingChange = { attaching = it }, emoji = chat.emoji, gifs = gifTab, audio = audioState)
        }
        viewerState.open?.let { (media, index) ->
            MediaViewerHost(
                items = media,
                start = index,
                onClose = { viewerState.open = null },
                engines = engines,
                onShare = shareMedia,
                onSave = saveMedia,
                saving = saving,
                audio = playbackAudio,
            )
        }
      }
    }
}

/** A sent picture or video as the viewer takes it. */
private fun mediaItem(file: AttachmentModel) = MediaItem(
    fileId = file.fileId,
    name = file.name,
    mimeType = file.mimeType,
    video = file.look == AttachmentLook.Video,
    thumbnail = file.thumbnail,
    sizeBytes = file.sizeBytes,
)

/** The output sheet's rows and tick. */
internal data class CallOutputs(val options: List<AudioOutputOption>, val selectedId: String?)

/**
 * The call's outputs as state: read again whenever [changes] fires while [call]'s sheet is open,
 * so a headset plugged in or disconnected shows up in a sheet already on screen.
 */
@Composable
internal fun rememberCallOutputs(call: Any?, changes: Flow<Unit>, read: () -> CallOutputs): CallOutputs {
    var outputs by remember(call) { mutableStateOf(read()) }
    LaunchedEffect(call, changes) {
        // Read once more when listening starts: a change since the first read was not heard.
        changes.onStart { emit(Unit) }.collect { outputs = read() }
    }
    return outputs
}
