// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import app.semaphorechat.android.kit.UiEffect
import app.semaphorechat.android.screens.ParticipantActions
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
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import android.widget.Toast
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.rememberCoroutineScope
import app.semaphorechat.android.kit.chat.LocalRemotePictures
import app.semaphorechat.android.kit.chat.RemotePictures
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import androidx.activity.compose.setContent
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.key
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import app.semaphorechat.android.kit.LocalAvatarImages
import app.semaphorechat.android.kit.KitRoot
import app.semaphorechat.android.kit.LocalSheetWatch
import app.semaphorechat.android.kit.SheetWatch
import app.semaphorechat.android.kit.UiDispatcher
import app.semaphorechat.android.kit.collectOnMain
import app.semaphorechat.android.kit.voice.AudioOutputOption
import app.semaphorechat.android.screens.ChatFormat
import kotlinx.coroutines.flow.MutableStateFlow
import app.semaphorechat.android.screens.open
import app.semaphorechat.android.screens.FullscreenWindow
import app.semaphorechat.android.screens.NoFullscreenWindow
import app.semaphorechat.android.screens.Route
import app.semaphorechat.android.screens.UpdateInfo
import app.semaphorechat.android.screens.StartScreen
import app.semaphorechat.android.screens.StartState
import androidx.lifecycle.Lifecycle
import app.semaphorechat.android.kit.layout.LocalWidthRange
import app.semaphorechat.android.kit.layout.WidthRange
import app.semaphorechat.android.screens.Frame
import app.semaphorechat.android.screens.frameOf
import app.semaphorechat.android.screens.anchorOf
import java.time.ZoneId
import org.unifiedpush.android.connector.UnifiedPush
import uniffi.semaphore.Appearance
import uniffi.semaphore.SessionState

private const val TAG = "SemaphoreMain"
private const val SAVED_PLACE = "semaphore.place"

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
    /** The call's picture-in-picture window: this activity itself, shrunk. */
    private val callWindow by lazy { CallWindow(ActivityPipHost(this), this) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        AppLog.d(TAG, "activity created action=${intent?.action ?: "none"} deep_link=${intent?.dataString?.let(SemaphoreHost::isDeepLink) == true}")
        // TLS is initialised by SemaphoreApp.onCreate, before any component of this process starts.
        // Recreated inside the window (dark mode, font size, language): still the window.
        if (isInPictureInPictureMode) callWindow.modeChanged(true)
        addOnUserLeaveHintListener { callWindow.leaving() }
        addOnPictureInPictureModeChangedListener { info ->
            callWindow.modeChanged(info.isInPictureInPictureMode)
            SemaphoreHost.smallWindow(info.isInPictureInPictureMode)
        }
        setContent { AppRoot(callWindow) }
        // A recreated activity has the tap's intent again: it was opened already.
        if (savedInstanceState == null) openTapped(intent)
        // After a process death: back to where the app was.
        SemaphoreHost.restorePlace(savedInstanceState?.getString(SAVED_PLACE))
        joinAnswersWhileResumed()
    }

    override fun onResume() {
        super.onResume()
        callWindow.resumed()
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putString(SAVED_PLACE, SemaphoreHost.savedPlace())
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
        TapExtras.friendsTapOf(intent.extras)?.let(SemaphoreHost::openFriendRequests)
        // A `semaphore://` link (the manifest's filter): its screen, or an invite's join sheet.
        if (intent.action == Intent.ACTION_VIEW) intent.dataString?.let(SemaphoreHost::openAppLink)
        // Another app's share, from ShareActivity (#1178): checked again, then copied in at once
        // (this activity holds the read grant), signed in or not. The picker waits for the sign-in.
        readForwardedShare(intent, packageName, ::providerOwner)?.let { request ->
            // Before the server has said its limit, take what any server could: attaching checks again.
            ShareStore.get(this).receive(request, shareReceiveLimit(SemaphoreHost.current()?.host?.core()))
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
        // Not in the small window, which may not open the OS picker.
        if (!isInPictureInPictureMode && runCatching { UnifiedPush.getDistributors(this) }.getOrDefault(emptyList()).size > 1) {
            UnifiedPush.tryUseCurrentOrDefaultDistributor(this) { ok ->
                if (ok) PushController.refresh(this)
            }
        }
        // Visible: the one time a foreground service may be started. A cold start isn't signed in
        // yet here; Screens runs the push decision once the session is.
        PushController.refresh(this)
        // Started again as the small window (after a screen lock): still not readable.
        SemaphoreHost.smallWindow(isInPictureInPictureMode)
    }

    /** Focus, not resume: a paused activity recreated under Android's install prompt resumes too. */
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) runCatching { UpdateHost.get(this).onBackInFront() }
    }

    override fun onStop() {
        super.onStop()
        AppLog.d(TAG, "activity stopped action=${intent?.action ?: "none"} deep_link=${intent?.dataString?.let(SemaphoreHost::isDeepLink) == true}")
        // A recreation stops and starts the activity at once: not a trip to the background.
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
internal val DEFAULT_APPEARANCE = Appearance(
    mode = uniffi.semaphore.ThemeMode.DARK,
    accent = uniffi.semaphore.AccentColor.PURPLE,
    intensity = uniffi.semaphore.ThemeIntensity.MINIMAL,
    base = uniffi.semaphore.Rgb(0x8Eu, 0x75u, 0xFFu),
    matchSystem = false,
    loadRemoteContent = true,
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

@Composable
private fun AppRoot(window: CallWindow) {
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
        CoreTheme(rememberThemePicks(null)) {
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
    val appearance by model.store.appearanceView.collectOnMain()
    CoreTheme(rememberThemePicks(appearance)) {
        val voice = requireNotNull(model.voice) { "the app starts voice with the core" }
        val demands = remember(voice) { TileDemands(voice::setVideoDemands) }
        InWindow(window, voice.call, model.answerRequest, demands, loaded.avatars) { inWindow, _ ->
            // Every sheet, wherever it is drawn, covers the chat (#1415).
            val sheets = remember { SheetWatch() }
            CompositionLocalProvider(LocalSheetWatch provides sheets) {
                Screens(
                    model,
                    LinkOpener(launch = { openInTab(context, it) }, inApp = model::openAppLink),
                    window = window,
                    inWindow = inWindow,
                    demands = demands,
                ) { openWeb(context, it) }
            }
        }
    }
}

@Composable
internal fun Screens(
    model: AppModel,
    links: LinkOpener,
    /** The call's picture-in-picture window; null where there is no activity to shrink (a test). */
    window: CallWindow? = null,
    /** The app is that window now: nothing that opens a dialog may run. */
    inWindow: Boolean = false,
    demands: TileDemands? = null,
    openWeb: (String) -> Unit,
) {
    val stack by model.navigator.stack.collectOnMain()
    val frame = frameOf(stack)
    val voice = requireNotNull(model.voice) { "the app starts voice with the core" }
    val call by voice.call.collectOnMain()
    val prejoin by voice.prejoin.collectOnMain()
    val joinError by voice.joinError.collectOnMain()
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
    // At launch, then while the process is alive: the controller itself refuses more than one
    // check in six hours. A debug build opts in at build time (see UpdateController).
    LaunchedEffect(updates) {
        while (isActive) {
            updates.maybeCheck()
            delay(30 * 60 * 1000L)
        }
    }
    // Back with no overlay open goes one screen back; at the root, to the platform (the activity
    // finishes). Registered before the screens', so an open sheet takes the Back first.
    // At Compact and Wide a page over its list beside it is the last one: Back goes to the platform.
    val range = LocalWidthRange.current
    LaunchedEffect(range) { model.setWidthRange(range) }
    BackHandler(enabled = model.canBack(range)) { model.back(range) }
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
    // Signing in with a code ends with a short word on who is in.
    LaunchedEffect(model) {
        withContext(UiDispatcher) {
            model.welcome.collect { text ->
                if (text != null) {
                    Toast.makeText(context, text, Toast.LENGTH_SHORT).show()
                    model.welcomeShown()
                }
            }
        }
    }
    val codeSignIn by model.codeSignIn.state.collectOnMain()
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
        // Android 8 to 11 count the dialog as leaving the app: no window for it.
        window?.holdOff()
        VoicePermissionPrefs.update(context) { micDenialOnRequest(it, context.voiceMicGranted()) }
        permissions.launch(voicePermissions(Build.VERSION.SDK_INT).toTypedArray())
    }
    // A search over its conversation leaves that conversation's sheets and panel as they are.
    val sheetRoute = anchorOf(stack)
    val shown = rememberOpenSheets(sheetRoute, model.account)
    var micSettingsOpen by shown::micSettings
    var cameraSettingsOpen by shown::cameraSettings
    var audioOpen by shown::audio
    var callMenuOpen by shown::callMenu
    var soundboardOpen by shown::soundboard
    var composing by shown::composing
    var channelMenuFor by shown::channelMenuFor
    var profileUser by shown::profileUser
    var addingFriend by shown::addingFriend
    // The camera is asked for when its button is pressed, not at the join: the mic's pattern.
    val cameraPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        val rationale = context.findActivity()?.shouldShowRequestPermissionRationale(VOICE_CAMERA) == true
        AppLog.d(TAG, "permission $VOICE_CAMERA granted=$granted")
        CameraPermissionPrefs.update(context) { cameraDenialOnAnswer(it, granted, rationale) }
        voice.cameraPermissionResult(granted)
    }
    val askCamera = {
        window?.holdOff()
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
    val onJoin: (Boolean) -> Unit = { muted ->
        if (voice.pressJoin(muted, context.voicePermissionState()) == VoiceJoinDecision.RequestPermissions) askPermissions()
    }
    // A DM's call (its header, a ring's Join, a notification's Answer): no sheet, the mic asked on the press.
    val joinDm: (String, String, Boolean, Boolean, Boolean) -> Unit = { id, name, video, held, isAnswer ->
        val permissions = context.voicePermissionState()
        if (voice.pressDmJoin(id, name, video, permissions, held, isAnswer) == VoiceJoinDecision.RequestPermissions) {
            askPermissions()
        }
    }
    // A ring's Join is an answer, as the notification's: it goes through the model, which then asks
    // for the join below (`answer`).
    val onDmCall: (String, String, Boolean) -> Unit = { id, name, video ->
        val rings = ring?.takeIf { it.dmGroupId == id }
        if (rings != null) model.answerRingingCall(rings, name, video) else joinDm(id, name, video, false, false)
    }
    AnswerEffect(answer, inWindow) { request ->
        AppLog.i("SemaphoreRing", "answering")
        model.answerHandled()
        joinDm(request.dmGroupId, request.name, request.video, request.held, true)
    }
    // The mic button of a listen-only call asks for the microphone; otherwise it mutes.
    val onMute: () -> Unit = {
        // Not the button's action: while connecting core offers none, and the permission is
        // still missing.
        val micAllowed = call?.micAllowed != false
        when (micButtonAction(micAllowed, context.voicePermissionState().permanentlyDenied)) {
            MicButtonAction.Mute -> voice.toggleMute()
            MicButtonAction.OpenSettings -> micSettingsOpen = true
            MicButtonAction.Ask -> {
                voice.requestMic()
                askPermissions()
            }
        }
    }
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
            muteStream = voice::setStreamMuted,
            setMutedForMe = voice::setMutedForMe,
            setSoundboardMuted = voice::setSoundboardMuted,
            viewProfile = { id ->
                voice.closeParticipant()
                shown.openCallProfile(id, call?.communityId)
            },
            serverMute = voice::serverMute,
            askRemove = voice::askRemove,
            cancelRemove = voice::cancelRemove,
            confirmRemove = voice::confirmRemove,
            watch = voice::setWatching,
            extras = callModerationExtras(model, call?.communityId, rememberChatFormat(context), voice::closeParticipant),
        )

    // At Wide, the members, pins and search sit beside the chat instead of over it.
    val panelPrefs = remember(context) { SidePanelPrefs(context) }
    val side = SidePanelWiring(model, shown, panelPrefs, range, stack)
    val panel = side.panel
    val contents = rememberPanelContents(model, shown, side::closeList, openProfile)

    var openShare by remember { mutableStateOf<String?>(null) }

    // The call state and controls the Lounge's detail screens share with Screens's top overlay.
    val loungeCalls = LoungeCalls(
        call = call,
        callRoom = callRoom,
        ring = ring,
        voice = voice,
        fullscreenWindow = fullscreenWindow,
        participantActions = participantActions,
        onMute = onMute,
        onCamera = onCamera,
        onOutput = { audioOpen = true },
        onMore = { callMenuOpen = true },
        onSoundboard = onSoundboard,
        onDmCall = onDmCall,
        openShare = openShare,
        onWatchLive = { id ->
            openShare = id
            model.openCurrentCall()
        },
        onShareOpened = { openShare = null },
        onPage = { window?.page(it) },
        onVideoTiles = demands?.let { it::page } ?: voice::setVideoDemands,
    )

    val callInSlot = range != WidthRange.Phone && (frame is Frame.Lounge || frame is Frame.SettingsPages)
    val route = stack.last()
    TopChromeHost(
        model = model,
        voice = voice,
        route = route,
        ringRoute = side.ringRoute,
        callInSlot = callInSlot,
        call = call,
        callRoom = callRoom,
        ring = ring,
        updates = updates,
        prejoin = prejoin,
        joinError = joinError,
        notice = notice,
        onCloseNotice = { notice = null },
        onMute = onMute,
        onDmCall = onDmCall,
        // In the page's own layout, after it: an open sheet takes Back before the page.
        sheets = {
            SheetsHost(
                model = model,
                voice = voice,
                frame = frame,
                sheetRoute = sheetRoute,
                range = range,
                topRoute = stack.last(),
                shown = shown,
                call = call,
                prejoin = prejoin,
                joinError = joinError,
                onJoin = onJoin,
                soundboard = soundboard,
                soundboardState = soundboardState,
                soundboardShown = soundboardShown,
                openProfile = openProfile,
                panel = panel,
                contents = contents,
            )
            E2eeQuestionHost(model, route, inCall = call != null, ringing = ring != null)
        },
    ) {
        val entry = codeSignIn
        if (entry != null) {
            // Over whichever signed-out screen is up, and before its Back.
            CodeSignInRoute(model, entry)
        } else when (route) {
            Route.Start -> StartRoute(model)
            Route.Connect -> ConnectRoute(model, openWeb)
            Route.SignIn -> SignInRoute(model)
            Route.Register -> RegisterRoute(model)
            Route.ForgotPassword -> ForgotPasswordRoute(model)
            Route.ResetPassword -> ResetPasswordRoute(model)
            is Route.Community, Route.Inbox, Route.Friends, is Route.Dm, is Route.Search, is Route.DmCall,
            is Route.Channel, is Route.Thread, is Route.Voice -> (frame as? Frame.Lounge)?.let { loungeFrame ->
                key(model.account) {
                    LoungeHost(
                        model = model,
                        frame = loungeFrame,
                        stack = stack,
                        inboxCount = inboxCounts.total,
                        links = links,
                        calls = loungeCalls,
                        callSlot = call?.takeIf { callInSlot && callBarVisible(route, it) }?.let { current -> { CallBarRow(current, model, voice, onMute) } },
                        onNewMessage = { composing = true },
                        onOpenDmDetails = side::openDmDetails,
                        onOpenMembers = side::openMembers,
                        onOpenChannelMenu = { channelMenuFor = it },
                        onOpenProfile = openProfile,
                        onAddFriend = { addingFriend = true },
                        panel = panel,
                        listBeside = side.listBeside,
                        contents = contents,
                    )
                }
            }
            is Route.Settings, is Route.CommunitySettings, is Route.InstanceAdmin, is Route.ChannelSettings,
            is Route.MentionGroupSettings, is Route.RoleSettings, is Route.RoleMembers, is Route.MemberRoles,
            Route.PushSetup, Route.PushTroubleshoot, Route.Licences -> (frame as? Frame.SettingsPages)?.let { settingsFrame ->
                key(model.account) {
                    SettingsPagesHost(
                        model = model,
                        frame = settingsFrame,
                        stack = stack,
                        updates = updates,
                        openWeb = openWeb,
                        callSlot = call?.takeIf { callInSlot && callBarVisible(route, it) }?.let { current -> { CallBarRow(current, model, voice, onMute) } },
                    )
                }
            }
        }
    }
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
internal fun Context.voicePermissionState(): VoicePermissionState {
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

/** The in-app ring's banner shows over every screen but its own DM's (which has the prompt) and a call's. */
fun incomingBannerVisible(route: Route, dmGroupId: String): Boolean =
    route != Route.Dm(dmGroupId) && route !is Route.DmCall && route !is Route.Voice

/** The output sheet's rows and tick. */
internal data class CallOutputs(val options: List<AudioOutputOption>, val selectedId: String?)

/**
 * The call's outputs as state: read again whenever [changes] fires while [call]'s sheet is open,
 * so a headset plugged in or disconnected shows up in a sheet already on screen.
 */
@Composable
internal fun rememberCallOutputs(call: Any?, changes: Flow<Unit>, read: () -> CallOutputs): CallOutputs {
    var outputs by remember(call) { mutableStateOf(read()) }
    UiEffect(call, changes) {
        // Read once more when listening starts: a change since the first read was not heard.
        changes.onStart { emit(Unit) }.collect { outputs = read() }
    }
    return outputs
}
