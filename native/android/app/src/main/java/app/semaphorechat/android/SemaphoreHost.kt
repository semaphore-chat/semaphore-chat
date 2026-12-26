// Semaphore Chat's Android client. Copyright (C) 2026 the Semaphore Chat authors.
// SPDX-License-Identifier: AGPL-3.0-only
//
// This program is free software: you can redistribute it and/or modify it under the terms of the
// GNU Affero General Public License, version 3, as published by the Free Software Foundation. It
// is distributed without any warranty. See LICENSE.md at the repository root.

package app.semaphorechat.android

import android.Manifest
import android.app.NotificationManager
import android.content.Context
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.os.Build
import android.provider.Settings
import android.widget.Toast
import java.io.File
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import app.semaphorechat.android.design.Tokens
import app.semaphorechat.android.screens.CallStatus
import app.semaphorechat.android.telecom.TelecomFeed
import app.semaphorechat.android.telecom.TelecomRuntime
import app.semaphorechat.android.telecom.TelecomSession
import app.semaphorechat.android.telecom.TelecomSwitch
import app.semaphorechat.android.voice.CallAudioOwnership
import app.semaphorechat.android.voice.LiveKitMediaEngine
import app.semaphorechat.android.voice.LiveKitRoomGateway
import app.semaphorechat.android.voice.MediaEngineCore
import uniffi.semaphore.VoiceRoom
import uniffi.semaphore.MediaReport
import uniffi.semaphore.NetworkState
import uniffi.semaphore.SemaphoreCallSlot
import uniffi.semaphore.SemaphoreCore
import uniffi.semaphore.SessionState
import uniffi.semaphore.SessionStorage
import uniffi.semaphore.WallClock
import uniffi.semaphore_mobile.MobileConfig
import uniffi.semaphore_mobile.MobileHost
import uniffi.semaphore_mobile.start

/**
 * The process's one core, over the real transports (semaphore-mobile), and the [AppModel] over
 * it. Built on first use and kept for the life of the process, so an activity recreated on a
 * configuration change finds the same ones.
 */
/**
 * Where the sign-in page hands sign in with browser's code back (core's `APP_CALLBACK`): a scheme
 * of the app's own, which only BrowserSignInActivity answers.
 */
const val BROWSER_SIGN_IN_LINK = "app.semaphorechat.android://sign-in"

private const val TAG = "SemaphoreHost"

/**
 * The started host's core, told that nothing is on screen. Core's "focused" is a conversation on
 * screen, which a screen sets when it shows one. It starts as true, so a process with no window
 * would raise no friend request alert.
 */
internal fun unfocusedCore(started: MobileHost) = started.core().also { it.setFocused(false) }

object SemaphoreHost {
    private val lock = Mutex()

    /** A started core and what the app keeps over it. */
    class Session(
        val host: MobileHost,
        val model: AppModel,
        val scope: CoroutineScope,
        private val events: EventPipe,
        private val network: ConnectivityManager.NetworkCallback?,
        private val connectivity: ConnectivityManager?,
        /** The chat's pictures, through core's `file`. */
        val images: AttachmentLoader,
        /** Avatars and community icons, through core's `file`, in caches of their own by drawn size. */
        val avatars: AvatarLoaders,
        /** Opens sent files in other apps. */
        val files: FileOpener,
        /** Saves to the device: they outlive the chat they were started in. */
        val saves: MediaSaves,
        /** The call's state and controls, and the LiveKit room behind them. */
        val voice: VoiceStore,
        private val gateway: LiveKitRoomGateway,
        /** The DM call ringing, and where it shows (the in-app prompt or the call notification). */
        val incoming: IncomingCalls,
        /** The image viewer's pictures at screen size, through core's `file`. */
        val viewerPictures: ViewerPictureLoader,
        /** The call's sound cues (#1183). */
        private val cues: CallCues,
        /** Telecom for DM rings, or null where it is off. */
        private val telecom: TelecomSession? = null,
        /** What is still sending, and what that keeps running (#1622). */
        val uploads: UploadWatch,
        /** Sign-ins on other devices and a session that won't be kept, collected from the start. */
        val accountNotices: AccountNoticeStore? = null,
    ) {
        /**
         * How many remote audio tracks of [identity] the room has subscribed (the engine's own
         * view: the device test asserts a call hears the other participant).
         */
        fun subscribedAudioTracks(identity: String): Int =
            gateway.snapshot().participants.firstOrNull { it.identity == identity }?.audioTracks?.size ?: 0

        /**
         * How many of [identity]'s video tracks the engine asks the server for (the SDK's
         * `isDesired`). Stop watching sets it false and tells the server at once; the SDK keeps
         * the track object on the publication until the server renegotiates, so
         * [subscribedVideoTracks] can lag behind it.
         */
        fun desiredVideoTracks(identity: String): Int =
            gateway.snapshot().participants.firstOrNull { it.identity == identity }
                ?.publications?.count { it.video && it.desired } ?: 0

        /**
         * How many of [identity]'s video tracks are subscribed (the device test asserts a tile on
         * screen made the engine subscribe the demo's camera).
         */
        fun subscribedVideoTracks(identity: String): Int =
            gateway.snapshot().participants.firstOrNull { it.identity == identity }
                ?.videoTracks?.count { it.subscribed } ?: 0

        /**
         * Closes the LiveKit room at once, under core and the engine, as a hang-up that lands
         * mid-negotiation does inside the SDK (DeviceCallTeardownTest, #1258).
         */
        internal fun disconnectRoomForTest() = gateway.disconnect()

        /** Makes the room reconnect from scratch (DeviceVoiceTest, #1426). */
        internal fun forceFullReconnectForTest() = gateway.forceFullReconnectForTest()

        /** Whether the gateway's LiveKit room was released (for the device tests). */
        internal val gatewayReleased: Boolean get() = gateway.released

        /**
         * Only the device tests close a session ([shutdownForTest]); in the app one session lasts
         * the process, and signing out keeps it. Releases the gateway's room after the disconnect.
         */
        internal fun close() {
            network?.let { runCatching { connectivity?.unregisterNetworkCallback(it) } }
            runCatching { gateway.disconnect() }
            uploads.close()
            telecom?.close()
            gateway.release()
            cues.close()
            events.close()
            scope.cancel()
            host.shutdown()
        }
    }

    @Volatile
    private var session: Session? = null

    /** Guards [state] together with [session] being set, so a change is applied exactly once. */
    private val lifecycle = Any()

    /**
     * Whether the app is in the background, whether core is suspended for it, and whether
     * [ConnectionService] or [CallService] keeps it connected. Process-wide, so an activity
     * recreated while in the background still resumes core; see [HostLifecycle] for the
     * transitions.
     */
    private val state = HostLifecycle()

    /** Sends core's current idle state, serialized so a late background send can't overwrite foreground. */
    private val idleSender = IdleSender { synchronized(lifecycle) { state.idle } }

    /** Started already, or null. */
    fun current(): Session? = session

    /** Marks this process's saved place: an activity recreated within it has its screens already. */
    private var processMark = java.util.UUID.randomUUID().toString()

    /** The place a killed process's activity saved, before the core had started. */
    private var pendingPlace: String? = null

    /** The activity is saving its state: where the app is ([AppModel.savedPlace]), or null. */
    fun savedPlace(): String? {
        val place = session?.model?.savedPlace() ?: synchronized(lifecycle) { pendingPlace } ?: return null
        return "$processMark\n$place"
    }

    /** An activity was created with [saved]: from a killed process, its screens come back. */
    fun restorePlace(saved: String?) {
        val (mark, place) = saved?.split('\n', limit = 2)?.takeIf { it.size == 2 } ?: return
        if (mark == processMark) return
        val started = synchronized(lifecycle) {
            if (session == null) pendingPlace = place
            session
        } ?: return
        started.model.restorePlace(place)
    }

    /** As if the process had been killed: what was saved before counts as another's. For the device test. */
    fun newProcessForTest() {
        processMark = java.util.UUID.randomUUID().toString()
    }

    /** A notification tapped before the core had started: opened once it has. */
    private var pendingTap: NotificationTap? = null

    /** The same for a friend request's tap. */
    private var pendingFriends: FriendsTap? = null

    /** A `semaphore://` link opened before the core had started: handed on once it has. */
    private var pendingAppLink: String? = null

    /** A sign-in code came back before a session was up: its attempt is gone (#1170). */
    private var pendingBrowserSignInExpired = false

    /** A ring's notification tapped before the core had started: handled once it has. */
    private var pendingCall: CallTap? = null

    /** The tap held for a core that has not started yet (the tests of who may reach [callTapped]). */
    internal fun pendingCallForTest(): CallTap? = synchronized(lifecycle) { pendingCall }

    internal fun clearPendingCallForTest() = synchronized(lifecycle) { pendingCall = null }

    /**
     * A `semaphore://` link opened the app (MainActivity's `VIEW` intent): its screen or sheet, now
     * or once started (and signed in). Only that scheme: the activity is exported, so another app
     * can name it with any address, and a web address from outside is not ours to read.
     */
    fun openAppLink(link: String) {
        if (!isDeepLink(link)) return
        val started = synchronized(lifecycle) {
            if (session == null) pendingAppLink = link
            session
        } ?: return
        started.model.openAppLink(link)
    }

    /**
     * The browser came back from sign in with browser (BrowserSignInActivity's link): core checks
     * it against the attempt it waits on. With no session running the attempt died with the
     * process, so the link is dropped. Never logged: it holds the sign-in code and `state`.
     */
    fun finishBrowserSignIn(link: String) {
        if (!isBrowserSignInLink(link)) return
        val running = synchronized(lifecycle) {
            // No session: the attempt died with the process. Only that is kept, never the link,
            // and sign-in says so once the session is up.
            if (session == null && isBrowserSignInCode(link)) pendingBrowserSignInExpired = true
            session
        }
        running?.model?.auth?.finishBrowserSignIn(link)
    }

    /** The sign-in receiver's scheme and host (core checks the rest). */
    internal fun isBrowserSignInLink(link: String): Boolean =
        link.startsWith("$BROWSER_SIGN_IN_LINK?", ignoreCase = true)

    /**
     * Opens sign in with browser's page; a device test swaps it to catch the page instead of
     * opening a browser (the emulator image has none).
     */
    @Volatile
    var browserOpenerForTest: ((String) -> Unit)? = null

    /** A `semaphore://` address, the only kind another app may hand us. */
    internal fun isDeepLink(link: String): Boolean = link.startsWith("semaphore://", ignoreCase = true)

    /** A ring's notification, its Answer or the full-screen ring's Answer (CallIntentActivity's intent). */
    fun callTapped(tap: CallTap) {
        val started = synchronized(lifecycle) {
            if (session == null) pendingCall = tap
            session
        } ?: return
        started.model.callTapped(tap)
    }

    /** A notification was tapped (MainActivity's intent): opens its conversation, now or once started. */
    fun openTapped(tap: NotificationTap) {
        val started = synchronized(lifecycle) {
            if (session == null) pendingTap = tap
            session
        } ?: return
        started.model.openLink(tap.link, tap.parentMessageId)
    }

    /** A friend request's notification was tapped: Friends > Pending, now or once started. */
    fun openFriendRequests(tap: FriendsTap) {
        val started = synchronized(lifecycle) {
            if (session == null) pendingFriends = tap
            session
        } ?: return
        started.model.openFriendRequests(tap)
    }

    /**
     * The core and the app model, started on first call.
     *
     * The start runs on [Dispatchers.Default], whatever the caller's context. uniffi resumes an
     * awaited Rust future from a Tokio worker, through a JNA callback; a caller whose dispatcher
     * resumes inline (a Compose test's frame clock does) would then run Kotlin, and the next poll,
     * inside that callback, and JNA's detach at its end aborts the process ("attempting to detach
     * while still running code", seen on the emulator). Default's dispatch only enqueues.
     */
    suspend fun get(context: Context): Session {
        session?.let { return it }
        val app = context.applicationContext
        return withContext(Dispatchers.Default) {
            lock.withLock { session ?: create(app) }
        }
    }

    private val windows = VisibleWindows()

    /** [window] is on screen (`onStart`): resumes the core if it was suspended. Again for the same one is harmless. */
    fun foregrounded(window: Any) {
        windows.started(window)
        AppLog.d(TAG, "app foreground")
        var resume = false
        val started = synchronized(lifecycle) {
            resume = state.foregrounded() == HostLifecycle.Action.Resume
            session
        }
        // A call service start put off while in the background is made now, while visible.
        session?.voice?.foregrounded()
        // A ring moves from the notification into the app, unless it is only the small window.
        ringOnScreen(readable)
        session?.uploads?.returned()
        // An unreachable restore tries again now that the app is on screen.
        session?.model?.appForegrounded()
        if (started == null) return
        if (resume) {
            started.host.core().resume()
            // The views went stale while the socket was closed; read them again.
            started.model.store.refresh()
        }
        // Back on screen: no longer idle, whether or not the socket was closed meanwhile.
        idleSender.sync { started.host.core().setIdle(it) }
    }

    /**
     * [window] left the screen (`onStop`). When it was the last one, and not for a recreation
     * ([recreating]), the app went to the background: suspends the core, then
     * waits up to [FLUSH_BOUND_MS] for the secret store, on an IO thread. Waiting here, while
     * Android still counts the app as visible, is what lets a just-rotated refresh token land
     * before the process becomes one the OS may end at once.
     */
    fun backgroundedNow(window: Any, recreating: Boolean) {
        if (!windows.stopped(window, recreating)) return
        AppLog.d(TAG, "app background")
        // Before the suspend decision: what is still sending keeps core connected, and the upload
        // service can only be started while the app is leaving the screen.
        session?.uploads?.left()
        var suspend = false
        var idle = false
        val started = synchronized(lifecycle) {
            suspend = state.backgrounded() == HostLifecycle.Action.Suspend
            idle = state.idle
            session
        } ?: return
        val core = started.host.core()
        // No restore retry runs in the background.
        started.model.appBackgrounded()
        // A ring moves from the app to the call notification.
        started.incoming.setForeground(false)
        // The call details sheet is live numbers: no refresh loop while nothing shows it.
        started.voice?.backgrounded()
        // No conversation is on screen now, so its messages notify again.
        core.setFocused(false)
        // While ConnectionService runs, a call does or something is still sending, the socket stays open and core's
        // notifications arrive. Core connected in the background is idle (a call does not stop it).
        when {
            suspend -> core.suspend()
            idle -> idleSender.sync { core.setIdle(it) }
        }
        runBlocking(Dispatchers.IO) { started.host.flush(FLUSH_BOUND_MS) }
    }

    /**
     * [ConnectionService] started or stopped. Stopped in the background (its Disconnect action),
     * core is suspended as `backgroundedNow` would have; started again while the app is there, it
     * resumes (the service is what keeps the connection then).
     */
    fun keepConnected(on: Boolean) = applyLifecycle { state.keepConnected(on) }

    /**
     * [CallService] started or stopped. Like [keepConnected]: an ending call in the background
     * suspends core unless [ConnectionService] still keeps it connected, and a call that starts
     * while the socket was closed resumes it.
     */
    fun inCall(on: Boolean) = applyLifecycle { state.inCall(on) }

    /** Something sent is unfinished, or no longer is ([UploadWatch]): like [inCall]. */
    fun sending(on: Boolean) = applyLifecycle { state.sending(on) }

    /**
     * A notification's Reply or Mark as read started or ended ([NotificationActionService]):
     * like [inCall], core stays connected while one runs and suspends after unless kept.
     */
    fun notificationAction(on: Boolean) {
        applyLifecycle { state.notificationAction(on) }
        if (on) session?.model?.actionBegan()
    }

    private fun applyLifecycle(change: () -> HostLifecycle.Action) {
        var action = HostLifecycle.Action.None
        var idle = false
        val started = synchronized(lifecycle) {
            action = change()
            idle = state.idle
            session
        } ?: return
        when (action) {
            HostLifecycle.Action.Suspend -> started.host.core().suspend()
            HostLifecycle.Action.Resume -> {
                started.host.core().resume()
                // The views went stale while the socket was closed; read them again.
                started.model.store.refresh()
                if (idle) idleSender.sync { started.host.core().setIdle(it) }
            }
            HostLifecycle.Action.None -> if (idle) idleSender.sync { started.host.core().setIdle(it) }
        }
    }

    /** Whether going to the background leaves core connected now (for the device test). */
    val keepsConnected: Boolean get() = synchronized(lifecycle) { state.keepsConnected }

    /** Whether the app is in the foreground now (recorded by [foregrounded] and [backgroundedNow]). */
    val inForeground: Boolean get() = synchronized(lifecycle) { state.foreground }

    /** The app is only the call's picture-in-picture window (see [smallWindow]). */
    @Volatile
    private var small = false

    /** Tells the ring whether the app can show it; replaced only by a test. */
    @Volatile
    internal var ringOnScreen: (Boolean) -> Unit = { session?.incoming?.setForeground(it) }

    /** The call's store, for [smallWindow]; replaced only by a test. */
    @Volatile
    internal var windowVoice: () -> VoiceStore? = { session?.voice }

    /** The app is on screen at full size: it can show a ring or a friend request itself. */
    val readable: Boolean get() = inForeground && !small

    /**
     * The app is only a floating window ([on]), or full size again. Nothing in the window can be
     * read or tapped, so a ring goes to the notification. Core stays connected: the app is visible.
     */
    fun smallWindow(on: Boolean) {
        small = on
        ringOnScreen(readable)
        if (on) {
            // Releases a held talk button and closes the call details sheet.
            windowVoice()?.backgrounded()
            session?.host?.core()?.setFocused(false)
        }
    }

    /** The User-Agent a push subscription's server sees, as the core sends for its own requests. */
    fun userAgent(context: Context): String =
        "Semaphore-Android/${versionName(context)} (Android ${Build.VERSION.RELEASE})"

    /** Short: `onStop` runs on the main thread. */
    private val FLUSH_BOUND_MS = 300u

    /**
     * Shuts the core down and forgets it, as the process ending would: the next [get] starts a
     * new one, which restores the session from what was stored. For the device test.
     */
    suspend fun shutdownForTest() = withContext(Dispatchers.Default) {
        lock.withLock {
            synchronized(lifecycle) {
                session?.let {
                    it.host.flush(2_000u)
                    it.close()
                }
                session = null
                small = false
                state.ended()
            }
        }
    }

    private suspend fun create(app: Context): Session {
        NativeLib.init(app)
        // Before any screen: an earlier process's share copies are swept, and its old camera captures.
        ShareStore.get(app)
        // noBackupFilesDir: neither the remembered server nor the sealed secrets go into backups.
        val base = app.noBackupFilesDir
        val events = EventPipe()
        val modelScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        // The engine needs core, and core needs the engine to start: the engine's reports and
        // tokens reach core once `start` has returned it.
        val mediaCore = PendingMediaCore()
        val audioOwnership = CallAudioOwnership()
        val gateway = LiveKitRoomGateway(app, audioOwnership)
        val engine = LiveKitMediaEngine(gateway, mediaCore, modelScope)
        // A device preference: read before core starts, so the first call already has it.
        val voiceSettings = VoiceSettingsStore(PrefsVoiceSettingsStorage(app), engine::setMediaSettings, gateway::micState)
        val started = start(
            MobileConfig(
                dataDir = File(base, "core").path,
                userAgent = userAgent(app),
                deviceName = deviceName(app),
                appVersion = versionName(app),
            ),
            KeystoreSecretStore(File(base, "secrets")),
            SystemClock,
            events,
            engine,
        )
        val core = unfocusedCore(started)
        mediaCore.slot = started.callSlot()
        voiceSettings.bindSoundboard { core.setSoundboardVolume(it.toUInt()) }
        // Core turns this on when a call starts connecting and off when it ends; idle otherwise.
        core.setKeepAwake(KeepAwake(app))
        val connectivity = app.getSystemService(ConnectivityManager::class.java)
        // Opened files left by an earlier run (another session's, maybe) go first.
        val files = FileOpener(app, core).also { runCatching { it.clear() } }
        val images = AttachmentLoader({ fileId, thumbnail -> core.file(fileId, thumbnail) }, modelScope, maxSide = { imageSide(app) })
        val viewerPictures = ViewerPictureLoader({ fileId -> core.file(fileId, false) }, modelScope, maxSide = { screenSide(app) })
        val saves = MediaSaves(modelScope) { Toast.makeText(app, it, Toast.LENGTH_SHORT).show() }
        val fetchAvatar: suspend (String, Boolean) -> ByteArray = { fileId, thumbnail -> core.file(fileId, thumbnail) }
        val avatars = AvatarLoaders(
            small = AttachmentLoader(fetchAvatar, modelScope, maxSide = { avatarSide(app, Tokens.Avatar.Md) }, budgetBytes = smallAvatarCacheBytes(), cover = true),
            large = AttachmentLoader(fetchAvatar, modelScope, maxSide = { avatarSide(app, Tokens.Avatar.Xl) }, budgetBytes = largeAvatarCacheBytes(), cover = true),
        )
        // On the main thread, as the other lifecycle changes are, so none overtakes another.
        val mainScope = CoroutineScope(modelScope.coroutineContext + Dispatchers.Main.immediate)
        val uploads = UploadWatch(
            AndroidUploadHost(app, core, mainScope),
            mainScope,
            online = connectivity?.activeNetwork != null,
            away = !inForeground,
            size = UploadNotification.size(app),
        )
        // The network back: pictures that failed while it was gone, and still on screen, try again.
        val network = connectivity?.let {
            watchNetwork(it, core, onChanged = { up -> mainScope.launch { uploads.network(up) } }) {
                images.retryFailed()
                avatars.retryFailed()
            }
        }
        // Pictures from other sites: only ever through the library's gate, off until core's rule
        // says otherwise for the account signed in (RemoteContent).
        val pictures = RemotePictureLoader({ url, kind -> started.thirdPartyImage(url, kind.ffi()) }, modelScope, maxSide = { imageSide(app) })
        val remoteContent = RemoteContent(
            core = CoreRemoteContent(core),
            switch = HostThirdPartySwitch(started, core),
            prefs = PrefsRemoteContent(app.getSharedPreferences(PrefsRemoteContent.FILE, Context.MODE_PRIVATE)),
            scope = modelScope,
            session = { core.session() },
            onOff = pictures::clear,
        )
        val voice = VoiceStore(
            core = AndroidVoiceCore(core),
            events = events.observed,
            scope = modelScope,
            platform = AndroidCallPlatform(app),
            outputs = VoiceOutputs.of(gateway.audioOutputs, audioOwnership, modelScope),
            audioOwnership = audioOwnership,
            voiceHost = VoiceHost(modelScope) { core.refreshVoicePresence() },
            inForeground = { SemaphoreHost.inForeground },
            watchLog = { AppLog.i("SemaphoreWatch", it) },
            mediaSettings = voiceSettings.settings,
            engineControls = engine,
            cameraAllowed = {
                app.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
            },
            videoSurface = { sid ->
                val snapshot = gateway.snapshot()
                snapshot.localCamera?.takeIf { it.sid == sid }?.surface()
                    ?: snapshot.participants.firstNotNullOfOrNull { participant ->
                        participant.videoTracks.firstOrNull { it.sid == sid }?.surface()
                    }
            },
        )
        // The call's sound cues (#1183), as this phone's Call sounds setting allows.
        val callSounds = CallSoundsStore(PrefsCallSoundsStorage(app))
        val cues = CallCues(
            events = events.observed,
            calling = calling(voice.call),
            scope = modelScope,
            settings = { callSounds.settings.value },
            player = SoundPoolCuePlayer(app),
            joined = { joined(voice.call.value) },
        )
        callSounds.preview = cues::preview
        // DM rings through the phone's call system (#1008), when it registered; null keeps every ring
        // on the notification path it had before.
        val telecom = TelecomRuntime.platform?.takeIf { TelecomRuntime.registered }?.let { platform ->
            TelecomSession(platform, app, core, voice, modelScope, audioOwnership) {
                app.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
            }
        }
        val telecomFeed = telecom?.let {
            TelecomFeed(
                send = { inputs ->
                    it.controller.update(inputs)
                    it.answering.refresh()
                },
                // Read live: Settings' switch counts from the next ring or call; one in Telecom goes on.
                enabled = TelecomSwitch.feedEnabled(app),
                answerable = it::answerable,
                room = { voice.room.value },
                // Of the room above: while a join moves us, the call model is still the last call's.
                connected = { voice.call.value?.status == CallStatus.Connected && voice.currentRoom() == voice.room.value },
                others = voice::othersInPublishedRoom,
                dmName = voice::currentRoomName,
                dmVideo = voice::currentRoomVideo,
            )
        }
        val incoming = IncomingCalls(
            read = { core.incomingCall() },
            events = events.observed,
            calls = voice.call,
            callRoom = { voice.currentRoom() },
            scope = modelScope,
            outputs = AndroidRingOutputs(app),
            expire = { core.expireIncomingCall() },
            foreground = readable,
            telecom = telecomFeed,
            rooms = voice.room.takeIf { telecom != null },
            answered = { ring -> telecom?.answering?.answered(ring) == true },
            phoneOff = { PrefsPushStore(app).phoneOff },
        )
        telecom?.incomingCalls(incoming)
        // Cleared when a session really ends, not on the signed-out read a cold start makes.
        val notifications = SessionNotifications(AndroidNotifier(app), PrefsNotificationOwner(app))
        val recentEmoji = RecentEmoji(PrefsRecentEmoji(app)) { (core.session() as? SessionState.SignedIn)?.me?.id }
        val store = CoreStore(core, modelScope, events.events, notifier = notifications.forStore,
            onPlaySound = { PrefsPushStore(app).playSound = it }, onRefreshed = remoteContent::refresh, recentEmoji = recentEmoji,
            phoneNotifications = { !PrefsPushStore(app).phoneOff },
            // In the small window a friend request can only be a notification.
            inForeground = { SemaphoreHost.readable },
            assets = AssetPlatform(previewer = { AndroidSoundPreviewer(app) }, decode = ::decodeEmojiPicture, durationMs = ::audioDurationMs),
            sends = { count ->
                val over = uploads.composing(count)
                // Ends off the main thread; the watch is told on it, as for everything else.
                return@CoreStore { failed -> mainScope.launch { over(failed) } }
            },
            intake = contentIntake(app),
        ) {
            mainScope.launch { uploads.sessionEnded() }
            remoteContent.sessionEnded()
            pictures.clear()
            images.clear()
            viewerPictures.clear()
            saves.cancelAll()
            avatars.clear()
            runCatching { files.clear() }
            // Signed out: there is nothing to stay connected for. A tap is not dropped here: this
            // runs once for the signed-out read every start makes before its restore, which is
            // when the tap that started the app is still pending. AppModel.openLink decides (a tap
            // belongs to a restore, and a restore that comes back signed out drops it).
            ConnectionService.stop(app)
            voice.sessionEnded()
            telecom?.signOut()
            // The engine outlives the account: its per-user volumes were this account's.
            engine.sessionEnded()
        }
        val model = AppModel(
            core = core,
            store = store,
            scope = modelScope,
            lastCommunity = FileLastCommunity(File(base, "last-community")),
            lastServer = started.lastServer(),
            networks = connectivity?.let(::connectivityWatch) ?: NetworkWatch.None,
            onSignedIn = { server ->
                // First: another account's notifications go before this one's are posted.
                val another = (core.session() as? uniffi.semaphore.SessionState.SignedIn)?.let { notifications.signedIn(server, it.me.id) }
                // A photo the other account was taking when its process ended.
                if (another == true) ShareCopier.sweep(captureDir(app))
                PushController.refresh(app)
            },
            onSignedOut = {
                PushController.sessionEnded(app)
                notifications.sessionEnded()
                // A share waiting for its conversation, every shared copy and camera capture, was this account's.
                ShareStore.get(app).dropAll()
                // The instance admin pages, their forms and the settings base were this account's.
                store.instanceAdmin.reset()
            },
            onRestoredSignedOut = restoredSignedOut(
                endPush = { PushController.sessionEnded(app) },
                withdrawRing = { IncomingCallNotification.withdraw(app, it) },
                notifications,
                // A killed process's camera capture was that session's.
                dropCaptures = { ShareCopier.sweep(captureDir(app)) },
            ),
            voice = voice,
            voiceSettings = voiceSettings,
            callSounds = callSounds,
            ringing = incoming.ring,
            remoteContent = remoteContent,
            pictures = pictures,
            recents = FileRecentConversations(java.io.File(app.filesDir, "recent-conversations")),
            inForeground = { SemaphoreHost.inForeground },
            actionRunning = { synchronized(lifecycle) { state.actionRunning } },
        )
        telecom?.started(model)
        // Published with whatever the activity recorded meanwhile: a start that finished in the
        // background is suspended now, and `foregrounded` resumes it.
        val accountNotices = AccountNoticeStore(store.notices, store.session, modelScope) {
            core.sessionStorage() == SessionStorage.UNAVAILABLE
        }
        val startedSession = Session(started, model, modelScope, events, network, connectivity, images, avatars, files, saves, voice, gateway, incoming, viewerPictures, cues, telecom, uploads, accountNotices)
        var tapped: NotificationTap? = null
        var friends: FriendsTap? = null
        var call: CallTap? = null
        var appLink: String? = null
        var place: String? = null
        var browserSignInExpired = false
        var idle = false
        val suspend = synchronized(lifecycle) {
            session = startedSession
            browserSignInExpired = pendingBrowserSignInExpired
            pendingBrowserSignInExpired = false
            tapped = pendingTap
            pendingTap = null
            friends = pendingFriends
            pendingFriends = null
            appLink = pendingAppLink
            pendingAppLink = null
            call = pendingCall
            pendingCall = null
            place = pendingPlace
            pendingPlace = null
            val suspended = state.started() == HostLifecycle.Action.Suspend
            idle = state.idle
            suspended
        }
        when {
            suspend -> core.suspend()
            idle -> idleSender.sync { core.setIdle(it) }
        }
        // Once the session is published: what the watch keeps connected applies to it.
        mainScope.launch {
            // As the app is now: it may have left or come back during the start.
            if (inForeground) uploads.returned() else uploads.left()
            events.outgoing.collect { uploads.changed() }
        }
        // Before the taps: they open over it.
        model.restorePlace(place)
        tapped?.let { model.openLink(it.link, it.parentMessageId) }
        friends?.let(model::openFriendRequests)
        call?.let(model::callTapped)
        appLink?.let(model::openAppLink)
        if (browserSignInExpired) model.auth.browserSignInExpired()
        // The foreground as it is now: the activity may have come and gone during the start.
        incoming.setForeground(readable)
        return startedSession
    }

    /** Pixels on the longer side of the largest image box (320 dp) on this screen. */
    private fun imageSide(app: Context): Int = (320 * app.resources.displayMetrics.density).toInt().coerceAtLeast(320)

    /** The screen's longer side in pixels: the viewer decodes a picture no bigger. */
    private fun screenSide(app: Context): Int =
        app.resources.displayMetrics.let { maxOf(it.widthPixels, it.heightPixels) }.coerceAtLeast(320)

    /** An avatar bucket's largest size, [side], in pixels on this screen: its avatars are decoded no bigger. */
    private fun avatarSide(app: Context, side: androidx.compose.ui.unit.Dp): Int =
        (side.value * app.resources.displayMetrics.density).toInt().coerceAtLeast(side.value.toInt())

    private object SystemClock : WallClock {
        override fun nowMs(): ULong = System.currentTimeMillis().toULong()
    }

    /** The default network coming and going, as core's `network_changed`. */
    private fun watchNetwork(
        connectivity: ConnectivityManager,
        core: SemaphoreCore,
        onChanged: (up: Boolean) -> Unit,
        onAvailable: () -> Unit,
    ): ConnectivityManager.NetworkCallback {
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                AppLog.d(TAG, "network available")
                core.networkChanged(NetworkState.AVAILABLE)
                onChanged(true)
                onAvailable()
            }

            override fun onLost(network: Network) {
                AppLog.d(TAG, "network lost")
                core.networkChanged(NetworkState.UNAVAILABLE)
                onChanged(false)
            }
        }
        connectivity.registerDefaultNetworkCallback(callback)
        return callback
    }

    /** [NetworkWatch] over the system's default-network callback: all the platform the model needs. */
    private fun connectivityWatch(connectivity: ConnectivityManager) = NetworkWatch { onAvailable ->
        val networks = NewNetworks(connectivity.activeNetwork)
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                if (!networks.cameUp(network)) return
                AppLog.d(TAG, "network available")
                onAvailable()
            }

            override fun onLost(network: Network) {
                AppLog.d(TAG, "network lost")
            }
        }
        connectivity.registerDefaultNetworkCallback(callback)
        AutoCloseable { runCatching { connectivity.unregisterNetworkCallback(callback) } }
    }

    /** The name the user gave the device, else its model. semaphore-mobile makes it header-safe. */
    private fun deviceName(app: Context): String =
        Settings.Global.getString(app.contentResolver, Settings.Global.DEVICE_NAME)
            ?.takeIf { it.isNotBlank() }
            ?: Build.MODEL

    private fun versionName(app: Context): String =
        runCatching { app.packageManager.getPackageInfo(app.packageName, 0).versionName }
            .getOrNull()
            ?: "0.0.0"
}

/** [UploadWatch]'s way to the app. */
private class AndroidUploadHost(
    private val app: Context,
    private val core: SemaphoreCore,
    private val scope: CoroutineScope,
) : UploadHost {
    override fun outgoing() = core.outgoing()

    override fun sending(on: Boolean) = SemaphoreHost.sending(on)

    override fun startService() = UploadService.start(app)

    override fun alert(notice: UploadNotice?) {
        val manager = app.getSystemService(NotificationManager::class.java)
        if (notice == null) {
            manager.cancel(UploadNotification.ALERT_ID)
        } else {
            AndroidNotifier.createChannels(app)
            manager.notify(UploadNotification.ALERT_ID, UploadNotification.build(app, notice))
        }
    }

    override fun cancelUploads(uploadIds: List<ULong>) {
        scope.launch {
            runCatching { core.cancelUploads(uploadIds) }
                .onFailure { AppLog.w(TAG, "cancel failed: ${it.javaClass.simpleName}") }
        }
    }
}

/**
 * The call slot's media hooks for [LiveKitMediaEngine] until `start` has returned the slot: the
 * engine is built first, since core takes it at start.
 */
private class PendingMediaCore : MediaEngineCore {
    @Volatile
    var slot: SemaphoreCallSlot? = null

    override fun ingestMediaReport(call: ULong, report: MediaReport) {
        slot?.ingestMediaReport(call, report)
    }

    override suspend fun voiceToken(call: ULong): String =
        checkNotNull(slot) { "core is starting" }.voiceToken(call)

    override fun roomCloseEndsCall(call: ULong): Boolean = slot?.roomCloseEndsCall(call) == true
}

/**
 * [LastCommunity] in one small file, one `server<TAB>community` line per server, beside the
 * remembered server (no backups). Written whole through a temp file and a rename.
 */
class FileLastCommunity(private val file: File) : LastCommunity {
    private val lock = Any()

    private fun read(): Map<String, String> = runCatching {
        file.readLines().mapNotNull { line ->
            line.split('\t').takeIf { it.size == 2 }?.let { it[0] to it[1] }
        }.toMap()
    }.getOrDefault(emptyMap())

    override fun get(server: String): String? = synchronized(lock) { read()[server] }

    override fun set(server: String, communityId: String) {
        synchronized(lock) {
            val next = read() + (server to communityId)
            runCatching {
                file.parentFile?.mkdirs()
                val temp = File(file.path + ".tmp")
                temp.writeText(next.entries.joinToString("") { "${it.key}\t${it.value}\n" })
                check(temp.renameTo(file)) { "rename failed" }
            }
        }
    }
}
